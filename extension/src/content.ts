// EDM Content Script — Media Sniffer, Floating Video Overlay & Bypass Coordinator

import { isVisibleElement, queryAllDeep } from "./utils/dom";
import {
  cleanMediaTitle,
  detectFormat,
  formatBytes,
  collectPageLinks,
  extractVideoPoster,
  type DetectedMedia,
  type CollectedPageLink,
} from "./content/mediaUtils";
import { ensureYoutubeCustomStyles } from "./content/youtubeStyles";
import { openSmartMenu } from "./content/smartMenu";

export type { DetectedMedia, CollectedPageLink };
// 1. Download Interception Bypass Coordinator (Alt / Shift Key)
let isAltPressed = false;

window.addEventListener("keydown", (e) => {
  if ((e.key === "Alt" || e.key === "Shift") && !isAltPressed) {
    isAltPressed = true;
    chrome.runtime.sendMessage({ action: "bypass_next" }).catch(() => {});
  }
});

window.addEventListener("keyup", (e) => {
  if (e.key === "Alt" || e.key === "Shift") {
    isAltPressed = false;
  }
});

window.addEventListener("click", (e) => {
  if (e.shiftKey || e.altKey) {
    chrome.runtime.sendMessage({ action: "bypass_next" }).catch(() => {});
    return;
  }
  // Automatically hand off clicked BitTorrent magnet links to EDM
  const link = (e.target as HTMLElement)?.closest?.("a");
  if (link && link.href && link.href.toLowerCase().startsWith("magnet:")) {
    e.preventDefault();
    chrome.runtime.sendMessage({
      action: "create_task",
      url: link.href,
      referrer: window.location.href,
    }).catch(() => {});
  }
}, true);

const detectedMediaMap = new Map<string, DetectedMedia>();
let isMediaReportPending = false;


function registerMedia(url: string, titleHint?: string, type: "video" | "audio" | "stream" = "video", duration?: number, quality?: string) {
  if (!url || typeof url !== "string") return;
  if (url.startsWith("data:") || url.length < 8) return;
  // Only catch video streams/files (ignore audio-only or non-video assets)
  if (type === "audio") return;
  const cleanPath = url.split("?")[0].toLowerCase();
  if (/\.(mp3|flac|wav|m4a|aac|ogg|opus|wma|png|jpe?g|gif|webp|svg|ico|css|js|ts|json|woff2?|ttf)$/.test(cleanPath)) {
    return;
  }
  if (detectedMediaMap.has(url)) return;

  const title = cleanMediaTitle(titleHint || document.title, url);
  const format = detectFormat(url);

  detectedMediaMap.set(url, {
    url,
    title,
    type,
    format,
    duration: duration && Number.isFinite(duration) ? Math.round(duration) : undefined,
    quality,
  });

  scheduleMediaReport();
}

function scheduleMediaReport() {
  if (isMediaReportPending) return;
  isMediaReportPending = true;
  setTimeout(() => {
    isMediaReportPending = false;
    const mediaList = Array.from(detectedMediaMap.values());
    if (mediaList.length > 0) {
      chrome.runtime.sendMessage({
        action: "media_detected",
        media: mediaList,
      }).catch(() => {});
    }
  }, 500);
}

// 3. Scan DOM for Media Elements and Streaming Sources (including Shadow DOM, lazy attributes, & meta tags)
function scanDOMForMedia() {
  const resolveUrl = (raw: string | null | undefined) => {
    const val = (raw || "").trim();
    if (!val || val.startsWith("blob:") || val.startsWith("data:")) return "";
    try {
      return new URL(val, window.location.href).href;
    } catch {
      return "";
    }
  };

  // A. Scan <video> elements (light + open shadow DOM)
  queryAllDeep<HTMLVideoElement>(document, "video").forEach((video) => {
    const title = video.getAttribute("title") || video.getAttribute("aria-label") || document.title;
    const quality = video.videoHeight ? `${video.videoHeight}p` : undefined;
    const candidates = [
      video.currentSrc,
      video.src,
      video.getAttribute("data-src"),
      video.getAttribute("data-video-url"),
      video.getAttribute("data-hls"),
      video.getAttribute("data-mp4"),
    ];
    for (const raw of candidates) {
      const url = resolveUrl(raw);
      if (url) registerMedia(url, title, "video", video.duration, quality);
    }

    video.querySelectorAll<HTMLSourceElement>("source").forEach((source) => {
      for (const raw of [source.src, source.getAttribute("data-src")]) {
        const url = resolveUrl(raw);
        if (url) registerMedia(url, title, "video", video.duration, quality);
      }
    });
  });

  // B. OpenGraph / Twitter player video meta tags on general sites
  document
    .querySelectorAll<HTMLMetaElement>(
      "meta[property='og:video'], meta[property='og:video:url'], meta[property='og:video:secure_url'], meta[name='twitter:player:stream']"
    )
    .forEach((meta) => {
      const url = resolveUrl(meta.content);
      if (url && /\.(mp4|mkv|webm|m3u8|mpd|mov|m4v)(\?|$)/i.test(url)) {
        registerMedia(url, document.title, "video");
      }
    });

  // C. Scan <a> links that directly point to video files/streams
  const videoLinkRegex = /\.(mp4|mkv|webm|m3u8|mpd|mov|m4v|flv|avi)(\?.*)?$/i;
  document.querySelectorAll<HTMLAnchorElement>("a[href]").forEach((link) => {
    const href = link.href;
    if (videoLinkRegex.test(href)) {
      registerMedia(href, link.innerText || link.getAttribute("title") || document.title, "video");
    }
  });
}

// 4. Clean up any legacy floating badges once on load
function cleanupFloatingBadges() {
  document.querySelectorAll(".edm-floating-media-badge, #edm-floating-overlay").forEach((el) => el.remove());
}
cleanupFloatingBadges();

// 5. Observers & Lifecycle Triggers (Debounced to ensure 60fps smooth scrolling)
let mutationThrottleTimer: any = null;
const mutationObserver = new MutationObserver(() => {
  if (mutationThrottleTimer) return;
  mutationThrottleTimer = setTimeout(() => {
    mutationThrottleTimer = null;
    scanDOMForMedia();
    injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
  }, 350);
});

mutationObserver.observe(document.documentElement, {
  childList: true,
  subtree: true,
});

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// 6. YOUTUBE QUICK DOWNLOAD PILL (NEXT TO SUBSCRIBE BUTTON)
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
let isYoutubePillEnabled = true;
let isMasterExtensionEnabled = true;
import {
  removeYoutubePill,
  injectYoutubePillIfNeeded,
  clearCachedStreamData,
} from "./content/youtubePill";

// Load user preference for YouTube pill & master extension toggle
chrome.storage.local.get(["edm_youtube_pill_enabled", "edm_extension_enabled"], (res) => {
  isMasterExtensionEnabled = res?.edm_extension_enabled !== false;
  isYoutubePillEnabled = res?.edm_youtube_pill_enabled !== false;
  if (!isMasterExtensionEnabled || !isYoutubePillEnabled) {
    removeYoutubePill();
  } else {
    injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
  }
});

chrome.storage.onChanged.addListener((changes, area) => {
  if (area === "local" && (changes.edm_youtube_pill_enabled || changes.edm_extension_enabled)) {
    if (changes.edm_youtube_pill_enabled) {
      isYoutubePillEnabled = changes.edm_youtube_pill_enabled.newValue !== false;
    }
    if (changes.edm_extension_enabled) {
      isMasterExtensionEnabled = changes.edm_extension_enabled.newValue !== false;
    }
    if (isMasterExtensionEnabled && isYoutubePillEnabled) {
      injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
    } else {
      removeYoutubePill();
    }
  }
});

window.addEventListener("DOMContentLoaded", () => {
  scanDOMForMedia();
  injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
});

window.addEventListener("load", () => {
  scanDOMForMedia();
  injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
});

setInterval(() => {
  if (document.visibilityState !== "visible") return;
  scanDOMForMedia();
  injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
}, 1500);


// Watch navigation events in YouTube SPA
window.addEventListener("yt-navigate-finish", () => {
  cleanupFloatingBadges();
  clearCachedStreamData();
  setTimeout(() => injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled), 700);
});
window.addEventListener("yt-page-data-updated", () => {
  cleanupFloatingBadges();
  clearCachedStreamData();
  setTimeout(() => injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled), 500);
});
window.addEventListener("popstate", () => {
  if (window.location.hostname.includes("youtube.com")) {
    cleanupFloatingBadges();
    clearCachedStreamData();
    setTimeout(() => injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled), 500);
  }
});

// 6b. Social Media Quick Download Buttons live in dedicated social-buttons.ts content script.



chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg?.type === "edm-videos") {
    const isInstagram = window.location.hostname.toLowerCase().includes("instagram.com");
    const list = queryAllDeep<HTMLVideoElement>(document, "video").map((v) => {
      const r = v.getBoundingClientRect();
      const w = Math.max(0, Math.min(r.right, window.innerWidth) - Math.max(r.left, 0));
      const h = Math.max(0, Math.min(r.bottom, window.innerHeight) - Math.max(r.top, 0));
      let frame: string | null = null;
      const captureCanvas = () => {
        if (v.readyState >= 2 && v.videoWidth > 0 && v.videoHeight > 0) {
          try {
            const c = document.createElement("canvas");
            c.width = 160;
            c.height = Math.max(60, Math.round((160 * v.videoHeight) / v.videoWidth));
            c.getContext("2d")?.drawImage(v, 0, 0, c.width, c.height);
            const d = c.toDataURL("image/jpeg", 0.7);
            if (d.startsWith("data:image/jpeg")) return d;
          } catch {
            // cross-origin video: use the poster instead
          }
        }
        return null;
      };
      if (isInstagram) {
        frame = captureCanvas();
      }
      const poster = isInstagram && frame ? "" : extractVideoPoster(v);
      if (!frame && poster.startsWith("data:image/jpeg")) frame = poster;
      if (!frame) frame = captureCanvas();
      return {
        src: v.currentSrc || v.src || "",
        poster: poster.startsWith("data:") ? "" : poster,
        frame,
        playing: !v.paused && w * h > 0,
        area: w * h,
        boxArea: Math.round(r.width * r.height),
      };
    });
    sendResponse(list);
    return true;
  }
  if (msg?.action === "collect_page_links") {
    sendResponse(collectPageLinks());
    return true;
  }
  if (msg?.action === "get_page_media_meta") {
    const videos = queryAllDeep<HTMLVideoElement>(document, "video").sort((a, b) => {
      if (a.paused !== b.paused) return a.paused ? 1 : -1;
      const ra = a.getBoundingClientRect();
      const rb = b.getBoundingClientRect();
      return rb.width * rb.height - ra.width * ra.height;
    });
    const bestVideo = videos.find(isVisibleElement) || videos[0];
    const videoPosters: Array<{ src: string; poster: string }> = [];
    for (const v of videos.slice(0, 12)) {
      const p = extractVideoPoster(v);
      if (p) videoPosters.push({ src: v.currentSrc || v.src || "", poster: p });
    }

    let poster = (bestVideo ? extractVideoPoster(bestVideo) : "") || videoPosters[0]?.poster || "";
    if (!poster) {
      const metaPoster =
        document.querySelector<HTMLMetaElement>(
          "meta[property='og:image'], meta[property='og:image:url'], meta[name='twitter:image']"
        )?.content ||
        document.querySelector<HTMLLinkElement>("link[rel='image_src']")?.href ||
        "";
      const isGenericSiteLogo =
        /favicon|apple-touch-icon|rsrc\.php|fb_icon|facebook\.com\/images|static\.cdninstagram|instagram\.com\/static|abs\.twimg\.com\/responsive-web|redditstatic\.com\/.*(favicon|icon|logo)|\/logo\./i.test(
          metaPoster
        );
      if (metaPoster && !isGenericSiteLogo) {
        poster = metaPoster;
      }
    }

    let videoRect: { left: number; top: number; width: number; height: number; vw: number; vh: number } | undefined;
    if (bestVideo) {
      const r = bestVideo.getBoundingClientRect();
      if (r.width >= 80 && r.height >= 50 && r.bottom > 0 && r.right > 0) {
        videoRect = {
          left: Math.max(0, r.left),
          top: Math.max(0, r.top),
          width: Math.min(window.innerWidth - Math.max(0, r.left), r.width),
          height: Math.min(window.innerHeight - Math.max(0, r.top), r.height),
          vw: window.innerWidth,
          vh: window.innerHeight,
        };
      }
    }

    const ogTitle = document.querySelector<HTMLMetaElement>("meta[property='og:title'], meta[name='twitter:title']")?.content?.trim();
    const rawDocTitle = (document.title || "").replace(/^\(\d+\)\s*/, "").trim();
    sendResponse({
      pageTitle: (ogTitle && ogTitle.length > 4 ? ogTitle : rawDocTitle) || rawDocTitle,
      poster,
      videoPosters,
      videoRect,
    });
    return true;
  }
});



