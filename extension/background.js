"use strict";
(() => {
  // src/utils/token.ts
  var DUMMY_TOKEN_PREFIX = "ed0000000000";
  var LOOPBACK_TOKEN_URLS = [
    "http://127.0.0.1:14370/token",
    "http://localhost:14370/token"
  ];
  function isValidToken(token) {
    return typeof token === "string" && token.trim().length >= 32 && !token.trim().startsWith(DUMMY_TOKEN_PREFIX);
  }
  async function autoDetectToken() {
    try {
      const nmhToken = await new Promise((resolve) => {
        chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_token" }, (response) => {
          if (chrome.runtime.lastError || !response) {
            return resolve(null);
          }
          resolve(isValidToken(response.token) ? response.token.trim() : null);
        });
      });
      if (nmhToken) {
        await chrome.storage.local.set({ edm_ws_token: nmhToken });
        return nmhToken;
      }
    } catch {
    }
    for (const url of LOOPBACK_TOKEN_URLS) {
      try {
        const resp = await fetch(url, {
          method: "GET",
          cache: "no-store",
          redirect: "error"
        });
        if (resp.ok) {
          const data = await resp.json();
          if (data && isValidToken(data.token)) {
            const token = data.token.trim();
            await chrome.storage.local.set({ edm_ws_token: token });
            return token;
          }
        }
      } catch {
      }
    }
    return null;
  }

  // src/utils/url.ts
  var KNOWN_DOMAIN_ALIASES = {
    "twitter.com": "x.com",
    "twimg.com": "x.com",
    "fb.com": "facebook.com",
    "fbcdn.net": "facebook.com",
    "cdninstagram.com": "instagram.com",
    "redd.it": "reddit.com",
    "youtu.be": "youtube.com"
  };
  var MULTI_PART_PUBLIC_SUFFIXES = /* @__PURE__ */ new Set([
    "co.uk",
    "org.uk",
    "gov.uk",
    "ac.uk",
    "com.au",
    "net.au",
    "org.au",
    "co.nz",
    "co.jp",
    "ne.jp",
    "or.jp",
    "co.in",
    "net.in",
    "org.in",
    "com.br",
    "com.mx",
    "co.za",
    "com.cn",
    "com.hk",
    "com.sg",
    "com.tw"
  ]);
  function normalizeHost(hostname) {
    return hostname.toLowerCase().replace(/^\[|\]$/g, "").replace(/\.+$/, "");
  }
  function isPrivateOrLoopbackHostname(rawUrl) {
    if (typeof rawUrl !== "string" || !rawUrl.trim() || /[\x00-\x1f\x7f]/.test(rawUrl)) {
      return true;
    }
    try {
      const u = new URL(rawUrl.trim());
      if (u.protocol !== "http:" && u.protocol !== "https:") return true;
      const h = normalizeHost(u.hostname);
      if (!h) return true;
      if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h.endsWith(".internal") || h === "metadata.google.internal" || h === "metadata.goog" || h === "0:0:0:0:0:0:0:1" || h === "0:0:0:0:0:0:0:0" || /^::/.test(h) || /^f[cd][0-9a-f]{0,2}:/i.test(h) || /^fe[89ab][0-9a-f]?:/i.test(h) || /^64:ff9b:/i.test(h) || /^100::/i.test(h) || /^2001:db8:/i.test(h) || /^0\./.test(h) || /^127\./.test(h) || /^10\./.test(h) || /^172\.(1[6-9]|2\d|3[01])\./.test(h) || /^192\.168\./.test(h) || /^169\.254\./.test(h) || /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h) || /^192\.0\.0\./.test(h) || /^198\.1[89]\./.test(h) || /^(22[4-9]|23\d|24\d|25[0-5])\./.test(h)) {
        return true;
      }
      return false;
    } catch {
      return true;
    }
  }
  function isSafeRemoteMediaUrl(rawUrl) {
    return !isPrivateOrLoopbackHostname(rawUrl);
  }
  function isAllowedDownloadUrl(rawUrl, allowMagnet = true) {
    if (typeof rawUrl !== "string") return false;
    const trimmed = rawUrl.trim();
    if (!trimmed || /[\x00-\x1f\x7f]/.test(trimmed)) return false;
    try {
      const u = new URL(trimmed);
      const proto = u.protocol.toLowerCase();
      if (allowMagnet && proto === "magnet:") return true;
      return proto === "http:" || proto === "https:" || proto === "ftp:" || proto === "ftps:" || proto === "sftp:";
    } catch {
      return false;
    }
  }
  function getRegistrableSite(hostname) {
    const h = normalizeHost(hostname);
    if (!h) return "";
    if (KNOWN_DOMAIN_ALIASES[h]) return KNOWN_DOMAIN_ALIASES[h];
    const parts = h.split(".").filter(Boolean);
    if (parts.length <= 2) return h;
    const lastTwo = parts.slice(-2).join(".");
    if (KNOWN_DOMAIN_ALIASES[lastTwo]) return KNOWN_DOMAIN_ALIASES[lastTwo];
    if (MULTI_PART_PUBLIC_SUFFIXES.has(lastTwo) && parts.length >= 3) {
      return parts.slice(-3).join(".");
    }
    return lastTwo;
  }
  function isSameSiteOrKnownAlias(targetUrl, senderTabUrl) {
    if (!senderTabUrl) return false;
    try {
      const target = new URL(targetUrl);
      const tab = new URL(senderTabUrl);
      if (target.protocol !== "http:" && target.protocol !== "https:") return false;
      if (tab.protocol !== "http:" && tab.protocol !== "https:") return false;
      const tSite = getRegistrableSite(target.hostname);
      const sSite = getRegistrableSite(tab.hostname);
      return Boolean(tSite && sSite && tSite === sSite);
    } catch {
      return false;
    }
  }
  function shouldAttachCookies(targetUrl, isExtensionSender, senderTabUrl) {
    if (!isSafeRemoteMediaUrl(targetUrl)) return false;
    if (isExtensionSender) return true;
    return isSameSiteOrKnownAlias(targetUrl, senderTabUrl);
  }

  // src/background/mediaHelpers.ts
  function cleanUrl(raw) {
    try {
      const u = new URL(raw);
      u.searchParams.delete("bytestart");
      u.searchParams.delete("byteend");
      return u.href;
    } catch {
      return raw;
    }
  }
  function parseFbcdnEfg(u) {
    try {
      const rawEfg = u.searchParams.get("efg");
      if (!rawEfg) return null;
      let b64 = rawEfg.replace(/-/g, "+").replace(/_/g, "/");
      while (b64.length % 4) b64 += "=";
      return JSON.parse(atob(b64));
    } catch {
      return null;
    }
  }
  function mediaKey(raw) {
    try {
      const u = new URL(raw);
      const x = u.hostname.endsWith("twimg.com") && u.pathname.match(/(?:ext_tw_video|amplify_video|tweet_video|dm_video)[a-z0-9_]*\/([\w-]+)/i);
      if (x) return "x:" + x[1];
      if (u.hostname === "v.redd.it") {
        const rm = u.pathname.match(/^(?:\/link\/[^/]+\/asset)?\/([^/]+)/);
        if (rm && rm[1]) return "reddit:" + rm[1];
      }
      if (u.hostname.endsWith("fbcdn.net") || u.hostname.endsWith("cdninstagram.com")) {
        const meta = parseFbcdnEfg(u);
        const postId = meta?.video_id || meta?.media_id || meta?.ig_media_id || meta?.fb_video_id || u.searchParams.get("video_id");
        if (postId) return "fb:" + postId;
        if (meta && (meta.duration_s || meta.vi_usecase_id || meta.client_name === "ig")) {
          const oeRaw = u.searchParams.get("oe") || "";
          const oeDay = oeRaw ? Math.floor((parseInt(oeRaw, 16) || 0) / 86400) : 0;
          return `ig:${meta.vi_usecase_id || 0}:${meta.duration_s || 0}:${oeDay}`;
        }
        return "fb-path:" + u.pathname;
      }
      return u.origin + u.pathname;
    } catch {
      return raw.split("?")[0];
    }
  }
  function scoreVideoQuality(url, vencodeTag, size) {
    const path = url.split("?")[0];
    const isM3u8 = path.toLowerCase().endsWith(".m3u8");
    const isVariantM3u8 = /\/\d+x\d+\//.test(path);
    if (isM3u8 && !isVariantM3u8) {
      return { score: 2e12 + size, label: void 0 };
    }
    const resMatch = /\/(\d{3,4})x(\d{3,4})\//.exec(path) || /(?:CMAF_|DASH_|m2-res_|_)(\d{3,4})p?(?:\.|_|$)/i.exec(path) || /(\d{3,4})p/i.exec(vencodeTag);
    const res = resMatch ? Math.max(parseInt(resMatch[1], 10), parseInt(resMatch[2] || "0", 10)) : 0;
    const score = res * 1e11 + size;
    return { score, label: res >= 144 ? `${res}p` : void 0 };
  }
  async function toThumb(src) {
    if (src.startsWith("data:")) return src;
    if (src.startsWith("blob:")) throw new Error("blob poster unreachable from SW");
    if (isPrivateOrLoopbackHostname(src)) throw new Error("blocked poster URL");
    const res = await fetch(src, { redirect: "error" });
    if (!res.ok) throw new Error("poster " + res.status);
    const img = await createImageBitmap(await res.blob());
    const h = Math.max(48, Math.round(160 * img.height / Math.max(1, img.width)));
    const canvas = new OffscreenCanvas(160, h);
    canvas.getContext("2d").drawImage(img, 0, 0, canvas.width, canvas.height);
    const blob = await canvas.convertToBlob({ type: "image/jpeg", quality: 0.72 });
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let bin = "";
    for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
    return "data:image/jpeg;base64," + btoa(bin);
  }
  function mergeMediaGroup(target, dup) {
    for (const u of dup.urls || []) {
      if (u && !target.urls.includes(u)) target.urls.push(u);
    }
    for (const t of dup.tracks || []) {
      const existing = target.tracks?.find((x) => x.url === t.url);
      if (existing) {
        if ((t.size || 0) > (existing.size || 0)) existing.size = t.size;
      } else {
        target.tracks = target.tracks || [];
        target.tracks.push(t);
      }
    }
    if ((dup.qualityScore || 0) > (target.qualityScore || 0)) {
      target.qualityScore = dup.qualityScore;
      target.url = dup.url;
      target.size = dup.size || target.size;
      target.title = dup.title || target.title;
      if (dup.quality) target.quality = dup.quality;
    }
  }
  async function resolveGroupDownloadTarget(group) {
    const urls = Array.isArray(group?.urls) && group.urls.length ? group.urls : [group?.url].filter(Boolean);
    const hlsUrls = urls.filter((u) => /\.m3u8(\?|$)/i.test(u.split("?")[0]) || group?.format?.includes("HLS"));
    if (hlsUrls.length > 1) {
      for (const candidate of hlsUrls.slice(0, 6)) {
        if (isPrivateOrLoopbackHostname(candidate)) continue;
        try {
          const res = await fetch(candidate, { redirect: "error" });
          if (res.ok) {
            const text = await res.text();
            if (text.includes("#EXT-X-STREAM-INF")) return { url: candidate };
          }
        } catch {
        }
      }
    }
    const tracks = Array.isArray(group?.tracks) ? group.tracks : [];
    const videoTracks = tracks.filter((t) => t.kind !== "audio").sort((a, b) => scoreVideoQuality(b.url, "", b.size || 0).score - scoreVideoQuality(a.url, "", a.size || 0).score);
    const audioTracks = tracks.filter((t) => t.kind === "audio").sort((a, b) => (b.size || 0) - (a.size || 0));
    return {
      url: videoTracks[0]?.url || urls[0] || group.url,
      audioUrl: audioTracks[0]?.url
    };
  }

  // src/background/nmhHelpers.ts
  function detectCurrentBrowser() {
    const ua = navigator.userAgent;
    if (ua.includes("Edg/")) return "edge";
    if (ua.includes("Firefox/")) return "firefox";
    if (navigator.brave && typeof navigator.brave.isBrave === "function") return "brave";
    return "chrome";
  }
  function mapNmhStateToWs(state) {
    switch (state) {
      case "downloading":
      case "probing":
      case "verifying":
        return "downloading";
      case "paused":
        return "paused";
      case "completed":
        return "completed";
      case "failed":
      case "cancelled":
      case "link_expired":
      case "needs_attention":
        return "failed";
      default:
        return "queued";
    }
  }
  var ACTIVE_TASK_STATUSES = /* @__PURE__ */ new Set(["downloading", "probing", "connecting", "allocating", "queued", "finishing"]);
  function hasActiveTasks(tasks) {
    return tasks.some((t) => ACTIVE_TASK_STATUSES.has(t.status));
  }

  // src/background/iconBadge.ts
  var cachedOffIconImageData = null;
  async function getOffIconImageData() {
    if (cachedOffIconImageData) return cachedOffIconImageData;
    if (typeof OffscreenCanvas === "undefined" || typeof createImageBitmap === "undefined") {
      return null;
    }
    try {
      const out = {};
      for (const size of [16, 32, 48]) {
        const resp = await fetch(chrome.runtime.getURL(`icons/icon-${size}.png`));
        const bitmap = await createImageBitmap(await resp.blob());
        const canvas = new OffscreenCanvas(size, size);
        const ctx = canvas.getContext("2d");
        if (!ctx) return null;
        ctx.drawImage(bitmap, 0, 0, size, size);
        const r = Math.max(3, Math.round(size * 0.22));
        const ring = Math.max(1, Math.round(size * 0.06));
        const cx = size - r - Math.max(0, Math.floor(ring * 0.5));
        const cy = r + Math.max(0, Math.floor(ring * 0.5));
        ctx.beginPath();
        ctx.arc(cx, cy, r + ring, 0, Math.PI * 2);
        ctx.fillStyle = "#0F172A";
        ctx.fill();
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
        ctx.fillStyle = "#EF4444";
        ctx.fill();
        out[size] = ctx.getImageData(0, 0, size, size);
      }
      cachedOffIconImageData = out;
      return out;
    } catch {
      return null;
    }
  }
  var DEFAULT_ICON_PATHS = { 16: "logo.png", 32: "logo.png", 48: "logo.png", 128: "logo.png" };
  function syncExtensionPowerBadge(enabled, onEnabled, isStillEnabled) {
    try {
      if (enabled) {
        chrome.action.setIcon({ path: DEFAULT_ICON_PATHS });
        onEnabled?.();
        return;
      }
      chrome.action.setBadgeText({ text: "" });
      getOffIconImageData().then((imageData) => {
        if (isStillEnabled?.()) return;
        if (imageData) {
          chrome.action.setIcon({ imageData });
        }
      });
    } catch {
    }
  }

  // src/background/contextMenus.ts
  function registerContextMenus(deps) {
    const {
      knownThumbsByKey: knownThumbsByKey2,
      tabUrlByTab: tabUrlByTab2,
      detectedMediaByTab: detectedMediaByTab2,
      withTabMediaLock: withTabMediaLock2,
      scheduleFindThumb: scheduleFindThumb2,
      persistTabMedia: persistTabMedia2
    } = deps;
    chrome.runtime.onInstalled.addListener((details) => {
      if (details.reason === "update" || details.reason === "install") {
        chrome.storage.local.remove([
          "edm_tasks",
          "edm_history",
          "edm_tasks_cache",
          "downloads",
          "history"
        ]);
      }
      chrome.contextMenus.removeAll(() => {
        chrome.contextMenus.create({
          id: "edm_download_link",
          title: "Download with EDM",
          contexts: ["link", "video", "audio", "image"]
        });
        chrome.contextMenus.create({
          id: "edm_download_all_links",
          title: "Download all links with EDM",
          contexts: ["page", "selection"]
        });
      });
    });
    if (chrome.webRequest?.onHeadersReceived) {
      chrome.webRequest.onHeadersReceived.addListener(
        (details) => {
          if (details.tabId < 0 || details.statusCode >= 400) return;
          const url = details.url;
          if (!/^https?:\/\//i.test(url)) return;
          const cleanPath = url.split("?")[0].toLowerCase();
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
          if (cleanPath.includes("pbs.twimg.com/") && /(?:ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\/[\w-]+/.test(cleanPath)) {
            const xKey = mediaKey(url);
            if (xKey.startsWith("x:")) {
              knownThumbsByKey2.set(xKey, url);
              if (knownThumbsByKey2.size > 120) {
                const firstKey = knownThumbsByKey2.keys().next().value;
                if (firstKey) knownThumbsByKey2.delete(firstKey);
              }
              withTabMediaLock2(details.tabId, (list) => {
                const group = list.find((m) => m.key === xKey);
                if (group && !group.thumbnail) scheduleFindThumb2(details.tabId, xKey);
              });
            }
            return;
          }
          const isHls = cleanPath.endsWith(".m3u8") || contentType === "application/vnd.apple.mpegurl" || contentType === "application/x-mpegurl";
          const isDash = cleanPath.endsWith(".mpd") || contentType === "application/dash+xml";
          const isMetaCdn = cleanPath.includes("fbcdn.net") || cleanPath.includes("cdninstagram.com");
          const isAudioTrack = contentType.startsWith("audio/");
          const isVideoStream = contentType.startsWith("video/") && contentType !== "video/mp2t" || /\.(mp4|mkv|webm|mov|m4v|flv|ogv)(\?|$)/i.test(cleanPath) || /\.(mp4|mkv|webm|mov|m4v|flv|ogv|m3u8|mpd)$/i.test(dispFilename);
          if (!isHls && !isDash && !isVideoStream && !(isMetaCdn && isAudioTrack)) return;
          if (!isHls && !isDash && !isMetaCdn && contentLength > 0 && contentLength < 128 * 1024) return;
          if (!isHls && !isDash && isMetaCdn && !isAudioTrack && contentLength > 0 && contentLength < 700 * 1024) return;
          const cleanedUrl = cleanUrl(url);
          let key = mediaKey(cleanedUrl);
          const efgMeta = isMetaCdn ? parseFbcdnEfg(new URL(cleanedUrl)) : null;
          const vencodeTag = String(efgMeta?.vencode_tag || "").toLowerCase();
          const trackKind = isAudioTrack || vencodeTag.includes("audio") || vencodeTag.includes("heaac") || vencodeTag.includes("mp4a") || /(?:cmaf_audio|dash_audio|\/cmaf_96\.mp4)/i.test(cleanPath) ? "audio" : isHls ? "hls" : isDash ? "dash" : "video";
          const qualityInfo = trackKind !== "audio" ? scoreVideoQuality(cleanedUrl, vencodeTag, contentLength) : { score: 0 };
          const format = isHls ? "HLS (m3u8)" : isDash ? "DASH (mpd)" : contentType.split("/")[1]?.toUpperCase() || "VIDEO";
          const title = dispFilename || cleanPath.split("/").pop() || `Stream (${format})`;
          withTabMediaLock2(details.tabId, async (list) => {
            if (isMetaCdn && !tabUrlByTab2.has(details.tabId)) {
              await new Promise((resolve) => {
                chrome.tabs.get(details.tabId, (tab) => {
                  if (!chrome.runtime.lastError && tab?.url) tabUrlByTab2.set(details.tabId, tab.url);
                  resolve();
                });
              });
            }
            const cachedTabUrl = tabUrlByTab2.get(details.tabId) || "";
            const isFacebookTab = /facebook\.com|fb\.com/i.test(cachedTabUrl);
            if (isMetaCdn && !key.startsWith("fb:")) {
              if (/\/(reel|reels|p|videos|watch|share\/[rv])|permalink\.php|story\.php/i.test(cachedTabUrl)) {
                key = `meta-single:${details.tabId}`;
              } else if (isFacebookTab || key.startsWith("fb-path:")) {
                key = `fb-feed:${details.tabId}:${Math.floor(Date.now() / 6e4)}`;
              }
            }
            const existing = list.find((m) => m.key === key);
            if (existing) {
              if (!existing.urls.includes(cleanedUrl)) existing.urls.push(cleanedUrl);
              const existingTrack = existing.tracks?.find((t) => t.url === cleanedUrl);
              if (existingTrack) {
                if (contentLength > (existingTrack.size || 0)) existingTrack.size = contentLength;
              } else {
                existing.tracks = existing.tracks || [];
                existing.tracks.push({ url: cleanedUrl, size: contentLength || void 0, kind: trackKind });
              }
              if (trackKind !== "audio" && qualityInfo.score > (existing.qualityScore || 0)) {
                existing.qualityScore = qualityInfo.score;
                existing.size = contentLength || existing.size;
                existing.url = cleanedUrl;
                existing.title = title;
                if (qualityInfo.label) existing.quality = qualityInfo.label;
              }
              if (!existing.thumbnail) scheduleFindThumb2(details.tabId, key);
            } else {
              if (trackKind === "audio") return;
              const entry = {
                key,
                url: cleanedUrl,
                urls: [cleanedUrl],
                tracks: [{ url: cleanedUrl, size: contentLength > 0 ? contentLength : void 0, kind: trackKind }],
                title,
                quality: qualityInfo.label,
                qualityScore: qualityInfo.score,
                type: "video",
                format,
                size: contentLength > 0 ? contentLength : void 0,
                source: "webRequest"
              };
              list.unshift(entry);
              scheduleFindThumb2(details.tabId, key);
            }
          }).then(() => {
            chrome.tabs.get(details.tabId, (tab) => {
              if (chrome.runtime.lastError || !tab) return;
              if (tab.url) tabUrlByTab2.set(details.tabId, tab.url);
              const tabTitle = tab.title?.trim();
              const currentList = detectedMediaByTab2.get(details.tabId);
              if (!currentList) return;
              const target = currentList.find((m) => m.key === key);
              if (target && tabTitle) {
                target.tabTitle = tabTitle;
                persistTabMedia2(details.tabId);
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
          const links = await new Promise((resolve) => {
            chrome.tabs.sendMessage(tab.id, { action: "collect_page_links" }, (resp) => {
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
              title: "EDM \u2014 No Links Found",
              message: "No downloadable links were found on this page."
            });
            return;
          }
          await chrome.storage.local.set({
            pending_batch_links: {
              links,
              referrer: tab.url || "",
              createdAt: Date.now()
            }
          });
          if (chrome.action && typeof chrome.action.openPopup === "function") {
            try {
              await chrome.action.openPopup();
              return;
            } catch {
            }
          }
          chrome.notifications.create({
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM \u2014 Links Captured",
            message: `Found ${links.length} links. Click the EDM extension icon to review and download.`
          });
        } catch (err) {
          console.warn("[EDM Extension] collect_page_links failed:", err);
        }
        return;
      }
      const targetUrl = info.linkUrl || info.srcUrl;
      if (!targetUrl) return;
      const wsReady = deps.isWsReady();
      const bridgeReady = deps.isNmhBridgeActive() && detectCurrentBrowser() === "firefox";
      if (!wsReady && !bridgeReady) {
        const wakeRes = await deps.wakeDesktop(false);
        if (!wakeRes.ok) {
          chrome.notifications.create({
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM Offline",
            message: "Could not wake EDM Desktop to handle context menu download."
          });
          return;
        }
      }
      const req_id = crypto.randomUUID();
      let cookies = [];
      if (targetUrl.startsWith("http://") || targetUrl.startsWith("https://")) {
        try {
          const rawCookies = await chrome.cookies.getAll({ url: targetUrl });
          cookies = rawCookies.map((c) => ({ name: c.name, value: c.value }));
        } catch {
        }
      }
      const ack = await deps.sendWsCreateTask({
        type: "create_task",
        req_id,
        url: targetUrl,
        referrer: tab?.url,
        user_agent: navigator.userAgent,
        cookies
      });
      if (ack && ack.ok) {
        chrome.notifications.create({
          type: "basic",
          iconUrl: "logo.png",
          title: "EDM \u2014 Task Added",
          message: `Started: ${targetUrl.split("/").pop()?.split("?")[0] || "Download"}`
        });
      }
    });
  }

  // src/background/downloadFilters.ts
  function safeDownloadCancel(downloadId) {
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
  function safeDownloadErase(query) {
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
  function safeDownloadPause(downloadId) {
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
  function safeDownloadResume(downloadId) {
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
  var recentInterceptedUrls = /* @__PURE__ */ new Map();
  function markUrlIntercepted(url) {
    const now = Date.now();
    recentInterceptedUrls.set(url, now);
    if (recentInterceptedUrls.size > 200) {
      for (const [k, ts] of recentInterceptedUrls) {
        if (now - ts > 15e3) recentInterceptedUrls.delete(k);
      }
    }
  }
  function wasRecentlyIntercepted(url) {
    const ts = recentInterceptedUrls.get(url);
    if (!ts) return false;
    if (Date.now() - ts > 1e4) {
      recentInterceptedUrls.delete(url);
      return false;
    }
    return true;
  }
  function isDomainExcluded(url, excludedList) {
    if (!excludedList.length) return false;
    try {
      const host = new URL(url).hostname.toLowerCase();
      return excludedList.some(
        (d) => host === d || host.endsWith("." + d) || d.startsWith("*.") && host.endsWith(d.slice(1))
      );
    } catch {
      return false;
    }
  }
  function isAllowedExtensionFilter(filename, allowedList) {
    if (!allowedList.length || !filename) return true;
    const fileExt = filename.split(".").pop()?.toLowerCase() || "";
    return allowedList.includes(fileExt);
  }
  function extractFilenameFromUrl(url) {
    try {
      const u = new URL(url);
      const last = u.pathname.split("/").pop();
      if (last && last.includes(".")) return decodeURIComponent(last);
    } catch {
    }
    return void 0;
  }
  var DOWNLOAD_CONTENT_TYPES = /* @__PURE__ */ new Set([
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
    "audio/aac"
  ]);
  function isDownloadContentType(contentType) {
    const ct = (contentType || "").split(";")[0].trim().toLowerCase();
    if (!ct) return false;
    return DOWNLOAD_CONTENT_TYPES.has(ct) || ct.startsWith("video/") || ct.startsWith("audio/");
  }
  async function getCookiesForUrl(url, storeId) {
    let cookies = [];
    try {
      const query = storeId ? { url, storeId } : { url };
      const rawCookies = await chrome.cookies.getAll(query);
      cookies = rawCookies.map((c) => ({
        name: c.name,
        value: c.value,
        domain: c.domain,
        path: c.path
      }));
    } catch (e) {
      console.warn("[EDM Extension] Cookie retrieval failed:", e);
    }
    return cookies;
  }

  // src/background/downloadInterception.ts
  function registerDownloadInterception(deps, handledDownloadIds2, tabUrlByTab2) {
    async function handoffPreemptedDownload(opts) {
      const { url, filename, referrer = "", storeId } = opts;
      const fallbackToBrowser = () => {
        deps.markBypassUrl(url);
        try {
          chrome.downloads.download({ url, filename });
        } catch {
          try {
            chrome.downloads.download({ url });
          } catch {
          }
        }
      };
      deps.incHandoffs();
      try {
        const cookies = /^https?:\/\//i.test(url) ? await getCookiesForUrl(url, storeId) : [];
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
                title: "EDM Wake Failed \u2014 Download Handled by Browser",
                message: `${wakeRes.error || "EDM could not be woken"}. Browser download started. Click to view Diagnostics.`
              });
            } catch {
            }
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
            filename
          },
          5e3
        );
        if (!ack || !ack.ok) {
          if (ack?.timedOut) {
            console.warn("[EDM Extension] Preempted download ack timed out; skipping duplicate browser fallback.");
            try {
              chrome.notifications.create("edm-handoff-timeout", {
                type: "basic",
                iconUrl: "logo.png",
                title: "EDM Confirmation Timed Out",
                message: `Check EDM for ${filename || "your download"} before retrying in the browser.`
              });
            } catch {
            }
            return;
          }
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
    function handleInterceptedDownload(item, safeSuggest, markIncremented) {
      const url = item.finalUrl || item.url;
      if (handledDownloadIds2.has(item.id) || url && wasRecentlyIntercepted(url)) {
        safeSuggest();
        return false;
      }
      const isFallbackOnCreated = !onDeterminingFilenameApi;
      if (isFallbackOnCreated && deps.getCachedExtEnabled() && deps.getCachedInterceptionEnabled() && !deps.getBypassNextDownload()) {
        safeDownloadPause(item.id);
      }
      handledDownloadIds2.add(item.id);
      if (handledDownloadIds2.size > 500) {
        const first = handledDownloadIds2.values().next().value;
        if (first !== void 0) handledDownloadIds2.delete(first);
      }
      if (url) markUrlIntercepted(url);
      deps.persistVolatileState?.();
      markIncremented?.();
      deps.incHandoffs();
      (async () => {
        try {
          const store = await chrome.storage.local.get([
            "edm_extension_enabled",
            "edm_interception_enabled",
            "edm_min_size",
            "edm_excluded_domains",
            "edm_file_extensions"
          ]);
          deps.applyCachedSettings(store);
          if (!deps.getCachedExtEnabled() || !deps.getCachedInterceptionEnabled()) {
            if (isFallbackOnCreated) await safeDownloadResume(item.id);
            safeSuggest();
            return;
          }
          const isTorrentFile = item.filename && item.filename.toLowerCase().endsWith(".torrent") || url && url.toLowerCase().split("?")[0].endsWith(".torrent") || item.mime === "application/x-bittorrent";
          if (!isTorrentFile && deps.getCachedMinSizeKb() > 0 && typeof item.fileSize === "number" && item.fileSize > 0) {
            if (item.fileSize < deps.getCachedMinSizeKb() * 1024) {
              if (isFallbackOnCreated) await safeDownloadResume(item.id);
              safeSuggest();
              return;
            }
          }
          if (deps.consumeBypass(url) || item.url && item.url !== url && deps.consumeBypass(item.url)) {
            if (isFallbackOnCreated) await safeDownloadResume(item.id);
            safeSuggest();
            return;
          }
          if (!url || !isAllowedDownloadUrl(url, false)) {
            if (isFallbackOnCreated) await safeDownloadResume(item.id);
            safeSuggest();
            return;
          }
          if (isDomainExcluded(url, deps.getCachedExcludedDomains())) {
            if (isFallbackOnCreated) await safeDownloadResume(item.id);
            safeSuggest();
            return;
          }
          let filename = void 0;
          if (item.filename) {
            const base = item.filename.split(/[\\/]/).pop();
            if (base && base !== "download" && base !== "download.bin") {
              filename = base;
            }
          }
          if (!filename || !filename.includes(".")) {
            filename = extractFilenameFromUrl(url) || filename;
          }
          if (!isAllowedExtensionFilter(filename, deps.getCachedAllowedExtensions())) {
            if (isFallbackOnCreated) await safeDownloadResume(item.id);
            safeSuggest();
            return;
          }
          const cookies = /^https?:\/\//i.test(url) ? await getCookiesForUrl(url, item.cookieStoreId) : [];
          const referrer = item.referrer || "";
          const userAgent = navigator.userAgent;
          const req_id = crypto.randomUUID();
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
                  title: "EDM Wake Failed \u2014 Download Handled by Browser",
                  message: `${wakeRes.error || "EDM could not be woken"}. Browser download resumed. Click to view Diagnostics.`,
                  priority: 2
                });
              } catch {
              }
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
                filename
              },
              5e3
            );
            if (ack && ack.ok) {
              await safeDownloadCancel(item.id);
              await safeDownloadErase({ id: item.id });
              safeSuggest();
            } else if (ack?.timedOut) {
              console.warn("[EDM Extension] create_task ack timed out; leaving browser download paused.");
              await safeDownloadPause(item.id);
              try {
                chrome.notifications.create("edm-handoff-timeout", {
                  type: "basic",
                  iconUrl: "logo.png",
                  title: "EDM Confirmation Timed Out",
                  message: `Check EDM for ${filename || "your download"} before resuming in the browser.`
                });
              } catch {
              }
              safeSuggest();
            } else {
              console.warn("[EDM Extension] App rejected task. Calling suggest for normal browser download.");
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
          } catch {
          }
        } finally {
          safeSuggest();
        }
      })();
      return true;
    }
    const onDeterminingFilenameApi = Reflect.get(chrome.downloads, "onDeterminingFilename");
    if (onDeterminingFilenameApi && typeof onDeterminingFilenameApi.addListener === "function") {
      onDeterminingFilenameApi.addListener((item, suggest) => {
        let suggested = false;
        let didIncrement = false;
        const safeSuggest = (options) => {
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
      if (chrome.webRequest?.onHeadersReceived) {
        const parseDownloadHeaders = (details) => {
          let contentType = "";
          let contentDisposition = "";
          let contentLength = 0;
          let dispFilename;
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
          return {
            contentType,
            contentLength,
            dispFilename,
            isAttachment: /\battachment\b/.test(contentDisposition),
            isBinaryMime: isDownloadContentType(contentType)
          };
        };
        const evaluateAndPreempt = (details, parsed) => {
          if (!deps.getCachedExtEnabled() || !deps.getCachedInterceptionEnabled()) return void 0;
          const url = details.url;
          if (wasRecentlyIntercepted(url)) return void 0;
          if (deps.consumeBypass(url)) return void 0;
          if (isDomainExcluded(url, deps.getCachedExcludedDomains())) return void 0;
          const filename = parsed.dispFilename || extractFilenameFromUrl(url);
          const isTorrent = parsed.contentType === "application/x-bittorrent" || Boolean(filename && filename.toLowerCase().endsWith(".torrent")) || url.toLowerCase().split("?")[0].endsWith(".torrent");
          if (!isTorrent && deps.getCachedMinSizeKb() > 0 && parsed.contentLength > 0 && parsed.contentLength < deps.getCachedMinSizeKb() * 1024) {
            return void 0;
          }
          if (!isAllowedExtensionFilter(filename, deps.getCachedAllowedExtensions())) return void 0;
          markUrlIntercepted(url);
          const referrer = details.documentUrl || details.originUrl || (details.tabId >= 0 ? tabUrlByTab2.get(details.tabId) : "") || "";
          handoffPreemptedDownload({
            url,
            filename,
            referrer,
            storeId: details.cookieStoreId
          });
          return { cancel: true };
        };
        chrome.webRequest.onHeadersReceived.addListener(
          (details) => {
            if (details.method !== "GET" || details.statusCode < 200 || details.statusCode >= 300) return;
            if (details.statusCode === 204 || details.statusCode === 205) return;
            const url = details.url;
            if (!url || !url.startsWith("http://") && !url.startsWith("https://")) return;
            if (wasRecentlyIntercepted(url)) return;
            const parsed = parseDownloadHeaders(details);
            if (!parsed.isAttachment && !parsed.isBinaryMime) return;
            if (!deps.getSettingsHydrated()) {
              const waitFn = typeof deps.waitForSettingsHydrated === "function" ? deps.waitForSettingsHydrated() : Promise.resolve();
              return Promise.race([
                waitFn,
                new Promise((resolve) => setTimeout(resolve, 1500))
              ]).then(() => {
                if (!deps.getSettingsHydrated()) return void 0;
                return evaluateAndPreempt(details, parsed);
              }).catch(() => void 0);
            }
            return evaluateAndPreempt(details, parsed);
          },
          { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] },
          ["blocking", "responseHeaders"]
        );
      }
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
  }

  // src/utils/version.ts
  function parseSemver(v) {
    if (!v || typeof v !== "string") return null;
    const clean = v.trim().replace(/^[vV]/, "");
    const core = clean.split(/[-+]/)[0].trim();
    const parts = core.split(".");
    if (parts.length < 3) return null;
    const major = parseInt(parts[0], 10);
    const minor = parseInt(parts[1], 10);
    const patch = parseInt(parts[2], 10);
    if (Number.isNaN(major) || Number.isNaN(minor) || Number.isNaN(patch)) {
      return null;
    }
    return { major, minor, patch };
  }
  function compareVersions(a, b) {
    const va = parseSemver(a);
    const vb = parseSemver(b);
    if (va && vb) {
      if (va.major !== vb.major) return va.major > vb.major ? 1 : -1;
      if (va.minor !== vb.minor) return va.minor > vb.minor ? 1 : -1;
      if (va.patch !== vb.patch) return va.patch > vb.patch ? 1 : -1;
      return 0;
    }
    const sa = (a || "").trim().replace(/^[vV]/, "");
    const sb = (b || "").trim().replace(/^[vV]/, "");
    if (sa === sb) return 0;
    return sa > sb ? 1 : -1;
  }

  // src/background/runtimeMessages.ts
  var PRIVILEGED_ACTIONS = /* @__PURE__ */ new Set([
    "wake_desktop",
    "update_token",
    "test_token",
    "auto_detect_token",
    "refresh_task",
    "get_detected_media",
    "capture_tab_preview",
    "probe_media",
    "check_update",
    "reload_extension"
  ]);
  function registerRuntimeMessages(deps, detectedMediaByTab2, tabUrlByTab2, tabMediaLocks2) {
    chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      const isExtensionSender = !_sender?.tab && _sender?.id === chrome.runtime.id;
      const isSameExtensionSender = _sender?.id === chrome.runtime.id;
      if (PRIVILEGED_ACTIONS.has(msg?.action) && !isExtensionSender) {
        sendResponse({ ok: false, error: "Unauthorized sender" });
        return true;
      }
      if (msg?.type === "edm-download" && typeof msg.pageUrl === "string") {
        if (!isSameExtensionSender) {
          sendResponse({ ok: false, error: "Unauthorized sender" });
          return true;
        }
        const rawUrl = msg.pageUrl.trim();
        if (!/^https?:\/\//i.test(rawUrl) || !isAllowedDownloadUrl(rawUrl, false)) {
          sendResponse({ ok: false, error: "Invalid URL" });
          return true;
        }
        const req_id = crypto.randomUUID();
        (async () => {
          const storeId = _sender?.tab?.cookieStoreId;
          const cookies = shouldAttachCookies(rawUrl, isExtensionSender, _sender?.tab?.url) ? await getCookiesForUrl(rawUrl, storeId) : [];
          const res = await deps.sendWsCreateTask({
            type: "create_task",
            req_id,
            url: rawUrl,
            referrer: isExtensionSender ? rawUrl : _sender?.tab?.url || rawUrl,
            user_agent: navigator.userAgent,
            cookies
          });
          sendResponse(res);
        })();
        return true;
      }
      if (msg.action === "wake_desktop") {
        deps.wakeDesktop(!!msg.show_window).then((res) => {
          sendResponse(res);
        });
        return true;
      }
      if (msg.action === "bypass_next") {
        if (!isSameExtensionSender) {
          sendResponse({ ok: false, error: "Unauthorized sender" });
          return true;
        }
        if (typeof msg.url === "string" && isAllowedDownloadUrl(msg.url, true)) {
          deps.markBypassUrl(msg.url.trim());
          sendResponse({ ok: true });
          return true;
        }
        if (!isExtensionSender) {
          sendResponse({ ok: false, error: "URL-scoped bypass required" });
          return true;
        }
        deps.setBypassNextDownload(true);
        setTimeout(() => {
          deps.setBypassNextDownload(false);
        }, 4e3);
        sendResponse({ ok: true });
        return true;
      }
      if (msg.action === "get_status") {
        sendResponse({
          connectionStatus: deps.getConnectionStatus(),
          tasksCount: deps.getLatestTasks().length,
          activeTasks: deps.getLatestTasks().filter((t) => t.status === "downloading").length,
          theme: deps.getCurrentTheme(),
          palette: deps.getCurrentPalette(),
          fontFamily: deps.getCurrentFontFamily()
        });
        return true;
      }
      if (msg.action === "update_token") {
        if (typeof msg.token === "string" && isValidToken(msg.token)) {
          chrome.storage.local.set({ edm_ws_token: msg.token }).then(() => {
            deps.connectWebSocket(true, msg.token);
            sendResponse({ ok: true });
          });
          return true;
        }
      }
      if (msg.action === "test_token") {
        let testToken = msg.token && typeof msg.token === "string" ? msg.token.trim() : "";
        const start = Date.now();
        let testWs = null;
        let finished = false;
        (async () => {
          if (!isValidToken(testToken)) {
            testToken = await deps.getToken();
          }
          if (deps.getConnectionStatus() === "asleep" || deps.getConnectionStatus() === "disconnected" || !deps.getSocket() && !deps.isNmhBridgeActive() || deps.getSocket() && deps.getSocket().readyState !== WebSocket.OPEN && !deps.isNmhBridgeActive()) {
            try {
              const wakeRes = await deps.wakeDesktop(false);
              if (wakeRes) {
                if (!wakeRes.ok) {
                  sendResponse({ ok: false, error: wakeRes.error || "Failed to wake EDM Desktop" });
                  return;
                }
                if (wakeRes.token) {
                  testToken = wakeRes.token;
                }
              }
            } catch (err) {
              sendResponse({ ok: false, error: err?.message || "Failed to wake EDM Desktop" });
              return;
            }
          }
          if (detectCurrentBrowser() === "firefox" && deps.isNmhBridgeActive() && (!deps.getSocket() || deps.getSocket().readyState !== WebSocket.OPEN)) {
            const resp = await deps.sendNmhRequest({ type: "get_status" });
            if (resp && resp.type === "status" && resp.running) {
              sendResponse({ ok: true, latency: Date.now() - start });
              return;
            }
          }
          const timer = setTimeout(() => {
            if (!finished) {
              finished = true;
              if (testWs) testWs.close();
              sendResponse({ ok: false, error: "Connection timed out after 3 seconds" });
            }
          }, 3500);
          try {
            testWs = new WebSocket(deps.getWsUrl());
            testWs.onopen = () => {
              testWs?.send(
                JSON.stringify({
                  type: "hello",
                  token: testToken,
                  browser: detectCurrentBrowser(),
                  version: chrome.runtime.getManifest().version,
                  extension_id: chrome.runtime.id
                })
              );
            };
            testWs.onmessage = (event) => {
              if (!finished) {
                try {
                  const data = JSON.parse(event.data);
                  if (data.type === "ready") {
                    finished = true;
                    clearTimeout(timer);
                    const latency = Date.now() - start;
                    testWs?.close();
                    if (testToken && testToken.length >= 32) {
                      chrome.storage.local.set({ edm_ws_token: testToken });
                    }
                    sendResponse({ ok: true, latency });
                  }
                } catch {
                }
              }
            };
            testWs.onerror = () => {
              if (!finished) {
                finished = true;
                clearTimeout(timer);
                sendResponse({ ok: false, error: "WebSocket connection error to 127.0.0.1:14370" });
              }
            };
            testWs.onclose = () => {
              if (!finished) {
                finished = true;
                clearTimeout(timer);
                sendResponse({ ok: false, error: "Connection closed (Invalid token or origin)" });
              }
            };
          } catch (e) {
            if (!finished) {
              finished = true;
              clearTimeout(timer);
              sendResponse({ ok: false, error: e?.message || "Failed to initiate WebSocket test" });
            }
          }
        })();
        return true;
      }
      if (msg.action === "auto_detect_token") {
        deps.autoDetectAndSetToken().then((token) => {
          if (token) {
            deps.connectWebSocket(true, token);
            sendResponse({ ok: true, token });
          } else {
            sendResponse({
              ok: false,
              error: "Could not auto-detect token from EDM Desktop. Please ensure EDM Desktop application is running."
            });
          }
        });
        return true;
      }
      if (msg.action === "refresh_task") {
        const newUrl = typeof msg.new_url === "string" ? msg.new_url.trim() : "";
        if (!/^https?:\/\//i.test(newUrl)) {
          sendResponse({ ok: false, error: "Invalid or unsupported refresh URL scheme" });
          return true;
        }
        deps.sendWsRefreshTask(msg.task_id, newUrl).then((res) => {
          sendResponse(res);
        });
        return true;
      }
      if (msg.action === "create_task") {
        if (!isSameExtensionSender) {
          sendResponse({ ok: false, error: "Unauthorized sender" });
          return true;
        }
        const rawUrl = typeof msg.url === "string" ? msg.url.trim() : "";
        if (!isAllowedDownloadUrl(rawUrl, true)) {
          sendResponse({ ok: false, error: "Invalid or unsupported URL scheme" });
          return true;
        }
        const req_id = crypto.randomUUID();
        (async () => {
          let targetUrl = rawUrl;
          if (isExtensionSender && typeof msg.media_key === "string" && typeof msg.tabId === "number") {
            const list = await deps.loadTabMedia(msg.tabId);
            const group = list.find((g) => g.key === msg.media_key);
            if (group) {
              const resolved = await resolveGroupDownloadTarget(group);
              if (resolved.url && isAllowedDownloadUrl(resolved.url, true)) {
                targetUrl = resolved.url;
              }
            }
          }
          const storeId = _sender?.tab?.cookieStoreId;
          const cookies = shouldAttachCookies(targetUrl, isExtensionSender, _sender?.tab?.url) ? await getCookiesForUrl(targetUrl, storeId) : [];
          const res = await deps.sendWsCreateTask({
            type: "create_task",
            req_id,
            url: targetUrl,
            filename: isExtensionSender ? msg.filename : typeof msg.filename === "string" ? msg.filename.slice(0, 255) : void 0,
            referrer: isExtensionSender ? msg.referrer : _sender?.tab?.url || "",
            user_agent: navigator.userAgent,
            cookies
          });
          sendResponse(res);
        })();
        return true;
      }
      if (msg.action === "media_detected") {
        if (!isSameExtensionSender) {
          sendResponse({ ok: false, error: "Unauthorized sender" });
          return true;
        }
        const tabId = _sender.tab?.id;
        if (tabId && Array.isArray(msg.media)) {
          const validMedia = msg.media.slice(0, 50).filter(
            (m) => m && typeof m.url === "string" && /^https?:\/\//i.test(m.url)
          );
          deps.withTabMediaLock(tabId, (list) => {
            for (const m of validMedia) {
              if (!m?.url) continue;
              const cleaned = cleanUrl(m.url);
              const key = mediaKey(cleaned);
              const isAudio = m.type === "audio";
              const existing = list.find((g) => g.key === key);
              if (existing) {
                if (existing.urls.length < 20 && !existing.urls.includes(cleaned)) {
                  existing.urls.push(cleaned);
                }
                if (!isAudio && !existing.thumbnail) deps.scheduleFindThumb(tabId, key);
              } else {
                list.push({
                  key,
                  url: cleaned,
                  urls: [cleaned],
                  type: typeof m.type === "string" ? m.type.slice(0, 32) : "video",
                  title: typeof m.title === "string" ? m.title.slice(0, 200) : void 0,
                  size: typeof m.size === "number" && Number.isFinite(m.size) ? m.size : void 0,
                  format: typeof m.format === "string" ? m.format.slice(0, 32) : void 0,
                  quality: typeof m.quality === "string" ? m.quality.slice(0, 32) : void 0,
                  duration: typeof m.duration === "number" && Number.isFinite(m.duration) ? m.duration : void 0,
                  tracks: [{ url: cleaned, size: m.size, kind: isAudio ? "audio" : "video" }]
                });
                if (!isAudio) deps.scheduleFindThumb(tabId, key);
              }
            }
          });
        }
        sendResponse({ ok: true });
        return true;
      }
      if (msg.action === "get_detected_media") {
        const tabId = msg.tabId;
        if (!tabId) {
          sendResponse({ ok: true, media: [] });
          return true;
        }
        deps.loadTabMedia(tabId).then(async (media) => {
          const lookups = [];
          for (const g of media) {
            if (g?.key && !g.thumbnail) lookups.push(deps.scheduleFindThumb(tabId, g.key));
          }
          if (lookups.length > 0) {
            await Promise.race([
              Promise.allSettled(lookups),
              new Promise((r) => setTimeout(r, 350))
            ]);
          }
          sendResponse({ ok: true, media: detectedMediaByTab2.get(tabId) || media });
        });
        return true;
      }
      if (msg.action === "capture_tab_preview") {
        const windowId = typeof msg.windowId === "number" ? msg.windowId : chrome.windows.WINDOW_ID_CURRENT;
        chrome.tabs.captureVisibleTab(windowId, { format: "jpeg", quality: 72 }, (dataUrl) => {
          if (chrome.runtime.lastError || !dataUrl) {
            sendResponse({ ok: false });
          } else {
            sendResponse({ ok: true, dataUrl });
          }
        });
        return true;
      }
      if (msg.action === "probe_media") {
        deps.sendWsProbeMedia(msg.url).then((res) => {
          sendResponse(res);
        });
        return true;
      }
      if (msg.action === "check_update") {
        const currentVer = chrome.runtime.getManifest().version;
        const requestUpdateCheckFn = Reflect.get(chrome.runtime, "requestUpdateCheck");
        if (typeof requestUpdateCheckFn !== "function") {
          chrome.storage.local.set({
            expected_extension_version: currentVer,
            edm_update_status: "latest"
          });
          sendResponse({ ok: true, status: "no_update", version: currentVer });
          return true;
        }
        try {
          requestUpdateCheckFn.call(chrome.runtime, (status, details) => {
            if (chrome.runtime.lastError) {
              chrome.storage.local.set({
                expected_extension_version: currentVer,
                edm_update_status: "latest"
              });
              sendResponse({ ok: true, status: "no_update", version: currentVer });
            } else {
              const nextVer = details?.version || currentVer;
              const hasUpdate = status === "update_available" && compareVersions(currentVer, nextVer) < 0;
              chrome.storage.local.set({
                expected_extension_version: hasUpdate ? nextVer : currentVer,
                edm_update_status: hasUpdate ? "update_available" : "latest"
              });
              sendResponse({
                ok: true,
                status: hasUpdate ? "update_available" : "no_update",
                version: hasUpdate ? nextVer : currentVer
              });
            }
          });
        } catch {
          chrome.storage.local.set({
            expected_extension_version: currentVer,
            edm_update_status: "latest"
          });
          sendResponse({ ok: true, status: "no_update", version: currentVer });
        }
        return true;
      }
      if (msg.action === "reload_extension") {
        sendResponse({ ok: true });
        setTimeout(() => {
          try {
            chrome.runtime.reload();
          } catch (e) {
            console.warn("[EDM Extension] reload error:", e);
          }
        }, 150);
        return true;
      }
    });
    chrome.tabs.onRemoved.addListener((tabId) => {
      detectedMediaByTab2.delete(tabId);
      tabUrlByTab2.delete(tabId);
      tabMediaLocks2.delete(tabId);
      try {
        chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {
        });
      } catch {
      }
      deps.persistVolatileState?.();
      deps.syncActionBadge();
    });
    chrome.tabs.onActivated.addListener(() => {
      deps.syncActionBadge();
    });
    chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
      if (changeInfo.url) {
        tabUrlByTab2.set(tabId, changeInfo.url);
        detectedMediaByTab2.delete(tabId);
        try {
          chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {
          });
        } catch {
        }
        deps.persistVolatileState?.();
        deps.syncActionBadge();
      }
    });
  }

  // src/background/popupPort.ts
  function registerPopupPort(d, popupPorts2) {
    chrome.runtime.onConnect.addListener((port) => {
      if (port.name === "popup") {
        if (port.sender?.id !== chrome.runtime.id || port.sender?.tab) {
          try {
            port.disconnect();
          } catch {
          }
          return;
        }
        popupPorts2.add(port);
        d.checkNmhHealth();
        if (d.isNmhBridgeActive()) {
          d.startNmhPolling(true);
        } else if (d.getSocket() && d.getSocket().readyState === WebSocket.OPEN && d.isSocketAuthenticated()) {
          try {
            d.getSocket().send(JSON.stringify({ type: "subscribe" }));
          } catch {
          }
        } else {
          d.checkIfEdmRunning().then((st) => {
            if (st.running) {
              if (st.token) chrome.storage.local.set({ edm_ws_token: st.token });
              d.connectWebSocket(false, st.token);
            }
          });
        }
        port.postMessage({
          type: "snapshot",
          tasks: d.getLatestTasks(),
          connectionStatus: d.getConnectionStatus(),
          lifecycleState: d.getLatestLifecycleState(),
          nmhHealth: d.getNmhHealth(),
          nmhBridgeActive: d.isNmhBridgeActive(),
          lastWsError: d.getLastWsError(),
          diagnosticsReport: d.getLatestDiagnosticsReport(),
          epoch: d.getCurrentEpoch(),
          rev: d.getCurrentRev(),
          theme: d.getCurrentTheme(),
          palette: d.getCurrentPalette(),
          fontFamily: d.getCurrentFontFamily(),
          currentVersion: chrome.runtime.getManifest().version,
          browser: detectCurrentBrowser()
        });
        port.onMessage.addListener((msg) => {
          if (msg.type === "task_action" && msg.id && msg.action) {
            d.sendWsTaskAction(msg.id, msg.action, msg.delete_file, msg.req_id).then((ack) => {
              try {
                port.postMessage({ type: "ack", ...ack, req_id: msg.req_id || "" });
              } catch {
              }
            });
          } else if (msg.type === "create_task") {
            const req_id = msg.req_id || crypto.randomUUID();
            const rawUrl = typeof msg.url === "string" ? msg.url.trim() : "";
            if (!isAllowedDownloadUrl(rawUrl, true)) {
              try {
                port.postMessage({ type: "ack", ok: false, error: "Invalid or unsupported URL scheme", req_id });
              } catch {
              }
              return;
            }
            (async () => {
              const cookies = Array.isArray(msg.cookies) ? msg.cookies : shouldAttachCookies(rawUrl, true) ? await getCookiesForUrl(rawUrl) : [];
              const ack = await d.sendWsCreateTask({
                ...msg,
                url: rawUrl,
                cookies,
                user_agent: msg.user_agent || navigator.userAgent,
                req_id
              });
              try {
                port.postMessage({ type: "ack", ...ack, req_id });
              } catch {
              }
            })();
          } else if (msg.type === "refresh_task") {
            const req_id = msg.req_id || crypto.randomUUID();
            const newUrl = typeof msg.new_url === "string" ? msg.new_url.trim() : "";
            if (!/^https?:\/\//i.test(newUrl)) {
              try {
                port.postMessage({ type: "ack", ok: false, error: "Invalid refresh URL scheme", req_id });
              } catch {
              }
              return;
            }
            d.sendWsRefreshTask(msg.task_id, newUrl, req_id).then((ack) => {
              try {
                port.postMessage({ type: "ack", ...ack, req_id });
              } catch {
              }
            });
          } else if (msg.type === "reconnect") {
            d.connectWebSocket();
          } else if (msg.type === "wake_desktop") {
            d.wakeDesktop(!!msg.show_window).then((res) => {
              try {
                port.postMessage({ type: "wake_result", ...res });
              } catch {
              }
            });
          } else if (msg.type === "get_diagnostics") {
            d.checkNmhHealth().then((h) => {
              try {
                port.postMessage({ type: "diagnostics_report", report: h.report || d.getLatestDiagnosticsReport() });
              } catch {
              }
            });
          } else if (msg.type === "repair_registration") {
            chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "repair_registration" }, (resp) => {
              d.checkNmhHealth().then((h) => {
                try {
                  port.postMessage({
                    type: "repair_result",
                    ok: !!resp?.ok,
                    message: resp?.message || "Repair completed",
                    report: h.report || d.getLatestDiagnosticsReport()
                  });
                } catch {
                }
              });
            });
          }
        });
        port.onDisconnect.addListener(() => {
          popupPorts2.delete(port);
          if (popupPorts2.size === 0 && !hasActiveTasks(d.getLatestTasks())) d.stopNmhPolling();
        });
      }
    });
  }

  // src/background/wsActions.ts
  function createWsActions(d, pendingAcks2) {
    async function sendWsCreateTask2(payload, timeoutMs = 5e3) {
      const sendViaNmh = async () => {
        const nmhCookies = (payload.cookies || []).map((c) => ({
          name: c.name,
          value: c.value,
          domain: c.domain ?? null,
          path: c.path ?? null
        }));
        const resp = await d.sendNmhRequest({
          type: "add_download",
          url: payload.url,
          referrer: payload.referrer || null,
          userAgent: payload.user_agent || navigator.userAgent,
          cookies: nmhCookies,
          filename: payload.filename || null,
          source: detectCurrentBrowser()
        });
        if (resp && resp.type === "accepted") {
          d.setNmhBridgeActive(true);
          d.setConnectionStatus("connected");
          d.startNmhPolling(true);
          return { ok: true, id: resp.id };
        }
        return { ok: false, error: resp?.message || resp?.reason || "NMH add_download rejected" };
      };
      if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
        if (d.isNmhBridgeActive() && detectCurrentBrowser() === "firefox") {
          const nmhRes = await sendViaNmh();
          if (nmhRes.ok) return nmhRes;
        }
        const wake = await d.wakeDesktop(false);
        if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
        if ((!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) && detectCurrentBrowser() === "firefox") {
          return sendViaNmh();
        }
      }
      return new Promise((resolve) => {
        if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
          if (detectCurrentBrowser() === "firefox") {
            sendViaNmh().then(resolve);
            return;
          }
          return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
        }
        const timer = setTimeout(() => {
          pendingAcks2.delete(payload.req_id);
          resolve({ ok: false, error: "Timeout waiting for EDM desktop ack", timedOut: true });
        }, timeoutMs);
        pendingAcks2.set(payload.req_id, { resolve, timer });
        d.getSocket().send(JSON.stringify(payload));
      });
    }
    async function sendWsTaskAction2(id, action, delete_file, req_id) {
      const rId = req_id || crypto.randomUUID();
      if (action === "remove") {
        d.setLatestTasks(d.getLatestTasks().filter((t) => t.id !== id));
        d.notifyPopupPorts();
      }
      const sendActionViaNmh = async () => {
        const typeMap = {
          pause: "pause_download",
          resume: "resume_download",
          cancel: "cancel_download",
          retry: "retry_download",
          open_file: "open_downloaded_file",
          open_folder: "open_download_folder",
          remove: "remove_download_history"
        };
        const nmhType = typeMap[action];
        if (!nmhType) return { ok: false, error: `Unsupported NMH action: ${action}` };
        const msg = { type: nmhType, id };
        if (action === "remove") msg.delete_file = !!delete_file;
        const resp = await d.sendNmhRequest(msg);
        if (resp && resp.type === "success") {
          if (d.getPopupPorts().size > 0) d.syncTasksViaNmh();
          return { ok: true };
        }
        return { ok: false, error: resp?.message || "NMH action failed" };
      };
      if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
        if (d.isNmhBridgeActive() && detectCurrentBrowser() === "firefox") {
          return sendActionViaNmh();
        }
        const wake = await d.wakeDesktop(false);
        if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
        if ((!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) && detectCurrentBrowser() === "firefox") {
          return sendActionViaNmh();
        }
      }
      return new Promise((resolve) => {
        if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
          if (detectCurrentBrowser() === "firefox") {
            sendActionViaNmh().then(resolve);
            return;
          }
          return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
        }
        const timer = setTimeout(() => {
          pendingAcks2.delete(rId);
          resolve({ ok: false, error: "Action timeout waiting for EDM Desktop" });
        }, 4e3);
        pendingAcks2.set(rId, { resolve, timer });
        d.getSocket().send(
          JSON.stringify({
            type: "task_action",
            req_id: rId,
            id,
            action,
            delete_file: !!delete_file
          })
        );
      });
    }
    async function sendWsRefreshTask2(taskId, newUrl, reqId) {
      const rId = reqId || crypto.randomUUID();
      if (d.getConnectionStatus() === "asleep" || !d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
        const wake = await d.wakeDesktop(false);
        if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
      }
      return new Promise((resolve) => {
        if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
          return resolve({ ok: false, error: "WebSocket not connected or authenticated with EDM Desktop" });
        }
        const timer = setTimeout(() => {
          pendingAcks2.delete(rId);
          resolve({ ok: false, error: "Refresh task timeout waiting for EDM Desktop" });
        }, 16e3);
        pendingAcks2.set(rId, { resolve, timer });
        try {
          d.getSocket().send(
            JSON.stringify({
              type: "refresh_task",
              req_id: rId,
              task_id: taskId,
              new_url: newUrl
            })
          );
        } catch (err) {
          clearTimeout(timer);
          pendingAcks2.delete(rId);
          resolve({ ok: false, error: err?.message || "Failed to send refresh_task" });
        }
      });
    }
    async function sendWsProbeMedia2(url, reqId) {
      const rId = reqId || crypto.randomUUID();
      if (d.getConnectionStatus() === "asleep" || !d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
        const wake = await d.wakeDesktop(false);
        if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
      }
      return new Promise((resolve) => {
        if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
          return resolve({ ok: false, error: "WebSocket not connected or authenticated with EDM Desktop" });
        }
        const timer = setTimeout(() => {
          pendingAcks2.delete(rId);
          resolve({ ok: false, error: "Probe timeout waiting for EDM Desktop" });
        }, 12e3);
        pendingAcks2.set(rId, {
          resolve: (ack) => resolve(ack),
          timer
        });
        try {
          d.getSocket().send(
            JSON.stringify({
              type: "probe_media",
              req_id: rId,
              media_url: url
            })
          );
        } catch (err) {
          clearTimeout(timer);
          pendingAcks2.delete(rId);
          resolve({ ok: false, error: err?.message || "Failed to send probe_media" });
        }
      });
    }
    return { sendWsCreateTask: sendWsCreateTask2, sendWsTaskAction: sendWsTaskAction2, sendWsRefreshTask: sendWsRefreshTask2, sendWsProbeMedia: sendWsProbeMedia2 };
  }

  // src/background/nmhHealth.ts
  function createNmhHealth(d) {
    async function checkNmhHealth2() {
      if (d.connectionStatus === "connected") {
        d.nmhHealth = { ok: true };
        return d.nmhHealth;
      }
      return new Promise((resolve) => {
        try {
          const extId = d.getActiveExtId();
          chrome.runtime.sendNativeMessage(
            "com.edm.nmh",
            { type: "get_diagnostics", extension_id: extId },
            async (response) => {
              if (chrome.runtime.lastError) {
                const st = await checkIfEdmRunning2();
                if (st.running) {
                  d.nmhHealth = { ok: true };
                  d.notifyPopupPorts();
                  return resolve(d.nmhHealth);
                }
                const err = chrome.runtime.lastError.message || "Native host not found";
                d.nmhHealth = { ok: false, reason: err };
                d.notifyPopupPorts();
                return resolve(d.nmhHealth);
              }
              if (response && response.type === "diagnostics" && response.report) {
                d.latestDiagnosticsReport = response.report;
                const rep = response.report;
                const myBrowser = rep.browsers.find((b) => b.origin_matched) || rep.browsers[0];
                if (!rep.app_installed) {
                  d.nmhHealth = { ok: false, reason: "EDM desktop executable not found on disk", report: rep };
                } else if (myBrowser && !myBrowser.helper_registered) {
                  d.nmhHealth = { ok: false, reason: `Native host not registered for ${myBrowser.browser}`, report: rep };
                } else if (myBrowser && !myBrowser.manifest_exists) {
                  d.nmhHealth = { ok: false, reason: `Manifest file missing for ${myBrowser.browser}`, report: rep };
                } else {
                  d.nmhHealth = { ok: true, report: rep };
                }
              } else {
                d.nmhHealth = { ok: true };
              }
              d.notifyPopupPorts();
              resolve(d.nmhHealth);
            }
          );
        } catch (e) {
          d.nmhHealth = { ok: false, reason: e?.message || "Failed to contact host" };
          d.notifyPopupPorts();
          resolve(d.nmhHealth);
        }
      });
    }
    let inFlightWakePromise = null;
    async function wakeDesktop2(showWindow = false) {
      if (inFlightWakePromise) {
        if (showWindow) {
          try {
            if (detectCurrentBrowser() === "firefox" && d.firefoxWakePort) {
              d.firefoxWakePort.postMessage({ type: "wake", show_window: true });
            } else {
              chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "wake", show_window: true }, () => {
                void chrome.runtime.lastError;
              });
            }
          } catch {
          }
        }
        return inFlightWakePromise;
      }
      inFlightWakePromise = (async () => {
        d.isWaking = true;
        d.connectionStatus = "waking";
        d.notifyPopupPorts();
        try {
          const res = detectCurrentBrowser() === "firefox" ? await d.wakeViaPersistentPort(showWindow) : await new Promise((resolve) => {
            chrome.runtime.sendNativeMessage(
              "com.edm.nmh",
              { type: "wake", show_window: showWindow },
              async (response) => {
                if (chrome.runtime.lastError) {
                  const err = chrome.runtime.lastError.message || "Failed to communicate with NMH";
                  const runningCheck = await checkIfEdmRunning2();
                  if (runningCheck.running) {
                    d.nmhHealth = { ok: true };
                    return resolve({ ok: true, token: runningCheck.token });
                  }
                  d.nmhHealth = { ok: false, reason: err };
                  return resolve({ ok: false, error: err });
                }
                d.nmhHealth = { ok: true };
                resolve(response || { ok: false, error: "No response from NMH" });
              }
            );
          });
          if (res && !res.ok && detectCurrentBrowser() === "firefox") {
            const runningCheck = await checkIfEdmRunning2();
            if (runningCheck.running) {
              d.nmhHealth = { ok: true };
              res.ok = true;
              res.token = res.token || runningCheck.token;
            } else if (res.error) {
              d.nmhHealth = { ok: false, reason: res.error };
            }
          }
          if (res && res.ok) {
            d.nmhHealth = { ok: true };
            if (res.token && typeof res.token === "string" && res.token.length >= 32) {
              await chrome.storage.local.set({ edm_ws_token: res.token });
            }
            const wsWaitMs = detectCurrentBrowser() === "firefox" ? 2500 : 2e4;
            const connected = await connectWebSocketPromise2(wsWaitMs, res.token);
            if (connected) {
              d.nmhBridgeActive = false;
              d.stopNmhPolling();
              d.connectionStatus = "connected";
              d.notifyPopupPorts();
              return { ok: true, token: res.token };
            }
            if (detectCurrentBrowser() === "firefox") {
              const st = await queryNmhRunning2();
              if (st.running) {
                d.nmhBridgeActive = true;
                d.lastWsError = null;
                d.connectionStatus = "connected";
                if (d.popupPorts.size > 0 || hasActiveTasks(d.latestTasks)) d.startNmhPolling();
                d.notifyPopupPorts();
                return { ok: true, token: st.token || res.token };
              }
            }
            d.connectionStatus = "asleep";
            d.notifyPopupPorts();
            return { ok: false, error: "Wake succeeded but WebSocket failed to connect within timeout" };
          } else {
            const runningCheck = await checkIfEdmRunning2();
            if (runningCheck.running) {
              d.nmhHealth = { ok: true };
              if (runningCheck.token) {
                await chrome.storage.local.set({ edm_ws_token: runningCheck.token });
              }
              const connected = await connectWebSocketPromise2(5e3, runningCheck.token);
              if (connected) {
                d.connectionStatus = "connected";
                d.notifyPopupPorts();
                return { ok: true, token: runningCheck.token };
              }
            }
            d.connectionStatus = "asleep";
            if (res && res.error) {
              d.nmhHealth = { ok: false, reason: res.error };
            }
            d.notifyPopupPorts();
            return { ok: false, error: res?.error || "Wake failed" };
          }
        } catch (err) {
          d.connectionStatus = "asleep";
          d.nmhHealth = { ok: false, reason: err?.message || String(err) };
          d.notifyPopupPorts();
          return { ok: false, error: err?.message || String(err) };
        } finally {
          d.isWaking = false;
          inFlightWakePromise = null;
          d.onHandoffSettle();
        }
      })();
      return inFlightWakePromise;
    }
    async function connectWebSocketPromise2(timeoutMs = 8e3, overrideToken) {
      if (d.socket && d.socket.readyState === WebSocket.OPEN && d.connectionStatus === "connected") {
        return true;
      }
      d.connectWebSocket(true, overrideToken);
      const start = Date.now();
      while (Date.now() - start < timeoutMs) {
        if (d.socket && d.socket.readyState === WebSocket.OPEN && d.connectionStatus === "connected") {
          return true;
        }
        if (!d.connectPending && (!d.socket || d.socket.readyState === WebSocket.CLOSED)) {
          d.connectWebSocket(false, overrideToken);
        }
        await new Promise((r) => setTimeout(r, 200));
      }
      return d.socket !== null && d.socket.readyState === WebSocket.OPEN && d.connectionStatus === "connected";
    }
    function queryNmhRunning2() {
      return new Promise((resolve) => {
        try {
          chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_status" }, (res) => {
            if (chrome.runtime.lastError || !res) {
              return resolve({ running: false });
            }
            if (res.running || res.status === "running" || res.status === "connected") {
              if (isValidToken(res.token)) {
                return resolve({ running: true, token: res.token.trim() });
              }
              chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_token" }, (tokRes) => {
                const tok = !chrome.runtime.lastError && isValidToken(tokRes?.token) ? tokRes.token.trim() : void 0;
                resolve({ running: true, token: tok });
              });
              return;
            }
            return resolve({ running: false });
          });
        } catch {
          resolve({ running: false });
        }
      });
    }
    async function checkIfEdmRunning2() {
      if (detectCurrentBrowser() === "firefox") {
        const nmhStatus = await queryNmhRunning2();
        if (nmhStatus.running) return nmhStatus;
      }
      const ctrl = new AbortController();
      const timer = setTimeout(() => ctrl.abort(), 600);
      try {
        const resp = await fetch("http://127.0.0.1:14370/token", {
          method: "GET",
          signal: ctrl.signal,
          cache: "no-store",
          redirect: "error"
        });
        if (resp.ok) {
          const data = await resp.json();
          if (data && data.token && typeof data.token === "string" && data.token.length >= 32) {
            return { running: true, token: data.token };
          }
        }
      } catch {
      } finally {
        clearTimeout(timer);
      }
      if (detectCurrentBrowser() === "firefox") {
        return { running: false };
      }
      return queryNmhRunning2();
    }
    return { checkNmhHealth: checkNmhHealth2, wakeDesktop: wakeDesktop2, connectWebSocketPromise: connectWebSocketPromise2, queryNmhRunning: queryNmhRunning2, checkIfEdmRunning: checkIfEdmRunning2 };
  }

  // src/background/wsConnect.ts
  function createWsConnect(d) {
    async function connectWebSocket2(force = false, overrideToken) {
      if (d.socket) {
        if (d.socket.readyState === WebSocket.OPEN && d.connectionStatus === "connected") {
          return;
        }
        if (!force && (d.socket.readyState === WebSocket.CONNECTING || d.socket.readyState === WebSocket.OPEN)) {
          return;
        }
        d.disconnectSocket();
      }
      if (d.connectPending && !force) {
        return;
      }
      const mySeq = ++d.connectSeq;
      d.connectPending = true;
      d.connectionStatus = "connecting";
      d.socketAuthenticated = false;
      d.notifyPopupPorts();
      let token;
      try {
        token = overrideToken && isValidToken(overrideToken) ? overrideToken.trim() : await d.getToken(force);
      } finally {
        if (mySeq === d.connectSeq) {
          d.connectPending = false;
        }
      }
      if (mySeq !== d.connectSeq) {
        return;
      }
      if (!isValidToken(token)) {
        d.lastWsError = "no_valid_token";
        d.connectionStatus = "asleep";
        d.notifyPopupPorts();
        return;
      }
      d.disconnectSocket();
      let ws;
      try {
        ws = new WebSocket(d.WS_URL);
        d.socket = ws;
      } catch (e) {
        d.socket = null;
        d.lastWsError = `ctor: ${e?.message || String(e)}`;
        d.connectionStatus = "asleep";
        d.notifyPopupPorts();
        return;
      }
      let opened = false;
      const handshakeTimer = setTimeout(() => {
        if (d.socket === ws && d.connectionStatus !== "connected") {
          d.lastWsError = opened ? "hello_timeout (5s waiting for ready)" : "connect_timeout (5s waiting for open)";
          try {
            ws.close();
          } catch {
          }
        }
      }, 5e3);
      ws.onopen = () => {
        opened = true;
        d.reconnectAttempts = 0;
        if (d.reconnectTimer) {
          clearTimeout(d.reconnectTimer);
          d.reconnectTimer = null;
        }
        if (d.socket === ws && ws.readyState === WebSocket.OPEN) {
          const manifest = chrome.runtime.getManifest();
          const browser = detectCurrentBrowser();
          try {
            ws.send(
              JSON.stringify({
                type: "hello",
                token,
                browser,
                version: manifest.version,
                extension_id: chrome.runtime.id
              })
            );
          } catch (e) {
            d.lastWsError = `hello_send: ${e?.message || String(e)}`;
          }
        }
      };
      ws.onmessage = (event) => {
        try {
          if (typeof event.data !== "string") return;
          const data = JSON.parse(event.data);
          if (!data || typeof data !== "object" || Array.isArray(data) || typeof data.type !== "string") {
            return;
          }
          switch (data.type) {
            case "ready": {
              clearTimeout(handshakeTimer);
              d.socketAuthenticated = true;
              d.lastWsError = null;
              d.nmhBridgeActive = false;
              d.stopNmhPolling();
              d.connectionStatus = "connected";
              d.nmhHealth = { ok: true };
              if (typeof data.extension_version === "string") {
                d.checkAndPerformAutoReload(data.extension_version);
              }
              if (d.socket && d.socket.readyState === WebSocket.OPEN) {
                d.socket.send(JSON.stringify({ type: "subscribe" }));
              }
              startPingInterval2();
              d.notifyPopupPorts();
              break;
            }
            case "pong": {
              break;
            }
            case "snapshot": {
              if (typeof data.extension_version === "string") {
                d.checkAndPerformAutoReload(data.extension_version);
              }
              const epoch = typeof data.epoch === "string" ? data.epoch : "";
              const rev = typeof data.rev === "number" ? data.rev : 0;
              let tasksUpdated = false;
              let validTasks = null;
              if (Array.isArray(data.tasks)) {
                const deduped = /* @__PURE__ */ new Map();
                for (const t of data.tasks) {
                  if (t && typeof t === "object" && typeof t.id === "string" && typeof t.status === "string") {
                    deduped.set(t.id, t);
                  }
                }
                validTasks = Array.from(deduped.values());
              }
              if (epoch !== d.currentEpoch) {
                d.currentEpoch = epoch;
                d.currentRev = rev;
                if (validTasks) {
                  d.latestTasks = validTasks;
                  tasksUpdated = true;
                }
              } else if (rev >= d.currentRev) {
                d.currentRev = rev;
                if (validTasks) {
                  d.latestTasks = validTasks;
                  tasksUpdated = true;
                }
              }
              if (tasksUpdated && Array.isArray(d.latestTasks)) {
                d.notifyTaskTransitions(d.latestTasks);
                d.persistVolatileState?.();
              } else if (epoch !== d.currentEpoch) {
                d.persistVolatileState?.();
              }
              if (data.theme) {
                d.currentTheme = data.theme;
                chrome.storage.local.set({ edm_theme: data.theme });
              }
              if (data.palette) {
                d.currentPalette = data.palette;
                chrome.storage.local.set({ edm_palette: data.palette });
              }
              if (data.font_family) {
                d.currentFontFamily = data.font_family;
                chrome.storage.local.set({ edm_font_family: data.font_family });
              }
              if (data.lifecycle_state) {
                d.latestLifecycleState = data.lifecycle_state;
              }
              if (typeof data.delete_preference === "string" && data.delete_preference) {
                d.currentDeletePreference = data.delete_preference;
                chrome.storage.local.set({ deletePreference: data.delete_preference });
              }
              d.notifyPopupPorts();
              break;
            }
            case "task_removed": {
              if (data.id) {
                if (data.epoch && data.epoch === d.currentEpoch && typeof data.rev === "number" && data.rev < d.currentRev) {
                  break;
                }
                if (data.epoch && data.epoch !== d.currentEpoch) {
                  d.currentEpoch = data.epoch;
                }
                if (typeof data.rev === "number") {
                  d.currentRev = data.rev;
                }
                d.latestTasks = d.latestTasks.filter((t) => t.id !== data.id);
                d.persistVolatileState?.();
                d.notifyPopupPorts();
              }
              break;
            }
            case "ack": {
              if (data.req_id && d.pendingAcks.has(data.req_id)) {
                const pending = d.pendingAcks.get(data.req_id);
                clearTimeout(pending.timer);
                d.pendingAcks.delete(data.req_id);
                pending.resolve({
                  ok: !!data.ok,
                  id: data.id,
                  error: data.error
                });
              }
              break;
            }
            case "media_variants": {
              if (data.req_id && d.pendingAcks.has(data.req_id)) {
                const pending = d.pendingAcks.get(data.req_id);
                clearTimeout(pending.timer);
                d.pendingAcks.delete(data.req_id);
                pending.resolve({
                  ok: true,
                  variants: data.variants || [],
                  is_drm: !!data.is_drm
                });
              }
              break;
            }
            case "refresh_link": {
              chrome.storage.local.set({
                pending_refresh_task: {
                  task_id: data.task_id,
                  page_url: data.page_url,
                  filename: data.filename,
                  size: data.size,
                  timestamp: Date.now()
                }
              });
              if (chrome.notifications) {
                chrome.notifications.create({
                  type: "basic",
                  iconUrl: "logo.png",
                  title: "EDM: Link Expired",
                  message: `${data.filename || "Your download"} expired mid-download. Refresh link in popup to resume.`,
                  priority: 2
                });
              }
              d.notifyPopupPorts();
              break;
            }
            case "power_countdown": {
              d.notifyPopupPorts();
              break;
            }
            default:
              break;
          }
        } catch (e) {
          console.warn("[EDM Extension] Error handling inbound message:", e);
        }
      };
      ws.onclose = async (event) => {
        clearTimeout(handshakeTimer);
        const failedBeforeReady = !d.socketAuthenticated;
        d.socketAuthenticated = false;
        if (failedBeforeReady) {
          const reason = event?.reason ? ` (${event.reason})` : "";
          d.lastWsError = `closed code=${event?.code ?? "?"} clean=${Boolean(event?.wasClean)} opened=${opened}${reason}`;
          console.warn("[EDM Extension] WS closed before ready:", d.lastWsError);
        }
        if (d.socket === ws) {
          d.socket = null;
        }
        for (const [reqId, pending] of d.pendingAcks) {
          clearTimeout(pending.timer);
          pending.resolve({ ok: false, error: "WebSocket connection closed" });
          d.pendingAcks.delete(reqId);
        }
        d.connectionStatus = "asleep";
        stopPingInterval2();
        d.notifyPopupPorts();
        const store = await chrome.storage.local.get("edm_auto_reconnect");
        if (store && store.edm_auto_reconnect === false) {
          return;
        }
        const st = await d.checkIfEdmRunning();
        if (st.running) {
          if (detectCurrentBrowser() === "firefox" && failedBeforeReady) {
            d.nmhBridgeActive = true;
            d.lastWsError = null;
            d.connectionStatus = "connected";
            if (d.reconnectTimer) {
              clearTimeout(d.reconnectTimer);
              d.reconnectTimer = null;
            }
            d.reconnectAttempts = 0;
            if (d.popupPorts.size > 0 || hasActiveTasks(d.latestTasks)) d.startNmhPolling();
            d.notifyPopupPorts();
            return;
          }
          let freshToken = st.token;
          if (freshToken && isValidToken(freshToken)) {
            await chrome.storage.local.set({ edm_ws_token: freshToken });
          } else if (failedBeforeReady) {
            await chrome.storage.local.remove("edm_ws_token");
            freshToken = await d.autoDetectAndSetToken() || void 0;
          }
          d.reconnectAttempts++;
          const delay = Math.min(1e3 * Math.pow(2, Math.min(d.reconnectAttempts, 5)), 3e4);
          if (d.reconnectTimer) clearTimeout(d.reconnectTimer);
          d.reconnectTimer = setTimeout(() => {
            if (d.connectionStatus !== "connected") {
              connectWebSocket2(failedBeforeReady, freshToken);
            }
          }, delay);
        } else {
          d.nmhBridgeActive = false;
          d.stopNmhPolling();
          if (d.firefoxWakePort && !d.isWaking) {
            d.releaseFirefoxWakePort();
          }
          if (d.reconnectTimer) {
            clearTimeout(d.reconnectTimer);
            d.reconnectTimer = null;
          }
          d.reconnectAttempts = 0;
        }
      };
      ws.onerror = (ev) => {
        clearTimeout(handshakeTimer);
        if (!d.socketAuthenticated && !d.lastWsError) {
          d.lastWsError = opened ? "ws_error after open" : "ws_error before open (blocked or refused)";
        }
        console.warn("[EDM Extension] WS error:", ev);
        try {
          ws.close();
        } catch {
        }
      };
    }
    function startPingInterval2() {
      stopPingInterval2();
      d.pingInterval = setInterval(() => {
        if (d.socket && d.socket.readyState === WebSocket.OPEN) {
          d.socket.send(JSON.stringify({ type: "ping" }));
        }
      }, 2e4);
    }
    function stopPingInterval2() {
      if (d.pingInterval) {
        clearInterval(d.pingInterval);
        d.pingInterval = null;
      }
    }
    return { connectWebSocket: connectWebSocket2, startPingInterval: startPingInterval2, stopPingInterval: stopPingInterval2 };
  }

  // src/background.ts
  var WS_URL = "ws://127.0.0.1:14370";
  var socket = null;
  var connectionStatus = "asleep";
  var latestLifecycleState = "active";
  var nmhHealth = { ok: true };
  var latestDiagnosticsReport = null;
  var reconnectTimer = null;
  var reconnectAttempts = 0;
  var pingInterval = null;
  var bypassNextDownload = false;
  var bypassUrls = /* @__PURE__ */ new Map();
  function markBypassUrl(url) {
    const now = Date.now();
    for (const [k, exp] of bypassUrls) {
      if (exp <= now) bypassUrls.delete(k);
    }
    bypassUrls.set(url, now + 4e3);
  }
  function consumeBypass(url) {
    const now = Date.now();
    if (url) {
      const exp = bypassUrls.get(url);
      if (exp !== void 0) {
        bypassUrls.delete(url);
        if (exp > now) return true;
      }
    }
    if (bypassNextDownload) {
      bypassNextDownload = false;
      return true;
    }
    return false;
  }
  var latestTasks = [];
  var currentEpoch = "";
  var currentRev = 0;
  var currentTheme = "dark";
  var currentPalette = "blue";
  var currentFontFamily = "system";
  var currentDeletePreference = "always_ask";
  var settingsHydrated = false;
  var cachedExtEnabled = true;
  var cachedInterceptionEnabled = true;
  var cachedMinSizeKb = 0;
  var cachedExcludedDomains = [];
  var cachedAllowedExtensions = [];
  var resolveSettingsHydrated;
  var settingsReadyPromise = new Promise((resolve) => {
    resolveSettingsHydrated = resolve;
  });
  function markSettingsHydrated() {
    if (!settingsHydrated) {
      settingsHydrated = true;
      resolveSettingsHydrated();
    }
  }
  function applyCachedSettings(res) {
    if (!res) return;
    markSettingsHydrated();
    if ("edm_extension_enabled" in res) cachedExtEnabled = res.edm_extension_enabled !== false;
    if ("edm_interception_enabled" in res) cachedInterceptionEnabled = res.edm_interception_enabled !== false;
    if ("edm_min_size" in res) cachedMinSizeKb = Number(res.edm_min_size || 0) || 0;
    if ("edm_excluded_domains" in res) {
      cachedExcludedDomains = String(res.edm_excluded_domains || "").split("\n").map((d) => d.trim().toLowerCase()).filter(Boolean);
    }
    if ("edm_file_extensions" in res) {
      cachedAllowedExtensions = String(res.edm_file_extensions || "").split(",").map((x) => x.trim().toLowerCase().replace(/^\./, "")).filter(Boolean);
    }
  }
  chrome.storage.local.get(
    [
      "edm_theme",
      "edm_palette",
      "edm_font_family",
      "edm_extension_enabled",
      "edm_interception_enabled",
      "edm_min_size",
      "edm_excluded_domains",
      "edm_file_extensions"
    ],
    (res) => {
      if (typeof res?.edm_theme === "string" && res.edm_theme) currentTheme = res.edm_theme;
      if (typeof res?.edm_palette === "string" && res.edm_palette) currentPalette = res.edm_palette;
      if (typeof res?.edm_font_family === "string" && res.edm_font_family) currentFontFamily = res.edm_font_family;
      applyCachedSettings(res || {});
      markSettingsHydrated();
      syncExtensionPowerBadge(cachedExtEnabled, syncActionBadge, () => cachedExtEnabled);
    }
  );
  var pendingAcks = /* @__PURE__ */ new Map();
  var popupPorts = /* @__PURE__ */ new Set();
  var previousTaskStates = /* @__PURE__ */ new Map();
  var detectedMediaByTab = /* @__PURE__ */ new Map();
  var thumbLookupPending = /* @__PURE__ */ new Map();
  var tabMediaLocks = /* @__PURE__ */ new Map();
  var knownThumbsByKey = /* @__PURE__ */ new Map();
  var tabUrlByTab = /* @__PURE__ */ new Map();
  var SW_SESSION_STATE_KEY = "edm_sw_state";
  function persistVolatileState() {
    try {
      if (!chrome.storage?.session?.set) return;
      const prevStates = {};
      for (const [k, v] of Array.from(previousTaskStates.entries()).slice(-200)) {
        prevStates[k] = v;
      }
      const tabUrls = Array.from(tabUrlByTab.entries()).slice(-100);
      const handledIds = Array.from(handledDownloadIds).slice(-500);
      chrome.storage.session.set({
        [SW_SESSION_STATE_KEY]: {
          latestTasks: latestTasks.slice(0, 200),
          currentEpoch,
          currentRev,
          latestLifecycleState,
          nmhBridgeActive,
          previousTaskStates: prevStates,
          tabUrls,
          handledDownloadIds: handledIds
        }
      }).catch?.(() => {
      });
    } catch {
    }
  }
  async function hydrateVolatileState() {
    try {
      if (!chrome.storage?.session?.get) return;
      const res = await chrome.storage.session.get(SW_SESSION_STATE_KEY);
      const s = res?.[SW_SESSION_STATE_KEY];
      if (!s || typeof s !== "object") return;
      if (Array.isArray(s.latestTasks) && latestTasks.length === 0) {
        latestTasks = s.latestTasks;
      }
      if (typeof s.currentEpoch === "string" && !currentEpoch) currentEpoch = s.currentEpoch;
      if (typeof s.currentRev === "number" && currentRev === 0) currentRev = s.currentRev;
      if (typeof s.latestLifecycleState === "string") latestLifecycleState = s.latestLifecycleState;
      if (typeof s.nmhBridgeActive === "boolean" && !nmhBridgeActive) nmhBridgeActive = s.nmhBridgeActive;
      if (s.previousTaskStates && typeof s.previousTaskStates === "object" && previousTaskStates.size === 0) {
        for (const [k, v] of Object.entries(s.previousTaskStates)) {
          if (typeof v === "string") previousTaskStates.set(k, v);
        }
      }
      if (Array.isArray(s.tabUrls) && tabUrlByTab.size === 0) {
        for (const entry of s.tabUrls) {
          if (Array.isArray(entry) && typeof entry[0] === "number" && typeof entry[1] === "string") {
            tabUrlByTab.set(entry[0], entry[1]);
          }
        }
      }
      if (Array.isArray(s.handledDownloadIds)) {
        for (const id of s.handledDownloadIds) {
          if (typeof id === "number") handledDownloadIds.add(id);
        }
      }
    } catch {
    }
  }
  function withTabMediaLock(tabId, fn) {
    const prev = tabMediaLocks.get(tabId) || Promise.resolve();
    const next = prev.catch(() => {
    }).then(async () => {
      const list = await loadTabMedia(tabId);
      await fn(list);
      detectedMediaByTab.set(tabId, list.slice(0, 50));
      persistTabMedia(tabId);
      syncActionBadge();
    });
    tabMediaLocks.set(tabId, next);
    return next;
  }
  function persistTabMedia(tabId) {
    const list = detectedMediaByTab.get(tabId) || [];
    try {
      chrome.storage.session?.set({ [`edm_media_${tabId}`]: list }).catch?.(() => {
      });
    } catch {
    }
  }
  async function loadTabMedia(tabId) {
    const mem = detectedMediaByTab.get(tabId);
    if (mem && mem.length > 0) return mem;
    try {
      const key = `edm_media_${tabId}`;
      const res = await chrome.storage.session?.get(key);
      const stored = res?.[key];
      if (Array.isArray(stored) && stored.length > 0) {
        detectedMediaByTab.set(tabId, stored);
        return stored;
      }
    } catch {
    }
    return mem || [];
  }
  async function findThumb(tabId, key) {
    const knownUrl = knownThumbsByKey.get(key);
    if (knownUrl) {
      try {
        return await toThumb(knownUrl);
      } catch {
        return knownUrl;
      }
    }
    try {
      const videos = await chrome.tabs.sendMessage(tabId, { type: "edm-videos" });
      if (!Array.isArray(videos) || videos.length === 0) return null;
      const withMedia = videos.filter((v) => v.frame || v.poster);
      const match = withMedia.find((v) => v.poster && mediaKey(v.poster) === key || v.src && mediaKey(v.src) === key) || withMedia.filter((v) => v.playing).sort((a, b) => (b.area || 0) - (a.area || 0))[0] || withMedia.filter((v) => (v.area || 0) > 0).sort((a, b) => (b.area || 0) - (a.area || 0))[0] || withMedia.sort((a, b) => (b.boxArea || 0) - (a.boxArea || 0))[0];
      const src = match && (match.frame || match.poster);
      if (!src) return null;
      try {
        return await toThumb(src);
      } catch {
        return /^https?:\/\//i.test(src) ? src : null;
      }
    } catch {
      return null;
    }
  }
  function scheduleFindThumb(tabId, key) {
    const lock = `${tabId}:${key}`;
    const existingPromise = thumbLookupPending.get(lock);
    if (existingPromise) return existingPromise;
    const p = findThumb(tabId, key).then((thumb) => {
      if (!thumb) return null;
      const list = detectedMediaByTab.get(tabId);
      const groupIdx = list ? list.findIndex((g) => g.key === key) : -1;
      const group = groupIdx >= 0 ? list[groupIdx] : null;
      if (group && !group.thumbnail) {
        group.thumbnail = thumb;
        const isMeta = /fbcdn\.net|cdninstagram\.com/i.test(group.url || "");
        if (isMeta && list) {
          const dupTarget = list.find(
            (other, i) => i !== groupIdx && other.thumbnail === thumb && /fbcdn\.net|cdninstagram\.com/i.test(other.url || "")
          );
          if (dupTarget) {
            mergeMediaGroup(dupTarget, group);
            list.splice(groupIdx, 1);
          }
        }
        persistTabMedia(tabId);
        for (const port of popupPorts) {
          try {
            port.postMessage({ type: "media_updated", tabId, media: list });
          } catch {
          }
        }
      }
      return thumb;
    }).finally(() => {
      thumbLookupPending.delete(lock);
    });
    thumbLookupPending.set(lock, p);
    return p;
  }
  var activeHandoffsCount = 0;
  var isWaking = false;
  var pendingReload = false;
  function checkAndPerformAutoReload(_expectedVersion) {
    const currentVersion = chrome.runtime.getManifest().version;
    pendingReload = false;
    chrome.storage.local.set({
      expected_extension_version: currentVersion,
      edm_update_status: "latest"
    });
  }
  function onHandoffSettle() {
    pendingReload = false;
  }
  async function autoDetectAndSetToken() {
    return autoDetectToken();
  }
  function getFallbackExtId() {
    return detectCurrentBrowser() === "firefox" ? "edm@suvesh.dev" : "ginpdimhcdbojbhemgjedghkeolbcmgj";
  }
  function getActiveExtId() {
    return typeof chrome !== "undefined" && chrome.runtime?.id ? chrome.runtime.id : getFallbackExtId();
  }
  var lastWsError = null;
  var socketAuthenticated = false;
  var connectSeq = 0;
  var nmhBridgeActive = false;
  var nmhPollTimer = null;
  var firefoxWakePort = null;
  var firefoxWakePending = null;
  function releaseFirefoxWakePort() {
    if (firefoxWakePending) {
      clearTimeout(firefoxWakePending.timer);
      firefoxWakePending.resolve({ ok: false, error: "Native wake port closed" });
      firefoxWakePending = null;
    }
    if (firefoxWakePort) {
      try {
        firefoxWakePort.disconnect();
      } catch {
      }
      firefoxWakePort = null;
    }
  }
  function wakeViaPersistentPort(showWindow) {
    return new Promise((resolve) => {
      try {
        if (!firefoxWakePort) {
          const port = chrome.runtime.connectNative("com.edm.nmh");
          firefoxWakePort = port;
          port.onMessage.addListener((response) => {
            if (firefoxWakePending) {
              const p = firefoxWakePending;
              firefoxWakePending = null;
              clearTimeout(p.timer);
              p.resolve(response || { ok: false, error: "No response from NMH" });
            }
          });
          port.onDisconnect.addListener(() => {
            const err = chrome.runtime.lastError?.message || "Native wake port disconnected";
            if (firefoxWakePort === port) {
              firefoxWakePort = null;
            }
            if (firefoxWakePending) {
              const p = firefoxWakePending;
              firefoxWakePending = null;
              clearTimeout(p.timer);
              p.resolve({ ok: false, error: err });
            }
          });
        }
        if (firefoxWakePending) {
          firefoxWakePort.postMessage({ type: "wake", show_window: showWindow });
          return resolve({ ok: true });
        }
        const timer = setTimeout(() => {
          if (firefoxWakePending) {
            firefoxWakePending = null;
            resolve({ ok: false, error: "Timeout waiting for EDM desktop to wake" });
          }
        }, 22e3);
        firefoxWakePending = { resolve, timer };
        firefoxWakePort.postMessage({ type: "wake", show_window: showWindow });
      } catch (err) {
        releaseFirefoxWakePort();
        resolve({ ok: false, error: err?.message || "Failed to connect native wake port" });
      }
    });
  }
  function sendNmhRequest(msg) {
    return new Promise((resolve) => {
      try {
        chrome.runtime.sendNativeMessage("com.edm.nmh", msg, (response) => {
          if (chrome.runtime.lastError) {
            return resolve({ type: "error", message: chrome.runtime.lastError.message || "NMH error" });
          }
          resolve(response || { type: "error", message: "Empty NMH response" });
        });
      } catch (e) {
        resolve({ type: "error", message: e?.message || "Failed to call NMH" });
      }
    });
  }
  function notifyTaskTransitions(tasks) {
    if (!Array.isArray(tasks)) return;
    chrome.storage.local.get(["edm_notify_complete", "edm_notify_fail"]).then((st) => {
      const notifyComplete = st.edm_notify_complete !== false;
      const notifyFail = st.edm_notify_fail !== false;
      for (const t of tasks) {
        const currentStatus = t.status || t.state;
        const prev = previousTaskStates.get(t.id);
        if (prev && prev !== currentStatus) {
          if (currentStatus === "completed" && notifyComplete) {
            chrome.notifications.create({
              type: "basic",
              iconUrl: "logo.png",
              title: "EDM: Download Completed",
              message: `${t.filename || "File"} has finished downloading.`
            });
          } else if ((String(currentStatus) === "error" || currentStatus === "failed") && notifyFail) {
            chrome.notifications.create({
              type: "basic",
              iconUrl: "logo.png",
              title: "EDM: Download Error",
              message: `${t.filename || "File"} failed or was interrupted.`
            });
          }
        }
        previousTaskStates.set(t.id, currentStatus);
      }
      const activeIds = new Set(tasks.map((t) => t.id));
      for (const id of previousTaskStates.keys()) {
        if (!activeIds.has(id)) previousTaskStates.delete(id);
      }
      persistVolatileState();
    });
  }
  async function syncTasksViaNmh() {
    if (!nmhBridgeActive || popupPorts.size === 0 && !hasActiveTasks(latestTasks)) {
      if (!nmhBridgeActive || !nmhForceSyncOnce) {
        stopNmhPolling();
        return;
      }
    }
    nmhForceSyncOnce = false;
    const resp = await sendNmhRequest({ type: "list_downloads", filter: "all" });
    if (resp && resp.type === "download_list" && Array.isArray(resp.downloads)) {
      latestTasks = resp.downloads.map((d) => ({
        id: d.id,
        url: d.url,
        filename: d.filename,
        save_dir: d.save_dir,
        category: d.category,
        total: d.size_total ?? null,
        downloaded: d.size_done ?? 0,
        speed: d.speed_bytes_per_sec ?? 0,
        status: mapNmhStateToWs(d.state),
        created_at: d.created_at,
        error_msg: d.error_msg ?? null,
        scan_status: d.scan_status ?? null
      }));
      notifyTaskTransitions(latestTasks);
      persistVolatileState();
      notifyPopupPorts();
      if (popupPorts.size === 0 && !hasActiveTasks(latestTasks)) {
        stopNmhPolling();
      }
    } else if (resp && resp.type === "error") {
      const st = await queryNmhRunning();
      if (!st.running) {
        nmhBridgeActive = false;
        stopNmhPolling();
        if (firefoxWakePort && !isWaking) releaseFirefoxWakePort();
        if (connectionStatus !== "connected" || !socket) {
          connectionStatus = "asleep";
          notifyPopupPorts();
        }
      }
    }
  }
  var nmhForceSyncOnce = false;
  function startNmhPolling(forceOnce = false) {
    if (forceOnce) nmhForceSyncOnce = true;
    if (!nmhBridgeActive) return;
    if (!forceOnce && popupPorts.size === 0 && !hasActiveTasks(latestTasks)) return;
    syncTasksViaNmh();
    if (nmhPollTimer) return;
    nmhPollTimer = setInterval(() => {
      if (!nmhBridgeActive || popupPorts.size === 0 && !hasActiveTasks(latestTasks)) {
        stopNmhPolling();
        return;
      }
      syncTasksViaNmh();
    }, 2e3);
  }
  function stopNmhPolling() {
    if (nmhPollTimer) {
      clearInterval(nmhPollTimer);
      nmhPollTimer = null;
    }
  }
  function disconnectSocket() {
    if (!socket) return;
    const old = socket;
    socket = null;
    try {
      old.onclose = null;
      old.onerror = null;
      old.onopen = null;
      old.onmessage = null;
      old.close();
    } catch {
    }
  }
  async function getToken(forceRefresh = false) {
    if (forceRefresh) {
      const detected2 = await autoDetectAndSetToken();
      if (detected2) {
        return detected2;
      }
    }
    const store = await chrome.storage.local.get("edm_ws_token");
    if (!forceRefresh && store && isValidToken(store.edm_ws_token)) {
      return store.edm_ws_token.trim();
    }
    const detected = await autoDetectAndSetToken();
    if (detected) {
      return detected;
    }
    return "";
  }
  function notifyPopupPorts() {
    const msg = {
      type: "snapshot",
      tasks: latestTasks,
      connectionStatus,
      lifecycleState: latestLifecycleState,
      nmhHealth,
      nmhBridgeActive,
      lastWsError,
      diagnosticsReport: latestDiagnosticsReport,
      epoch: currentEpoch,
      rev: currentRev,
      theme: currentTheme,
      palette: currentPalette,
      fontFamily: currentFontFamily,
      delete_preference: currentDeletePreference,
      currentVersion: chrome.runtime.getManifest().version,
      browser: detectCurrentBrowser()
    };
    for (const port of popupPorts) {
      try {
        port.postMessage(msg);
      } catch {
        popupPorts.delete(port);
      }
    }
    syncActionBadge();
  }
  function syncActionBadge() {
    if (!cachedExtEnabled) {
      try {
        chrome.action.setBadgeText({ text: "" });
      } catch {
      }
      return;
    }
    const activeCount = latestTasks.filter((t) => ACTIVE_TASK_STATUSES.has(t.status)).length;
    try {
      const setBadgeTextColor = Reflect.get(chrome.action, "setBadgeTextColor");
      if (typeof setBadgeTextColor === "function") {
        setBadgeTextColor.call(chrome.action, { color: "#FFFFFF" });
      }
    } catch {
    }
    if (connectionStatus === "waking") {
      chrome.action.setBadgeText({ text: "..." });
      chrome.action.setBadgeBackgroundColor({ color: "#F59E0B" });
    } else if (activeCount > 0) {
      chrome.action.setBadgeText({ text: String(activeCount) });
      chrome.action.setBadgeBackgroundColor({ color: "#2563EB" });
    } else {
      chrome.action.setBadgeText({ text: "" });
    }
  }
  var connectPending = false;
  var expectedDesktopVersion = void 0;
  var bgCtx = {
    get socket() {
      return socket;
    },
    set socket(v) {
      socket = v;
    },
    get socketAuthenticated() {
      return socketAuthenticated;
    },
    set socketAuthenticated(v) {
      socketAuthenticated = v;
    },
    get connectionStatus() {
      return connectionStatus;
    },
    set connectionStatus(v) {
      connectionStatus = v;
    },
    get lastWsError() {
      return lastWsError;
    },
    set lastWsError(v) {
      lastWsError = v;
    },
    get nmhBridgeActive() {
      return nmhBridgeActive;
    },
    set nmhBridgeActive(v) {
      nmhBridgeActive = v;
    },
    get latestTasks() {
      return latestTasks;
    },
    set latestTasks(v) {
      latestTasks = v;
    },
    get connectPending() {
      return connectPending;
    },
    set connectPending(v) {
      connectPending = v;
    },
    get isWaking() {
      return isWaking;
    },
    set isWaking(v) {
      isWaking = v;
    },
    get nmhHealth() {
      return nmhHealth;
    },
    set nmhHealth(v) {
      nmhHealth = v;
    },
    get latestLifecycleState() {
      return latestLifecycleState;
    },
    set latestLifecycleState(v) {
      latestLifecycleState = v;
    },
    get latestDiagnosticsReport() {
      return latestDiagnosticsReport;
    },
    set latestDiagnosticsReport(v) {
      latestDiagnosticsReport = v;
    },
    get currentEpoch() {
      return currentEpoch;
    },
    set currentEpoch(v) {
      currentEpoch = v;
    },
    get currentRev() {
      return currentRev;
    },
    set currentRev(v) {
      currentRev = v;
    },
    get pingInterval() {
      return pingInterval;
    },
    set pingInterval(v) {
      pingInterval = v;
    },
    get reconnectTimer() {
      return reconnectTimer;
    },
    set reconnectTimer(v) {
      reconnectTimer = v;
    },
    get reconnectAttempts() {
      return reconnectAttempts;
    },
    set reconnectAttempts(v) {
      reconnectAttempts = v;
    },
    get expectedDesktopVersion() {
      return expectedDesktopVersion;
    },
    set expectedDesktopVersion(v) {
      expectedDesktopVersion = v;
    },
    get WS_URL() {
      return WS_URL;
    },
    popupPorts,
    pendingAcks,
    getActiveExtId,
    getFallbackExtId,
    getToken,
    wakeViaPersistentPort,
    releaseFirefoxWakePort,
    disconnectSocket,
    notifyPopupPorts,
    syncActionBadge,
    syncTasksViaNmh,
    startNmhPolling,
    stopNmhPolling,
    sendNmhRequest,
    notifyTaskTransitions,
    checkAndPerformAutoReload,
    get connectSeq() {
      return connectSeq;
    },
    set connectSeq(v) {
      connectSeq = v;
    },
    get firefoxWakePort() {
      return firefoxWakePort;
    },
    set firefoxWakePort(v) {
      firefoxWakePort = v;
    },
    get currentTheme() {
      return currentTheme;
    },
    set currentTheme(v) {
      currentTheme = v;
    },
    get currentPalette() {
      return currentPalette;
    },
    set currentPalette(v) {
      currentPalette = v;
    },
    get currentFontFamily() {
      return currentFontFamily;
    },
    set currentFontFamily(v) {
      currentFontFamily = v;
    },
    get currentDeletePreference() {
      return currentDeletePreference;
    },
    set currentDeletePreference(v) {
      currentDeletePreference = v;
    },
    onHandoffSettle,
    autoDetectAndSetToken,
    persistVolatileState,
    checkIfEdmRunning: () => checkIfEdmRunning(),
    connectWebSocket: (force, tok) => connectWebSocket(force, tok),
    checkNmhHealth: () => checkNmhHealth()
  };
  var { checkNmhHealth, wakeDesktop, connectWebSocketPromise, queryNmhRunning, checkIfEdmRunning } = createNmhHealth(bgCtx);
  var { connectWebSocket, startPingInterval, stopPingInterval } = createWsConnect(bgCtx);
  var { sendWsCreateTask, sendWsTaskAction, sendWsRefreshTask, sendWsProbeMedia } = createWsActions({
    getConnectionStatus: () => connectionStatus,
    setConnectionStatus: (v) => {
      connectionStatus = v;
    },
    isNmhBridgeActive: () => nmhBridgeActive,
    setNmhBridgeActive: (v) => {
      nmhBridgeActive = v;
    },
    getLatestTasks: () => latestTasks,
    setLatestTasks: (v) => {
      latestTasks = v;
    },
    getPopupPorts: () => popupPorts,
    wakeDesktop: (show) => wakeDesktop(show),
    isSocketAuthenticated: () => socketAuthenticated,
    getSocket: () => socket,
    connectWebSocketPromise,
    connectWebSocket,
    sendNmhRequest,
    startNmhPolling,
    syncTasksViaNmh,
    notifyPopupPorts
  }, pendingAcks);
  registerPopupPort({
    getConnectionStatus: () => connectionStatus,
    getLastWsError: () => lastWsError,
    isNmhBridgeActive: () => nmhBridgeActive,
    getLatestTasks: () => latestTasks,
    isSocketAuthenticated: () => socketAuthenticated,
    getSocket: () => socket,
    getCurrentTheme: () => currentTheme,
    getCurrentPalette: () => currentPalette,
    getCurrentFontFamily: () => currentFontFamily,
    startNmhPolling,
    stopNmhPolling,
    syncTasksViaNmh,
    sendWsCreateTask,
    sendWsTaskAction,
    wakeDesktop,
    connectWebSocket,
    notifyPopupPorts,
    sendNmhRequest,
    getActiveExtId,
    checkNmhHealth,
    checkIfEdmRunning,
    sendWsRefreshTask,
    getLatestLifecycleState: () => latestLifecycleState,
    getNmhHealth: () => nmhHealth,
    getLatestDiagnosticsReport: () => latestDiagnosticsReport,
    getCurrentEpoch: () => currentEpoch,
    getCurrentRev: () => currentRev
  }, popupPorts);
  var handledDownloadIds = /* @__PURE__ */ new Set();
  registerDownloadInterception({
    incHandoffs: () => {
      activeHandoffsCount++;
    },
    decHandoffs: () => {
      activeHandoffsCount = Math.max(0, activeHandoffsCount - 1);
    },
    getBypassNextDownload: () => bypassNextDownload,
    setBypassNextDownload: (v) => {
      bypassNextDownload = v;
    },
    markBypassUrl,
    consumeBypass,
    getSettingsHydrated: () => settingsHydrated,
    waitForSettingsHydrated: () => settingsReadyPromise,
    getCachedExtEnabled: () => cachedExtEnabled,
    getCachedInterceptionEnabled: () => cachedInterceptionEnabled,
    getCachedMinSizeKb: () => cachedMinSizeKb,
    getCachedExcludedDomains: () => cachedExcludedDomains,
    getCachedAllowedExtensions: () => cachedAllowedExtensions,
    isNmhBridgeActive: () => nmhBridgeActive,
    isSocketAuthenticated: () => socketAuthenticated,
    getSocket: () => socket,
    applyCachedSettings,
    persistVolatileState,
    onHandoffSettle,
    sendWsCreateTask,
    wakeDesktop
  }, handledDownloadIds, tabUrlByTab);
  chrome.storage.onChanged.addListener((changes, areaName) => {
    if (areaName !== "local") return;
    const patch = {};
    for (const key of [
      "edm_extension_enabled",
      "edm_interception_enabled",
      "edm_min_size",
      "edm_excluded_domains",
      "edm_file_extensions"
    ]) {
      if (key in changes) patch[key] = changes[key].newValue;
    }
    if (Object.keys(patch).length > 0) {
      applyCachedSettings(patch);
    }
    if (changes.edm_extension_enabled) {
      syncExtensionPowerBadge(cachedExtEnabled, syncActionBadge, () => cachedExtEnabled);
    }
  });
  registerRuntimeMessages({
    getBypassNextDownload: () => bypassNextDownload,
    setBypassNextDownload: (v) => {
      bypassNextDownload = v;
    },
    markBypassUrl,
    getConnectionStatus: () => connectionStatus,
    getLatestTasks: () => latestTasks,
    getCurrentTheme: () => currentTheme,
    getCurrentPalette: () => currentPalette,
    getCurrentFontFamily: () => currentFontFamily,
    isNmhBridgeActive: () => nmhBridgeActive,
    getSocket: () => socket,
    getWsUrl: () => WS_URL,
    sendWsCreateTask,
    sendWsRefreshTask,
    sendWsProbeMedia,
    wakeDesktop,
    connectWebSocket,
    loadTabMedia,
    withTabMediaLock,
    scheduleFindThumb,
    getToken,
    sendNmhRequest,
    autoDetectAndSetToken,
    persistVolatileState,
    syncActionBadge
  }, detectedMediaByTab, tabUrlByTab, tabMediaLocks);
  registerContextMenus({
    sendWsCreateTask,
    wakeDesktop,
    isNmhBridgeActive: () => nmhBridgeActive,
    isWsReady: () => Boolean(socket && socket.readyState === WebSocket.OPEN && socketAuthenticated),
    knownThumbsByKey,
    tabUrlByTab,
    detectedMediaByTab,
    withTabMediaLock,
    scheduleFindThumb,
    persistTabMedia
  });
  chrome.notifications.onClicked.addListener((notifId) => {
    if (notifId === "edm-wake-fail") {
      if (chrome.runtime.openOptionsPage) {
        chrome.runtime.openOptionsPage();
      }
    }
  });
  async function initOnStartup() {
    await hydrateVolatileState();
    const pref = await chrome.storage.local.get("edm_auto_reconnect");
    if (pref && pref.edm_auto_reconnect === false) {
      connectionStatus = "asleep";
      notifyPopupPorts();
      return;
    }
    const st = await checkIfEdmRunning();
    if (st.running) {
      if (st.token) {
        await chrome.storage.local.set({ edm_ws_token: st.token });
      }
      connectWebSocket();
    } else {
      connectionStatus = "asleep";
      notifyPopupPorts();
    }
  }
  initOnStartup();
  if (typeof chrome !== "undefined" && chrome.alarms) {
    chrome.alarms.create("edm-ws-keepalive", { periodInMinutes: 0.5 });
    chrome.alarms.onAlarm.addListener((alarm) => {
      if (alarm.name !== "edm-ws-keepalive") return;
      if (socket && socket.readyState === WebSocket.OPEN && socketAuthenticated) {
        try {
          socket.send(JSON.stringify({ type: "ping" }));
        } catch {
        }
        return;
      }
      if (nmhBridgeActive) {
        syncTasksViaNmh();
        return;
      }
      chrome.storage.local.get("edm_auto_reconnect").then((pref) => {
        if (pref && pref.edm_auto_reconnect === false) return;
        checkIfEdmRunning().then((st) => {
          if (st.running) {
            if (st.token) chrome.storage.local.set({ edm_ws_token: st.token });
            connectWebSocket(false, st.token);
          }
        });
      });
    });
  }
})();
