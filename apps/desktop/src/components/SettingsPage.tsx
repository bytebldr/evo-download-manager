import { useState, useRef, useEffect } from "react";
import { motion, AnimatePresence } from "motion/react";
import {
  Sliders,
  Download,
  Globe,
  Clock,
  ShieldCheck,
  Info,
  RotateCcw,
  Search,
  X,
  Package,
} from "lucide-react";
import {
  tauriGetExtensionToken,
  tauriGetAppVersion,
  tauriCheckForUpdates,
  tauriInstallUpdate,
  tauriListenOtaProgress,
  tauriSelectDownloadDirectory,
  openFolderDialog,
  tauriGetSystemUserDirs,
  tauriGetDiskFreeSpace,
  DiskFreeSpace,
  UpdateCheckResult,
  OtaProgress,
} from "../services/tauriBridge";
import { EdmSettings, defaultSettings, saveSettings } from "../types/settings";
import { APP_VERSION } from "../config/constants";
import { useI18n } from "../features/languages";
import { Tooltip } from "./ui/Tooltip";
import { GeneralSettingsTab } from "./settings/GeneralSettingsTab";
import { PacksSettingsTab } from "./settings/PacksSettingsTab";
import { AutomationSettingsTab } from "./settings/AutomationSettingsTab";
import { EngineSettingsTab } from "./settings/EngineSettingsTab";
import { DownloadsSettingsTab } from "./settings/DownloadsSettingsTab";
import { NetworkSettingsTab } from "./settings/NetworkSettingsTab";
import { AboutSettingsTab } from "./settings/AboutSettingsTab";
import type { DownloadItem } from "../App";

interface SettingsPageProps {
  settings: EdmSettings;
  onUpdateSettings: (newSettings: EdmSettings) => void;
  onBack: () => void;
  speedLimit?: string;
  onSpeedLimitChange?: (val: string) => void;
  selectedDownload?: DownloadItem | null;
  totalSpeed?: string;
  totalUploadSpeed?: string;
  activeThreads?: number;
  totalSessionBytes?: number;
}

type SettingsSection =
  | "general"
  | "downloads"
  | "packs"
  | "network"
  | "automation"
  | "engine"
  | "about";

const paletteOptions = [
  { id: "blue", label: "Sapphire Blue", color: "#2563EB" },
  { id: "emerald", label: "Nordic Emerald", color: "#10B981" },
  { id: "amber", label: "Cyberpunk Amber", color: "#F59E0B" },
  { id: "violet", label: "Velvet Violet", color: "#8B5CF6" },
  { id: "rose", label: "Crimson Flame", color: "#F43F5E" },
  { id: "titanium", label: "Titanium Slate", color: "#64748B" },
] as const;

export default function SettingsPage({
  settings,
  onUpdateSettings,
}: SettingsPageProps) {
  const { locale, setLocale, availableLocales } = useI18n();
  const [activeSection, setActiveSection] = useState<SettingsSection>("general");
  const [searchQuery, setSearchQuery] = useState("");
  const [customCatName, setCustomCatName] = useState("");
  const [customCatExt, setCustomCatExt] = useState("");
  const [importStatus, setImportStatus] = useState<{ type: "success" | "error"; message: string } | null>(null);
  const [appVersion, setAppVersion] = useState<string>(APP_VERSION);
  const [updateStatus, setUpdateStatus] = useState<
    "idle" | "checking" | "up-to-date" | "update-available" | "downloading" | "ready" | "error"
  >("idle");
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  const [otaProgress, setOtaProgress] = useState<OtaProgress | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [lastCheckedTime, setLastCheckedTime] = useState<string>("Not checked yet");
  const [wsToken, setWsToken] = useState<string>("");
  const [copiedToken, setCopiedToken] = useState<boolean>(false);
  const [diskSpace, setDiskSpace] = useState<DiskFreeSpace | null>(null);
  const mainRef = useRef<HTMLElement>(null);
  const systemDirsRef = useRef<{ downloads: string; documents: string; music: string; pictures: string; videos: string; temp: string } | null>(null);

  useEffect(() => {
    tauriGetDiskFreeSpace(settings.downloads.defaultDirectory).then((res) => {
      if (res) setDiskSpace(res);
    });
  }, [settings.downloads.defaultDirectory]);

  const updateFixedDirectory = (newDir: string) => {
    const edmBase = ensureSingleEdm(newDir);
    const updated = {
      ...settings,
      downloads: { ...settings.downloads, defaultDirectory: newDir },
      categories:
        settings.storage.folderMode === "fixed" && edmBase
          ? settings.categories.map((cat) => ({
              ...cat,
              destinationDirectory: `${edmBase}\\${cat.name}`,
            }))
          : settings.categories,
    };
    onUpdateSettings(updated);
    saveSettings(updated);
  };

  const handleBrowseFolder = async () => {
    const chosen = await tauriSelectDownloadDirectory(settings.downloads.defaultDirectory);
    if (chosen) {
      updateFixedDirectory(chosen);
    }
  };

  const handleBrowseCategoryFolder = async (catId: string, currentPath: string) => {
    const chosen = await openFolderDialog(currentPath || settings.downloads.defaultDirectory);
    if (chosen) {
      const updatedCats = settings.categories.map((c) =>
        c.id === catId ? { ...c, destinationDirectory: chosen } : c
      );
      onUpdateSettings({ ...settings, categories: updatedCats });
      saveSettings({ ...settings, categories: updatedCats });
    }
  };

  // Helper to ensure a Windows known folder path has exactly one trailing \EDM subfolder
  const ensureSingleEdm = (base: string): string => {
    if (!base) return "";
    const normalized = base.replace(/\//g, "\\");
    const stripped = normalized.replace(/(\\EDM)+$/i, "");
    return `${stripped}\\EDM`;
  };

  // Legacy path segments that should be migrated to Windows Known Folders
  const LEGACY_PATH_MIGRATIONS: Record<string, (dirs: NonNullable<typeof systemDirsRef.current>) => string> = {
    "Downloads\\Video":    (d) => ensureSingleEdm(d.videos),
    "Downloads\\Audio":   (d) => ensureSingleEdm(d.music),
    "Downloads\\Music":   (d) => ensureSingleEdm(d.music),
    "Downloads\\Pictures":(d) => ensureSingleEdm(d.pictures),
    "Downloads\\Documents":(d) => ensureSingleEdm(d.documents),
  };

  const AUTO_CATEGORY_PATHS = (dirs: NonNullable<typeof systemDirsRef.current>): Record<string, string> => ({
    audio:     ensureSingleEdm(dirs.music),
    music:     ensureSingleEdm(dirs.music),
    pictures:  ensureSingleEdm(dirs.pictures),
    video:     ensureSingleEdm(dirs.videos),
    programs:  `${dirs.downloads}\\Programs`,
    archives:  `${dirs.downloads}\\Archives`,
    documents: ensureSingleEdm(dirs.documents),
  });

  const handleFolderModeSwitch = async (mode: "auto" | "fixed") => {
    const dirs = systemDirsRef.current ?? await tauriGetSystemUserDirs();
    if (dirs) systemDirsRef.current = dirs;

    let updatedCats = settings.categories;
    if (mode === "auto" && dirs) {
      const autoMap = AUTO_CATEGORY_PATHS(dirs);
      updatedCats = settings.categories.map((cat) => ({
        ...cat,
        destinationDirectory: autoMap[cat.id.toLowerCase()] ?? cat.destinationDirectory,
      }));
    } else if (mode === "fixed") {
      const base = settings.downloads.defaultDirectory || dirs?.downloads || "";
      const edmBase = ensureSingleEdm(base);
      updatedCats = settings.categories.map((cat) => ({
        ...cat,
        destinationDirectory: edmBase ? `${edmBase}\\${cat.name}` : cat.destinationDirectory,
      }));
    }

    const updated = {
      ...settings,
      storage: { ...settings.storage, folderMode: mode },
      categories: updatedCats,
    };
    onUpdateSettings(updated);
    saveSettings(updated);
  };

  useEffect(() => {
    tauriGetSystemUserDirs().then((dirs) => {
      if (!dirs) return;
      systemDirsRef.current = dirs;

      let needsSave = false;
      const updatedDownloads = { ...settings.downloads };
      if (!updatedDownloads.defaultDirectory) {
        updatedDownloads.defaultDirectory = dirs.downloads;
        needsSave = true;
      }
      if (!updatedDownloads.temporaryDirectory) {
        updatedDownloads.temporaryDirectory = dirs.temp || `${dirs.downloads}\\temp`;
        needsSave = true;
      }

      const categoryFolderMap = AUTO_CATEGORY_PATHS(dirs);

      const updatedCategories = settings.categories.map((cat) => {
        let dest = cat.destinationDirectory || "";
        const catId = cat.id.toLowerCase();

        // 1. Fix duplicate \EDM\EDM occurrences in destination
        if (dest.includes("\\EDM\\EDM") || dest.includes("/EDM/EDM")) {
          dest = dest.replace(/([\\/]EDM)+$/gi, "\\EDM");
          needsSave = true;
        }

        // 2. Audio category in Downloads\Audio -> migrate to Music\EDM
        if ((catId === "audio" || catId === "music") && (dest.includes("Downloads\\Audio") || dest.includes("Downloads/Audio") || dest.includes("Downloads\\Music") || dest.includes("Downloads/Music"))) {
          dest = ensureSingleEdm(dirs.music);
          needsSave = true;
        }

        // 3. Keep category paths synced with the active folder mode
        if (settings.storage.folderMode === "fixed") {
          const edmBase = ensureSingleEdm(updatedDownloads.defaultDirectory || dirs.downloads);
          const expected = `${edmBase}\\${cat.name}`;
          if (dest !== expected) {
            dest = expected;
            needsSave = true;
          }
        } else if (settings.storage.folderMode === "auto" && categoryFolderMap[catId]) {
          if (dest !== categoryFolderMap[catId]) {
            dest = categoryFolderMap[catId];
            needsSave = true;
          }
        } else if (!dest) {
          dest = categoryFolderMap[catId] || `${dirs.downloads}\\${cat.name}`;
          needsSave = true;
        } else {
          // Check for legacy migration
          const legacyKey = Object.keys(LEGACY_PATH_MIGRATIONS).find((k) => dest.includes(k));
          if (legacyKey) {
            dest = LEGACY_PATH_MIGRATIONS[legacyKey](dirs);
            needsSave = true;
          }
        }

        return { ...cat, destinationDirectory: dest };
      });

      if (needsSave) {
        const nextSettings = {
          ...settings,
          downloads: updatedDownloads,
          categories: updatedCategories,
        };
        onUpdateSettings(nextSettings);
        saveSettings(nextSettings);
      }
    });

    tauriGetAppVersion().then((v) => {
      if (v) setAppVersion(v);
    });
    tauriGetExtensionToken().then((t) => {
      if (t) setWsToken(t);
    });

    let unlistenFn: (() => void) | undefined;
    tauriListenOtaProgress((prog) => {
      setOtaProgress(prog);
      if (prog.status === "downloading") {
        setUpdateStatus("downloading");
      } else if (prog.status === "ready") {
        setUpdateStatus("ready");
      }
    }).then((unlisten) => {
      unlistenFn = unlisten;
    });

    return () => {
      if (unlistenFn) unlistenFn();
    };
  }, []);

  const handleCopyToken = () => {
    if (wsToken) {
      navigator.clipboard.writeText(wsToken);
      setCopiedToken(true);
      setTimeout(() => setCopiedToken(false), 2000);
    }
  };

  const navItems = [
    {
      id: "general" as const,
      label: "General",
      icon: Sliders,
      keywords: "theme dark light system accent palette font language startup tray awake timeout stream boundaries shortcuts keyboard",
    },
    {
      id: "downloads" as const,
      label: "Downloads",
      icon: Download,
      keywords: "storage folder routing directory concurrency streams threads adaptive ceiling auto byte-range collision conflict extensions category rules delete extract archive",
    },
    {
      id: "packs" as const,
      label: "Feature Packs",
      icon: Package,
      keywords: "http bittorrent ftp ed2k m3u8 ffmpeg yt-dlp github huggingface protocols adapters",
    },
    {
      id: "network" as const,
      label: "Network",
      icon: Globe,
      keywords: "browser extension websocket token proxy socks5 http routing",
    },
    {
      id: "automation" as const,
      label: "Alerts",
      icon: Clock,
      keywords: "notifications toast sound chime automation webhook",
    },
    {
      id: "engine" as const,
      label: "Security & Engine",
      icon: ShieldCheck,
      keywords: "security scan antivirus defender motw http https checksum sha256 md5 ntfs sparse allocation wal",
    },
    {
      id: "about" as const,
      label: "About",
      icon: Info,
      keywords: "version updates ota repair backup restore export import json factory reset",
    },
  ];

  const trimmedQuery = searchQuery.trim().toLowerCase();
  const isSearching = trimmedQuery.length > 0;

  const doesNavItemMatch = (item: (typeof navItems)[number]) => {
    if (!isSearching) return true;
    return (
      item.label.toLowerCase().includes(trimmedQuery) ||
      item.keywords.toLowerCase().includes(trimmedQuery) ||
      item.id.toLowerCase().includes(trimmedQuery)
    );
  };

  const isSectionVisible = (id: SettingsSection) => {
    if (!isSearching) return activeSection === id;
    const navItem = navItems.find((item) => item.id === id);
    return navItem ? doesNavItemMatch(navItem) : false;
  };

  const handleSelectSection = (sectionId: SettingsSection) => {
    setActiveSection(sectionId);
    if (isSearching) {
      setSearchQuery("");
    }
    mainRef.current?.scrollTo({ top: 0 });
  };

  const update = <K extends keyof EdmSettings>(section: K, patch: Partial<EdmSettings[K]>) => {
    const updated = {
      ...settings,
      [section]: {
        ...(settings[section] as any),
        ...patch,
      },
    };
    onUpdateSettings(updated);
    saveSettings(updated);
  };

  const resetCurrentSection = () => {
    if (confirm(`Reset ${activeSection.toUpperCase()} settings to factory defaults?`)) {
      let updated = { ...settings };
      if (activeSection === "general") {
        updated.general = defaultSettings.general;
      } else if (activeSection === "downloads") {
        updated.downloads = defaultSettings.downloads;
        updated.storage = defaultSettings.storage;
        updated.categories = defaultSettings.categories;
      } else if (activeSection === "packs") {
        updated.featurePacks = defaultSettings.featurePacks;
      } else if (activeSection === "network") {
        updated.network = defaultSettings.network;
        updated.browser = defaultSettings.browser;
      } else if (activeSection === "automation") {
        updated.queues = defaultSettings.queues;
        updated.notifications = defaultSettings.notifications;
      } else if (activeSection === "engine") {
        updated.security = defaultSettings.security;
        updated.advanced = defaultSettings.advanced;
      } else if (activeSection === "about") {
        updated = defaultSettings;
      }
      onUpdateSettings(updated);
      saveSettings(updated);
    }
  };

  const handleExport = () => {
    const dataStr = "data:text/json;charset=utf-8," + encodeURIComponent(JSON.stringify(settings, null, 2));
    const downloadAnchor = document.createElement("a");
    downloadAnchor.setAttribute("href", dataStr);
    downloadAnchor.setAttribute("download", `edm-settings-v${settings.schemaVersion}.json`);
    document.body.appendChild(downloadAnchor);
    downloadAnchor.click();
    downloadAnchor.remove();
  };

  const handleImport = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = (event) => {
      try {
        const parsed = JSON.parse(event.target?.result as string);
        if (parsed && typeof parsed === "object" && parsed.schemaVersion) {
          const merged: EdmSettings = {
            ...defaultSettings,
            ...parsed,
            general: { ...defaultSettings.general, ...parsed.general },
            downloads: { ...defaultSettings.downloads, ...parsed.downloads },
            storage: { ...defaultSettings.storage, ...parsed.storage },
            browser: { ...defaultSettings.browser, ...parsed.browser },
            network: { ...defaultSettings.network, ...parsed.network },
            queues: { ...defaultSettings.queues, ...parsed.queues },
            notifications: { ...defaultSettings.notifications, ...parsed.notifications },
            security: { ...defaultSettings.security, ...parsed.security },
            advanced: { ...defaultSettings.advanced, ...parsed.advanced },
            featurePacks: { ...defaultSettings.featurePacks, ...parsed.featurePacks },
            categories: Array.isArray(parsed.categories) && parsed.categories.length
              ? parsed.categories
              : defaultSettings.categories,
          };
          onUpdateSettings(merged);
          saveSettings(merged);
          setImportStatus({ type: "success", message: "Settings imported successfully." });
        } else {
          setImportStatus({ type: "error", message: "Invalid EDM settings file format." });
        }
      } catch (err) {
        setImportStatus({ type: "error", message: "Failed to parse settings JSON file." });
      }
      setTimeout(() => setImportStatus(null), 4000);
    };
    reader.readAsText(file);
  };

  const handleCheckUpdate = async () => {
    setUpdateStatus("checking");
    setUpdateError(null);
    try {
      const res = await tauriCheckForUpdates();
      setUpdateInfo(res);
      const now = new Date();
      setLastCheckedTime(
        `Today, ${now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`
      );
      if (res.update_available) {
        setUpdateStatus("update-available");
      } else {
        setUpdateStatus("up-to-date");
      }
    } catch (err: any) {
      setUpdateError(err?.message || String(err));
      setUpdateStatus("error");
    }
  };

  const handleInstallUpdate = async () => {
    if (!updateInfo?.download_url) return;
    setUpdateStatus("downloading");
    setOtaProgress({
      downloaded_bytes: 0,
      total_bytes: updateInfo.asset_size || 0,
      percent: 0,
      status: "downloading",
    });
    try {
      await tauriInstallUpdate(updateInfo.download_url);
    } catch (err: any) {
      setUpdateError(err?.message || String(err));
      setUpdateStatus("error");
    }
  };

  const handleAddCategory = () => {
    if (!customCatName.trim() || !customCatExt.trim()) return;
    const exts = customCatExt
      .split(",")
      .map((e) => e.trim().toLowerCase().replace(/^\./, ""))
      .filter(Boolean);
    if (!exts.length) return;

    const newCat = {
      id: customCatName.toLowerCase().replace(/[^a-z0-9]/g, "-"),
      name: customCatName.trim(),
      enabled: true,
      extensions: exts,
      destinationDirectory: `${settings.downloads.defaultDirectory}\\${customCatName.trim()}`,
      priority: "normal" as const,
    };

    const updated = {
      ...settings,
      categories: [...settings.categories, newCat],
    };
    onUpdateSettings(updated);
    saveSettings(updated);
    setCustomCatName("");
    setCustomCatExt("");
  };

  const handleDeleteCategory = (catId: string) => {
    const updated = {
      ...settings,
      categories: settings.categories.filter((c) => c.id !== catId),
    };
    onUpdateSettings(updated);
    saveSettings(updated);
  };

  const filteredNavItems = navItems.filter(doesNavItemMatch);

  return (
    <div className="flex flex-col h-full w-full min-h-0 overflow-hidden text-sm bg-[var(--bg-chassis)] text-[var(--text-primary)]">
      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          1. INLINE UTILITY STRIP
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <div className="h-11 px-4 sm:px-6 border-b border-[var(--border-dim)] flex items-center justify-between gap-3 shrink-0 select-none bg-[var(--bg-chassis)]">
        <div className="flex items-center gap-2 shrink-0">
          <span className="font-semibold text-xs sm:text-sm text-[var(--text-primary)] tracking-tight whitespace-nowrap">
            Preferences
          </span>
          <span className="text-[10px] px-1.5 py-0.5 rounded font-mono bg-[var(--bg-card)] border border-[var(--border-dim)] text-[var(--text-muted)] hidden md:inline">
            v{appVersion}
          </span>
        </div>

        {/* Search & Global Actions */}
        <div className="flex items-center gap-2 shrink-0">
          <div className="relative">
            <Search className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)] pointer-events-none" />
            <input
              type="text"
              placeholder="Search settings..."
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              className="w-48 sm:w-64 h-8 pl-8 pr-7 rounded-lg text-xs bg-[var(--bg-card)] border border-[var(--border-subtle)] text-[var(--text-primary)] placeholder-[var(--text-muted)] focus:outline-none focus:border-[var(--accent)] transition-colors truncate"
            />
            {searchQuery && (
              <Tooltip content="Clear search" side="bottom" className="!absolute right-2 top-1/2 -translate-y-1/2">
                <button
                  onClick={() => setSearchQuery("")}
                  aria-label="Clear search"
                  className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer flex items-center justify-center"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              </Tooltip>
            )}
          </div>

          <Tooltip content="Reset active section to defaults" side="bottom">
            <button
              onClick={resetCurrentSection}
              aria-label="Reset active category to factory defaults"
              className="h-8 px-2.5 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-secondary)] hover:text-amber-400 inline-flex items-center gap-1.5 cursor-pointer whitespace-nowrap shrink-0 transition-colors"
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span className="hidden lg:inline">Reset</span>
            </button>
          </Tooltip>

          <Tooltip content="Export settings JSON" side="bottom" align="end">
            <button
              onClick={handleExport}
              aria-label="Export settings JSON"
              className="h-8 px-2.5 rounded-lg border border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-xs font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer whitespace-nowrap shrink-0 transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
              <span className="hidden sm:inline">Export</span>
            </button>
          </Tooltip>
        </div>
      </div>

      {/* â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
          2. SPLIT LAYOUT: COMPACT RAIL + MAIN CONFIG CANVAS
      â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€ */}
      <div className="flex flex-1 min-h-0 overflow-hidden">
        {/* Navigation Rail */}
        <aside className="w-48 md:w-52 border-r border-[var(--border-dim)] bg-[var(--bg-sidebar)] p-2 space-y-0.5 flex flex-col shrink-0 overflow-y-auto">
          {filteredNavItems.map((item) => {
            const Icon = item.icon;
            const isActive = !isSearching && activeSection === item.id;
            return (
              <button
                key={item.id}
                onClick={() => handleSelectSection(item.id)}
                className={`w-full h-8 flex items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs font-medium text-left transition-colors cursor-pointer relative ${
                  isActive
                    ? "bg-[var(--accent-badge-bg)] text-[var(--accent-badge-text)]"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/[0.04]"
                }`}
              >
                {isActive && (
                  <span className="absolute left-0 top-1.5 bottom-1.5 w-[2px] rounded-r bg-[var(--accent)]" />
                )}
                <Icon className={`w-3.5 h-3.5 shrink-0 ${isActive ? "text-[var(--accent-badge-text)]" : "text-[var(--text-muted)]"}`} />
                <span className="truncate">{item.label}</span>
              </button>
            );
          })}
          {filteredNavItems.length === 0 && (
            <div className="px-2.5 py-3 text-[11px] text-[var(--text-muted)]">
              No matching categories
            </div>
          )}
        </aside>

        {/* Main Configuration Viewport */}
        <main
          ref={mainRef}
          className="flex-1 min-w-0 bg-[var(--bg-chassis)] overflow-y-auto px-5 py-5 sm:px-8 custom-scrollbar"
        >
          <div className="max-w-4xl w-full mx-auto space-y-8">
          <AnimatePresence mode="wait" initial={false}>
            <motion.div
              key={isSearching ? "search-results" : activeSection}
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -4 }}
              transition={{ duration: 0.16, ease: [0.22, 1, 0.36, 1] }}
              className="space-y-8"
            >
          {isSearching && filteredNavItems.length === 0 && (
            <div className="rounded-xl border border-[var(--border-dim)] bg-[var(--bg-card)] p-8 text-center">
              <p className="text-xs font-medium text-[var(--text-secondary)]">
                No settings match &ldquo;{searchQuery}&rdquo;
              </p>
              <button
                onClick={() => setSearchQuery("")}
                className="mt-3 h-7 px-3 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-white/[0.05] cursor-pointer transition-colors"
              >
                Clear search
              </button>
            </div>
          )}
          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 1: GENERAL & INTERFACE
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("general") && (
            <GeneralSettingsTab
              settings={settings}
              update={update}
              paletteOptions={paletteOptions}
              locale={locale}
              setLocale={setLocale}
              availableLocales={availableLocales}
            />
          )}

          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 2: DOWNLOADS & STORAGE (Smart Storage & Routing)
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("downloads") && (
            <DownloadsSettingsTab
              settings={settings}
              update={update}
              onUpdateSettings={onUpdateSettings}
              diskSpace={diskSpace}
              customCatName={customCatName}
              setCustomCatName={setCustomCatName}
              customCatExt={customCatExt}
              setCustomCatExt={setCustomCatExt}
              handleAddCategory={handleAddCategory}
              handleDeleteCategory={handleDeleteCategory}
              handleBrowseFolder={handleBrowseFolder}
              handleBrowseCategoryFolder={handleBrowseCategoryFolder}
              handleFolderModeSwitch={handleFolderModeSwitch}
              updateFixedDirectory={updateFixedDirectory}
            />
          )}


          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 3: FEATURE PACKS & PROTOCOL ENGINES
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("packs") && <PacksSettingsTab />}

          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 4: NETWORK & BROWSER
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("network") && (
            <NetworkSettingsTab
              settings={settings}
              update={update}
              wsToken={wsToken}
              copiedToken={copiedToken}
              handleCopyToken={handleCopyToken}
              appVersion={appVersion}
            />
          )}


          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 5: ALERTS & NOTIFICATIONS
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("automation") && (
            <AutomationSettingsTab settings={settings} update={update} />
          )}

          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 6: SECURITY & ENGINE
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("engine") && (
            <EngineSettingsTab settings={settings} update={update} />
          )}

          {/* â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
              SECTION 7: ABOUT & MAINTENANCE
          â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â• */}
          {isSectionVisible("about") && (
            <AboutSettingsTab
              settings={settings}
              update={update}
              onUpdateSettings={onUpdateSettings}
              appVersion={appVersion}
              updateStatus={updateStatus}
              updateInfo={updateInfo}
              otaProgress={otaProgress}
              updateError={updateError}
              lastCheckedTime={lastCheckedTime}
              importStatus={importStatus}
              handleCheckUpdate={handleCheckUpdate}
              handleInstallUpdate={handleInstallUpdate}
              handleExport={handleExport}
              handleImport={handleImport}
            />
          )}
            </motion.div>
          </AnimatePresence>
          </div>
        </main>
      </div>
    </div>
  );
}

