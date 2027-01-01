import type { CategoryRule, EdmSettings } from "../types/settings";

export const APP_NAME = "EDM";
export const APP_SUBTITLE = "Evo Download Manager";
import pkg from "../../package.json";

export const APP_VERSION = pkg.version;

export const DOWNLOADS_STORAGE_KEY = "edm_downloads_v1";
export const DISMISSED_UPDATE_VERSION_KEY = "edm_dismissed_update_version";

export const DEFAULT_MAX_CONNECTIONS = 32;
export const DEFAULT_FALLBACK_SIZE_BYTES = 100_000_000;
export const BACKEND_SYNC_INTERVAL_MS = 1500;
export const TELEMETRY_TICK_INTERVAL_MS = 250;
export const UI_THROTTLE_MS = 500;
export const STALLED_THRESHOLD_MS = 10_000;
export const LOCAL_PREVIEW_GRACE_MS = 5_000;

export const SPEED_LIMIT_BYTES_MAP: Record<string, number | null> = {
  Unlimited: null,
  "50 MB/s": 50 * 1024 * 1024,
  "20 MB/s": 20 * 1024 * 1024,
  "10 MB/s": 10 * 1024 * 1024,
  "5 MB/s": 5 * 1024 * 1024,
  "2 MB/s": 2 * 1024 * 1024,
  "500 KB/s": 500 * 1024,
};

export const VALID_DOWNLOAD_CATEGORIES = [
  "Video",
  "Music",
  "Documents",
  "Compressed",
  "Programs",
  "Pictures",
  "Other",
] as const;

export type DownloadCategory = (typeof VALID_DOWNLOAD_CATEGORIES)[number];
export type DownloadState = "downloading" | "paused" | "queued" | "completed" | "failed";

export const BACKEND_STATE_MAP: Record<string, DownloadState> = {
  downloading: "downloading",
  verifying: "downloading",
  paused: "paused",
  cancelled: "paused",
  completed: "completed",
  failed: "failed",
  link_expired: "failed",
  needs_attention: "failed",
  queued: "queued",
  created: "queued",
  probing: "queued",
};

export const CATEGORY_EXTENSIONS: Record<Exclude<DownloadCategory, "Other">, readonly string[]> = {
  Programs: ["exe", "msi", "bat", "cmd", "ps1", "sh", "appx", "msix", "apk", "jar", "vbs", "reg", "bin", "com", "scr", "appimage", "run"],
  Video: ["mp4", "mkv", "webm", "avi", "mov", "flv", "wmv", "m4v", "ts", "mts", "m2ts", "vob", "ogv", "3gp", "3g2", "rm", "rmvb", "divx", "asf"],
  Music: ["mp3", "flac", "wav", "aac", "ogg", "m4a", "wma", "opus", "aiff", "alac", "mid", "midi", "ape", "ac3", "dts", "amr"],
  Compressed: ["zip", "rar", "7z", "tar", "gz", "bz2", "xz", "zst", "lz4", "iso", "dmg", "img", "vhd", "vhdx", "tgz", "tbz2", "txz", "cab", "cpio", "z", "lzma", "pkg", "deb", "rpm", "wim"],
  Documents: ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "odt", "ods", "odp", "csv", "tsv", "md", "epub", "mobi", "azw3", "djvu", "pages", "numbers", "key"],
  Pictures: ["jpg", "jpeg", "png", "gif", "webp", "avif", "svg", "bmp", "ico", "tiff", "tif", "psd", "ai", "raw", "cr2", "nef", "heic", "heif", "dng"],
};

function canonicalCategoryFromRule(rule: CategoryRule): DownloadCategory {
  const key = (rule.id || rule.name).toLowerCase();
  if (key === "video") return "Video";
  if (key === "audio" || key === "music") return "Music";
  if (key === "pictures" || key === "images") return "Pictures";
  if (key === "documents") return "Documents";
  if (key === "archives" || key === "compressed") return "Compressed";
  return "Programs";
}

export function inferCategoryFromExtension(
  ext: string,
  categories?: CategoryRule[]
): DownloadCategory {
  const normalized = ext.replace(/^\./, "").toLowerCase();
  if (normalized && categories) {
    const matchedCat = categories.find(
      (c) => c.enabled && c.extensions.some((e) => e.replace(/^\./, "").toLowerCase() === normalized)
    );
    if (matchedCat) {
      return canonicalCategoryFromRule(matchedCat);
    }
  }
  for (const [category, extensions] of Object.entries(CATEGORY_EXTENSIONS)) {
    if (extensions.includes(normalized)) {
      return category as DownloadCategory;
    }
  }
  return "Programs";
}

export function fixedEdmSubfolder(catName: string): string {
  const key = catName.toLowerCase();
  if (key === "video") return "Video";
  if (key === "music" || key === "audio") return "Audio";
  if (key === "pictures") return "Pictures";
  if (key === "documents") return "Documents";
  if (key === "compressed" || key === "archives") return "Archives";
  return "Programs";
}

export function pathSeparatorFor(base?: string): "\\" | "/" {
  if (base) {
    if (base.includes("\\") || /^[a-zA-Z]:/.test(base)) return "\\";
    if (base.includes("/")) return "/";
  }
  if (typeof navigator !== "undefined" && /win/i.test(navigator.platform || navigator.userAgent)) {
    return "\\";
  }
  return "/";
}

export function joinPath(base: string, ...segments: string[]): string {
  const sep = pathSeparatorFor(base);
  const cleanBase = base.replace(/[\\/]+$/, "");
  const cleanSegments = segments
    .map((s) => s.replace(/^[\\/]+|[\\/]+$/g, ""))
    .filter(Boolean);
  if (!cleanBase) return cleanSegments.join(sep);
  if (cleanSegments.length === 0) return cleanBase;
  return [cleanBase, ...cleanSegments].join(sep);
}

export function resolveCategoryDestination(settings: EdmSettings, catName: string): string {
  if (settings.storage.folderMode === "none" || settings.storage.folderMode === "flat") {
    return settings.downloads.defaultDirectory;
  }
  if (settings.storage.folderMode === "fixed") {
    const edmRoot = ensureSingleEdmPath(settings.downloads.defaultDirectory);
    return edmRoot ? joinPath(edmRoot, fixedEdmSubfolder(catName)) : "";
  }
  const cat = settings.categories.find(
    (c) =>
      c.enabled &&
      (c.name.toLowerCase() === catName.toLowerCase() ||
        c.id.toLowerCase() === catName.toLowerCase() ||
        (catName === "Compressed" && (c.id === "archives" || c.name === "Archives")) ||
        (catName === "Music" && (c.id === "audio" || c.name === "Audio")))
  );
  return cat?.destinationDirectory || settings.downloads.defaultDirectory;
}

export function ensureSingleEdmPath(base: string): string {
  if (!base) return "";
  const sep = pathSeparatorFor(base);
  const normalized = sep === "\\" ? base.replace(/\//g, "\\") : base.replace(/\\/g, "/");
  const stripped = normalized.replace(/[\\/]+$/, "").replace(/([\\/]EDM)+$/i, "");
  return `${stripped}${sep}EDM`;
}

export function buildCategoryFolderMap(dirs: {
  music: string;
  videos: string;
  pictures: string;
  documents: string;
  downloads: string;
}): Record<string, string> {
  return {
    audio: ensureSingleEdmPath(dirs.music),
    music: ensureSingleEdmPath(dirs.music),
    video: ensureSingleEdmPath(dirs.videos),
    pictures: ensureSingleEdmPath(dirs.pictures),
    documents: ensureSingleEdmPath(dirs.documents),
    programs: joinPath(dirs.downloads, "Programs"),
    archives: joinPath(dirs.downloads, "Archives"),
  };
}
