import { useEffect } from "react";
import { isTauri, tauriListDownloads } from "../services/tauriBridge";
import { formatSpeed, formatEta } from "../utils/format";
import { loadTelemetryCacheMap, resolveDownloadTelemetry, savePersistedTelemetryEntry } from "../features/download-status";
import {
  BACKEND_STATE_MAP,
  BACKEND_SYNC_INTERVAL_MS,
  LOCAL_PREVIEW_GRACE_MS,
  VALID_DOWNLOAD_CATEGORIES,
  joinPath,
} from "../config/constants";
import type { DownloadItem } from "../App";
export function useBackendSync(deps: any) {
  useEffect(() => {
    let mounted = true;

    const syncWithBackend = async () => {
      const backendItems = await tauriListDownloads();
      if (!backendItems || !mounted) return;

      deps.setDownloads((prev: DownloadItem[]) => {
        const existingMap = new Map<string, DownloadItem>(prev.map((item: DownloadItem) => [item.id, item]));
        const cacheMap = loadTelemetryCacheMap();

        const updated: DownloadItem[] = backendItems.map((b) => {
          const existing = existingMap.get(b.id);
          const rawState = BACKEND_STATE_MAP[b.state] || (existing?.state || "downloading");
          const isCompleted = b.state === "completed";
          const total = Math.max(b.size_total || 0, existing?.sizeTotal || 0);
          const done = Math.max(b.size_done || 0, existing?.sizeDone || 0);
          const calculatedPct = total > 0 ? Math.min(isCompleted ? 100 : 99, Math.floor((done / total) * 100)) : 0;
          const pct = isCompleted ? 100 : Math.min(99, Math.max(calculatedPct, existing?.progress || 0));
          const speedVal = b.speed_bytes_per_sec || 0;
          const activelyReceiving = speedVal > 0 || (existing !== undefined && done > existing.sizeDone);
          const effectiveState =
            !isCompleted && rawState === "queued" && activelyReceiving ? ("downloading" as const) : rawState;

          const category = VALID_DOWNLOAD_CATEGORIES.includes(b.category as any)
            ? (b.category as DownloadItem["category"])
            : "Programs";

          const domain = (() => {
            try {
              return new URL(b.url).hostname;
            } catch {
              return "web";
            }
          })();

          if (existing && existing.state !== "completed" && isCompleted) {
            deps.triggerCompletionNotification(b.filename, b.id, b.save_dir ? joinPath(b.save_dir, b.filename) : undefined);
          }
          const itemState = isCompleted ? ("completed" as const) : effectiveState;
          const finalTotal = isCompleted && total === 0 && done > 0 ? done : total;
          const finalDone = isCompleted && finalTotal > 0 ? finalTotal : done;
          const cached = cacheMap[b.id];
          const isDownloading = itemState === "downloading";
          const currentBps = isDownloading ? speedVal : 0;
          const resolvedTelem = resolveDownloadTelemetry({
            isDownloading,
            isCompleted,
            currentSpeedBps: currentBps,
            existing,
            cached,
            backend: b,
          });
          const history = resolvedTelem.speedHistory;
          const baseUploadHist = resolvedTelem.uploadHistory;
          const basePeak = resolvedTelem.peakSpeedBps;
          const baseElapsed = resolvedTelem.elapsedSeconds;
          const baseUploaded = resolvedTelem.uploadedBytes;

          if (isDownloading || (existing && existing.state !== "completed" && isCompleted)) {
            if (history.some((v) => v > 0) || basePeak > 0 || baseElapsed > 0) {
              savePersistedTelemetryEntry(
                b.id,
                {
                  speedHistory: history,
                  uploadHistory: baseUploadHist,
                  peakSpeedBps: basePeak,
                  elapsedSeconds: baseElapsed,
                  uploadedBytes: baseUploaded,
                },
                Boolean(existing && existing.state !== "completed" && isCompleted)
              );
            }
          }

          // Single source of truth: preserve live smoothed ETA and connections from telemetry
          const eta = isCompleted
            ? "Finished"
            : itemState === "failed"
            ? (b.error_msg || "Download Failed")
            : itemState === "paused"
            ? "Paused"
            : (existing?.eta && existing.eta !== "—"
                ? existing.eta
                : (b.eta_seconds ? formatEta(b.eta_seconds) : "Calculating..."));

          const isTorrentItem =
            b.url.startsWith("magnet:") ||
            b.url.toLowerCase().includes(".torrent") ||
            b.filename.toLowerCase().endsWith(".torrent") ||
            category.toLowerCase() === "torrents";
          const finalWorkers = isCompleted && existing?.workers
            ? existing.workers.map((w: any) => ({
                ...w,
                pos: w.end,
                speed: "0 B/s",
                status: isTorrentItem ? "Complete" : "Chunk verified • Complete",
              }))
            : existing?.workers;

          return {
            id: b.id,
            name: b.filename,
            category,
            sizeTotal: finalTotal,
            totalBytes: finalTotal,
            sizeDone: finalDone,
            error_msg: b.error_msg || existing?.error_msg || null,
            speed: isDownloading ? (speedVal > 0 ? formatSpeed(speedVal) : (existing?.speed || "0 B/s")) : "0 B/s",
            speedBps: isDownloading ? (speedVal > 0 ? speedVal : (existing?.speedBps || 0)) : 0,
            eta,
            connections: isDownloading ? (existing?.connections || b.connections || 1) : 0,
            state: itemState,
            progress: isCompleted ? 100 : pct,
            url: b.url,
            domain,
            createdAt: b.created_at ? new Date(b.created_at).getTime() : (existing?.createdAt || Date.now()),
            dateAdded: b.created_at ? new Date(b.created_at).toLocaleDateString() : (existing?.dateAdded || "Today"),
            workers: finalWorkers,
            completedRanges: existing?.completedRanges,
            speedHistory: history,
            uploadHistory: baseUploadHist,
            uploadedBytes: baseUploaded,
            peakSpeedBps: basePeak,
            elapsedSeconds: baseElapsed,
          };
        });

        // Also keep any local-only preview items that haven't hit backend yet
        const backendIds = new Set(backendItems.map((b) => b.id));
        for (const item of prev) {
          if (!backendIds.has(item.id) && Date.now() - (item.createdAt || Number(item.id) || 0) < LOCAL_PREVIEW_GRACE_MS) {
            updated.push(item);
          }
        }

        return updated;
      });
    };

    // Initial immediate sync
    syncWithBackend();

    // Listen for backend downloads-changed and prompt-add-download events
    let unlisten: (() => void) | undefined;
    let unlistenPrompt: (() => void) | undefined;
    if (isTauri()) {
      import("@tauri-apps/api/event").then(({ listen }) => {
        try {
          listen("downloads-changed", () => {
            syncWithBackend();
          }).then((fn) => {
            if (mounted) unlisten = fn;
            else fn();
          }).catch(() => {});

          listen<{ url: string; filename?: string; size?: number | null }>(
            "prompt-add-download",
            (event) => {
              if (!event.payload?.url) return;
              deps.setPendingCapture({
                url: event.payload.url,
                filename: event.payload.filename,
                size: event.payload.size,
              });
              deps.setIsAddSchedulerMode(false);
              deps.setIsAddModalOpen(true);
            }
          ).then((fn) => {
            if (mounted) unlistenPrompt = fn;
            else fn();
          }).catch(() => {});
        } catch {}
      }).catch(() => {});
    }

    // Fast sync interval (paused while document is hidden/minimized)
    const interval = setInterval(() => {
      if (!document.hidden) {
        void syncWithBackend();
      }
    }, BACKEND_SYNC_INTERVAL_MS);
    return () => {
      mounted = false;
      clearInterval(interval);
      if (unlisten) unlisten();
      if (unlistenPrompt) unlistenPrompt();
    };
  }, []);
}
