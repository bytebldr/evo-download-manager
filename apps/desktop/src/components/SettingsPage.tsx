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
  tauriExportDiagnosticBundle,
  DiskFreeSpace,
  UpdateCheckResult,
  OtaProgress,
} from "../services/tauriBridge";
import { EdmSettings, defaultSettings, saveSettings } from "../types/settings";
import { APP_VERSION, ensureSingleEdmPath, joinPath } from "../config/constants";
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
  const [categoryError, setCategoryError] = useState<string | null>(null);
  const [confirmResetSection, setConfirmResetSection] = useState<boolean>(false);
  const [importStatus, setImportStatus] = useState<{ type: "success" | "error"; message: string } | null>(null);
  const [diagStatus, setDiagStatus] = useState<{ type: "success" | "error"; message: string } | null>(null);
  const [diagBusy, setDiagBusy] = useState<boolean>(false);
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
    const edmBase = ensureSingleEdmPath(newDir);
    const updated = {
      ...settings,
      downloads: { ...settings.downloads, defaultDirectory: newDir },
      categories:
        settings.storage.folderMode === "fixed" && edmBase
          ? settings.categories.map((cat) => ({
              ...cat,
              destinationDirectory: joinPath(edmBase, cat.name),
            }))
          : settings.storage.folderMode === "none" || settings.storage.folderMode === "flat"
          ? settings.categories.map((cat) => ({
              ...cat,
              destinationDirectory: newDir,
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

  // Legacy path segments that should be migrated to OS Known Folders
  const LEGACY_PATH_MIGRATIONS: Record<string, (dirs: NonNullable<typeof systemDirsRef.current>) => string> = {
    "Downloads\\Video":    (d) => ensureSingleEdmPath(d.videos),
    "Downloads\\Audio":   (d) => ensureSingleEdmPath(d.music),
    "Downloads\\Music":   (d) => ensureSingleEdmPath(d.music),
    "Downloads\\Pictures":(d) => ensureSingleEdmPath(d.pictures),
    "Downloads\\Documents":(d) => ensureSingleEdmPath(d.documents),
  };

  const AUTO_CATEGORY_PATHS = (dirs: NonNullable<typeof systemDirsRef.current>): Record<string, string> => ({
    audio:     ensureSingleEdmPath(dirs.music),
    music:     ensureSingleEdmPath(dirs.music),
    pictures:  ensureSingleEdmPath(dirs.pictures),
    video:     ensureSingleEdmPath(dirs.videos),
    programs:  joinPath(dirs.downloads, "Programs"),
    archives:  joinPath(dirs.downloads, "Archives"),
    documents: ensureSingleEdmPath(dirs.documents),
  });

  const handleFolderModeSwitch = async (mode: "auto" | "fixed" | "none" | "flat") => {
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
      const edmBase = ensureSingleEdmPath(base);
      updatedCats = settings.categories.map((cat) => ({
        ...cat,
        destinationDirectory: edmBase ? joinPath(edmBase, cat.name) : cat.destinationDirectory,
      }));
    } else if (mode === "none" || mode === "flat") {
      const flatBase = settings.downloads.defaultDirectory || dirs?.downloads || "";
      updatedCats = settings.categories.map((cat) => ({
        ...cat,
        destinationDirectory: flatBase || cat.destinationDirectory,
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
        updatedDownloads.temporaryDirectory = dirs.temp || joinPath(dirs.downloads, "temp");
        needsSave = true;
      }

      const categoryFolderMap = AUTO_CATEGORY_PATHS(dirs);

      const updatedCategories = settings.categories.map((cat) => {
        let dest = cat.destinationDirectory || "";
        const catId = cat.id.toLowerCase();

        // 1. Fix duplicate EDM/EDM occurrences in destination
        if (dest.includes("\\EDM\\EDM") || dest.includes("/EDM/EDM")) {
          dest = ensureSingleEdmPath(dest);
          needsSave = true;
        }

        // 2. Audio category in Downloads/Audio -> migrate to Music/EDM
        if ((catId === "audio" || catId === "music") && (dest.includes("Downloads\\Audio") || dest.includes("Downloads/Audio") || dest.includes("Downloads\\Music") || dest.includes("Downloads/Music"))) {
          dest = ensureSingleEdmPath(dirs.music);
          needsSave = true;
        }

        // 3. Keep category paths synced with the active folder mode
        if (settings.storage.folderMode === "fixed") {
          const edmBase = ensureSingleEdmPath(updatedDownloads.defaultDirectory || dirs.downloads);
          const expected = joinPath(edmBase, cat.name);
          if (dest !== expected) {
            dest = expected;
            needsSave = true;
          }
        } else if (settings.storage.folderMode === "auto" && categoryFolderMap[catId]) {
          if (dest !== categoryFolderMap[catId]) {
            dest = categoryFolderMap[catId];
            needsSave = true;
          }
        } else if (settings.storage.folderMode === "none" || settings.storage.folderMode === "flat") {
          const flatDir = updatedDownloads.defaultDirectory || dirs.downloads;
          if (dest !== flatDir) {
            dest = flatDir;
            needsSave = true;
          }
        } else if (!dest) {
          dest = categoryFolderMap[catId] || joinPath(dirs.downloads, cat.name);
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
    if (!wsToken) return;
    if (!navigator.clipboard || typeof navigator.clipboard.writeText !== "function") return;
    navigator.clipboard
      .writeText(wsToken)
      .then(() => {
        setCopiedToken(true);
        setTimeout(() => setCopiedToken(false), 2000);
      })
      .catch((err) => {
        console.warn("Clipboard write failed:", err);
        setCopiedToken(false);
      });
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
    setConfirmResetSection(false);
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
    if (!confirmResetSection) {
      setConfirmResetSection(true);
      return;
    }
    setConfirmResetSection(false);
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
  };

  const handleExportDiagnostics = async () => {
    setDiagBusy(true);
    setDiagStatus(null);
    try {
      const outPath = await tauriExportDiagnosticBundle();
      setDiagStatus({ type: "success", message: `Diagnostic bundle saved to ${outPath}` });
    } catch (err: any) {
      setDiagStatus({
        type: "error",
        message: err?.message || String(err) || "Failed to export diagnostic bundle.",
      });
    } finally {
      setDiagBusy(false);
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

  const isPlainObject = (v: unknown): v is Record<string, unknown> =>
    typeof v === "object" && v !== null && !Array.isArray(v);

  const handleImport = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    const reader = new FileReader();
    reader.onload = (event) => {
      try {
        const parsed: unknown = JSON.parse(String(event.target?.result ?? ""));
        if (!isPlainObject(parsed) || typeof parsed.schemaVersion !== "number" || !Number.isFinite(parsed.schemaVersion)) {
          setImportStatus({ type: "error", message: "Invalid EDM settings file: missing numeric schemaVersion." });
          return;
        }
        const sectionKeys = [
          "general",
          "downloads",
          "storage",
          "browser",
          "network",
          "queues",
          "notifications",
          "security",
          "advanced",
          "featurePacks",
        ] as const;
        for (const key of sectionKeys) {
          if (parsed[key] !== undefined && !isPlainObject(parsed[key])) {
            setImportStatus({ type: "error", message: `Invalid settings section: ${key}.` });
            return;
          }
        }
        const rawFolderMode = isPlainObject(parsed.storage) ? parsed.storage.folderMode : undefined;
        if (
          rawFolderMode !== undefined &&
          rawFolderMode !== "auto" &&
          rawFolderMode !== "fixed" &&
          rawFolderMode !== "none" &&
          rawFolderMode !== "flat"
        ) {
          setImportStatus({ type: "error", message: "Invalid storage.folderMode value in settings file." });
          return;
        }
        let validatedCategories = defaultSettings.categories;
        if (parsed.categories !== undefined) {
          if (!Array.isArray(parsed.categories)) {
            setImportStatus({ type: "error", message: "Invalid categories array in settings file." });
            return;
          }
          const seenIds = new Set<string>();
          const validList = parsed.categories.filter((c): c is typeof defaultSettings.categories[number] => {
            if (!isPlainObject(c)) return false;
            if (typeof c.id !== "string" || !c.id.trim() || typeof c.name !== "string" || !c.name.trim()) return false;
            if (!Array.isArray(c.extensions) || !c.extensions.every((ext) => typeof ext === "string")) return false;
            const normId = c.id.trim().toLowerCase();
            if (seenIds.has(normId)) return false;
            seenIds.add(normId);
            return true;
          });
          if (validList.length === 0) {
            setImportStatus({ type: "error", message: "Settings file contains no valid category entries." });
            return;
          }
          validatedCategories = validList;
        }
        const merged: EdmSettings = {
          ...defaultSettings,
          schemaVersion: parsed.schemaVersion,
          general: { ...defaultSettings.general, ...(isPlainObject(parsed.general) ? parsed.general : {}) } as EdmSettings["general"],
          downloads: { ...defaultSettings.downloads, ...(isPlainObject(parsed.downloads) ? parsed.downloads : {}) } as EdmSettings["downloads"],
          storage: { ...defaultSettings.storage, ...(isPlainObject(parsed.storage) ? parsed.storage : {}) } as EdmSettings["storage"],
          browser: { ...defaultSettings.browser, ...(isPlainObject(parsed.browser) ? parsed.browser : {}) } as EdmSettings["browser"],
          network: { ...defaultSettings.network, ...(isPlainObject(parsed.network) ? parsed.network : {}) } as EdmSettings["network"],
          queues: { ...defaultSettings.queues, ...(isPlainObject(parsed.queues) ? parsed.queues : {}) } as EdmSettings["queues"],
          notifications: { ...defaultSettings.notifications, ...(isPlainObject(parsed.notifications) ? parsed.notifications : {}) } as EdmSettings["notifications"],
          security: { ...defaultSettings.security, ...(isPlainObject(parsed.security) ? parsed.security : {}) } as EdmSettings["security"],
          advanced: { ...defaultSettings.advanced, ...(isPlainObject(parsed.advanced) ? parsed.advanced : {}) } as EdmSettings["advanced"],
          featurePacks: { ...defaultSettings.featurePacks, ...(isPlainObject(parsed.featurePacks) ? parsed.featurePacks : {}) } as EdmSettings["featurePacks"],
          categories: validatedCategories,
        };
        onUpdateSettings(merged);
        saveSettings(merged);
        setImportStatus({ type: "success", message: "Settings imported successfully." });
      } catch {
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
    const trimmedName = customCatName.trim();
    if (!trimmedName || !customCatExt.trim()) {
      setCategoryError("Enter both a category name and at least one extension.");
      return;
    }
    const id = trimmedName.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
    if (!id) {
      setCategoryError("Category name must contain letters or numbers.");
      return;
    }
    const isDuplicate = settings.categories.some(
      (c) => c.id.toLowerCase() === id || c.name.trim().toLowerCase() === trimmedName.toLowerCase()
    );
    if (isDuplicate) {
      setCategoryError(`Category "${trimmedName}" already exists.`);
      return;
    }
    const exts = Array.from(
      new Set(
        customCatExt
          .split(",")
          .map((e) => e.trim().toLowerCase().replace(/^\./, ""))
          .filter(Boolean)
      )
    );
    if (!exts.length) {
      setCategoryError("Enter at least one valid file extension.");
      return;
    }

    const newCat = {
      id,
      name: trimmedName,
      enabled: true,
      extensions: exts,
      destinationDirectory: joinPath(settings.downloads.defaultDirectory, trimmedName),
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
    setCategoryError(null);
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

          <Tooltip content={confirmResetSection ? `Click again to reset ${activeSection}` : "Reset active section to defaults"} side="bottom">
            <button
              onClick={resetCurrentSection}
              aria-label="Reset active category to factory defaults"
              className={`h-8 px-2.5 rounded-lg border text-xs font-medium inline-flex items-center gap-1.5 cursor-pointer whitespace-nowrap shrink-0 transition-colors ${
                confirmResetSection
                  ? "border-amber-500/60 bg-amber-500/15 text-amber-300"
                  : "border-[var(--border-subtle)] bg-transparent hover:bg-white/[0.05] text-[var(--text-secondary)] hover:text-amber-400"
              }`}
            >
              <RotateCcw className="w-3.5 h-3.5" />
              <span className="hidden lg:inline">
                {confirmResetSection ? `Confirm Reset (${activeSection})` : "Reset"}
              </span>
            </button>
          </Tooltip>
          {confirmResetSection && (
            <button
              onClick={() => setConfirmResetSection(false)}
              className="h-8 px-2 rounded-lg border border-[var(--border-subtle)] text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer transition-colors"
            >
              Cancel
            </button>
          )}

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
              categoryError={categoryError}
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
              diagStatus={diagStatus}
              diagBusy={diagBusy}
              handleCheckUpdate={handleCheckUpdate}
              handleInstallUpdate={handleInstallUpdate}
              handleExport={handleExport}
              handleExportDiagnostics={handleExportDiagnostics}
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

