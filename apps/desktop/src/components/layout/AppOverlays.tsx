import React from "react";
import { X, CalendarClock } from "lucide-react";
import { motion, AnimatePresence } from "motion/react";
import { backdropVariants, modalVariants } from "../../utils/motion";
import { RefreshLinkModal } from "../modals/RefreshLinkModal";
import { PowerCountdownModal } from "../modals/PowerCountdownModal";
import { AddDownloadModal } from "../modals/AddDownloadModal";
import { DeleteConfirmModal } from "../modals/DeleteConfirmModal";
import { AboutEdmModal } from "../modals/AboutEdmModal";
import { UpdateBannerToast } from "../modals/UpdateBannerToast";
import { DownloadContextMenu } from "../downloads/DownloadContextMenu";
import {
  isTauri,
  tauriOpenFile,
  tauriOpenFolder,
  tauriPauseDownload,
  tauriResumeDownload,
} from "../../services/tauriBridge";
import type { DownloadItem } from "../../App";
import type { ImportedLink } from "../../features/batch-import";
import type { EdmSettings } from "../../types/settings";
import type { TorrentPowerConfig } from "../../features/torrent-options";

const SetupWizard = React.lazy(() => import("../wizards/SetupWizard"));
const DetailsInspectorDrawer = React.lazy(() =>
  import("../../features/download-status").then((m) => ({ default: m.DownloadStatusModal }))
);
const BatchImportModal = React.lazy(() =>
  import("../../features/batch-import").then((m) => ({ default: m.BatchImportModal }))
);
const QueueSchedulerPanel = React.lazy(() =>
  import("../../features/scheduler").then((m) => ({ default: m.QueueSchedulerPanel }))
);
const EditRequestModal = React.lazy(() =>
  import("../../features/routing").then((m) => ({ default: m.EditRequestModal }))
);

export interface AppOverlaysProps {
  isInspectorOpen: boolean;
  setIsInspectorOpen: React.Dispatch<React.SetStateAction<boolean>>;
  activeSelectedDownload: DownloadItem | null;
  settings: EdmSettings;
  toggleDownloadState: (id: string, e?: React.MouseEvent) => void;
  isAddModalOpen: boolean;
  setIsAddModalOpen: React.Dispatch<React.SetStateAction<boolean>>;
  isAddSchedulerMode: boolean;
  setIsAddSchedulerMode: React.Dispatch<React.SetStateAction<boolean>>;
  pendingCapture: { url: string; filename?: string; size?: number | null } | null;
  setPendingCapture: React.Dispatch<
    React.SetStateAction<{ url: string; filename?: string; size?: number | null } | null>
  >;
  setDownloads: React.Dispatch<React.SetStateAction<DownloadItem[]>>;
  handleAddDownload: (
    url?: string,
    filename?: string,
    category?: string,
    conns?: number,
    saveDir?: string,
    selectedFiles?: number[],
    queueOnly?: boolean,
    scheduleQueueId?: string,
    torrentPower?: TorrentPowerConfig
  ) => Promise<void>;
  isBatchImportOpen: boolean;
  setIsBatchImportOpen: React.Dispatch<React.SetStateAction<boolean>>;
  isSchedulerOpen: boolean;
  setIsSchedulerOpen: React.Dispatch<React.SetStateAction<boolean>>;
  isWizardOpen: boolean;
  setIsWizardOpen: React.Dispatch<React.SetStateAction<boolean>>;
  handleUpdateSettings: (s: EdmSettings) => void;
  refreshModalTask: DownloadItem | null;
  setRefreshModalTask: React.Dispatch<React.SetStateAction<DownloadItem | null>>;
  editRequestTask: DownloadItem | null;
  setEditRequestTask: React.Dispatch<React.SetStateAction<DownloadItem | null>>;
  deleteModalTarget: { id: string; name: string } | null;
  setDeleteModalTarget: React.Dispatch<React.SetStateAction<{ id: string; name: string } | null>>;
  deleteModalDontAsk: boolean;
  setDeleteModalDontAsk: React.Dispatch<React.SetStateAction<boolean>>;
  handleConfirmDelete: (deleteFile: boolean) => void;
  isAboutOpen: boolean;
  setIsAboutOpen: React.Dispatch<React.SetStateAction<boolean>>;
  contextMenu: { visible: boolean; x: number; y: number; item: DownloadItem | null };
  setContextMenu: React.Dispatch<
    React.SetStateAction<{ visible: boolean; x: number; y: number; item: DownloadItem | null }>
  >;
  setSelectedDownload: React.Dispatch<React.SetStateAction<DownloadItem | null>>;
  handleRequestDelete: (id: string, name: string) => void;
  showUpdateBanner: boolean;
  updateInfo: any;
  updateBannerState: any;
  updateBannerProgress: any;
  updateBannerError: string | null;
  handleBannerUpdate: () => void;
  handleDismissUpdateBanner: () => void;
}

export function AppOverlays(props: AppOverlaysProps) {
  const {
    isInspectorOpen,
    setIsInspectorOpen,
    activeSelectedDownload,
    settings,
    toggleDownloadState,
    isAddModalOpen,
    setIsAddModalOpen,
    isAddSchedulerMode,
    setIsAddSchedulerMode,
    pendingCapture,
    setPendingCapture,
    setDownloads,
    handleAddDownload,
    isBatchImportOpen,
    setIsBatchImportOpen,
    isSchedulerOpen,
    setIsSchedulerOpen,
    isWizardOpen,
    setIsWizardOpen,
    handleUpdateSettings,
    refreshModalTask,
    setRefreshModalTask,
    editRequestTask,
    setEditRequestTask,
    deleteModalTarget,
    setDeleteModalTarget,
    deleteModalDontAsk,
    setDeleteModalDontAsk,
    handleConfirmDelete,
    isAboutOpen,
    setIsAboutOpen,
    contextMenu,
    setContextMenu,
    setSelectedDownload,
    handleRequestDelete,
    showUpdateBanner,
    updateInfo,
    updateBannerState,
    updateBannerProgress,
    updateBannerError,
    handleBannerUpdate,
    handleDismissUpdateBanner,
  } = props;

  return (
    <>
      <React.Suspense fallback={null}>
        <DetailsInspectorDrawer
          isOpen={isInspectorOpen}
          download={activeSelectedDownload}
          onClose={() => setIsInspectorOpen(false)}
          settings={settings}
          onToggleState={toggleDownloadState}
          onOpenFile={tauriOpenFile}
        />

        <AddDownloadModal
          isOpen={isAddModalOpen}
          onClose={() => {
            setIsAddModalOpen(false);
            setIsAddSchedulerMode(false);
            setPendingCapture(null);
          }}
          initialQueueMode={isAddSchedulerMode}
          initialUrl={pendingCapture?.url}
          initialFilename={pendingCapture?.filename}
          initialSize={pendingCapture?.size}
          onAdd={(url, filename, category, conns, saveDir, selectedFiles, scheduleQueueId, queueOnly, torrentPower) => {
            if ((scheduleQueueId || queueOnly) && !isTauri()) {
              const parsedName = filename || url.split("/").pop()?.split("?")[0] || "scheduled-download";
              let domain = "scheduled";
              try {
                domain = new URL(url).hostname;
              } catch {}
              setDownloads((prev) => [
                {
                  id: `sched-${Date.now()}`,
                  name: parsedName,
                  category: (category as DownloadItem["category"]) || "Other",
                  sizeTotal: 0,
                  sizeDone: 0,
                  speed: "0 B/s",
                  speedBps: 0,
                  eta: "Queued",
                  connections: 0,
                  state: "queued",
                  progress: 0,
                  url,
                  domain,
                  createdAt: Date.now(),
                  dateAdded: "Just now",
                },
                ...prev,
              ]);
              return;
            }
            void handleAddDownload(
              url,
              filename,
              category,
              conns,
              saveDir,
              selectedFiles,
              queueOnly || Boolean(scheduleQueueId),
              scheduleQueueId,
              torrentPower
            );
          }}
          onOpenBatchImport={() => setIsBatchImportOpen(true)}
          settings={settings}
        />

        <BatchImportModal
          isOpen={isBatchImportOpen}
          onClose={() => setIsBatchImportOpen(false)}
          onQueueSelected={async (links: ImportedLink[]) => {
            for (const link of links) {
              await handleAddDownload(
                link.url,
                link.filename_hint ?? undefined,
                link.category_hint ?? undefined
              );
            }
          }}
        />

        <AnimatePresence>
          {isSchedulerOpen && (
            <motion.div
              variants={backdropVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              className="fixed inset-0 bg-black/75 backdrop-blur-sm flex items-center justify-center p-4 z-50"
              onClick={() => setIsSchedulerOpen(false)}
            >
              <motion.div
                variants={modalVariants}
                initial="initial"
                animate="animate"
                exit="exit"
                role="dialog"
                aria-modal="true"
                aria-label="Queue Scheduler"
                className="w-full max-w-2xl max-h-[85vh] rounded-xl bg-[var(--bg-panel)] border border-[var(--border-subtle)] shadow-[0_24px_48px_-12px_rgba(0,0,0,0.7)] flex flex-col overflow-hidden"
                onClick={(e) => e.stopPropagation()}
              >
                <div className="px-4 py-3 border-b border-[var(--border-dim)] flex items-center justify-between shrink-0">
                  <span className="font-semibold tracking-tight text-xs sm:text-sm text-[var(--text-primary)] flex items-center gap-2">
                    <CalendarClock className="w-4 h-4 stroke-[1.75] text-[var(--accent)]" />
                    Queue Scheduler
                  </span>
                  <button
                    onClick={() => setIsSchedulerOpen(false)}
                    aria-label="Close Queue Scheduler"
                    className="w-7 h-7 rounded-lg flex items-center justify-center text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-white/[0.06] transition-colors cursor-pointer"
                  >
                    <X className="w-4 h-4 stroke-[1.75]" />
                  </button>
                </div>
                <div className="p-4 overflow-y-auto">
                  <QueueSchedulerPanel />
                </div>
              </motion.div>
            </motion.div>
          )}
        </AnimatePresence>

        <SetupWizard
          isOpen={isWizardOpen}
          onClose={() => setIsWizardOpen(false)}
          settings={settings}
          onSaveSettings={handleUpdateSettings}
        />

        <RefreshLinkModal
          isOpen={Boolean(refreshModalTask)}
          task={refreshModalTask}
          onClose={() => setRefreshModalTask(null)}
          onRefreshed={(taskId, newUrl) => {
            setDownloads((prev) =>
              prev.map((d) =>
                d.id === taskId
                  ? { ...d, url: newUrl, state: "downloading", speed: "Connecting..." }
                  : d
              )
            );
          }}
        />

        <PowerCountdownModal />

        {editRequestTask && (
          <EditRequestModal
            isOpen={Boolean(editRequestTask)}
            taskId={editRequestTask.id}
            initialUrl={editRequestTask.url}
            onClose={() => setEditRequestTask(null)}
            onSaved={(override) => {
              if (override.url) {
                setDownloads((prev) =>
                  prev.map((d) =>
                    d.id === editRequestTask.id ? { ...d, url: override.url! } : d
                  )
                );
              }
            }}
          />
        )}
      </React.Suspense>

      <DeleteConfirmModal
        target={deleteModalTarget}
        dontAsk={deleteModalDontAsk}
        onChangeDontAsk={setDeleteModalDontAsk}
        onConfirm={handleConfirmDelete}
        onClose={() => {
          setDeleteModalTarget(null);
          setDeleteModalDontAsk(false);
        }}
      />

      <AboutEdmModal isOpen={isAboutOpen} onClose={() => setIsAboutOpen(false)} />

      <DownloadContextMenu
        visible={contextMenu.visible}
        x={contextMenu.x}
        y={contextMenu.y}
        item={contextMenu.item}
        onClose={() => setContextMenu((p) => ({ ...p, visible: false }))}
        onOpenFile={tauriOpenFile}
        onPause={(id) => {
          tauriPauseDownload(id);
          setDownloads((prev) =>
            prev.map((d) => (d.id === id ? { ...d, state: "paused", speed: "0 B/s" } : d))
          );
        }}
        onResume={(id) => {
          tauriResumeDownload(id);
          setDownloads((prev) =>
            prev.map((d) => (d.id === id ? { ...d, state: "downloading" } : d))
          );
        }}
        onOpenFolder={tauriOpenFolder}
        onInspect={(item) => {
          setSelectedDownload(item);
          setIsInspectorOpen(true);
        }}
        onEditRequest={(item) => setEditRequestTask(item)}
        onDelete={handleRequestDelete}
      />

      <UpdateBannerToast
        visible={showUpdateBanner}
        updateInfo={updateInfo}
        state={updateBannerState}
        progress={updateBannerProgress}
        error={updateBannerError}
        onUpdate={handleBannerUpdate}
        onDismiss={handleDismissUpdateBanner}
      />
    </>
  );
}
