import { AnimatePresence, motion } from "motion/react";
import { FolderOpen, X } from "lucide-react";
import { tauriOpenInstallerFolder, type UpdateCheckResult } from "../../services/tauriBridge";

interface UpdateBannerToastProps {
  visible: boolean;
  updateInfo: UpdateCheckResult | null;
  state: "available" | "downloading" | "installing" | "failed";
  progress: number;
  error: string | null;
  onUpdate: () => void;
  onDismiss: () => void;
}

export function UpdateBannerToast({
  visible: showUpdateBanner,
  updateInfo,
  state: updateBannerState,
  progress: updateBannerProgress,
  error: updateBannerError,
  onUpdate: handleBannerUpdate,
  onDismiss: handleDismissUpdateBanner,
}: UpdateBannerToastProps) {
  return (      <AnimatePresence>
        {showUpdateBanner && updateInfo && (
          <motion.div
            initial={{ opacity: 0, y: 12, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 12, scale: 0.98 }}
            transition={{ duration: 0.16, ease: "easeOut" }}
            role="alert"
            aria-label="Update notification"
            className="fixed z-50 bottom-11 left-1/2 -translate-x-1/2 flex items-center gap-3 px-3.5 py-2 rounded-lg bg-[var(--bg-elevated)]/95 backdrop-blur-md border border-[var(--border-subtle)] shadow-[0_8px_24px_rgba(0,0,0,0.24)] text-xs w-auto max-w-[90vw] select-none"
          >
            {/* Status Dot + Version & Release Notes */}
            <div className="flex items-center gap-2 min-w-0">
              <span
                className="w-2 h-2 rounded-full shrink-0"
                style={{ backgroundColor: "var(--accent)" }}
              />
              <span className="font-semibold text-[var(--text-primary)] text-xs whitespace-nowrap tabular-nums">
                Update available: v{updateInfo.latest_version}
              </span>
              {updateInfo.html_url && updateInfo.html_url.startsWith("https://") && (
                <a
                  href={updateInfo.html_url}
                  target="_blank"
                  rel="noreferrer"
                  className="text-[11px] font-medium hover:underline underline-offset-2 whitespace-nowrap"
                  style={{ color: "var(--accent)" }}
                  onClick={(e) => e.stopPropagation()}
                >
                  Release notes ↗
                </a>
              )}
            </div>

            {updateBannerState === "downloading" && (
              <div className="flex items-center gap-2 min-w-[110px]">
                <div className="flex-1 h-1.5 bg-[var(--bg-card)] rounded-full overflow-hidden border border-[var(--border-subtle)]">
                  <div
                    className="h-full rounded-full transition-all duration-200"
                    style={{
                      width: `${Math.max(0, Math.min(100, updateBannerProgress))}%`,
                      backgroundColor: "var(--accent)",
                    }}
                  />
                </div>
                <span className="text-[11px] text-[var(--text-secondary)] font-medium tabular-nums shrink-0">
                  {updateBannerProgress}%
                </span>
              </div>
            )}
            {updateBannerState === "installing" && (
              <span className="text-[11px] text-[var(--text-secondary)] animate-pulse whitespace-nowrap">
                Installing...
              </span>
            )}
            {updateBannerState === "failed" && (
              <span className="text-[11px] text-rose-500 whitespace-nowrap" title={updateBannerError || ""}>
                {updateBannerError || "Installation failed"}
              </span>
            )}

            {/* Action Buttons */}
            <div className="flex items-center gap-1.5 shrink-0 pl-1 border-l border-[var(--border-subtle)]">
              {updateBannerState === "failed" && (
                <button
                  onClick={() => tauriOpenInstallerFolder()}
                  className="px-2.5 py-1 rounded-md text-[11px] font-medium text-[var(--text-primary)] bg-[var(--bg-card)] border border-[var(--border-subtle)] hover:bg-[var(--bg-hover)] cursor-pointer flex items-center gap-1 transition-colors"
                  title="Open installer folder in File Explorer"
                >
                  <FolderOpen className="w-3 h-3" />
                  <span>Open folder</span>
                </button>
              )}
              <button
                onClick={handleBannerUpdate}
                disabled={updateBannerState === "downloading" || updateBannerState === "installing"}
                className="px-3 py-1 rounded-md text-[11px] font-semibold text-white cursor-pointer flex items-center gap-1.5 transition-opacity hover:opacity-90 disabled:opacity-50 disabled:cursor-not-allowed"
                style={{ backgroundColor: "var(--accent)" }}
                aria-label="Install software update"
              >
                {updateBannerState === "downloading" ? (
                  <span>Downloading...</span>
                ) : updateBannerState === "installing" ? (
                  <span>Restarting...</span>
                ) : updateBannerState === "failed" ? (
                  <span>Retry</span>
                ) : (
                  <span>Update Now</span>
                )}
              </button>
              <button
                onClick={handleDismissUpdateBanner}
                className="p-1 rounded-md text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-hover)] transition-colors cursor-pointer"
                title="Dismiss update banner"
                aria-label="Dismiss update banner"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
  );
}

