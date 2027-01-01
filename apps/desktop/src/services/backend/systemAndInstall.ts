import {
  isTauri,
  type DiskFreeSpace,
  type ExistingInstallationInfo,
  type NativeRepairReport,
  type SystemUserDirs,
} from "./types";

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
  // No-op in browser/dev mode â€” wizard transitions to "done" anyway.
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

export async function tauriExportDiagnosticBundle(): Promise<string> {
  if (!isTauri()) {
    throw new Error("Diagnostic bundle export requires the desktop app runtime.");
  }
  const { invoke } = await import("@tauri-apps/api/core");
  return await invoke<string>("export_diagnostic_bundle");
}



