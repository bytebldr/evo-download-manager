import type { EdmSettings } from "../types/settings";
import { APP_VERSION } from "../config/constants";

// Safe dynamic check for Tauri v2 runtime
export const isTauri = (): boolean => {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
};

export interface BackendProbeResult {
  url: string;
  final_url: string;
  filename: string | null;
  content_type: string | null;
  size_total: number | null;
  resumable: boolean;
  etag: string | null;
  last_modified: string | null;
}

export interface BackendTelemetry {
  download_id: string;
  total_bytes: number | null;
  downloaded_bytes: number;
  progress_pct: number;
  instant_throughput_bps: number;
  rolling_throughput_bps: number;
  upload_throughput_bps?: number;
  uploaded_bytes?: number;
  active_connections: number;
  target_connections?: number;
  live_workers?: number;
  max_allowed_connections: number;
  mode: "auto" | "optimizing" | "stable" | "limited" | "fallback_single_stream";
  phase?: string | null;
  bottleneck?: string;
  mirror_lanes?: Record<string, number>;
  server_cap?: number | null;
  server_cap_ttl_secs?: number | null;
  global_share?: number;
  slope?: number;
  fair_share_bps?: number;
  median_conn_bps?: number;
  warm_lanes?: number;
  guard_fired?: string | null;
  decision_log?: string[];
  eta_seconds: number | null;
  decision_reason: string;
  workers: Array<{
    idx: number;
    start: number;
    end: number;
    pos: number;
    bytes_downloaded: number;
    speed_bps: number;
    status: string;
    retry_count: number;
  }>;
  completed_ranges?: [number, number][];
}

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

export interface TorrentFileEntry {
  index: number;
  path: string;
  size_bytes: number;
}

export interface TorrentInspectionResult {
  name: string;
  total_bytes: number;
  files: TorrentFileEntry[];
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

export interface BackendDownloadItem {
  id: string;
  url: string;
  filename: string;
  save_dir: string;
  category: string;
  state: string;
  size_total: number | null;
  size_done: number;
  resumable: boolean;
  speed_bytes_per_sec: number;
  connections: number;
  eta_seconds?: number | null;
  created_at: string;
  completed_at: string | null;
  error_msg: string | null;
  elapsed_seconds?: number | null;
  peak_speed_bps?: number | null;
  speed_history?: number[] | null;
  upload_history?: number[] | null;
  uploaded_bytes?: number | null;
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

export async function tauriSaveSettings(settings: EdmSettings): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("save_settings", { settings });
    } catch (err) {
      console.warn("Tauri save_settings fallback:", err);
    }
  }
}

export async function tauriWindowMinimize(): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("app_minimize");
      return;
    } catch (_) {}
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().minimize();
    } catch (err) {
      console.warn("Tauri window minimize:", err);
    }
  }
}

export async function tauriWindowToggleMaximize(): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("app_toggle_maximize");
      return;
    } catch (_) {}
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().toggleMaximize();
    } catch (err) {
      console.warn("Tauri window toggle maximize:", err);
    }
  }
}

export async function tauriWindowClose(): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("app_close");
      return;
    } catch (_) {}
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().close();
    } catch (err) {
      console.warn("Tauri window close:", err);
    }
  }
}

export async function tauriStartDragging(): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("app_start_dragging");
      return;
    } catch (_) {}
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      await getCurrentWindow().startDragging();
    } catch (err) {
      console.warn("Tauri window start dragging:", err);
    }
  }
}

export async function tauriGetFeaturePacks(): Promise<any[]> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<unknown>("get_feature_packs");
      return Array.isArray(res) ? res : [];
    } catch (err) {
      console.warn("Tauri get_feature_packs:", err);
    }
  }
  return [];
}

export async function tauriGetExtensionToken(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const tok = await invoke<unknown>("get_extension_token");
      return typeof tok === "string" ? tok : "";
    } catch (err) {
      console.warn("Tauri get_extension_token:", err);
    }
  }
  return "";
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_name: string;
  release_notes: string;
  published_at: string;
  download_url: string | null;
  asset_name: string | null;
  asset_size: number;
  html_url: string;
}

export interface OtaProgress {
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  status: "downloading" | "ready" | string;
}

export async function tauriGetAppVersion(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("get_app_version");
    } catch (err) {
      console.warn("Tauri get_app_version failed:", err);
    }
  }
  return APP_VERSION;
}

function isSemverNewer(latest: string, current: string): boolean {
  const pLatest = latest.split(".").map((n) => parseInt(n, 10));
  const pCurrent = current.split(".").map((n) => parseInt(n, 10));
  for (let i = 0; i < 3; i++) {
    const l = pLatest[i] || 0;
    const c = pCurrent[i] || 0;
    if (l > c) return true;
    if (l < c) return false;
  }
  return false;
}

export async function tauriCheckForUpdates(): Promise<UpdateCheckResult> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<UpdateCheckResult>("check_for_updates");
    } catch (err) {
      console.warn("Tauri check_for_updates failed, using fallback:", err);
    }
  }

  const currentVersion = APP_VERSION;

  // Web fallback: query GitHub releases API directly
  try {
    const res = await fetch("https://api.github.com/repos/bytebldr/evo-download-manager/releases/latest", {
      headers: {
        Accept: "application/vnd.github.v3+json",
      },
    });
    if (res.ok) {
      const release = await res.json();
      const rawTag = (release.tag_name || "").replace(/^v/i, "").trim();
      const setupAsset =
        (release.assets || []).find((a: any) =>
          a.name.endsWith(".exe") && a.name.toLowerCase().includes("setup")
        ) || (release.assets || []).find((a: any) => a.name.endsWith(".exe"));

      return {
        current_version: currentVersion,
        latest_version: rawTag || currentVersion,
        update_available: isSemverNewer(rawTag, currentVersion),
        release_name: release.name || release.tag_name || `v${rawTag}`,
        release_notes: release.body || "",
        published_at: release.published_at || "",
        download_url: setupAsset?.browser_download_url || null,
        asset_name: setupAsset?.name || null,
        asset_size: setupAsset?.size || 0,
        html_url: release.html_url || "https://github.com/bytebldr/evo-download-manager/releases",
      };
    }
  } catch {
    // If GitHub API fetch fails or is blocked by CORS/network, use clean up-to-date fallback
  }

  return {
    current_version: currentVersion,
    latest_version: currentVersion,
    update_available: false,
    release_name: `v${currentVersion} Production`,
    release_notes: "EDM is up to date.",
    published_at: new Date().toISOString(),
    download_url: null,
    asset_name: null,
    asset_size: 0,
    html_url: "https://github.com/bytebldr/evo-download-manager/releases",
  };
}

export async function tauriInstallUpdate(downloadUrl: string): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("install_update", { downloadUrl });
  } else {
    window.open(downloadUrl, "_blank");
  }
}

export async function tauriStartOtaUpdate(downloadUrl?: string): Promise<void> {
  let url = downloadUrl;
  if (!url) {
    const update = await tauriCheckForUpdates();
    if (!update.update_available || !update.download_url) {
      throw new Error("No update package available to install");
    }
    url = update.download_url;
  }
  return await tauriInstallUpdate(url);
}

export async function tauriOpenInstallerFolder(): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("open_installer_folder");
  }
}

export async function tauriListenOtaProgress(
  callback: (progress: OtaProgress) => void
): Promise<() => void> {
  if (isTauri()) {
    try {
      const { listen } = await import("@tauri-apps/api/event");
      return await listen<OtaProgress>("ota-progress", (event) => {
        callback(event.payload);
      });
    } catch (err) {
      console.warn("Tauri listen ota-progress failed:", err);
    }
  }
  return () => {};
}

export interface BrowserDiagnostic {
  browser: string;
  registry_key: string;
  helper_registered: boolean;
  manifest_path: string | null;
  manifest_exists: boolean;
  helper_path: string | null;
  helper_exists: boolean;
  origin_matched: boolean;
  error: string | null;
  connected_extension_id?: string | null;
}

export interface DiagnosticsReport {
  app_version: string;
  os: string;
  helper_path: string | null;
  app_exe_path: string | null;
  app_installed: boolean;
  ws_port_ready: boolean;
  time_to_ready_ms: number | null;
  last_wake_error: string | null;
  last_wake_timestamp: string | null;
  browsers: BrowserDiagnostic[];
  connected_extension_id?: string | null;
}

export async function tauriGetBrowserDiagnostics(extId?: string): Promise<DiagnosticsReport> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<DiagnosticsReport>("get_browser_diagnostics", { extId });
    } catch (e) {
      console.warn("get_browser_diagnostics failed:", e);
    }
  }
  return {
    app_version: APP_VERSION,
    os: "Windows",
    helper_path: "C:\\Program Files\\EDM\\edm-nmh.exe",
    app_exe_path: "C:\\Program Files\\EDM\\EDM.exe",
    app_installed: true,
    ws_port_ready: true,
    time_to_ready_ms: 120,
    last_wake_error: null,
    last_wake_timestamp: new Date().toISOString(),
    browsers: [
      { browser: "edge", registry_key: "HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\com.edm.nmh", helper_registered: true, manifest_path: "C:\\Program Files\\EDM\\com.edm.nmh.json", manifest_exists: true, helper_path: "C:\\Program Files\\EDM\\edm-nmh.exe", helper_exists: true, origin_matched: true, error: null },
      { browser: "chrome", registry_key: "HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\com.edm.nmh", helper_registered: true, manifest_path: "C:\\Program Files\\EDM\\com.edm.nmh.json", manifest_exists: true, helper_path: "C:\\Program Files\\EDM\\edm-nmh.exe", helper_exists: true, origin_matched: true, error: null },
      { browser: "brave", registry_key: "HKCU\\Software\\BraveSoftware\\Brave-Browser\\NativeMessagingHosts\\com.edm.nmh", helper_registered: true, manifest_path: "C:\\Program Files\\EDM\\com.edm.nmh.json", manifest_exists: true, helper_path: "C:\\Program Files\\EDM\\edm-nmh.exe", helper_exists: true, origin_matched: true, error: null },
      { browser: "firefox", registry_key: "HKCU\\Software\\Mozilla\\NativeMessagingHosts\\com.edm.nmh", helper_registered: true, manifest_path: "C:\\Program Files\\EDM\\com.edm.nmh.firefox.json", manifest_exists: true, helper_path: "C:\\Program Files\\EDM\\edm-nmh.exe", helper_exists: true, origin_matched: true, error: null }
    ]
  };
}

export async function tauriRepairNativeHostRegistration(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("repair_native_host_registration");
    } catch (e: any) {
      return e?.toString() || "Repair failed";
    }
  }
  return "Native host registration repaired successfully";
}

export interface BrowserSetupInfo {
  id: string;
  name: string;
  installed: boolean;
  exe_path: string | null;
  helper_registered: boolean;
  extension_connected: boolean;
  store_url: string | null;
  extension_page_url: string;
}

export async function tauriDetectInstalledBrowsers(): Promise<BrowserSetupInfo[]> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<BrowserSetupInfo[]>("detect_installed_browsers");
    } catch (e) {
      console.warn("detect_installed_browsers failed:", e);
    }
  }
  return [
    { id: "chrome", name: "Google Chrome", installed: true, exe_path: "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", helper_registered: true, extension_connected: false, store_url: null, extension_page_url: "chrome://extensions" },
    { id: "edge", name: "Microsoft Edge", installed: true, exe_path: "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", helper_registered: true, extension_connected: false, store_url: null, extension_page_url: "edge://extensions" },
    { id: "brave", name: "Brave Browser", installed: true, exe_path: "C:\\Program Files\\BraveSoftware\\Brave-Browser\\Application\\brave.exe", helper_registered: true, extension_connected: false, store_url: null, extension_page_url: "brave://extensions" },
    { id: "firefox", name: "Mozilla Firefox", installed: true, exe_path: "C:\\Program Files\\Mozilla Firefox\\firefox.exe", helper_registered: true, extension_connected: false, store_url: "https://addons.mozilla.org/en-GB/firefox/addon/edm/", extension_page_url: "about:addons" },
  ];
}

export async function tauriPrepareExtensionFiles(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("prepare_extension_files");
    } catch (e: any) {
      throw new Error(e?.toString() || "Failed to prepare extension files");
    }
  }
  return "C:\\Users\\User\\AppData\\Local\\EDM\\extension";
}

export async function tauriGetExtensionFolderPath(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("get_extension_folder_path");
    } catch (e) {
      console.warn("get_extension_folder_path failed:", e);
    }
  }
  return "C:\\Users\\User\\AppData\\Roaming\\EDM\\extension";
}

export async function tauriRemoveExtensionFolder(): Promise<boolean> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<boolean>("remove_extension_folder");
    } catch (e: any) {
      throw new Error(e?.toString() || "Failed to remove extension folder");
    }
  }
  return true;
}

export async function tauriOpenBrowserUrl(browser: string, url: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("open_browser_url", { browser, url });
      return;
    } catch (e) {
      console.warn("open_browser_url failed:", e);
    }
  }
  window.open(url, "_blank");
}

export async function tauriGetFirefoxXpiUrl(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("get_firefox_xpi_url");
    } catch {}
  }
  return "http://127.0.0.1:14370/firefox.xpi";
}

export async function tauriIsWizardCompleted(): Promise<boolean> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const completed = await invoke<boolean>("is_wizard_completed");
      if (!completed) {
        localStorage.removeItem("edm_wizard_completed");
      }
      return completed;
    } catch {}
  }
  return localStorage.getItem("edm_wizard_completed") === "true";
}

export async function tauriSetWizardCompleted(completed: boolean): Promise<void> {
  localStorage.setItem("edm_wizard_completed", completed ? "true" : "false");
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("set_wizard_completed", { completed });
    } catch {}
  }
}

export async function tauriGetSystemDownloadsDir(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("get_system_downloads_dir");
    } catch {}
  }
  return "C:\\Users\\User\\Downloads";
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
    return await invoke<import("../features/media-picker").MediaProbeInfo>("probe_media_streams", { url });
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

export async function tauriSelectDownloadDirectory(defaultPath?: string): Promise<string | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string | null>("select_download_directory", {
        defaultPath: defaultPath || null,
        default_path: defaultPath || null,
      });
    } catch (err) {
      console.warn("Tauri select_download_directory failed:", err);
    }
  }
  return null;
}

export async function tauriSelectTorrentFile(): Promise<string | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string | null>("select_torrent_file");
    } catch (err) {
      console.warn("Tauri select_torrent_file failed:", err);
    }
  }
  return null;
}

export interface DiskFreeSpace {
  drive: string;
  total_bytes: number;
  free_bytes: number;
  pct_free: number;
}

export async function tauriGetDiskFreeSpace(path?: string): Promise<DiskFreeSpace | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<DiskFreeSpace>("get_disk_free_space", {
        path: path || null,
      });
    } catch (err) {
      console.warn("Tauri get_disk_free_space failed:", err);
    }
  }
  return null;
}

export async function tauriSetAutostart(enable: boolean): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (enable) {
        await invoke("plugin:autostart|enable");
      } else {
        await invoke("plugin:autostart|disable");
      }
    } catch (err) {
      console.warn("Tauri autostart toggle failed:", err);
    }
  }
}

export async function tauriOnDragDrop(onFilesDropped: (paths: string[]) => void): Promise<(() => void) | undefined> {
  if (isTauri()) {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      return await getCurrentWindow().onDragDropEvent((event) => {
        if (event.payload.type === "drop" && Array.isArray(event.payload.paths)) {
          onFilesDropped(event.payload.paths);
        }
      });
    } catch (err) {
      console.warn("Tauri onDragDropEvent failed to register:", err);
    }
  }
  return undefined;
}

export interface SystemUserDirs {
  downloads: string;
  documents: string;
  music: string;
  pictures: string;
  videos: string;
  temp: string;
}

export async function tauriGetSystemUserDirs(): Promise<SystemUserDirs | null> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<SystemUserDirs>("get_system_user_dirs");
    } catch (err) {
      console.warn("Tauri get_system_user_dirs failed:", err);
    }
  }
  return null;
}

export async function tauriSendSystemNotification(title: string, message: string, path?: string): Promise<void> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("send_system_notification", {
        title,
        message,
        path: path || null,
        file_path: path || null,
      });
      return;
    } catch (err) {
      console.warn("Tauri send_system_notification failed:", err);
    }
  }

  // Graceful browser fallback
  if (typeof window !== "undefined" && "Notification" in window) {
    try {
      if (Notification.permission === "granted") {
        new Notification(title, { body: message });
      } else if (Notification.permission !== "denied") {
        Notification.requestPermission().then((perm) => {
          if (perm === "granted") {
            new Notification(title, { body: message });
          }
        });
      }
    } catch {}
  }
}

export const openFolderDialog = tauriSelectDownloadDirectory;

export async function tauriGetDefaultInstallDir(): Promise<string> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<string>("get_default_install_dir");
    } catch (err) {
      console.warn("Tauri get_default_install_dir failed:", err);
    }
  }
  return "";
}

/**
 * Invokes the Rust `perform_native_installation` command.
 * Copies EDM to target_dir, optionally creates shortcut, startup registry key,
 * browser integration manifests, and writes the uninstall registry entry.
 */
export async function tauriPerformNativeInstallation(opts: {
  targetDir: string;
  createDesktopShortcut: boolean;
  startOnBoot: boolean;
  enableBrowserIntegration: boolean;
}): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("perform_native_installation", {
      targetDir: opts.targetDir,
      createDesktopShortcut: opts.createDesktopShortcut,
      startOnBoot: opts.startOnBoot,
      enableBrowserIntegration: opts.enableBrowserIntegration,
    });
  }
  // No-op in browser/dev mode — wizard transitions to "done" anyway.
}

export interface ExistingInstallationInfo {
  is_installed: boolean;
  install_dir: string | null;
  version: string | null;
  publisher: string | null;
}

export async function tauriCheckExistingInstallation(): Promise<ExistingInstallationInfo> {
  if (isTauri()) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<ExistingInstallationInfo>("check_existing_installation");
    } catch (err) {
      console.warn("Tauri check_existing_installation failed:", err);
    }
  }
  return {
    is_installed: false,
    install_dir: null,
    version: null,
    publisher: null,
  };
}

/**
 * Invokes the Rust `perform_native_uninstallation` command.
 * Removes shortcuts, registry entries, and terminates background files.
 */
export async function tauriPerformNativeUninstallation(opts: {
  purgeUserData: boolean;
}): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("perform_native_uninstallation", {
      purgeUserData: opts.purgeUserData,
    });
    return;
  }
  await new Promise((r) => setTimeout(r, 800));
}

export interface NativeRepairReport {
  success: boolean;
  repaired_browser: boolean;
  repaired_shortcuts: boolean;
  verified_binaries: boolean;
  details: string[];
}

export async function tauriPerformNativeRepair(opts: {
  repairBrowser: boolean;
  repairShortcuts: boolean;
  verifyBinaries: boolean;
}): Promise<NativeRepairReport> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<NativeRepairReport>("perform_native_repair", {
      repairBrowser: opts.repairBrowser,
      repairShortcuts: opts.repairShortcuts,
      verifyBinaries: opts.verifyBinaries,
    });
  }
  await new Promise((r) => setTimeout(r, 1200));
  return {
    success: true,
    repaired_browser: opts.repairBrowser,
    repaired_shortcuts: opts.repairShortcuts,
    verified_binaries: opts.verifyBinaries,
    details: [
      "Simulated repair: Browser manifests refreshed.",
      "Simulated repair: Shortcuts restored.",
      "Simulated repair: Binaries verified.",
    ],
  };
}

export async function tauriLaunchMainApp(): Promise<void> {
  if (isTauri()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("launch_main_app");
    return;
  }
  window.location.hash = "";
  window.location.reload();
}


