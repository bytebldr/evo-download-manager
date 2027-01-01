import React, { useState, useEffect, useRef, useMemo } from "react";
const SettingsPage = React.lazy(() => import("./components/SettingsPage"));
import { generateSpeedSvgPath } from "./features/download-status";
export { generateSpeedSvgPath };
import { AppToolbar } from "./components/layout/AppToolbar";
import { StatusFooter } from "./components/layout/StatusFooter";
import { AppSidebar } from "./components/layout/AppSidebar";
import { AppOverlays } from "./components/layout/AppOverlays";
import { getCategoryIcon, getStatusBadge } from "./utils/downloadBadges";
import { DownloadTableView } from "./components/downloads/DownloadTableView";
import { DownloadGridView } from "./components/downloads/DownloadGridView";
import {
  DOWNLOADS_STORAGE_KEY,
  DISMISSED_UPDATE_VERSION_KEY,
  SPEED_LIMIT_BYTES_MAP,
  ensureSingleEdmPath,
  buildCategoryFolderMap,
  joinPath,
} from "./config/constants";
import { useBackendSync } from "./hooks/useBackendSync";
import { useTelemetryPolling } from "./hooks/useTelemetryPolling";
import { useAppShortcuts } from "./hooks/useAppShortcuts";
import { useDownloadActions } from "./hooks/useDownloadActions";
import { loadSettings, saveSettings, defaultSettings, EdmSettings } from "./types/settings";
import { applyFontFamily } from "./lib/fonts";
import { formatSpeed } from "./utils/format";
import { motion, AnimatePresence } from "motion/react";
import { viewVariants } from "./utils/motion";
import {
  isTauri,
  tauriStartDownload,
  tauriSaveSettings,
  tauriLoadSettings,
  tauriIsWizardCompleted,
  tauriSetSpeedLimit,
  tauriOnDragDrop,
  tauriCheckForUpdates,
  tauriInstallUpdate,
  tauriListenOtaProgress,
  tauriGetSystemUserDirs,
  UpdateCheckResult,
} from "./services/tauriBridge";

export interface WorkerInfo {
  idx: number;
  start: number;
  end: number;
  pos: number;
  speed: string;
  status: string;
}

export interface DownloadItem {
  id: string;
  name: string;
  category: "Video" | "Music" | "Documents" | "Compressed" | "Programs" | "Pictures" | "Other";
  sizeTotal: number;
  totalBytes?: number;
  sizeDone: number;
  speed: string;
  speedBps?: number;
  eta: string;
  connections: number;
  state: "downloading" | "paused" | "queued" | "completed" | "failed";
  progress: number;
  url: string;
  domain: string;
  createdAt: number;
  dateAdded: string;
  workers?: WorkerInfo[];
  completedRanges?: [number, number][];
  speedHistory?: number[];
  uploadHistory?: number[];
  peakSpeedBps?: number;
  elapsedSeconds?: number;
  uploadedBytes?: number;
  error_msg?: string | null;
}

export type DownloadTask = DownloadItem;

export default function App() {
  const [activeView, setActiveView] = useState<"downloads" | "settings">(
    () => {
      if (typeof window !== "undefined") {
        if (window.location.hash === "#settings" || window.location.hash === "#queues" || window.location.hash === "#section-queues") return "settings";
      }
      return "downloads";
    }
  );
  const [settings, setSettings] = useState<EdmSettings>(loadSettings);
  const [isWizardOpen, setIsWizardOpen] = useState(false);
  const [refreshModalTask, setRefreshModalTask] = useState<DownloadItem | null>(null);
  const [editRequestTask, setEditRequestTask] = useState<DownloadItem | null>(null);

  useEffect(() => {
    tauriIsWizardCompleted().then((completed) => {
      if (!completed) {
        setIsWizardOpen(true);
      }
    });
  }, []);

  const [systemDark, setSystemDark] = useState<boolean>(() =>
    typeof window !== "undefined" && typeof window.matchMedia === "function"
      ? window.matchMedia("(prefers-color-scheme: dark)").matches
      : true
  );

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    setSystemDark(mq.matches);
    mq.addEventListener("change", onChange);
    return () => mq.removeEventListener("change", onChange);
  }, []);

  const mode = settings.general.theme === "system" ? (systemDark ? "dark" : "light") : settings.general.theme;
  const palette = settings.general.palette;

  useEffect(() => {
    applyFontFamily(settings.general.fontFamily);
  }, [settings.general.fontFamily]);

  const handleUpdateSettings = (newSettings: EdmSettings) => {
    setSettings(newSettings);
    saveSettings(newSettings);
    tauriSaveSettings(newSettings);
  };

  const [viewMode, setViewMode] = useState<"table" | "grid">("table");

  // Synchronize hash routing with activeView
  useEffect(() => {
    const handleHash = () => {
      if (window.location.hash === "#settings" || window.location.hash === "#queues" || window.location.hash === "#section-queues") setActiveView("settings");
      else setActiveView("downloads");
    };
    window.addEventListener("hashchange", handleHash);
    return () => window.removeEventListener("hashchange", handleHash);
  }, []);
  const [statusFilter, setStatusFilter] = useState("all");
  const [categoryFilter, setCategoryFilter] = useState("all");
  const [selectedDownload, setSelectedDownload] = useState<DownloadItem | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [isAddModalOpen, setIsAddModalOpen] = useState(false);
  const [pendingCapture, setPendingCapture] = useState<{
    url: string;
    filename?: string;
    size?: number | null;
  } | null>(null);
  const [isAddSchedulerMode, setIsAddSchedulerMode] = useState(false);
  const [isBatchImportOpen, setIsBatchImportOpen] = useState(false);
  const [isSchedulerOpen, setIsSchedulerOpen] = useState(false);
  const [isInspectorOpen, setIsInspectorOpen] = useState(false);
  const [deleteModalTarget, setDeleteModalTarget] = useState<{ id: string; name: string } | null>(null);
  const [deleteModalDontAsk, setDeleteModalDontAsk] = useState<boolean>(false);
  const [speedLimit, setSpeedLimit] = useState<string>(() => {
    const saved = settings.downloads.globalSpeedLimitBytesPerSecond;
    if (!saved || saved <= 0) return "Unlimited";
    const match = Object.entries(SPEED_LIMIT_BYTES_MAP).find(([, v]) => v === saved);
    return match ? match[0] : "Unlimited";
  });
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [showUpdateBanner, setShowUpdateBanner] = useState<boolean>(false);
  const [updateBannerState, setUpdateBannerState] = useState<"available" | "downloading" | "installing" | "failed">("available");
  const [updateBannerProgress, setUpdateBannerProgress] = useState<number>(0);
  const [updateBannerError, setUpdateBannerError] = useState<string | null>(null);
  const notifiedCompletedIdsRef = useRef<Set<string>>(new Set());

  const handleSpeedLimitChange = (val: string) => {
    const bytesPerSec = SPEED_LIMIT_BYTES_MAP[val] ?? null;
    setSpeedLimit(val);
    tauriSetSpeedLimit(bytesPerSec);
    const updatedSettings: EdmSettings = {
      ...settings,
      downloads: {
        ...settings.downloads,
        globalSpeedLimitBytesPerSecond: bytesPerSec && bytesPerSec > 0 ? bytesPerSec : null,
      },
    };
    handleUpdateSettings(updatedSettings);
  };

  useEffect(() => {
    if (settings.general.autoCheckUpdates) {
      tauriCheckForUpdates().then((res) => {
        if (res && res.update_available) {
          setUpdateInfo(res);
          const dismissed = localStorage.getItem(DISMISSED_UPDATE_VERSION_KEY);
          if (dismissed !== res.latest_version) {
            setShowUpdateBanner(true);
          }
        }
      }).catch((err) => {
        console.warn("Auto update check failed:", err);
      });
    }
  }, [settings.general.autoCheckUpdates]);

  const handleDismissUpdateBanner = () => {
    if (updateInfo?.latest_version) {
      try {
        localStorage.setItem(DISMISSED_UPDATE_VERSION_KEY, updateInfo.latest_version);
      } catch {}
    }
    setShowUpdateBanner(false);
  };

  const handleBannerUpdate = async () => {
    if (!updateInfo) return;
    if (updateInfo.download_url) {
      setUpdateBannerState("downloading");
      setUpdateBannerProgress(0);
      setUpdateBannerError(null);

      let unlistenFn: (() => void) | null = null;
      try {
        unlistenFn = await tauriListenOtaProgress((progress) => {
          setUpdateBannerProgress(Math.round(progress.percent));
          if (progress.status === "ready" || progress.percent >= 100) {
            setUpdateBannerState("installing");
          }
        });
        await tauriInstallUpdate(updateInfo.download_url);
      } catch (err: any) {
        console.warn("Update installation trigger failed:", err);
        setUpdateBannerState("failed");
        setUpdateBannerError(err?.message || String(err) || "Failed to download update");
      } finally {
        if (unlistenFn) unlistenFn();
      }
    } else {
      setActiveView("settings");
    }
  };

  const triggerCompletionNotification = (_filename: string, id: string, _filePath?: string) => {
    if (notifiedCompletedIdsRef.current.has(id)) return;
    notifiedCompletedIdsRef.current.add(id);

    // Audio chime if enabled
    if (settings.notifications.playSound) {
      try {
        const AudioCtx = window.AudioContext || (window as any).webkitAudioContext;
        if (AudioCtx) {
          const ctx = new AudioCtx();
          const now = ctx.currentTime;
          const osc = ctx.createOscillator();
          const gain = ctx.createGain();

          osc.type = "sine";
          osc.frequency.setValueAtTime(587.33, now); // D5
          osc.frequency.exponentialRampToValueAtTime(880, now + 0.12); // A5

          gain.gain.setValueAtTime(0.08, now);
          gain.gain.exponentialRampToValueAtTime(0.001, now + 0.45);

          osc.connect(gain);
          gain.connect(ctx.destination);

          osc.onended = () => {
            void ctx.close().catch(() => {});
          };
          osc.start(now);
          osc.stop(now + 0.45);
        }
      } catch {}
    }

    // OS notification is dispatched centrally by backend telemetry.rs (respecting downloadCompleted setting)
  };

  type SortField = "dateAdded" | "name" | "size" | "progress" | "speed";
  const [sortField, setSortField] = useState<SortField>("dateAdded");
  const [sortDirection, setSortDirection] = useState<"asc" | "desc">("desc");

  interface ContextMenuState {
    visible: boolean;
    x: number;
    y: number;
    item: DownloadItem | null;
  }
  const [contextMenu, setContextMenu] = useState<ContextMenuState>({
    visible: false,
    x: 0,
    y: 0,
    item: null,
  });

  const handleSort = (field: SortField) => {
    if (sortField === field) {
      setSortDirection((prev) => (prev === "asc" ? "desc" : "asc"));
    } else {
      setSortField(field);
      setSortDirection("asc");
    }
  };

  const handleContextMenu = (e: React.MouseEvent, item: DownloadItem) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedDownload(item);
    if (!selectedIds.includes(item.id)) {
      setSelectedIds([item.id]);
    }
    setContextMenu({
      visible: true,
      x: Math.min(e.clientX, window.innerWidth - 230),
      y: Math.min(e.clientY, window.innerHeight - 270),
      item,
    });
  };

  useEffect(() => {
    const handleCloseContext = () => {
      setContextMenu((prev) => (prev.visible ? { ...prev, visible: false } : prev));
    };
    window.addEventListener("click", handleCloseContext);
    return () => {
      window.removeEventListener("click", handleCloseContext);
    };
  }, []);

  // Window drag-and-drop ingestion for .torrent files
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    tauriOnDragDrop(async (paths) => {
      for (const p of paths) {
        if (p.toLowerCase().endsWith(".torrent")) {
          const fname = p.split(/[\\/]/).pop() || "torrent_download";
          await tauriStartDownload({
            url: p,
            filename: fname,
            saveDir: settings.downloads.defaultDirectory,
            maxConnections:
              settings.downloads.segmentedDownloads === "disabled"
                ? 1
                : settings.downloads.autoAdaptiveStreams !== false
                ? 0
                : settings.downloads.maxConnectionsPerFile,
          });
        }
      }
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  }, [settings.downloads.defaultDirectory]);

  const [searchQuery, setSearchQuery] = useState("");
  const [isAboutOpen, setIsAboutOpen] = useState(false);
  const [downloads, setDownloads] = useState<DownloadItem[]>(() => {
    if (isTauri()) return [];
    if (typeof window !== "undefined") {
      try {
        const saved = localStorage.getItem(DOWNLOADS_STORAGE_KEY);
        if (saved) {
          const parsed = JSON.parse(saved);
          if (Array.isArray(parsed) && parsed.length > 0) {
            return parsed.map((item: DownloadItem) => {
              const itemWithCreated: DownloadItem = {
                ...item,
                createdAt: item.createdAt || (item.dateAdded && item.dateAdded !== "Just now" && item.dateAdded !== "Today" ? new Date(item.dateAdded).getTime() : 0) || Date.now(),
              };
              if (item.state === "completed") {
                const total = item.sizeTotal || item.sizeDone || 0;
                return {
                  ...itemWithCreated,
                  state: "completed" as const,
                  progress: 100,
                  sizeDone: total,
                  sizeTotal: total,
                  speed: "0 B/s",
                  eta: "Finished",
                  connections: 0,
                  workers: item.workers?.map((w) => ({
                    ...w,
                    pos: w.end,
                    speed: "0 B/s",
                    status: "Chunk verified • Complete",
                  })),
                };
              }
              return {
                ...itemWithCreated,
                progress: Math.min(99, itemWithCreated.progress || 0),
              };
            });
          }
        }
      } catch (e) {
        console.warn("Failed to read edm_downloads_v1", e);
      }
    }
    return [];
  });

  // Persist download tasks across sessions in browser-preview mode only (SQLite is the store in Tauri)
  useEffect(() => {
    if (isTauri()) return;
    const timer = window.setTimeout(() => {
      try {
        localStorage.setItem(DOWNLOADS_STORAGE_KEY, JSON.stringify(downloads));
      } catch (e) {
        console.warn("Failed to persist edm_downloads_v1", e);
      }
    }, 2000);
    return () => window.clearTimeout(timer);
  }, [downloads]);

  // Hydrate settings from SQLite backend on startup if available
  useEffect(() => {
    tauriLoadSettings().then((backendSettings) => {
      if (backendSettings) {
        if (!backendSettings.categories?.some((c) => c.id === "pictures")) {
          const picCat = defaultSettings.categories.find((c) => c.id === "pictures");
          if (picCat) {
            backendSettings.categories = [...(backendSettings.categories || []), picCat];
          }
        }
        setSettings(backendSettings);
      }
    });

    tauriGetSystemUserDirs().then((dirs) => {
      if (!dirs) return;
      const categoryFolderMap = buildCategoryFolderMap(dirs);

      setSettings((current) => {
        let changed = false;
        const downloads = { ...current.downloads };
        if (!downloads.defaultDirectory) {
          downloads.defaultDirectory = dirs.downloads;
          changed = true;
        }
        if (!downloads.temporaryDirectory) {
          downloads.temporaryDirectory = dirs.temp || joinPath(dirs.downloads, "temp");
          changed = true;
        }

        const categories = current.categories.map((c) => {
          let dest = c.destinationDirectory || "";
          const catId = c.id.toLowerCase();

          // 1. Fix duplicate EDM/EDM occurrences
          if (dest.includes("\\EDM\\EDM") || dest.includes("/EDM/EDM")) {
            dest = ensureSingleEdmPath(dest);
            changed = true;
          }

          // 2. Audio in Downloads -> migrate to Music/EDM
          if ((catId === "audio" || catId === "music") && (dest.includes("Downloads\\Audio") || dest.includes("Downloads/Audio") || dest.includes("Downloads\\Music") || dest.includes("Downloads/Music"))) {
            dest = ensureSingleEdmPath(dirs.music);
            changed = true;
          }

          // 3. Keep category paths synced with active folder mode
          if (current.storage.folderMode === "fixed") {
            const edmBase = ensureSingleEdmPath(downloads.defaultDirectory || dirs.downloads);
            const expected = joinPath(edmBase, c.name);
            if (dest !== expected) {
              dest = expected;
              changed = true;
            }
          } else if (current.storage.folderMode === "auto" && categoryFolderMap[catId]) {
            if (dest !== categoryFolderMap[catId]) {
              dest = categoryFolderMap[catId];
              changed = true;
            }
          } else if (current.storage.folderMode === "none" || current.storage.folderMode === "flat") {
            const flatDir = downloads.defaultDirectory || dirs.downloads;
            if (dest !== flatDir) {
              dest = flatDir;
              changed = true;
            }
          } else if (!dest) {
            dest = categoryFolderMap[catId] || joinPath(dirs.downloads, c.name);
            changed = true;
          }

          return { ...c, destinationDirectory: dest };
        });

        if (changed) {
          const next = { ...current, downloads, categories };
          saveSettings(next);
          tauriSaveSettings(next);
          return next;
        }
        return current;
      });
    });
  }, []);

  // Bidirectional real-time sync with backend SQLite store & extension tasks
  const telemetrySmoothingRef = useRef<Map<string, any>>(new Map());

  const {
    resumeSelected,
    pauseSelected,
    stopSelected,
    handleAddDownload,
    toggleDownloadState,
    handleRequestDelete,
    handleConfirmDelete,
    deleteSelected,
  } = useDownloadActions({
    downloads,
    setDownloads,
    selectedIds,
    setSelectedIds,
    selectedDownload,
    setSelectedDownload,
    settings,
    setSettings,
    setIsAddModalOpen,
    deleteModalTarget,
    setDeleteModalTarget,
    deleteModalDontAsk,
    setDeleteModalDontAsk,
    telemetrySmoothingRef,
    notifiedCompletedIdsRef,
  });
  useBackendSync({
    setDownloads,
    setSelectedDownload,
    setSelectedIds,
    setPendingCapture,
  setIsAddSchedulerMode,
  setIsAddModalOpen,
  triggerCompletionNotification,
    notifiedCompletedIdsRef,
    telemetrySmoothingRef,
    settings,
  });

  // Synchronize mode and palette attributes on root document, and pause idle animations when unfocused
  useEffect(() => {
    document.documentElement.setAttribute("data-mode", mode);
    document.documentElement.setAttribute("data-palette", palette);
    document.documentElement.setAttribute("data-theme", mode);

    const onBlur = () => document.documentElement.classList.add("window-unfocused");
    const onFocus = () => document.documentElement.classList.remove("window-unfocused");
    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", onFocus);
    };
  }, [mode, palette]);





  const downloadsRef = useRef(downloads);
  useEffect(() => {
    downloadsRef.current = downloads;
  }, [downloads]);

  const hasDownloadingTasks = downloads.some((d) => d.state === "downloading");

  // Active Telemetry and Real Progress Tick (250 ms Monotonic Clock Sampling)
  useTelemetryPolling({
    hasDownloadingTasks,
    downloadsRef,
    telemetrySmoothingRef,
    setDownloads,
    setSelectedDownload,
    setPendingCapture,
  setIsAddSchedulerMode,
  setIsAddModalOpen,
  triggerCompletionNotification,
    settings,
    notifiedCompletedIdsRef,
  });

  const toggleSelect = (id: string, e: React.MouseEvent) => {
    e.stopPropagation();
    if (selectedIds.includes(id)) {
      const next = selectedIds.filter((item) => item !== id);
      setSelectedIds(next);
      if (selectedDownload?.id === id) {
        const remaining = downloads.find((d) => next.includes(d.id)) || null;
        setSelectedDownload(remaining);
      }
    } else {
      setSelectedIds([...selectedIds, id]);
      const item = downloads.find((d) => d.id === id);
      if (item) setSelectedDownload(item);
    }
  };

  const selectRow = (item: DownloadItem) => {
    setSelectedDownload(item);
    setSelectedIds([item.id]);
  };

  const filteredDownloads = useMemo(() => {
    const q = searchQuery.toLowerCase().trim();
    const list = downloads.filter((item) => {
      const matchesSearch =
        !q ||
        item.name.toLowerCase().includes(q) ||
        item.domain.toLowerCase().includes(q) ||
        item.category.toLowerCase().includes(q) ||
        item.url.toLowerCase().includes(q);
      const matchesStatus =
        statusFilter === "all" ||
        (statusFilter === "downloading" && item.state === "downloading") ||
        (statusFilter === "completed" && item.state === "completed") ||
        (statusFilter === "paused" && item.state === "paused") ||
        (statusFilter === "queued" && item.state === "queued") ||
        (statusFilter === "failed" && item.state === "failed");
      const matchesCategory =
        categoryFilter === "all" || item.category.toLowerCase() === categoryFilter.toLowerCase();
      return matchesSearch && matchesStatus && matchesCategory;
    });

    return [...list].sort((a, b) => {
      let cmp = 0;
      if (sortField === "dateAdded") {
        cmp = (b.createdAt || 0) - (a.createdAt || 0);
        return sortDirection === "asc" ? -cmp : cmp;
      } else if (sortField === "name") {
        cmp = a.name.localeCompare(b.name);
      } else if (sortField === "size") {
        cmp = (a.sizeTotal || a.sizeDone) - (b.sizeTotal || b.sizeDone);
      } else if (sortField === "progress") {
        cmp = a.progress - b.progress;
      } else if (sortField === "speed") {
        const speedA = a.state === "downloading" ? (a.speedBps || 0) : 0;
        const speedB = b.state === "downloading" ? (b.speedBps || 0) : 0;
        cmp = speedA - speedB;
      } else {
        cmp = (b.createdAt || 0) - (a.createdAt || 0);
      }
      return sortDirection === "asc" ? cmp : -cmp;
    });
  }, [downloads, searchQuery, statusFilter, categoryFilter, sortField, sortDirection]);

  const activeSelectedDownload = downloads.find((d) => d.id === selectedDownload?.id) || selectedDownload;

  // UI-02: Comprehensive Keyboard shortcuts (Ctrl+N, Ctrl+,, Esc, Space, Delete, Enter, Ctrl+A)
  useAppShortcuts({
    setIsAddModalOpen,
    setActiveView,
    setContextMenu,
    deleteModalTarget,
    setDeleteModalTarget,
    setDeleteModalDontAsk,
    activeView,
    setIsInspectorOpen,
    setSelectedDownload,
    setSelectedIds,
    filteredDownloads,
    activeSelectedDownload,
    selectedIds,
    toggleDownloadState,
    deleteSelected,
    handleRequestDelete,
  });

  // Real aggregate network telemetry calculations
  const activeDownloadsList = downloads.filter((d) => d.state === "downloading");
  const totalActiveThreads = activeDownloadsList.reduce((sum, d) => sum + (d.connections || 0), 0);
  const totalSessionBytes = downloads.reduce((sum, d) => sum + (d.sizeDone || 0), 0);

  let totalSpeedDisplay = "0 B/s";
  let totalUploadSpeedDisplay = "0 B/s";
  if (activeDownloadsList.length > 0) {
    let totalSpeedBps = 0;
    let totalUploadBps = 0;
    for (const d of activeDownloadsList) {
      totalSpeedBps += d.speedBps || 0;
      if (d.uploadHistory && d.uploadHistory.length > 0) {
        totalUploadBps += d.uploadHistory[d.uploadHistory.length - 1] || 0;
      }
    }
    totalSpeedDisplay = formatSpeed(totalSpeedBps);
    totalUploadSpeedDisplay = formatSpeed(totalUploadBps);
  }


  return (
    <div className="flex flex-col h-screen w-screen overflow-hidden text-sm bg-[var(--bg-chassis)] text-[var(--text-primary)]">
      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          1. PERSISTENT WINDOW HEADER & TOP COMMAND DECK
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <AppToolbar
        activeView={activeView}
        onBackToDownloads={() => {
          setActiveView("downloads");
          window.location.hash = "";
        }}
        selectedCount={selectedIds.length}
        onResumeSelected={resumeSelected}
        onPauseSelected={pauseSelected}
        onStopSelected={stopSelected}
        onDeleteSelected={deleteSelected}
        onAddUrl={() => {
          setIsAddSchedulerMode(false);
          setIsAddModalOpen(true);
        }}
        onAddToScheduler={() => {
          setIsAddSchedulerMode(true);
          setIsAddModalOpen(true);
        }}
        searchQuery={searchQuery}
        onSearchChange={setSearchQuery}
        viewMode={viewMode}
        onViewModeChange={setViewMode}
      />

      <AnimatePresence mode="wait">
        {activeView === "settings" ? (
          <motion.div
            key="settings-view"
            variants={viewVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            className="flex-1 flex flex-col min-h-0 overflow-hidden w-full"
          >
            <React.Suspense fallback={null}>
              <SettingsPage
                settings={settings}
                onUpdateSettings={handleUpdateSettings}
                onBack={() => {
                  setActiveView("downloads");
                  window.location.hash = "";
                }}
                speedLimit={speedLimit}
                onSpeedLimitChange={handleSpeedLimitChange}
                selectedDownload={activeSelectedDownload}
                totalSpeed={totalSpeedDisplay}
                totalUploadSpeed={totalUploadSpeedDisplay}
                activeThreads={totalActiveThreads}
                totalSessionBytes={totalSessionBytes}
              />
            </React.Suspense>
          </motion.div>
        ) : (
          <motion.div
            key="downloads-view"
            variants={viewVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            className="flex-1 flex flex-col min-h-0 overflow-hidden w-full"
          >
      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          2. WORKSPACE BODY: SIDEBAR + MAIN CONTENT AREA
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <div className="flex flex-1 min-h-0">
        {/* Left Navigation Spine (Blended Edge matching Upper Header) */}
        <AppSidebar
          downloads={downloads}
          statusFilter={statusFilter}
          setStatusFilter={setStatusFilter}
          categoryFilter={categoryFilter}
          setCategoryFilter={setCategoryFilter}
          onOpenSettings={() => setActiveView("settings")}
          onOpenAbout={() => setIsAboutOpen(true)}
        />

        {/* Center Main Canvas: Quiet Neutral Surface, Edge-to-Edge Rows */}
        <main className="flex-1 flex flex-col min-w-0 bg-[var(--bg-chassis)] overflow-hidden">
          {viewMode === "table" ? (
            /* Table View with edge-to-edge hairline rows & rounded selection */
            <DownloadTableView
              filteredDownloads={filteredDownloads}
              selectedIds={selectedIds}
              setSelectedIds={setSelectedIds}
              setSelectedDownload={setSelectedDownload}
              toggleSelect={toggleSelect}
              selectRow={selectRow}
              sortField={sortField}
              sortDirection={sortDirection}
              handleSort={handleSort}
              getCategoryIcon={getCategoryIcon}
              handleContextMenu={handleContextMenu}
              toggleDownloadState={toggleDownloadState}
              handleRequestDelete={handleRequestDelete}
              setIsInspectorOpen={setIsInspectorOpen}
              setIsAddModalOpen={setIsAddModalOpen}
              setRefreshModalTask={setRefreshModalTask}
            />
          ) : (
            <DownloadGridView
              filteredDownloads={filteredDownloads}
              selectedIds={selectedIds}
              setSelectedIds={setSelectedIds}
              setSelectedDownload={setSelectedDownload}
              selectRow={selectRow}
              getCategoryIcon={getCategoryIcon}
              getStatusBadge={getStatusBadge}
              handleContextMenu={handleContextMenu}
              toggleDownloadState={toggleDownloadState}
              handleRequestDelete={handleRequestDelete}
              setIsInspectorOpen={setIsInspectorOpen}
              setIsAddModalOpen={setIsAddModalOpen}
              setRefreshModalTask={setRefreshModalTask}
            />
          )}
        </main>
      </div>
          </motion.div>
        )}
      </AnimatePresence>

      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          3. PERSISTENT INTEGRATED BOTTOM STATUS BAR
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <StatusFooter
        activeView={activeView}
        onToggleView={() => {
          if (activeView === "settings") {
            setActiveView("downloads");
            window.location.hash = "";
          } else {
            setActiveView("settings");
          }
        }}
        onOpenScheduler={() => setIsSchedulerOpen(true)}
        speedLimit={speedLimit}
        onSpeedLimitChange={handleSpeedLimitChange}
        selectedDownload={activeSelectedDownload}
        totalSpeed={totalSpeedDisplay}
        totalUploadSpeed={totalUploadSpeedDisplay}
        activeThreads={totalActiveThreads}
        totalSessionBytes={totalSessionBytes}
      />

      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          4. MODAL DIALOGS & OVERLAYS (Modular Components)
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <AppOverlays
        isInspectorOpen={isInspectorOpen}
        setIsInspectorOpen={setIsInspectorOpen}
        activeSelectedDownload={activeSelectedDownload}
        settings={settings}
        toggleDownloadState={toggleDownloadState}
        isAddModalOpen={isAddModalOpen}
        setIsAddModalOpen={setIsAddModalOpen}
        isAddSchedulerMode={isAddSchedulerMode}
        setIsAddSchedulerMode={setIsAddSchedulerMode}
        pendingCapture={pendingCapture}
        setPendingCapture={setPendingCapture}
        setDownloads={setDownloads}
        handleAddDownload={handleAddDownload}
        isBatchImportOpen={isBatchImportOpen}
        setIsBatchImportOpen={setIsBatchImportOpen}
        isSchedulerOpen={isSchedulerOpen}
        setIsSchedulerOpen={setIsSchedulerOpen}
        isWizardOpen={isWizardOpen}
        setIsWizardOpen={setIsWizardOpen}
        handleUpdateSettings={handleUpdateSettings}
        refreshModalTask={refreshModalTask}
        setRefreshModalTask={setRefreshModalTask}
        editRequestTask={editRequestTask}
        setEditRequestTask={setEditRequestTask}
        deleteModalTarget={deleteModalTarget}
        setDeleteModalTarget={setDeleteModalTarget}
        deleteModalDontAsk={deleteModalDontAsk}
        setDeleteModalDontAsk={setDeleteModalDontAsk}
        handleConfirmDelete={handleConfirmDelete}
        isAboutOpen={isAboutOpen}
        setIsAboutOpen={setIsAboutOpen}
        contextMenu={contextMenu}
        setContextMenu={setContextMenu}
        setSelectedDownload={setSelectedDownload}
        handleRequestDelete={handleRequestDelete}
        showUpdateBanner={showUpdateBanner}
        updateInfo={updateInfo}
        updateBannerState={updateBannerState}
        updateBannerProgress={updateBannerProgress}
        updateBannerError={updateBannerError}
        handleBannerUpdate={handleBannerUpdate}
        handleDismissUpdateBanner={handleDismissUpdateBanner}
      />
    </div>
  );
}


