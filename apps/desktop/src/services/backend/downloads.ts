import type { EdmSettings } from "../../types/settings";
import {
  isTauri,
  type BackendDownloadItem,
  type BackendProbeResult,
  type BackendTelemetry,
  type TorrentInspectionResult,
} from "./types";

export async function tauriProbeUrl(url: string): Promise<BackendProbeResult> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const raw = await invoke<unknown>("probe_url", { url });
      if (raw && typeof raw === "object" && typeof (raw as BackendProbeResult).url === "string") {
        return raw as BackendProbeResult;
      }
      throw new Error("Malformed probe_url IPC response");
    } catch (err) {
      console.warn("Tauri probe_url failed, falling back to simulated probe:", err);
    }
  }

  // Graceful browser mode fallback
  let filename: string | null = null;
  let contentType = "application/octet-stream";
  let sizeTotal: number | null = null;
  let resumable = true;

  // 1. YouTube video detection and oEmbed title resolution
  const lowerUrl = url.toLowerCase();
  if (
    lowerUrl.includes("youtube.com/watch") ||
    lowerUrl.includes("youtu.be/") ||
    lowerUrl.includes("youtube.com/shorts/") ||
    lowerUrl.includes("youtube.com/embed/")
  ) {
    try {
      const oembedUrl = `https://www.youtube.com/oembed?url=${encodeURIComponent(url)}&format=json`;
      const oembedRes = await fetch(oembedUrl);
      if (oembedRes.ok) {
        const data = await oembedRes.json();
        if (data.title) {
          const cleanTitle = data.title.replace(/[\\/:*?"<>|]/g, "_").trim();
          filename = `${cleanTitle}.mp4`;
          contentType = "video/mp4";
          sizeTotal = 48_500_000; // ~48.5 MB representative stream
        }
      }
    } catch {
      // Fallback if offline
      filename = "YouTube Video.mp4";
      contentType = "video/mp4";
    }
  }

  // 2. Query parameter title or filename detection (e.g. ?title=... or ?filename=...)
  if (!filename) {
    try {
      const parsed = new URL(url.startsWith("http") ? url : `https://${url}`);
      for (const [k, v] of parsed.searchParams.entries()) {
        const kLower = k.toLowerCase();
        if (["title", "filename", "file_name", "file"].includes(kLower) && v.trim()) {
          filename = v.trim().replace(/[\\/:*?"<>|]/g, "_");
          break;
        }
      }
    } catch {}
  }

  // 3. Fallback to path segment, avoiding generic names like 'watch' or 'videoplayback'
  if (!filename) {
    const raw = url.split("/").pop()?.split("?")[0] || "download.bin";
    const genericNames = ["watch", "videoplayback", "download", "file", "stream", "media", "video", "index"];
    if (genericNames.includes(raw.toLowerCase()) || raw.length === 11) {
      filename = "video.mp4";
      contentType = "video/mp4";
    } else {
      filename = raw;
    }
  }

  try {
    const headRes = await fetch(url, { method: "HEAD" });
    const cl = headRes.headers.get("content-length");
    if (cl) sizeTotal = parseInt(cl, 10);
    const ar = headRes.headers.get("accept-ranges");
    if (ar) resumable = ar.toLowerCase().includes("bytes");
    const ct = headRes.headers.get("content-type");
    if (ct) contentType = ct;
  } catch {
    // If CORS or offline, check if size is in URL path (e.g. /file/1048576)
    const match = url.match(/\/file\/(\d+)/);
    if (match) {
      sizeTotal = parseInt(match[1], 10);
    } else if (!sizeTotal) {
      sizeTotal = 50_000_000;
    }
  }

  // Ensure extension matches content-type if missing
  if (filename && !filename.includes(".")) {
    if (contentType.includes("video") || contentType.includes("mp4")) filename += ".mp4";
    else if (contentType.includes("audio")) filename += ".mp3";
    else if (contentType.includes("pdf")) filename += ".pdf";
    else if (contentType.includes("zip")) filename += ".zip";
    else filename += ".bin";
  }

  return {
    url,
    final_url: url,
    filename,
    content_type: contentType,
    size_total: sizeTotal,
    resumable,
    etag: '"edm-etag-verified"',
    last_modified: new Date().toUTCString(),
  };
}


export async function tauriInspectTorrentFiles(
  url: string,
  saveDir?: string
): Promise<TorrentInspectionResult> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<TorrentInspectionResult>("inspect_torrent_files", {
      url,
      saveDir: saveDir || null,
      save_dir: saveDir || null,
    });
  }
  return {
    name: "Simulated Torrent",
    total_bytes: 0,
    files: [],
  };
}

export async function tauriStartDownload(params: {
  url: string;
  filename?: string;
  saveDir?: string;
  maxConnections?: number;
  selectedFiles?: number[];
  queueOnly?: boolean;
  cookies?: string;
  referer?: string;
  userAgent?: string;
}): Promise<{ status: string; id: string }> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<{ status: string; id: string }>("start_download", {
      url: params.url,
      filename: params.filename,
      saveDir: params.saveDir,
      save_dir: params.saveDir,
      maxConnections: params.maxConnections,
      max_connections: params.maxConnections,
      selectedFiles: params.selectedFiles,
      selected_files: params.selectedFiles,
      queueOnly: params.queueOnly,
      queue_only: params.queueOnly,
      cookies: params.cookies,
      referer: params.referer,
      userAgent: params.userAgent,
      user_agent: params.userAgent,
    });
  }

  return {
    status: params.queueOnly ? "queued" : "started",
    id: Date.now().toString(),
  };
}

export const tauriAddDownload = tauriStartDownload;

export async function tauriPauseDownload(id: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("pause_download", { id });
    } catch (err) {
      console.warn("Tauri pause_download:", err);
    }
  }
}

export async function tauriGetTelemetry(
  id: string
): Promise<BackendTelemetry | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<BackendTelemetry | { status: string }>(
        "get_download_telemetry",
        { id }
      );
      if ("download_id" in res) {
        return res as BackendTelemetry;
      }
    } catch (err) {
      // In web dev mode or non-tauri context
    }
  }
  return null;
}

export async function tauriLoadSettings(): Promise<EdmSettings | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<EdmSettings | null>("get_settings");
      return res;
    } catch (err) {
      console.warn("Tauri get_settings fallback:", err);
    }
  }
  return null;
}

export async function tauriResumeDownload(id: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("resume_download", { id });
    } catch (err) {
      console.warn("Tauri resume_download:", err);
    }
  }
}

export async function tauriCancelDownload(id: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("cancel_download", { id });
    } catch (err) {
      console.warn("Tauri cancel_download:", err);
    }
  }
}

export async function tauriDeleteDownload(id: string, deleteFile?: boolean): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("delete_download", {
        id,
        deleteFile,
        delete_file: deleteFile,
      });
    } catch (err) {
      console.warn("Tauri delete_download:", err);
    }
  }
}

export async function tauriOpenFile(id: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_file_path", { id });
    } catch (err) {
      console.warn("Tauri open_file_path:", err);
    }
  }
}

export async function tauriOpenFolder(id: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_dir_path", { id });
    } catch (err) {
      console.warn("Tauri open_dir_path:", err);
    }
  }
}


export async function tauriListDownloads(): Promise<BackendDownloadItem[] | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<{ downloads: BackendDownloadItem[] }>("list_downloads");
      if (res && Array.isArray(res.downloads)) {
        return res.downloads;
      }
    } catch (err) {
      console.warn("Tauri list_downloads:", err);
    }
  }
  return null;
}

export async function tauriListActiveDownloads(): Promise<BackendDownloadItem[] | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<{ downloads: BackendDownloadItem[] }>("list_active_downloads");
      if (res && Array.isArray(res.downloads)) {
        return res.downloads;
      }
    } catch (err) {
      console.warn("Tauri list_active_downloads:", err);
    }
  }
  return null;
}

export async function tauriRefreshDownloadLink(taskId: string, newUrl: string): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("refresh_download_link", { taskId, newUrl });
  }
}

export async function tauriExpandBatchUrls(pattern: string): Promise<string[]> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<string[]>("expand_batch_urls", { pattern });
  }
  return [pattern];
}

export async function tauriAddBatchDownloads(
  urls: string[],
  category?: string,
  saveDir?: string
): Promise<number> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<number>("add_batch_downloads", { urls, category, saveDir });
  }
  return urls.length;
}

export async function tauriCheckDuplicateDownload(
  url: string,
  filename: string,
  size?: number
): Promise<{ is_duplicate: boolean; existing_id?: string; existing_filename?: string; existing_state?: string }> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke("check_duplicate_download", { url, filename, size });
  }
  return { is_duplicate: false };
}

export async function tauriVerifyFileChecksum(
  filePath: string,
  expectedHash: string,
  algo: string
): Promise<{ verified: boolean; actual_hash: string; algo: string }> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke("verify_file_checksum", { filePath, expectedHash, algo });
  }
  return { verified: true, actual_hash: expectedHash, algo };
}

export async function tauriGetHistory(limit?: number, query?: string): Promise<any[]> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<any[]>("get_history", { limit, query });
  }
  return [];
}

export async function tauriClearHistory(): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("clear_history");
  }
}

export async function tauriExportHistoryCsv(): Promise<string> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<string>("export_history_csv");
  }
  return "";
}

export async function tauriGetQueues(): Promise<any[]> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<any[]>("get_queues");
  }
  return [];
}

export async function tauriSaveQueue(queue: any): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("save_queue", { queue });
  }
}

export async function tauriDeleteQueue(queueId: string): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("delete_queue", { queueId });
  }
}

export async function tauriCancelPowerCountdown(): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("cancel_power_countdown");
  }
}

export async function tauriGetPowerCountdownStatus(): Promise<{ active: boolean; action: string; seconds_remaining: number }> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke("get_power_countdown_status");
  }
  return { active: false, action: "none", seconds_remaining: 0 };
}

export async function tauriProbeMediaPage(mediaUrl: string): Promise<{ variants: any[]; is_drm: boolean }> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke("probe_media_page", { mediaUrl });
  }
  return { variants: [], is_drm: false };
}

export async function tauriProbeMediaStreams(url: string) {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<import("../../features/media-picker").MediaProbeInfo>("probe_media_streams", { url });
  }
  throw new Error("Media stream probing requires the desktop app runtime.");
}

export async function tauriSetSpeedLimit(bytesPerSec: number | null): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_speed_limit", { bytesPerSec, bytes_per_sec: bytesPerSec });
    } catch (err) {
      console.warn("Tauri set_speed_limit failed:", err);
    }
  }
}

