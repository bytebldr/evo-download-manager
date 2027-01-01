import { useEffect } from "react";
import { tauriGetTelemetry } from "../services/tauriBridge";
import { formatSpeed, formatEta } from "../utils/format";
import { savePersistedTelemetryEntry } from "../features/download-status";
import {
  STALLED_THRESHOLD_MS,
  TELEMETRY_TICK_INTERVAL_MS,
  UI_THROTTLE_MS,
} from "../config/constants";
import type { WorkerInfo } from "../App";
export function useTelemetryPolling(deps: any) {
  useEffect(() => {
    if (!deps.hasDownloadingTasks) return;

    let cancelled = false;
    let pollInFlight = false;
    const interval = setInterval(async () => {
      if (document.hidden || pollInFlight) return;
      pollInFlight = true;
      try {
      const activeTasks = deps.downloadsRef.current.filter(
        (d: any) => d.state === "downloading" && d.eta !== "Finished"
      );
      // Prune smoothing state for completed/paused/deleted tasks to prevent unbounded Map growth.
      const activeIds = new Set(activeTasks.map((t: any) => t.id));
      for (const cachedId of Array.from(deps.telemetrySmoothingRef.current.keys())) {
        if (!activeIds.has(cachedId)) {
          deps.telemetrySmoothingRef.current.delete(cachedId);
        }
      }
      if (activeTasks.length === 0) return;
      const updates = await Promise.all(
        activeTasks.map(async (task: any) => {
          const telem = await tauriGetTelemetry(task.id);
          let newWorkers: WorkerInfo[] = [];

          let smooth = deps.telemetrySmoothingRef.current.get(task.id);
          if (!smooth) {
            const nowInit = Date.now();
            smooth = {
              lastValidEta: task.eta || "Calculating...",
              lastProgressTime: nowInit,
              lastTickTime: nowInit,
              lastHistorySampleTime: nowInit,
              speedSamples: [],
              elapsedSeconds: task.elapsedSeconds || 0,
              lastUiUpdate: 0,
              displayedEta: task.eta || "Calculating...",
              displayedSpeed: task.speed || "0 B/s",
              displayedConns: task.connections || 8,
            };
            deps.telemetrySmoothingRef.current.set(task.id, smooth);
          }

          if (telem) {
            const phase = (telem as any).phase;
            const rawDone = telem.downloaded_bytes;
            const isMediaStreamPhase =
              phase === "DownloadingVideo" ||
              phase === "DownloadingAudio" ||
              phase === "Merging" ||
              phase === "Resolving";
            const effectiveTotal = telem.total_bytes && telem.total_bytes > 0
              ? telem.total_bytes
              : (phase === "Resolving" || isMediaStreamPhase ? 0 : task.sizeTotal);
            let calculatedPct = 0;
            if (effectiveTotal > 0) {
              calculatedPct = Math.min(99, Math.floor((rawDone / effectiveTotal) * 100));
            }
            const telemPct = Math.min(100, Math.floor(telem.progress_pct || 0));
            const isFinished =
              phase === "Completed" ||
              task.state === "completed" ||
              task.eta === "Finished";
            const rawProgress = isFinished
              ? 100
              : isMediaStreamPhase
                ? Math.min(99, telemPct)
                : Math.min(99, Math.max(calculatedPct, telemPct));
            const sizeTotal = effectiveTotal > 0
              ? effectiveTotal
              : (rawDone > 0 && rawProgress > 0 ? Math.round((rawDone / (rawProgress / 100))) : 0);
            const sizeDone = isFinished && sizeTotal > 0 ? sizeTotal : rawDone;
            const progress = isFinished ? 100 : (phase === "Merging" ? 95 : (phase === "Resolving" ? 0 : rawProgress));
            const now = Date.now();
            // Advance by real wall time (up to 300s jump cap); pause/resume clears `smooth`.
            const dtSecs = Math.min(300.0, Math.max(0, (now - smooth.lastTickTime) / 1000));
            smooth.lastTickTime = now;

            if (!isFinished) {
              smooth.elapsedSeconds += dtSecs;
            } else if (smooth.elapsedSeconds === 0 && (task.elapsedSeconds || 0) > 0) {
              smooth.elapsedSeconds = task.elapsedSeconds || 0;
            }

            // Speed smoothing EMA (8s window = 32 samples @ 250ms)
            const instantSpeed = Math.floor((telem.instant_throughput_bps || telem.rolling_throughput_bps) / 8);
            if (instantSpeed > 0) {
              smooth.lastProgressTime = now;
            }
            smooth.speedSamples = [...smooth.speedSamples.slice(-31), instantSpeed];
            const smoothedSpeedBps = Math.round(
              smooth.speedSamples.reduce((a: number, b: number) => a + b, 0) / smooth.speedSamples.length
            );

            // Phase and ETA stability logic (AdaptiveTelemetry is single source of truth)
            const isWarmup = smooth.elapsedSeconds < 3 && sizeDone < 1024 * 1024;
            let currentEta = smooth.lastValidEta || "Calculating...";

            if (isFinished) {
              currentEta = "Finished";
              smooth.lastValidEta = "Finished";
            } else if (phase === "Verifying" || telem.decision_reason?.toLowerCase().includes("verif")) {
              smooth.lastProgressTime = now;
              currentEta = telem.decision_reason || "Verifying local files...";
              smooth.lastValidEta = currentEta;
            } else if (phase === "Resolving" || telem.decision_reason?.toLowerCase().includes("fetching video info") || telem.decision_reason?.toLowerCase().includes("resolv")) {
              smooth.lastProgressTime = now;
              currentEta = telem.decision_reason || "Resolving metadata...";
              smooth.lastValidEta = currentEta;
            } else if (phase === "Merging" || telem.decision_reason?.toLowerCase().includes("merg")) {
              currentEta = "Merging...";
              smooth.lastValidEta = "Merging...";
            } else if (isWarmup) {
              currentEta = "Calculating...";
            } else if (telem.eta_seconds !== null && telem.eta_seconds !== undefined && telem.eta_seconds > 0) {
              currentEta = formatEta(telem.eta_seconds);
              smooth.lastValidEta = currentEta;
            } else if (smoothedSpeedBps > 0 && sizeTotal > sizeDone) {
              const rawSec = Math.ceil((sizeTotal - sizeDone) / smoothedSpeedBps);
              currentEta = formatEta(rawSec);
              smooth.lastValidEta = currentEta;
            } else {
              // Speed is zero: only show Stalled if zero bytes for >= 10s during active download
              const stalledMs = now - smooth.lastProgressTime;
              if (phase === "Verifying" || telem.decision_reason?.toLowerCase().includes("verif")) {
                smooth.lastProgressTime = now;
                currentEta = telem.decision_reason || "Verifying local files...";
              } else if (phase === "Resolving" || telem.decision_reason?.toLowerCase().includes("resolv")) {
                currentEta = telem.decision_reason || "Fetching video info...";
              } else if (phase === "Merging") {
                currentEta = "Merging...";
              } else if (stalledMs < STALLED_THRESHOLD_MS && smooth.lastValidEta && smooth.lastValidEta !== "Calculating...") {
                currentEta = smooth.lastValidEta;
              } else if (stalledMs >= STALLED_THRESHOLD_MS && (phase === "DownloadingVideo" || phase === "DownloadingAudio" || phase === "Downloading" || !phase)) {
                currentEta = "Stalled";
              }
            }

            const isVerifying = phase === "Verifying" || telem.decision_reason?.toLowerCase().includes("verif");
            const targetConns = isFinished
              ? 0
              : isVerifying
              ? 0
              : (telem.active_connections !== undefined ? telem.active_connections : (telem.target_connections || 1));

            // Throttle UI label updates to at most 1-2 per second (500ms)
            if (now - smooth.lastUiUpdate >= UI_THROTTLE_MS || isFinished) {
              smooth.displayedEta = currentEta;
              smooth.displayedSpeed = isFinished ? "0 B/s" : formatSpeed(smoothedSpeedBps);
              smooth.displayedConns = targetConns;
              smooth.lastUiUpdate = now;
            }

            const isTorrent =
              task.url.startsWith("magnet:") ||
              task.url.toLowerCase().includes(".torrent") ||
              task.name.toLowerCase().endsWith(".torrent") ||
              task.category?.toLowerCase() === "torrents";

            if (telem.workers && telem.workers.length > 0) {
              const rawWorkerBpsSum = telem.workers.reduce((acc, w) => acc + (w.speed_bps || 0), 0);
              const activeCount = telem.workers.filter(
                (w: any) => w.status === "downloading" || w.status === "connecting"
              ).length || telem.workers.length;

              newWorkers = telem.workers.map((w: any) => {
                let workerSpeedBps = 0;
                if (!isFinished && smoothedSpeedBps > 0) {
                  if (rawWorkerBpsSum > 0) {
                    workerSpeedBps = Math.round(smoothedSpeedBps * ((w.speed_bps || 0) / rawWorkerBpsSum));
                  } else if (w.status === "downloading" || w.status === "connecting") {
                    workerSpeedBps = Math.floor(smoothedSpeedBps / activeCount);
                  }
                }

                let workerStatusStr = w.status;
                if (isFinished || w.status === "completed") {
                  workerStatusStr = isTorrent ? "Complete" : "Chunk verified • Complete";
                } else if (w.status === "downloading") {
                  workerStatusStr = isTorrent ? "Active swarm exchange" : "Receiving chunk (HTTP 206)...";
                } else if (w.status === "stalled") {
                  workerStatusStr = "Worker stalled • Reconnecting...";
                } else if (w.status === "connecting") {
                  workerStatusStr = isTorrent ? "Contacting peer..." : "Connecting socket...";
                }

                return {
                  idx: w.idx,
                  start: w.start,
                  end: w.end,
                  pos: isFinished ? w.end : w.pos,
                  speed: isFinished ? "0 B/s" : formatSpeed(workerSpeedBps),
                  status: workerStatusStr,
                };
              });
            } else if (isFinished && task.workers && task.workers.length > 0) {
              newWorkers = task.workers.map((w: any) => ({
                ...w,
                pos: w.end,
                speed: "0 B/s",
                status: isTorrent ? "Complete" : "Chunk verified • Complete",
              }));
            } else {
              const numConns = Math.max(1, smooth.displayedConns);
              const chunkBytes = Math.floor(sizeTotal / numConns);
              newWorkers = Array.from({ length: numConns }).map((_, idx) => {
                const start = idx * chunkBytes;
                const end = idx === numConns - 1 ? sizeTotal : (idx + 1) * chunkBytes;
                const rangeSize = end - start;
                const workerBytes = Math.min(rangeSize, Math.floor((rangeSize * progress) / 100));
                return {
                  idx,
                  start,
                  end,
                  pos: start + workerBytes,
                  speed: formatSpeed(Math.floor(smoothedSpeedBps / numConns)),
                  status: isFinished
                    ? isTorrent ? "Complete" : "Chunk verified • Complete"
                    : isTorrent ? "Active swarm exchange" : "Receiving chunk (HTTP 206)...",
                };
              });
            }

            // Sample speed/upload histories once per real second to match SQLite ActiveTelemetryRecorder
            // and keep SpeedChart's 1s axis/hover elapsed labels accurate (60 samples = 60 real seconds).
            const prevHistory = task.speedHistory || [];
            const prevUlHistory = task.uploadHistory || [];
            const shouldSampleHistory =
              isFinished ||
              prevHistory.length === 0 ||
              now - (smooth.lastHistorySampleTime || 0) >= 1000;
            const hasNonZeroHistory = prevHistory.some((v: number) => v > 0);
            const uploadBps = Math.floor((telem.upload_throughput_bps || 0) / 8);
            let history = prevHistory;
            let ulHistory = prevUlHistory;
            if (shouldSampleHistory) {
              smooth.lastHistorySampleTime = now;
              history = isFinished
                ? hasNonZeroHistory
                  ? prevHistory
                  : smoothedSpeedBps > 0
                    ? [...prevHistory.slice(-59), smoothedSpeedBps]
                    : prevHistory.length > 0
                      ? prevHistory
                      : [0]
                : [...prevHistory.slice(-59), smoothedSpeedBps];
              ulHistory = [...prevUlHistory.slice(-59), uploadBps];
            }
            const peak = Math.max(task.peakSpeedBps || 0, smoothedSpeedBps);
            const uploadedBytes = (telem as any).uploaded_bytes ?? (task as any).uploadedBytes ?? 0;

            // Trigger alert notification immediately upon reaching completion
            if (isFinished && !deps.notifiedCompletedIdsRef.current.has(task.id)) {
              deps.triggerCompletionNotification(task.name, task.id);
            }

            const finalElapsedSeconds = isFinished
              ? (Math.floor(smooth.elapsedSeconds) || task.elapsedSeconds || 0)
              : Math.floor(smooth.elapsedSeconds);

            const lastPersist = (smooth as any).lastPersistTime || 0;
            if (isFinished || now - lastPersist >= 1500) {
              (smooth as any).lastPersistTime = now;
              savePersistedTelemetryEntry(
                task.id,
                {
                  speedHistory: history,
                  uploadHistory: ulHistory,
                  peakSpeedBps: peak,
                  elapsedSeconds: finalElapsedSeconds || task.elapsedSeconds || 0,
                  uploadedBytes,
                },
                isFinished
              );
            }

            return {
              id: task.id,
              sizeDone,
              sizeTotal,
              totalBytes: sizeTotal,
              progress,
              speed: smooth.displayedSpeed,
              speedBps: isFinished ? 0 : smoothedSpeedBps,
              eta: smooth.displayedEta,
              connections: smooth.displayedConns,
              state: isFinished ? ("completed" as const) : ("downloading" as const),
              workers: newWorkers,
              completedRanges: telem.completed_ranges ?? task.completedRanges,
              speedHistory: history,
              uploadHistory: ulHistory,
              peakSpeedBps: peak,
              elapsedSeconds: finalElapsedSeconds || task.elapsedSeconds || 0,
              uploadedBytes,
            };
          } else {
            const now = Date.now();
            // Advance by real wall time (up to 300s jump cap); pause/resume clears `smooth`.
            const dtSecs = Math.min(300.0, Math.max(0, (now - smooth.lastTickTime) / 1000));
            smooth.lastTickTime = now;
            if (task.state === "downloading" && task.eta !== "Finished" && task.progress < 100) {
              smooth.elapsedSeconds += dtSecs;
              const nextElapsed = Math.floor(smooth.elapsedSeconds) || task.elapsedSeconds || 0;
              if (now - smooth.lastUiUpdate >= 1500) {
                smooth.lastUiUpdate = now;
                savePersistedTelemetryEntry(task.id, {
                  speedHistory: task.speedHistory || [0],
                  uploadHistory: task.uploadHistory || [],
                  peakSpeedBps: task.peakSpeedBps || 0,
                  elapsedSeconds: nextElapsed,
                  uploadedBytes: task.uploadedBytes || 0,
                });
              }
            }
            return {
              id: task.id,
              elapsedSeconds: Math.floor(smooth.elapsedSeconds) || task.elapsedSeconds || 0,
            };
          }
        })
      );

      if (cancelled) return;
      const updateMap = new Map(updates.map((u) => [u.id, u]));
      deps.setDownloads((prev: any[]) =>
        prev.map((d: any) => {
          // Only apply telemetry updates if task is still actively downloading (prevents overwriting Pause).
          if (d.state !== "downloading") return d;
          const match = updateMap.get(d.id);
          return match ? { ...d, ...match } : d;
        })
      );

      deps.setSelectedDownload((prev: any) => {
        if (!prev || prev.state !== "downloading") return prev;
        const match = updateMap.get(prev.id);
        return match ? { ...prev, ...match } : prev;
      });
      } finally {
        pollInFlight = false;
      }
    }, TELEMETRY_TICK_INTERVAL_MS);

    return () => {
      cancelled = true;
      clearInterval(interval);
    };
  }, [deps.hasDownloadingTasks]);
}
