import {
  safeDownloadCancel,
  safeDownloadErase,
  safeDownloadPause,
  safeDownloadResume,
  markUrlIntercepted,
  wasRecentlyIntercepted,
  isDomainExcluded,
  isAllowedExtensionFilter,
  extractFilenameFromUrl,
  getCookiesForUrl,
  DOWNLOAD_CONTENT_TYPES,
} from "./downloadFilters";
import { detectCurrentBrowser } from "./nmhHelpers";

export function registerDownloadInterception(deps: any, handledDownloadIds: Set<number>, tabUrlByTab: Map<number, string>) {
async function handoffPreemptedDownload(opts: {
  url: string;
  filename?: string;
  referrer?: string;
  storeId?: string;
}) {
  const { url, filename, referrer = "", storeId } = opts;
  const fallbackToBrowser = () => {
    deps.setBypassNextDownload(true);
    setTimeout(() => {
      deps.setBypassNextDownload(false);
    }, 4000);
    try {
      chrome.downloads.download({ url, filename });
    } catch {
      try {
        chrome.downloads.download({ url });
      } catch {}
    }
  };

  deps.incHandoffs();
  try {
    const cookies = await getCookiesForUrl(url, storeId);
    const req_id = crypto.randomUUID();
    const wsReady = Boolean(deps.getSocket() && deps.getSocket().readyState === WebSocket.OPEN && deps.isSocketAuthenticated());
    const bridgeReady = deps.isNmhBridgeActive() && detectCurrentBrowser() === "firefox";

    if (!wsReady && !bridgeReady) {
      const wakeRes = await deps.wakeDesktop(false);
      if (!wakeRes.ok) {
        console.warn("[EDM Extension] NMH wake failed on preempted download:", wakeRes.error);
        fallbackToBrowser();
        try {
          chrome.notifications.create("edm-wake-fail", {
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM Wake Failed — Download Handled by Browser",
            message: `${wakeRes.error || "EDM could not be woken"}. Browser download started. Click to view Diagnostics.`,
          });
        } catch {}
        return;
      }
    }

    const ack = await deps.sendWsCreateTask(
      {
        type: "create_task",
        req_id,
        url,
        cookies,
        referrer,
        user_agent: navigator.userAgent,
        filename,
      },
      5000
    );
    if (!ack || !ack.ok) {
      console.warn("[EDM Extension] App rejected preempted task; falling back to browser download.");
      fallbackToBrowser();
    }
  } catch (err) {
    console.warn("[EDM Extension] Preempted download handoff failed:", err);
    fallbackToBrowser();
  } finally {
    deps.decHandoffs();
    deps.onHandoffSettle();
  }
}

// 7. Download Interception Engine (Chromium: onDeterminingFilename, Firefox: blocking webRequest + onCreated fallback)
function handleInterceptedDownload(
  item: chrome.downloads.DownloadItem,
  safeSuggest: (options?: { filename?: string; conflictAction?: string }) => void,
  markIncremented?: () => void
): boolean {
  const url = item.finalUrl || item.url;
  // Avoid duplicate handling when Firefox blocking webRequest or an earlier event already grabbed this download
  if (handledDownloadIds.has(item.id) || (url && wasRecentlyIntercepted(url))) {
    safeSuggest();
    return false;
  }

  // In Firefox onCreated fallback, pause immediately so fewer bytes download while checks run.
  const isFallbackOnCreated = !onDeterminingFilenameApi;
  if (isFallbackOnCreated && deps.getCachedExtEnabled() && deps.getCachedInterceptionEnabled() && !deps.getBypassNextDownload()) {
    safeDownloadPause(item.id);
  }

  // Record ID synchronously before awaiting storage so concurrent events cannot double-intercept.
  handledDownloadIds.add(item.id);
  if (handledDownloadIds.size > 500) {
    const first = handledDownloadIds.values().next().value;
    if (first !== undefined) handledDownloadIds.delete(first);
  }
  if (url) markUrlIntercepted(url);

  markIncremented?.();
  deps.incHandoffs();

  (async () => {
    try {
    // 1. Check master extension toggle, interception toggle, and filters
    const store = await chrome.storage.local.get([
      "edm_extension_enabled",
      "edm_interception_enabled",
      "edm_min_size",
      "edm_excluded_domains",
      "edm_file_extensions",
    ]);
    deps.applyCachedSettings(store);
    if (!deps.getCachedExtEnabled() || !deps.getCachedInterceptionEnabled()) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // Check if this is a .torrent file to ensure BitTorrent downloads are never skipped by min-size
    const isTorrentFile =
      (item.filename && item.filename.toLowerCase().endsWith(".torrent")) ||
      (url && url.toLowerCase().split("?")[0].endsWith(".torrent")) ||
      item.mime === "application/x-bittorrent";

    // Min file size check (in KB) - bypassed for .torrent metadata
    if (!isTorrentFile && deps.getCachedMinSizeKb() > 0 && typeof item.fileSize === "number" && item.fileSize > 0) {
      if (item.fileSize < deps.getCachedMinSizeKb() * 1024) {
        if (isFallbackOnCreated) await safeDownloadResume(item.id);
        safeSuggest();
        return;
      }
    }

    // 2. Shift-click / Alt bypass
    if (deps.getBypassNextDownload()) {
      deps.setBypassNextDownload(false);
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // 3. Skip non-http(s) URLs
    if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // Excluded domains check
    if (isDomainExcluded(url, deps.getCachedExcludedDomains())) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // 4. Gather metadata: suggested filename (basename only), mime, fileSize, referrer, cookies, user_agent
    let filename: string | undefined = undefined;
    if (item.filename) {
      const base = item.filename.split(/[\\/]/).pop();
      if (base && base !== "download" && base !== "download.bin") {
        filename = base;
      }
    }
    if (!filename || !filename.includes(".")) {
      filename = extractFilenameFromUrl(url) || filename;
    }

    // Custom allowed file extensions check (if configured)
    if (!isAllowedExtensionFilter(filename, deps.getCachedAllowedExtensions())) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    const cookies = await getCookiesForUrl(url, (item as any).cookieStoreId);

    const referrer = item.referrer || "";
    const userAgent = navigator.userAgent;
    const req_id = crypto.randomUUID();

    // 4b. If desktop is offline / asleep (and not bridged via NMH), pause download and wake via NMH
    const wsReady = Boolean(deps.getSocket() && deps.getSocket().readyState === WebSocket.OPEN && deps.isSocketAuthenticated());
    const bridgeReady = deps.isNmhBridgeActive() && detectCurrentBrowser() === "firefox";
    if (!wsReady && !bridgeReady) {
      await safeDownloadPause(item.id);

      const wakeRes = await deps.wakeDesktop(false);
      if (!wakeRes.ok) {
        console.warn("[EDM Extension] NMH wake failed or timed out:", wakeRes.error);
        await safeDownloadResume(item.id);
        safeSuggest();
        try {
          chrome.notifications.create("edm-wake-fail", {
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM Wake Failed — Download Handled by Browser",
            message: `${wakeRes.error || "EDM could not be woken"}. Browser download resumed. Click to view Diagnostics.`,
            priority: 2,
          });
        } catch {}
        return;
      }
    } else if (bridgeReady) {
      await safeDownloadPause(item.id);
    }

    try {
      const ack = await deps.sendWsCreateTask(
        {
          type: "create_task",
          req_id,
          url,
          cookies,
          referrer,
          user_agent: userAgent,
          filename,
        },
        5000
      );

      if (ack && ack.ok) {
        // Cancel and erase browser download, then call suggest so browser never opens Save-As dialog
        await safeDownloadCancel(item.id);
        await safeDownloadErase({ id: item.id });
        safeSuggest();
      } else {
        console.warn("[EDM Extension] App rejected task or ack timeout. Calling suggest for normal browser download.");
        await safeDownloadResume(item.id);
        safeSuggest();
      }
    } catch (err) {
      console.warn("[EDM Extension] create_task failed, falling back to browser download:", err);
      await safeDownloadResume(item.id);
      safeSuggest();
    }
    } catch (outerErr) {
      console.warn("[EDM Extension] handleInterceptedDownload failed, resuming browser download:", outerErr);
      try {
        await safeDownloadResume(item.id);
      } catch {}
    } finally {
      safeSuggest();
    }
  })();

  // Return true to indicate asynchronous suggest() invocation
  return true;
}

const onDeterminingFilenameApi = Reflect.get(chrome.downloads, "onDeterminingFilename") as
  | {
      addListener: (
        cb: (
          item: chrome.downloads.DownloadItem,
          suggest: (options?: { filename?: string; conflictAction?: string }) => void
        ) => boolean | void
      ) => void;
    }
  | undefined;

if (onDeterminingFilenameApi && typeof onDeterminingFilenameApi.addListener === "function") {
  onDeterminingFilenameApi.addListener((item, suggest) => {
    let suggested = false;
    let didIncrement = false;
    const safeSuggest = (options?: { filename?: string; conflictAction?: string }) => {
      if (!suggested) {
        suggested = true;
        if (didIncrement) {
          deps.decHandoffs();
          deps.onHandoffSettle();
        }
        try {
          if (options && options.filename) {
            suggest(options);
          } else {
            suggest();
          }
        } catch (err) {
          console.warn("[EDM Extension] suggest invocation:", err);
        }
      }
    };
    return handleInterceptedDownload(item, safeSuggest, () => {
      didIncrement = true;
    });
  });
} else if (chrome.downloads?.onCreated) {
  // Firefox lacks downloads.onDeterminingFilename, so preempt HTTP(S) downloads via blocking
  // webRequest.onHeadersReceived before Firefox opens its download panel or writes temp bytes.
  if (chrome.webRequest?.onHeadersReceived) {
    chrome.webRequest.onHeadersReceived.addListener(
      (details) => {
        // Wait until storage settings hydrate on cold wake before synchronously cancelling requests.
        if (!deps.getSettingsHydrated() || !deps.getCachedExtEnabled() || !deps.getCachedInterceptionEnabled()) return;
        if (details.method !== "GET" || details.statusCode < 200 || details.statusCode >= 300) return;
        if (details.statusCode === 204 || details.statusCode === 205) return;
        const url = details.url;
        if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) return;
        if (wasRecentlyIntercepted(url)) return;
        if (deps.getBypassNextDownload()) {
          deps.setBypassNextDownload(false);
          return;
        }
        if (isDomainExcluded(url, deps.getCachedExcludedDomains())) return;

        let contentType = "";
        let contentDisposition = "";
        let contentLength = 0;
        let dispFilename: string | undefined;
        for (const h of details.responseHeaders || []) {
          const name = h.name.toLowerCase();
          const val = h.value || "";
          if (name === "content-type") contentType = val.split(";")[0].trim().toLowerCase();
          else if (name === "content-disposition") {
            contentDisposition = val.toLowerCase();
            const m = /filename\*?=(?:UTF-8'')?["']?([^"';\r\n]+)["']?/i.exec(val);
            if (m && m[1]) {
              try {
                dispFilename = decodeURIComponent(m[1]).trim().split(/[\\/]/).pop();
              } catch {
                dispFilename = m[1].trim().split(/[\\/]/).pop();
              }
            }
          } else if (name === "content-length") contentLength = parseInt(val, 10) || 0;
        }

        const isAttachment = /\battachment\b/.test(contentDisposition);
        const isBinaryMime = DOWNLOAD_CONTENT_TYPES.has(contentType);
        if (!isAttachment && !isBinaryMime) return;

        const filename = dispFilename || extractFilenameFromUrl(url);
        const isTorrent =
          contentType === "application/x-bittorrent" ||
          Boolean(filename && filename.toLowerCase().endsWith(".torrent")) ||
          url.toLowerCase().split("?")[0].endsWith(".torrent");

        if (!isTorrent && deps.getCachedMinSizeKb() > 0 && contentLength > 0 && contentLength < deps.getCachedMinSizeKb() * 1024) {
          return;
        }
        if (!isAllowedExtensionFilter(filename, deps.getCachedAllowedExtensions())) return;

        markUrlIntercepted(url);
        const referrer =
          (details as any).documentUrl ||
          (details as any).originUrl ||
          (details.tabId >= 0 ? tabUrlByTab.get(details.tabId) : "") ||
          "";
        handoffPreemptedDownload({
          url,
          filename,
          referrer,
          storeId: (details as any).cookieStoreId,
        });
        return { cancel: true };
      },
      { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] },
      ["blocking", "responseHeaders"]
    );
  }

  // Fallback for downloads not intercepted by response headers (e.g., POST or special triggers).
  chrome.downloads.onCreated.addListener((item) => {
    if (item.state && item.state !== "in_progress") return;
    let settled = false;
    const safeDone = () => {
      if (!settled) {
        settled = true;
        deps.decHandoffs();
        deps.onHandoffSettle();
      }
    };
    handleInterceptedDownload(item, safeDone);
  });
}

const DEFAULT_ICON_PATHS = {
  16: "icons/icon-16.png",
  32: "icons/icon-32.png",
  48: "icons/icon-48.png",
  128: "icons/icon-128.png",
};
let cachedOffIconImageData: Record<number, ImageData> | null = null;

}
