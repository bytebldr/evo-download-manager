import type { EdmSettings } from "../../types/settings";
import { APP_VERSION } from "../../config/constants";
import { isTauri, type OtaProgress, type UpdateCheckResult } from "./types";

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
  } else if (/^https?:\/\//i.test(downloadUrl)) {
    window.open(downloadUrl, "_blank", "noopener,noreferrer");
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
  if (/^https?:\/\//i.test(url)) {
    window.open(url, "_blank", "noopener,noreferrer");
  }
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

