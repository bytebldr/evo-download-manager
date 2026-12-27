import { detectCurrentBrowser } from "./nmhHelpers";
import { cleanUrl, mediaKey, parseFbcdnEfg, scoreVideoQuality } from "./mediaHelpers";

export interface ContextMenuDeps {
  sendWsCreateTask: (payload: any, timeoutMs?: number) => Promise<any>;
  wakeDesktop: (showWindow?: boolean) => Promise<{ ok: boolean; token?: string; error?: string }>;
  isNmhBridgeActive: () => boolean;
  isWsReady: () => boolean;
  knownThumbsByKey: Map<string, string>;
  tabUrlByTab: Map<number, string>;
  detectedMediaByTab: Map<number, any[]>;
  withTabMediaLock: (tabId: number, fn: (list: any[]) => Promise<void> | void) => Promise<void>;
  scheduleFindThumb: (tabId: number, key: string) => Promise<string | null>;
  persistTabMedia: (tabId: number) => void;
}

export function registerContextMenus(deps: ContextMenuDeps) {
  const {
    knownThumbsByKey,
    tabUrlByTab,
    detectedMediaByTab,
    withTabMediaLock,
    scheduleFindThumb,
    persistTabMedia,
  } = deps;
// 9. Context Menus: "Download with EDM"
chrome.runtime.onInstalled.addListener((details) => {
  if (details.reason === "update" || details.reason === "install") {
    // Purge legacy persisted task and history keys so nothing resurrects
    chrome.storage.local.remove([
      "edm_tasks",
      "edm_history",
      "edm_tasks_cache",
      "downloads",
      "history",
    ]);
  }
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "edm_download_link",
      title: "Download with EDM",
      contexts: ["link", "video", "audio", "image"],
    });
    chrome.contextMenus.create({
      id: "edm_download_all_links",
      title: "Download all links with EDM",
      contexts: ["page", "selection"],
    });
  });
});

// ── Network-Level Media & Stream Sniffer (webRequest) ─────────────────────
if (chrome.webRequest?.onHeadersReceived) {
  chrome.webRequest.onHeadersReceived.addListener(
    (details) => {
      if (details.tabId < 0 || details.statusCode >= 400) return;
      const url = details.url;
      if (!/^https?:\/\//i.test(url)) return;

      const cleanPath = url.split("?")[0].toLowerCase();
      // Ignore individual HLS/DASH media segments to avoid flooding the Media tab
      if (/\.(ts|m4s|aac|vtt|srt)(\?|$)/i.test(cleanPath) || cleanPath.includes("videoplayback")) {
        return;
      }

      const headers = details.responseHeaders || [];
      let contentType = "";
      let contentLength = 0;
      let dispFilename = "";
      for (const h of headers) {
        const name = h.name.toLowerCase();
        const val = h.value || "";
        if (name === "content-type") contentType = val.split(";")[0].trim().toLowerCase();
        else if (name === "content-length") contentLength = parseInt(val, 10) || 0;
        else if (name === "content-disposition") {
          const m = /filename\*?=(?:UTF-8'')?["']?([^"';\r\n]+)["']?/i.exec(val);
          if (m && m[1]) {
            try {
              dispFilename = decodeURIComponent(m[1]).trim();
            } catch {
              dispFilename = m[1].trim();
            }
          }
        }
      }

      // Capture X video poster image requests directly at network layer for exact x:<id> grouping
      if (
        cleanPath.includes("pbs.twimg.com/") &&
        /(?:ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\/[\w-]+/.test(cleanPath)
      ) {
        const xKey = mediaKey(url);
        if (xKey.startsWith("x:")) {
          knownThumbsByKey.set(xKey, url);
          if (knownThumbsByKey.size > 120) {
            const firstKey = knownThumbsByKey.keys().next().value;
            if (firstKey) knownThumbsByKey.delete(firstKey);
          }
          withTabMediaLock(details.tabId, (list) => {
            const group = list.find((m) => m.key === xKey);
            if (group && !group.thumbnail) scheduleFindThumb(details.tabId, xKey);
          });
        }
        return;
      }

      const isHls =
        cleanPath.endsWith(".m3u8") ||
        contentType === "application/vnd.apple.mpegurl" ||
        contentType === "application/x-mpegurl";
      const isDash = cleanPath.endsWith(".mpd") || contentType === "application/dash+xml";
      const isMetaCdn = cleanPath.includes("fbcdn.net") || cleanPath.includes("cdninstagram.com");
      const isAudioTrack = contentType.startsWith("audio/");
      const isVideoStream =
        (contentType.startsWith("video/") && contentType !== "video/mp2t") ||
        /\.(mp4|mkv|webm|mov|m4v|flv|ogv)(\?|$)/i.test(cleanPath) ||
        /\.(mp4|mkv|webm|mov|m4v|flv|ogv|m3u8|mpd)$/i.test(dispFilename);

      if (!isHls && !isDash && !isVideoStream && !(isMetaCdn && isAudioTrack)) return;
      if (!isHls && !isDash && !isMetaCdn && contentLength > 0 && contentLength < 128 * 1024) return;
      // Ignore small (<700KB) low-quality/init chunks on Facebook & Instagram so only high-MB video tracks surface
      if (!isHls && !isDash && isMetaCdn && !isAudioTrack && contentLength > 0 && contentLength < 700 * 1024) return;

      const cleanedUrl = cleanUrl(url);
      let key = mediaKey(cleanedUrl);
      const efgMeta = isMetaCdn ? parseFbcdnEfg(new URL(cleanedUrl)) : null;
      const vencodeTag = String(efgMeta?.vencode_tag || "").toLowerCase();
      const trackKind: "audio" | "video" | "hls" | "dash" =
        isAudioTrack ||
        vencodeTag.includes("audio") ||
        vencodeTag.includes("heaac") ||
        vencodeTag.includes("mp4a") ||
        /(?:cmaf_audio|dash_audio|\/cmaf_96\.mp4)/i.test(cleanPath)
          ? "audio"
          : isHls
          ? "hls"
          : isDash
          ? "dash"
          : "video";

      const qualityInfo =
        trackKind !== "audio" ? scoreVideoQuality(cleanedUrl, vencodeTag, contentLength) : { score: 0 };

      const format = isHls
        ? "HLS (m3u8)"
        : isDash
        ? "DASH (mpd)"
        : contentType.split("/")[1]?.toUpperCase() || "VIDEO";
      const title =
        dispFilename ||
        cleanPath.split("/").pop() ||
        `Stream (${format})`;

      withTabMediaLock(details.tabId, async (list) => {
        if (isMetaCdn && !tabUrlByTab.has(details.tabId)) {
          await new Promise<void>((resolve) => {
            chrome.tabs.get(details.tabId, (tab) => {
              if (!chrome.runtime.lastError && tab?.url) tabUrlByTab.set(details.tabId, tab.url);
              resolve();
            });
          });
        }
        const cachedTabUrl = tabUrlByTab.get(details.tabId) || "";
        const isFacebookTab = /facebook\.com|fb\.com/i.test(cachedTabUrl);
        if (isMetaCdn && !key.startsWith("fb:")) {
          if (/\/(reel|reels|p|videos|watch|share\/[rv])|permalink\.php|story\.php/i.test(cachedTabUrl)) {
            key = `meta-single:${details.tabId}`;
          } else if (isFacebookTab || key.startsWith("fb-path:")) {
            // Collapse Facebook/Meta feed renditions arriving within 60s playback window into one highest-MB row
            key = `fb-feed:${details.tabId}:${Math.floor(Date.now() / 60000)}`;
          }
        }
        const existing = list.find((m) => m.key === key);

        if (existing) {
          if (!existing.urls.includes(cleanedUrl)) existing.urls.push(cleanedUrl);
          const existingTrack = existing.tracks?.find((t: any) => t.url === cleanedUrl);
          if (existingTrack) {
            if (contentLength > (existingTrack.size || 0)) existingTrack.size = contentLength;
          } else {
            existing.tracks = existing.tracks || [];
            existing.tracks.push({ url: cleanedUrl, size: contentLength || undefined, kind: trackKind });
          }
          if (trackKind !== "audio" && qualityInfo.score > (existing.qualityScore || 0)) {
            existing.qualityScore = qualityInfo.score;
            existing.size = contentLength || existing.size;
            existing.url = cleanedUrl;
            existing.title = title;
            if (qualityInfo.label) existing.quality = qualityInfo.label;
          }
          if (!existing.thumbnail) scheduleFindThumb(details.tabId, key);
        } else {
          if (trackKind === "audio") return; // Wait for video track to create the visible group
          const entry = {
            key,
            url: cleanedUrl,
            urls: [cleanedUrl],
            tracks: [{ url: cleanedUrl, size: contentLength > 0 ? contentLength : undefined, kind: trackKind }],
            title,
            quality: qualityInfo.label,
            qualityScore: qualityInfo.score,
            type: "video",
            format,
            size: contentLength > 0 ? contentLength : undefined,
            source: "webRequest",
          };
          list.unshift(entry);
          scheduleFindThumb(details.tabId, key);
        }
      }).then(() => {
        chrome.tabs.get(details.tabId, (tab) => {
          if (chrome.runtime.lastError || !tab) return;
          if (tab.url) tabUrlByTab.set(details.tabId, tab.url);
          const tabTitle = tab.title?.trim();
          const currentList = detectedMediaByTab.get(details.tabId);
          if (!currentList) return;
          const target = currentList.find((m) => m.key === key);
          if (target && tabTitle) {
            target.tabTitle = tabTitle;
            persistTabMedia(details.tabId);
          }
        });
      });
    },
    { urls: ["<all_urls>"] },
    ["responseHeaders"]
  );
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "edm_download_all_links") {
    if (!tab?.id) return;
    try {
      const links = await new Promise<any[]>((resolve) => {
        chrome.tabs.sendMessage(tab.id!, { action: "collect_page_links" }, (resp) => {
          if (chrome.runtime.lastError || !Array.isArray(resp)) {
            resolve([]);
          } else {
            resolve(resp);
          }
        });
      });
      if (links.length === 0) {
        chrome.notifications.create({
          type: "basic",
          iconUrl: "logo.png",
          title: "EDM — No Links Found",
          message: "No downloadable links were found on this page.",
        });
        return;
      }
      await chrome.storage.local.set({
        pending_batch_links: {
          links,
          referrer: tab.url || "",
          createdAt: Date.now(),
        },
      });
      if (chrome.action && typeof (chrome.action as any).openPopup === "function") {
        try {
          await (chrome.action as any).openPopup();
          return;
        } catch {
          // Fallback notification if openPopup is blocked
        }
      }
      chrome.notifications.create({
        type: "basic",
        iconUrl: "logo.png",
        title: "EDM — Links Captured",
        message: `Found ${links.length} links. Click the EDM extension icon to review and download.`,
      });
    } catch (err) {
      console.warn("[EDM Extension] collect_page_links failed:", err);
    }
    return;
  }

  const targetUrl = info.linkUrl || info.srcUrl;
  if (!targetUrl) return;

  // If EDM is asleep or disconnected (and not bridged via NMH), wake desktop first
  const wsReady = deps.isWsReady();
  const bridgeReady = deps.isNmhBridgeActive() && detectCurrentBrowser() === "firefox";
  if (!wsReady && !bridgeReady) {
    const wakeRes = await deps.wakeDesktop(false);
    if (!wakeRes.ok) {
      chrome.notifications.create({
        type: "basic",
        iconUrl: "logo.png",
        title: "EDM Offline",
        message: "Could not wake EDM Desktop to handle context menu download.",
      });
      return;
    }
  }

  const req_id = crypto.randomUUID();
  let cookies: Array<{ name: string; value: string }> = [];
  if (targetUrl.startsWith("http://") || targetUrl.startsWith("https://")) {
    try {
      const rawCookies = await chrome.cookies.getAll({ url: targetUrl });
      cookies = rawCookies.map((c) => ({ name: c.name, value: c.value }));
    } catch {}
  }

  const ack = await deps.sendWsCreateTask({
    type: "create_task",
    req_id,
    url: targetUrl,
    referrer: tab?.url,
    user_agent: navigator.userAgent,
    cookies,
  });

  if (ack && ack.ok) {
    chrome.notifications.create({
      type: "basic",
      iconUrl: "logo.png",
      title: "EDM — Task Added",
      message: `Started: ${targetUrl.split("/").pop()?.split("?")[0] || "Download"}`,
    });
  }
});

}
