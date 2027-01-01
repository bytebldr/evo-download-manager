export function safeDownloadCancel(downloadId: number): Promise<void> {
  return new Promise((resolve) => {
    try {
      chrome.downloads.cancel(downloadId, () => {
        void chrome.runtime.lastError;
        resolve();
      });
    } catch {
      resolve();
    }
  });
}

export function safeDownloadErase(query: chrome.downloads.DownloadQuery): Promise<void> {
  return new Promise((resolve) => {
    try {
      chrome.downloads.erase(query, () => {
        void chrome.runtime.lastError;
        resolve();
      });
    } catch {
      resolve();
    }
  });
}

export function safeDownloadPause(downloadId: number): Promise<void> {
  return new Promise((resolve) => {
    try {
      chrome.downloads.pause(downloadId, () => {
        void chrome.runtime.lastError;
        resolve();
      });
    } catch {
      resolve();
    }
  });
}

export function safeDownloadResume(downloadId: number): Promise<void> {
  return new Promise((resolve) => {
    try {
      chrome.downloads.resume(downloadId, () => {
        void chrome.runtime.lastError;
        resolve();
      });
    } catch {
      resolve();
    }
  });
}


export const recentInterceptedUrls = new Map<string, number>();

export function markUrlIntercepted(url: string) {
  const now = Date.now();
  recentInterceptedUrls.set(url, now);
  if (recentInterceptedUrls.size > 200) {
    for (const [k, ts] of recentInterceptedUrls) {
      if (now - ts > 15000) recentInterceptedUrls.delete(k);
    }
  }
}

export function wasRecentlyIntercepted(url: string): boolean {
  const ts = recentInterceptedUrls.get(url);
  if (!ts) return false;
  if (Date.now() - ts > 10000) {
    recentInterceptedUrls.delete(url);
    return false;
  }
  return true;
}

export function isDomainExcluded(url: string, excludedList: string[]): boolean {
  if (!excludedList.length) return false;
  try {
    const host = new URL(url).hostname.toLowerCase();
    return excludedList.some(
      (d) => host === d || host.endsWith("." + d) || (d.startsWith("*.") && host.endsWith(d.slice(1)))
    );
  } catch {
    return false;
  }
}

export function isAllowedExtensionFilter(filename: string | undefined, allowedList: string[]): boolean {
  if (!allowedList.length || !filename) return true;
  const fileExt = filename.split(".").pop()?.toLowerCase() || "";
  return allowedList.includes(fileExt);
}

export function extractFilenameFromUrl(url: string): string | undefined {
  try {
    const u = new URL(url);
    const last = u.pathname.split("/").pop();
    if (last && last.includes(".")) return decodeURIComponent(last);
  } catch {}
  return undefined;
}

export const DOWNLOAD_CONTENT_TYPES = new Set([
  "application/octet-stream",
  "binary/octet-stream",
  "application/x-bittorrent",
  "application/x-msdownload",
  "application/x-msi",
  "application/x-ms-installer",
  "application/vnd.microsoft.portable-executable",
  "application/x-apple-diskimage",
  "application/x-iso9660-image",
  "application/zip",
  "application/x-zip-compressed",
  "application/x-rar-compressed",
  "application/vnd.rar",
  "application/x-7z-compressed",
  "application/x-tar",
  "application/gzip",
  "application/x-gzip",
  "application/x-bzip2",
  "application/x-xz",
  "application/zstd",
  "application/x-deb",
  "application/x-rpm",
  "application/x-executable",
  "application/vnd.android.package-archive",
  "application/pdf",
  "application/rtf",
  "application/epub+zip",
  "application/msword",
  "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  "application/vnd.ms-excel",
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  "application/vnd.ms-powerpoint",
  "application/vnd.openxmlformats-officedocument.presentationml.presentation",
  "application/vnd.oasis.opendocument.text",
  "application/vnd.oasis.opendocument.spreadsheet",
  "application/vnd.oasis.opendocument.presentation",
  "video/mp4",
  "video/webm",
  "video/x-matroska",
  "video/quicktime",
  "video/x-msvideo",
  "video/x-flv",
  "video/mp2t",
  "audio/mpeg",
  "audio/mp4",
  "audio/flac",
  "audio/wav",
  "audio/x-wav",
  "audio/ogg",
  "audio/opus",
  "audio/aac",
]);

export function isDownloadContentType(contentType: string): boolean {
  const ct = (contentType || "").split(";")[0].trim().toLowerCase();
  if (!ct) return false;
  return DOWNLOAD_CONTENT_TYPES.has(ct) || ct.startsWith("video/") || ct.startsWith("audio/");
}

export async function getCookiesForUrl(url: string, storeId?: string) {
  let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
  try {
    const query: { url: string; storeId?: string } = storeId ? { url, storeId } : { url };
    const rawCookies = await chrome.cookies.getAll(query);
    cookies = rawCookies.map((c) => ({
      name: c.name,
      value: c.value,
      domain: c.domain,
      path: c.path,
    }));
  } catch (e) {
    console.warn("[EDM Extension] Cookie retrieval failed:", e);
  }
  return cookies;
}
