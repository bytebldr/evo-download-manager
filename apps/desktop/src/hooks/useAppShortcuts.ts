import { useEffect } from "react";
import { tauriOpenFile } from "../services/tauriBridge";
export function useAppShortcuts(deps: any) {
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const isInput =
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable);

      if ((e.ctrlKey || e.metaKey) && (e.key === "n" || e.key === "N")) {
        e.preventDefault();
        deps.setIsAddModalOpen(true);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        deps.setActiveView((v: any) => (v === "settings" ? "downloads" : "settings"));
        return;
      }
      if (e.key === "Escape") {
        deps.setContextMenu((p: any) => ({ ...p, visible: false }));
        if (deps.deleteModalTarget) {
          deps.setDeleteModalTarget(null);
          deps.setDeleteModalDontAsk(false);
          return;
        }
        if (deps.activeView === "settings") {
          deps.setActiveView("downloads");
          window.location.hash = "";
          return;
        }
        deps.setIsAddModalOpen(false);
        deps.setIsInspectorOpen(false);
        deps.setSelectedDownload(null);
        deps.setSelectedIds([]);
        return;
      }

      if (isInput) return;

      if ((e.ctrlKey || e.metaKey) && (e.key === "a" || e.key === "A")) {
        e.preventDefault();
        deps.setSelectedIds(deps.filteredDownloads.map((d: any) => d.id));
        return;
      }

      const isInteractive =
        target &&
        (target.tagName === "BUTTON" ||
          target.tagName === "SELECT" ||
          target.tagName === "A");
      if (isInteractive) return;

      if (e.key === " " || e.code === "Space") {
        e.preventDefault();
        const targetId = deps.activeSelectedDownload?.id || deps.selectedIds[0];
        if (targetId) {
          deps.toggleDownloadState(targetId);
        }
        return;
      }

      if (e.key === "Delete") {
        e.preventDefault();
        if (deps.selectedIds.length > 0) {
          deps.deleteSelected();
        } else if (deps.activeSelectedDownload) {
          deps.handleRequestDelete(deps.activeSelectedDownload.id, deps.activeSelectedDownload.name);
        }
        return;
      }

      if (e.key === "Enter") {
        if (deps.activeSelectedDownload) {
          e.preventDefault();
          if (deps.activeSelectedDownload.state === "completed" || deps.activeSelectedDownload.progress >= 100) {
            tauriOpenFile(deps.activeSelectedDownload.id);
          } else {
            deps.setIsInspectorOpen(true);
          }
        }
        return;
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [deps.activeView, deps.activeSelectedDownload, deps.selectedIds, deps.filteredDownloads, deps.deleteModalTarget]);
}
