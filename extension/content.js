"use strict";
(() => {
  // src/utils/dom.ts
  function queryAllDeep(root, selector, out = []) {
    try {
      out.push(...Array.from(root.querySelectorAll(selector)));
    } catch {
    }
    const children = root.querySelectorAll("*");
    for (let i = 0; i < children.length; i++) {
      const sr = children[i].shadowRoot;
      if (sr) queryAllDeep(sr, selector, out);
    }
    return out;
  }
  function isVisibleElement(el) {
    if (!(el instanceof HTMLElement)) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 4 || r.height < 4) return false;
    const cs = window.getComputedStyle(el);
    return cs.display !== "none" && cs.visibility !== "hidden" && cs.opacity !== "0";
  }

  // src/content/mediaUtils.ts
  function cleanMediaTitle(raw, fallbackUrl) {
    if (raw && raw.trim().length > 1) {
      return raw.trim().replace(/[\\/:*?"<>|]/g, "_");
    }
    try {
      const u = new URL(fallbackUrl);
      const lastPart = u.pathname.split("/").pop() || "media";
      return decodeURIComponent(lastPart).replace(/[\\/:*?"<>|]/g, "_");
    } catch {
      return document.title.replace(/[\\/:*?"<>|]/g, "_") || "media_file";
    }
  }
  function detectFormat(url) {
    const clean = url.split("?")[0].toLowerCase();
    if (clean.endsWith(".m3u8")) return "HLS (m3u8)";
    if (clean.endsWith(".mpd")) return "DASH (mpd)";
    if (clean.endsWith(".mp4")) return "MP4";
    if (clean.endsWith(".webm")) return "WebM";
    if (clean.endsWith(".mkv")) return "MKV";
    if (clean.endsWith(".mov")) return "MOV";
    if (clean.endsWith(".ts")) return "TS Stream";
    if (clean.endsWith(".mp3")) return "MP3 Audio";
    if (clean.endsWith(".flac")) return "FLAC";
    if (clean.endsWith(".wav")) return "WAV";
    if (clean.endsWith(".m4a")) return "M4A";
    if (clean.endsWith(".aac")) return "AAC";
    if (url.includes("blob:")) return "Media Stream (Blob)";
    return "Media";
  }
  function extractLinkExtension(rawUrl) {
    const lower = rawUrl.toLowerCase();
    if (lower.startsWith("magnet:")) return "magnet";
    try {
      const pathname = new URL(rawUrl).pathname;
      const lastSeg = pathname.split("/").pop() || "";
      const dotIdx = lastSeg.lastIndexOf(".");
      if (dotIdx > 0 && dotIdx < lastSeg.length - 1) {
        const ext = lastSeg.slice(dotIdx).toLowerCase();
        if (/^\.[a-z0-9]{1,8}$/.test(ext)) return ext;
      }
    } catch {
    }
    return "";
  }
  function collectPageLinks() {
    const seen = /* @__PURE__ */ new Set();
    const results = [];
    const elements = document.querySelectorAll(
      "a[href], video[src], audio[src], source[src]"
    );
    elements.forEach((el) => {
      const rawUrl = el instanceof HTMLAnchorElement ? el.href : el.src || el.getAttribute("src") || "";
      const url = rawUrl.trim();
      if (!url || seen.has(url)) return;
      if (!/^(https?:\/\/|ftps?:\/\/|sftp:\/\/|magnet:)/i.test(url)) return;
      seen.add(url);
      const text = (el.textContent || el.getAttribute("title") || el.getAttribute("aria-label") || "").trim().replace(/\s+/g, " ").slice(0, 120);
      results.push({
        url,
        text,
        ext: extractLinkExtension(url)
      });
    });
    return results;
  }
  function extractVideoPoster(video) {
    const direct = video.getAttribute("poster") || "";
    if (direct) return direct;
    const semanticBox = video.closest(
      "[role='article'], shreddit-post, article, [data-pagelet], [data-testid='tweet'], section"
    );
    const boxes = [];
    if (semanticBox) boxes.push(semanticBox);
    let ancestor = video.parentElement;
    for (let i = 0; i < 6 && ancestor && ancestor !== document.body; i++) {
      boxes.push(ancestor);
      ancestor = ancestor.parentElement;
    }
    for (const box of boxes) {
      const imgs = queryAllDeep(box, "img");
      const siblingImg = imgs.find((im) => {
        const src = im.currentSrc || im.src || "";
        return src && !src.startsWith("data:") && (im.naturalWidth >= 140 || im.clientWidth >= 140);
      });
      if (siblingImg) return siblingImg.currentSrc || siblingImg.src || "";
    }
    if (video.readyState >= 2 && video.videoWidth > 0 && video.videoHeight > 0) {
      try {
        const w = 160;
        const h = Math.max(60, Math.round(w * video.videoHeight / video.videoWidth));
        const canvas = document.createElement("canvas");
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.drawImage(video, 0, 0, w, h);
          const dataUrl = canvas.toDataURL("image/jpeg", 0.72);
          if (dataUrl.startsWith("data:image/jpeg")) return dataUrl;
        }
      } catch {
      }
    }
    return "";
  }

  // src/content/youtubeStyles.ts
  function ensureYoutubeCustomStyles() {
    if (document.getElementById("edm-yt-styles")) return;
    const style = document.createElement("style");
    style.id = "edm-yt-styles";
    style.textContent = `
    /* Permanent suppression of any floating video overlay badges */
    .edm-floating-media-badge,
    #edm-floating-overlay,
    [class*="edm-floating"],
    .html5-video-player .edm-floating-media-badge,
    ytd-player .edm-floating-media-badge {
      display: none !important;
      opacity: 0 !important;
      pointer-events: none !important;
      visibility: hidden !important;
      width: 0 !important;
      height: 0 !important;
      position: absolute !important;
      left: -9999px !important;
      z-index: -9999 !important;
    }

    #edm-yt-download-pill {
      position: relative !important;
      display: inline-flex !important;
      align-items: center !important;
      vertical-align: middle !important;
      margin-left: 10px !important;
      max-width: none !important;
      flex-shrink: 0 !important;
      min-width: 0 !important;
    }

    #edm-yt-download-pill .edm-yt-dropdown-menu,
    .edm-yt-dropdown-menu {
      z-index: 2147483647 !important;
      width: 310px !important;
      min-width: 310px !important;
      max-width: 310px !important;
      box-sizing: border-box !important;
      overflow-x: hidden !important;
      background: linear-gradient(180deg, #181c24 0%, #0d1017 100%) !important;
      border: 1px solid rgba(255, 255, 255, 0.16) !important;
      border-radius: 12px !important;
      box-shadow: 0 12px 32px rgba(0, 0, 0, 0.8), inset 0 1px 0 rgba(255, 255, 255, 0.15) !important;
      padding: 10px !important;
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif !important;
    }

    .edm-yt-dropdown-menu:popover-open {
      display: flex !important;
      flex-direction: column !important;
      gap: 6px !important;
    }

    #edm-yt-download-pill .edm-yt-dropdown-menu::-webkit-scrollbar {
      width: 5px !important;
    }
    #edm-yt-download-pill .edm-yt-dropdown-menu::-webkit-scrollbar-thumb {
      background: rgba(255, 255, 255, 0.22) !important;
      border-radius: 4px !important;
    }

    #edm-yt-download-pill .edm-yt-header,
    .edm-yt-header {
      width: 288px !important;
      max-width: 288px !important;
      min-width: 0 !important;
      box-sizing: border-box !important;
      overflow: hidden !important;
      padding: 4px 8px 8px 8px !important;
      border-bottom: 1px solid rgba(255, 255, 255, 0.1) !important;
      margin-bottom: 4px !important;
    }

    #edm-yt-download-pill .edm-yt-title-text,
    .edm-yt-title-text {
      display: block !important;
      width: 272px !important;
      max-width: 272px !important;
      min-width: 0 !important;
      white-space: nowrap !important;
      overflow: hidden !important;
      text-overflow: ellipsis !important;
      font-size: 12px !important;
      font-weight: 700 !important;
      color: #ffffff !important;
      line-height: 1.3 !important;
      box-sizing: border-box !important;
      cursor: default !important;
    }

    #edm-yt-download-pill .edm-yt-subtitle,
    .edm-yt-subtitle {
      font-size: 10px !important;
      color: #3b82f6 !important;
      font-weight: 600 !important;
      margin-top: 2px !important;
      display: block !important;
      white-space: nowrap !important;
      overflow: hidden !important;
      text-overflow: ellipsis !important;
    }

    #edm-yt-download-pill .edm-yt-sec-header,
    .edm-yt-sec-header {
      font-size: 9.5px !important;
      font-weight: 700 !important;
      text-transform: uppercase !important;
      letter-spacing: 0.05em !important;
      color: #71717a !important;
      padding: 5px 8px 3px 8px !important;
      display: block !important;
      box-sizing: border-box !important;
    }

    #edm-yt-download-pill .edm-yt-menu-item,
    .edm-yt-menu-item {
      display: flex !important;
      align-items: center !important;
      gap: 10px !important;
      padding: 7px 10px !important;
      border-radius: 7px !important;
      cursor: pointer !important;
      background: transparent !important;
      width: 288px !important;
      max-width: 288px !important;
      box-sizing: border-box !important;
      min-width: 0 !important;
      overflow: hidden !important;
      transition: background 0.15s ease, transform 0.1s ease !important;
    }

    #edm-yt-download-pill .edm-yt-menu-item:hover,
    .edm-yt-menu-item:hover {
      background: rgba(59, 130, 246, 0.15) !important;
      transform: translateX(2px) !important;
    }

    #edm-yt-download-pill .edm-yt-item-text,
    .edm-yt-item-text {
      flex: 1 1 0% !important;
      min-width: 0 !important;
      max-width: 228px !important;
      overflow: hidden !important;
      box-sizing: border-box !important;
    }

    #edm-yt-download-pill .edm-yt-item-title,
    .edm-yt-item-title {
      font-size: 12px !important;
      font-weight: 600 !important;
      color: #f4f4f5 !important;
      white-space: nowrap !important;
      overflow: hidden !important;
      text-overflow: ellipsis !important;
      max-width: 228px !important;
      display: block !important;
      line-height: 1.3 !important;
    }

    #edm-yt-download-pill .edm-yt-item-subtitle,
    .edm-yt-item-subtitle {
      font-size: 10px !important;
      color: #8fa0be !important;
      white-space: nowrap !important;
      overflow: hidden !important;
      text-overflow: ellipsis !important;
      max-width: 228px !important;
      display: block !important;
      line-height: 1.2 !important;
      margin-top: 1px !important;
    }
  `;
    (document.head || document.documentElement).appendChild(style);
  }

  // src/content/smartMenu.ts
  function openSmartMenu(button, menu, onClose) {
    const GAP = 8;
    const EDGE = 8;
    menu.setAttribute("popover", "manual");
    Object.assign(menu.style, {
      position: "fixed",
      inset: "auto",
      margin: "0",
      boxSizing: "border-box",
      overflowY: "auto",
      overscrollBehavior: "contain"
    });
    menu.showPopover();
    function place() {
      const b = button.getBoundingClientRect();
      if (b.bottom < 0 || b.top > window.innerHeight) return close();
      const scroll = menu.scrollTop;
      menu.style.maxHeight = "none";
      const full = menu.offsetHeight;
      const below = window.innerHeight - b.bottom - GAP - EDGE;
      const above = b.top - GAP - EDGE;
      const up = full > below && above > below;
      const height = Math.min(full, Math.max(0, up ? above : below));
      const maxLeft = document.documentElement.clientWidth - menu.offsetWidth - EDGE;
      menu.style.maxHeight = `${height}px`;
      menu.style.top = `${up ? b.top - GAP - height : b.bottom + GAP}px`;
      menu.style.left = `${Math.max(EDGE, Math.min(b.left, maxLeft))}px`;
      menu.scrollTop = scroll;
    }
    let frame = 0;
    function update(e) {
      if (e?.target === menu || frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        place();
      });
    }
    function outside(e) {
      const path = e.composedPath();
      if (!path.includes(menu) && !path.includes(button)) close();
    }
    function esc(e) {
      if (e.key === "Escape") close();
    }
    function close() {
      cancelAnimationFrame(frame);
      window.removeEventListener("scroll", update, true);
      window.removeEventListener("resize", update);
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", esc, true);
      document.removeEventListener("yt-navigate-start", close);
      if (menu.matches(":popover-open")) menu.hidePopover();
      onClose?.();
    }
    window.addEventListener("scroll", update, true);
    window.addEventListener("resize", update);
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", esc, true);
    document.addEventListener("yt-navigate-start", close);
    place();
    return close;
  }

  // src/content/youtubePill.ts
  var pillAbortController = null;
  function removeYoutubePill() {
    pillAbortController?.abort();
    pillAbortController = null;
    document.querySelectorAll(".edm-yt-pill-wrapper").forEach((el) => el.remove());
    document.getElementById("edm-yt-dropdown-portal")?.remove();
  }
  var cachedStreamData = null;
  function injectYoutubePillIfNeeded(isMasterExtensionEnabled2 = true, isYoutubePillEnabled2 = true) {
    if (window.top !== window.self) return;
    if (!isMasterExtensionEnabled2 || !isYoutubePillEnabled2) {
      removeYoutubePill();
      return;
    }
    const isYouTube = window.location.hostname.includes("youtube.com");
    if (!isYouTube) return;
    const isWatch = window.location.pathname === "/watch" || window.location.pathname.startsWith("/shorts");
    if (!isWatch) {
      removeYoutubePill();
      return;
    }
    const existing = document.getElementById("edm-yt-download-pill");
    if (existing && document.body.contains(existing)) {
      return;
    }
    const subscribeContainer = document.querySelector("#owner #subscribe-button") || document.querySelector("ytd-watch-metadata #owner #subscribe-button") || document.querySelector("#subscribe-button-shape") || document.querySelector("ytd-reel-player-header-renderer #subscribe-button") || document.querySelector("#actions #subscribe-button") || document.querySelector("#owner #sponsor-button") || document.querySelector("#owner ytd-button-renderer");
    if (!subscribeContainer || !subscribeContainer.parentElement) {
      return;
    }
    const wrapper = document.createElement("div");
    wrapper.id = "edm-yt-download-pill";
    wrapper.className = "edm-yt-pill-wrapper";
    wrapper.style.display = "inline-flex";
    wrapper.style.alignItems = "center";
    wrapper.style.marginLeft = "10px";
    wrapper.style.verticalAlign = "middle";
    wrapper.style.position = "relative";
    wrapper.style.fontFamily = "Roboto, Arial, sans-serif";
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "edm-yt-pill-btn";
    btn.style.height = "36px";
    btn.style.padding = "0 14px";
    btn.style.borderRadius = "18px";
    btn.style.background = "linear-gradient(180deg, rgba(255, 255, 255, 0.12) 0%, rgba(255, 255, 255, 0.04) 100%), #141414";
    btn.style.border = "1px solid rgba(255, 255, 255, 0.18)";
    btn.style.boxShadow = "inset 0 1px 0 rgba(255, 255, 255, 0.2), 0 2px 6px rgba(0, 0, 0, 0.5)";
    btn.style.color = "#f1f1f1";
    btn.style.fontSize = "13px";
    btn.style.fontWeight = "600";
    btn.style.cursor = "pointer";
    btn.style.display = "inline-flex";
    btn.style.alignItems = "center";
    btn.style.gap = "7px";
    btn.style.transition = "all 0.15s cubic-bezier(0.16, 1, 0.3, 1)";
    btn.style.userSelect = "none";
    btn.innerHTML = `
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#3b82f6" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" style="flex-shrink:0;">
      <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
      <polyline points="7 10 12 15 17 10"></polyline>
      <line x1="12" y1="15" x2="12" y2="3"></line>
    </svg>
    <span class="edm-yt-btn-label">Download</span>
    <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" style="opacity: 0.7; margin-left: 1px;">
      <polyline points="6 9 12 15 18 9"></polyline>
    </svg>
  `;
    ensureYoutubeCustomStyles();
    pillAbortController?.abort();
    pillAbortController = new AbortController();
    const { signal } = pillAbortController;
    document.getElementById("edm-yt-dropdown-portal")?.remove();
    const menu = document.createElement("div");
    menu.id = "edm-yt-dropdown-portal";
    menu.className = "edm-yt-dropdown-menu";
    menu.setAttribute("popover", "manual");
    menu.style.setProperty("width", "310px", "important");
    menu.style.setProperty("min-width", "310px", "important");
    menu.style.setProperty("max-width", "310px", "important");
    menu.style.setProperty("overflow-x", "hidden", "important");
    menu.style.background = "linear-gradient(180deg, #181c24 0%, #0d1017 100%)";
    menu.style.border = "1px solid rgba(255, 255, 255, 0.16)";
    menu.style.borderRadius = "12px";
    menu.style.boxShadow = "0 12px 32px rgba(0, 0, 0, 0.8), inset 0 1px 0 rgba(255, 255, 255, 0.15)";
    menu.style.padding = "10px";
    menu.style.color = "#f4f4f5";
    menu.style.backdropFilter = "blur(14px)";
    let closeMenu = null;
    signal.addEventListener("abort", () => closeMenu?.());
    window.addEventListener(
      "message",
      (event) => {
        if (event.source === window && event.origin === window.location.origin && event.data?.type === "EDM_STREAM_DATA_RESPONSE" && event.data?.payload) {
          cachedStreamData = event.data.payload;
        }
      },
      { signal }
    );
    function getCleanVideoTitle() {
      const titleEl = document.querySelector("h1.ytd-watch-metadata yt-formatted-string") || document.querySelector("h1.title yt-formatted-string") || document.querySelector("#title h1");
      if (titleEl && titleEl.textContent && titleEl.textContent.trim().length > 1) {
        return titleEl.textContent.trim().replace(/[\\/:*?"<>|]/g, "_");
      }
      return document.title.replace(" - YouTube", "").trim().replace(/[\\/:*?"<>|]/g, "_") || "YouTube_Video";
    }
    function extractStreamingDataFromDOM() {
      try {
        const scripts = Array.from(document.scripts);
        for (const script of scripts) {
          const text = script.textContent;
          if (!text || text.length < 50) continue;
          if (text.includes("ytInitialPlayerResponse")) {
            const m = text.match(/ytInitialPlayerResponse\s*=\s*(\{.+?\});/s) || text.match(/var\s+ytInitialPlayerResponse\s*=\s*(\{.+?\});/s) || text.match(/ytInitialPlayerResponse\s*=\s*(\{.+\})/);
            if (m && m[1]) {
              try {
                const obj = JSON.parse(m[1]);
                if (obj?.streamingData) return obj.streamingData;
              } catch {
              }
            }
          }
          if (text.includes('"streamingData"')) {
            const m = text.match(/"streamingData"\s*:\s*(\{.+?\})\s*,\s*"playbackTracking"/s) || text.match(/"streamingData"\s*:\s*(\{.+?\})\s*,\s*"/s);
            if (m && m[1]) {
              try {
                const obj = JSON.parse(m[1]);
                if (obj?.formats || obj?.adaptiveFormats) return obj;
              } catch {
              }
            }
          }
        }
      } catch {
      }
      return null;
    }
    function requestPageStreamData() {
      const immediate = extractStreamingDataFromDOM();
      if (immediate) {
        return Promise.resolve(immediate);
      }
      return new Promise((resolve) => {
        let resolved = false;
        const handler = (event) => {
          if (event.source === window && event.origin === window.location.origin && event.data?.type === "EDM_STREAM_DATA_RESPONSE") {
            window.removeEventListener("message", handler);
            if (!resolved) {
              resolved = true;
              resolve(event.data.payload || extractStreamingDataFromDOM());
            }
          }
        };
        window.addEventListener("message", handler);
        window.postMessage({ type: "EDM_REQUEST_STREAM_DATA" }, window.location.origin);
        setTimeout(() => {
          window.removeEventListener("message", handler);
          if (!resolved) {
            resolved = true;
            resolve(extractStreamingDataFromDOM());
          }
        }, 350);
      });
    }
    async function triggerDownload(formatTag, customTitleSuffix, isAudio = false) {
      const title = getCleanVideoTitle();
      const ext = isAudio ? formatTag.includes("m4a") ? "m4a" : "mp3" : "mp4";
      const filename = `${title}${customTitleSuffix}.${ext}`;
      const label = btn.querySelector(".edm-yt-btn-label");
      if (label) {
        label.textContent = "Adding...";
        label.style.color = "#60a5fa";
      }
      const cleanWatchUrl = window.location.href.split("#")[0];
      const downloadUrl = isAudio ? `${cleanWatchUrl}#${formatTag || "audio"}` : formatTag ? `${cleanWatchUrl}#${formatTag}` : cleanWatchUrl;
      chrome.runtime.sendMessage(
        {
          action: "create_task",
          url: downloadUrl,
          filename,
          referrer: window.location.href
        },
        (resp) => {
          if (label) {
            if (resp && resp.ok) {
              label.textContent = "Added \u2713";
              label.style.color = "#34d399";
            } else {
              label.textContent = resp?.error || "Error";
              label.style.color = "#f87171";
            }
            setTimeout(() => {
              label.textContent = "Download";
              label.style.color = "";
            }, 2500);
          }
        }
      );
      closeMenu?.();
    }
    function createMenuItem(iconSvg, title, subtitle, onClick) {
      const item = document.createElement("div");
      item.className = "edm-yt-menu-item";
      item.style.setProperty("width", "100%", "important");
      item.style.setProperty("max-width", "288px", "important");
      item.style.setProperty("box-sizing", "border-box", "important");
      item.style.setProperty("min-width", "0", "important");
      item.style.setProperty("overflow", "hidden", "important");
      const iconBox = document.createElement("div");
      iconBox.setAttribute("style", "width: 26px; height: 26px; border-radius: 6px; background: rgba(255,255,255,0.06); display: flex; align-items: center; justify-content: center; flex-shrink: 0;");
      try {
        const parsedSvg = new DOMParser().parseFromString(iconSvg, "image/svg+xml").documentElement;
        if (parsedSvg && parsedSvg.tagName.toLowerCase() === "svg") {
          iconBox.appendChild(document.importNode(parsedSvg, true));
        }
      } catch {
      }
      const textBox = document.createElement("div");
      textBox.className = "edm-yt-item-text";
      textBox.setAttribute("style", "flex: 1 1 0%; min-width: 0; max-width: 228px; overflow: hidden; box-sizing: border-box;");
      const titleEl = document.createElement("span");
      titleEl.className = "edm-yt-item-title";
      titleEl.setAttribute("style", "display: block; font-size: 12px; font-weight: 600; color: #f4f4f5; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 228px;");
      titleEl.textContent = title;
      titleEl.title = title;
      const subtitleEl = document.createElement("span");
      subtitleEl.className = "edm-yt-item-subtitle";
      subtitleEl.setAttribute("style", "display: block; font-size: 10px; color: #8fa0be; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 228px; margin-top: 1px;");
      subtitleEl.textContent = subtitle;
      subtitleEl.title = subtitle;
      textBox.append(titleEl, subtitleEl);
      item.append(iconBox, textBox);
      item.addEventListener("click", (e) => {
        e.stopPropagation();
        onClick();
      });
      return item;
    }
    function renderMenuContent(streamData) {
      menu.replaceChildren();
      const header = document.createElement("div");
      header.className = "edm-yt-header";
      header.style.setProperty("width", "100%", "important");
      header.style.setProperty("max-width", "288px", "important");
      header.style.setProperty("box-sizing", "border-box", "important");
      header.style.setProperty("overflow", "hidden", "important");
      const rawTitle = getCleanVideoTitle();
      const titleEl = document.createElement("div");
      titleEl.className = "edm-yt-title-text";
      titleEl.style.setProperty("display", "block", "important");
      titleEl.style.setProperty("width", "272px", "important");
      titleEl.style.setProperty("max-width", "272px", "important");
      titleEl.style.setProperty("min-width", "0", "important");
      titleEl.style.setProperty("white-space", "nowrap", "important");
      titleEl.style.setProperty("overflow", "hidden", "important");
      titleEl.style.setProperty("text-overflow", "ellipsis", "important");
      titleEl.textContent = rawTitle;
      titleEl.title = rawTitle;
      header.appendChild(titleEl);
      menu.appendChild(header);
      const videoSecTitle = document.createElement("div");
      videoSecTitle.className = "edm-yt-sec-header";
      videoSecTitle.textContent = "Video Qualities";
      menu.appendChild(videoSecTitle);
      const videoIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#60a5fa" stroke-width="2.2"><rect x="2" y="2" width="20" height="20" rx="2.18"></rect><line x1="7" y1="2" x2="7" y2="22"></line><line x1="17" y1="2" x2="17" y2="22"></line><line x1="2" y1="12" x2="22" y2="12"></line></svg>`;
      menu.appendChild(
        createMenuItem(videoIcon, "Best Available Quality", "Auto-select maximum resolution + audio", () => {
          triggerDownload("", "");
        })
      );
      const formats = streamData && Array.isArray(streamData.formats) ? streamData.formats : [];
      const adaptive = streamData && Array.isArray(streamData.adaptiveFormats) ? streamData.adaptiveFormats : [];
      const allFormats = [...formats, ...adaptive];
      const qualityTiers = [
        {
          tag: "4320p",
          title: "8K Ultra HD (4320p)",
          minH: 4320,
          maxH: 9999,
          suffix: " [4320p 8K]",
          defaultSub: "Supreme 8K resolution (Max fidelity)"
        },
        {
          tag: "2160p",
          title: "4K Ultra HD (2160p)",
          minH: 2160,
          maxH: 4319,
          suffix: " [2160p 4K]",
          defaultSub: "Ultra-crisp 2160p (Max detail)"
        },
        {
          tag: "1440p",
          title: "2K Quad HD (1440p)",
          minH: 1440,
          maxH: 2159,
          suffix: " [1440p 2K]",
          defaultSub: "High-res 1440p (Sharp detail)"
        },
        {
          tag: "1080p",
          title: "1080p Full HD",
          minH: 1080,
          maxH: 1439,
          suffix: " [1080p]",
          defaultSub: "Crisp 1080p MP4 with merged audio"
        },
        {
          tag: "720p",
          title: "720p HD",
          minH: 720,
          maxH: 1079,
          suffix: " [720p]",
          defaultSub: "Standard 720p MP4 (Fast download)"
        },
        {
          tag: "480p",
          title: "480p Standard",
          minH: 480,
          maxH: 719,
          suffix: " [480p]",
          defaultSub: "Standard 480p MP4"
        },
        {
          tag: "360p",
          title: "360p Medium",
          minH: 360,
          maxH: 479,
          suffix: " [360p]",
          defaultSub: "Standard 360p MP4 (Data saver)"
        },
        {
          tag: "240p",
          title: "240p Low Quality",
          minH: 240,
          maxH: 359,
          suffix: " [240p]",
          defaultSub: "Low bandwidth 240p stream"
        },
        {
          tag: "144p",
          title: "144p Data Saver",
          minH: 144,
          maxH: 239,
          suffix: " [144p]",
          defaultSub: "Minimum file size 144p stream"
        }
      ];
      if (allFormats.length > 0) {
        for (const tier of qualityTiers) {
          const matched = allFormats.filter((f) => {
            if (f.height && f.height >= tier.minH && f.height <= tier.maxH) return true;
            if (f.qualityLabel && f.qualityLabel.includes(tier.tag)) return true;
            return false;
          });
          if (matched.length > 0) {
            const best = matched.reduce((prev, cur) => {
              const prevLen = parseInt(prev.contentLength || "0", 10);
              const curLen = parseInt(cur.contentLength || "0", 10);
              return curLen >= prevLen ? cur : prev;
            }, matched[0]);
            const fpsStr = best.fps && best.fps > 30 ? ` \u2022 ${best.fps}fps` : "";
            const sub = `${tier.defaultSub}${fpsStr}`;
            menu.appendChild(
              createMenuItem(videoIcon, tier.title, sub, () => {
                triggerDownload(tier.tag, tier.suffix);
              })
            );
          }
        }
      } else {
        menu.appendChild(
          createMenuItem(
            videoIcon,
            "Scanning video qualities...",
            "Detecting streams for this video...",
            () => {
              triggerDownload("", "");
            }
          )
        );
      }
      const audioSecTitle = document.createElement("div");
      audioSecTitle.className = "edm-yt-sec-header";
      audioSecTitle.style.borderTop = "1px solid rgba(255, 255, 255, 0.08)";
      audioSecTitle.style.marginTop = "4px";
      audioSecTitle.textContent = "Audio Only";
      menu.appendChild(audioSecTitle);
      const audioIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#34d399" stroke-width="2.2"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle></svg>`;
      menu.appendChild(
        createMenuItem(
          audioIcon,
          "Extract Audio (MP3)",
          "Universal MP3 at highest bitrate",
          () => {
            triggerDownload("audio", "", true);
          }
        )
      );
      menu.appendChild(
        createMenuItem(
          audioIcon,
          "Extract Audio (M4A)",
          "Original AAC/M4A sound stream",
          () => {
            triggerDownload("m4a", "", true);
          }
        )
      );
    }
    async function updateMenuWithStreamingData() {
      try {
        const data = await requestPageStreamData();
        if (data) {
          cachedStreamData = data;
          if (closeMenu) {
            closeMenu();
            renderMenuContent(data);
            closeMenu = openSmartMenu(btn, menu, () => {
              closeMenu = null;
            });
          }
        }
      } catch {
      }
    }
    btn.addEventListener("click", (e) => {
      e.stopPropagation();
      e.preventDefault();
      if (closeMenu) {
        closeMenu();
        return;
      }
      if (!cachedStreamData) {
        cachedStreamData = extractStreamingDataFromDOM();
      }
      renderMenuContent(cachedStreamData);
      closeMenu = openSmartMenu(btn, menu, () => {
        closeMenu = null;
      });
      updateMenuWithStreamingData();
    });
    btn.addEventListener("mouseenter", () => {
      btn.style.background = "linear-gradient(180deg, rgba(255, 255, 255, 0.2) 0%, rgba(255, 255, 255, 0.06) 100%), #1e1e1e";
      btn.style.borderColor = "#3b82f6";
      btn.style.transform = "translateY(-1px)";
      if (!cachedStreamData) {
        cachedStreamData = extractStreamingDataFromDOM();
      }
      if (!cachedStreamData) {
        requestPageStreamData().then((data) => {
          if (data) cachedStreamData = data;
        }).catch(() => {
        });
      }
    });
    btn.addEventListener("mouseleave", () => {
      btn.style.background = "linear-gradient(180deg, rgba(255, 255, 255, 0.12) 0%, rgba(255, 255, 255, 0.04) 100%), #141414";
      btn.style.borderColor = "rgba(255, 255, 255, 0.18)";
      btn.style.transform = "translateY(0)";
    });
    wrapper.appendChild(btn);
    (document.documentElement || document.body).appendChild(menu);
    subscribeContainer.insertAdjacentElement("afterend", wrapper);
  }
  function clearCachedStreamData() {
    cachedStreamData = null;
  }

  // src/content.ts
  var INTERCEPTED_LINK_SCHEME_RE = /^(magnet:|ftps?:\/\/|sftp:\/\/)/i;
  window.addEventListener("click", (e) => {
    const link = e.target?.closest?.("a");
    if (e.shiftKey || e.altKey) {
      if (link && link.href) {
        chrome.runtime.sendMessage({ action: "bypass_next", url: link.href }).catch(() => {
        });
      }
      return;
    }
    if (link && link.href && INTERCEPTED_LINK_SCHEME_RE.test(link.href)) {
      e.preventDefault();
      chrome.runtime.sendMessage({
        action: "create_task",
        url: link.href,
        referrer: window.location.href
      }).catch(() => {
      });
    }
  }, true);
  var detectedMediaMap = /* @__PURE__ */ new Map();
  var isMediaReportPending = false;
  var AUDIO_EXT_RE = /\.(mp3|flac|wav|m4a|aac|ogg|opus|wma)$/;
  var IGNORED_ASSET_EXT_RE = /\.(png|jpe?g|gif|webp|svg|ico|css|js|mjs|cjs|json|map|woff2?|ttf|otf|eot)$/;
  function registerMedia(url, titleHint, type = "video", duration, quality) {
    if (!url || typeof url !== "string") return;
    if (url.startsWith("data:") || url.length < 8) return;
    const cleanPath = url.split("?")[0].toLowerCase();
    if (IGNORED_ASSET_EXT_RE.test(cleanPath)) {
      return;
    }
    if (detectedMediaMap.has(url)) return;
    const resolvedType = type === "audio" || AUDIO_EXT_RE.test(cleanPath) ? "audio" : type;
    const title = cleanMediaTitle(titleHint || document.title, url);
    const format = detectFormat(url);
    detectedMediaMap.set(url, {
      url,
      title,
      type: resolvedType,
      format,
      duration: duration && Number.isFinite(duration) ? Math.round(duration) : void 0,
      quality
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
          media: mediaList
        }).catch(() => {
        });
      }
    }, 500);
  }
  function scanDOMForMedia() {
    const resolveUrl = (raw) => {
      const val = (raw || "").trim();
      if (!val || val.startsWith("blob:") || val.startsWith("data:")) return "";
      try {
        return new URL(val, window.location.href).href;
      } catch {
        return "";
      }
    };
    queryAllDeep(document, "video").forEach((video) => {
      const title = video.getAttribute("title") || video.getAttribute("aria-label") || document.title;
      const quality = video.videoHeight ? `${video.videoHeight}p` : void 0;
      const candidates = [
        video.currentSrc,
        video.src,
        video.getAttribute("data-src"),
        video.getAttribute("data-video-url"),
        video.getAttribute("data-hls"),
        video.getAttribute("data-mp4")
      ];
      for (const raw of candidates) {
        const url = resolveUrl(raw);
        if (url) registerMedia(url, title, "video", video.duration, quality);
      }
      video.querySelectorAll("source").forEach((source) => {
        for (const raw of [source.src, source.getAttribute("data-src")]) {
          const url = resolveUrl(raw);
          if (url) registerMedia(url, title, "video", video.duration, quality);
        }
      });
    });
    queryAllDeep(document, "audio").forEach((audio) => {
      const title = audio.getAttribute("title") || audio.getAttribute("aria-label") || document.title;
      for (const raw of [audio.currentSrc, audio.src, audio.getAttribute("data-src")]) {
        const url = resolveUrl(raw);
        if (url) registerMedia(url, title, "audio", audio.duration);
      }
      audio.querySelectorAll("source").forEach((source) => {
        for (const raw of [source.src, source.getAttribute("data-src")]) {
          const url = resolveUrl(raw);
          if (url) registerMedia(url, title, "audio", audio.duration);
        }
      });
    });
    document.querySelectorAll(
      "meta[property='og:video'], meta[property='og:video:url'], meta[property='og:video:secure_url'], meta[name='twitter:player:stream']"
    ).forEach((meta) => {
      const url = resolveUrl(meta.content);
      if (url && /\.(mp4|mkv|webm|m3u8|mpd|mov|m4v|ts)(\?|$)/i.test(url)) {
        registerMedia(url, document.title, "video");
      }
    });
    const mediaLinkRegex = /\.(mp4|mkv|webm|m3u8|mpd|mov|m4v|flv|avi|ts|mp3|flac|wav|m4a|aac|ogg|opus|wma)(\?.*)?$/i;
    document.querySelectorAll("a[href]").forEach((link) => {
      const href = link.href;
      if (mediaLinkRegex.test(href)) {
        const type = AUDIO_EXT_RE.test(href.split("?")[0].toLowerCase()) ? "audio" : "video";
        registerMedia(href, link.innerText || link.getAttribute("title") || document.title, type);
      }
    });
  }
  function cleanupFloatingBadges() {
    document.querySelectorAll(".edm-floating-media-badge, #edm-floating-overlay").forEach((el) => el.remove());
  }
  cleanupFloatingBadges();
  var mutationThrottleTimer = null;
  var mutationObserver = new MutationObserver(() => {
    if (document.visibilityState !== "visible") return;
    if (mutationThrottleTimer) return;
    mutationThrottleTimer = setTimeout(() => {
      mutationThrottleTimer = null;
      if (document.visibilityState !== "visible") return;
      scanDOMForMedia();
      injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
    }, 350);
  });
  mutationObserver.observe(document.documentElement, {
    childList: true,
    subtree: true
  });
  var isYoutubePillEnabled = true;
  var isMasterExtensionEnabled = true;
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
  var scanIntervalTimer = null;
  function startScanInterval() {
    if (scanIntervalTimer || document.visibilityState !== "visible") return;
    scanIntervalTimer = setInterval(() => {
      if (document.visibilityState !== "visible") {
        stopScanInterval();
        return;
      }
      scanDOMForMedia();
      injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
    }, 1500);
  }
  function stopScanInterval() {
    if (scanIntervalTimer) {
      clearInterval(scanIntervalTimer);
      scanIntervalTimer = null;
    }
  }
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") {
      scanDOMForMedia();
      injectYoutubePillIfNeeded(isMasterExtensionEnabled, isYoutubePillEnabled);
      startScanInterval();
    } else {
      stopScanInterval();
    }
  });
  window.addEventListener("pagehide", stopScanInterval);
  window.addEventListener("pageshow", () => {
    if (document.visibilityState === "visible") startScanInterval();
  });
  startScanInterval();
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
  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (msg?.type === "edm-videos") {
      const isInstagram = window.location.hostname.toLowerCase().includes("instagram.com");
      const list = queryAllDeep(document, "video").map((v) => {
        const r = v.getBoundingClientRect();
        const w = Math.max(0, Math.min(r.right, window.innerWidth) - Math.max(r.left, 0));
        const h = Math.max(0, Math.min(r.bottom, window.innerHeight) - Math.max(r.top, 0));
        let frame = null;
        const captureCanvas = () => {
          if (v.readyState >= 2 && v.videoWidth > 0 && v.videoHeight > 0) {
            try {
              const c = document.createElement("canvas");
              c.width = 160;
              c.height = Math.max(60, Math.round(160 * v.videoHeight / v.videoWidth));
              c.getContext("2d")?.drawImage(v, 0, 0, c.width, c.height);
              const d = c.toDataURL("image/jpeg", 0.7);
              if (d.startsWith("data:image/jpeg")) return d;
            } catch {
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
          boxArea: Math.round(r.width * r.height)
        };
      });
      if (list.length === 0) {
        if (window.top !== window.self) {
          return false;
        }
        setTimeout(() => sendResponse(list), 80);
        return true;
      }
      sendResponse(list);
      return true;
    }
    if (msg?.action === "collect_page_links") {
      sendResponse(collectPageLinks());
      return true;
    }
    if (msg?.action === "get_page_media_meta") {
      const videos = queryAllDeep(document, "video").sort((a, b) => {
        if (a.paused !== b.paused) return a.paused ? 1 : -1;
        const ra = a.getBoundingClientRect();
        const rb = b.getBoundingClientRect();
        return rb.width * rb.height - ra.width * ra.height;
      });
      const bestVideo = videos.find(isVisibleElement) || videos[0];
      const videoPosters = [];
      for (const v of videos.slice(0, 12)) {
        const p = extractVideoPoster(v);
        if (p) videoPosters.push({ src: v.currentSrc || v.src || "", poster: p });
      }
      let poster = (bestVideo ? extractVideoPoster(bestVideo) : "") || videoPosters[0]?.poster || "";
      if (!poster) {
        const metaPoster = document.querySelector(
          "meta[property='og:image'], meta[property='og:image:url'], meta[name='twitter:image']"
        )?.content || document.querySelector("link[rel='image_src']")?.href || "";
        const isGenericSiteLogo = /favicon|apple-touch-icon|rsrc\.php|fb_icon|facebook\.com\/images|static\.cdninstagram|instagram\.com\/static|abs\.twimg\.com\/responsive-web|redditstatic\.com\/.*(favicon|icon|logo)|\/logo\./i.test(
          metaPoster
        );
        if (metaPoster && !isGenericSiteLogo) {
          poster = metaPoster;
        }
      }
      let videoRect;
      if (bestVideo) {
        const r = bestVideo.getBoundingClientRect();
        if (r.width >= 80 && r.height >= 50 && r.bottom > 0 && r.right > 0) {
          videoRect = {
            left: Math.max(0, r.left),
            top: Math.max(0, r.top),
            width: Math.min(window.innerWidth - Math.max(0, r.left), r.width),
            height: Math.min(window.innerHeight - Math.max(0, r.top), r.height),
            vw: window.innerWidth,
            vh: window.innerHeight
          };
        }
      }
      const ogTitle = document.querySelector("meta[property='og:title'], meta[name='twitter:title']")?.content?.trim();
      const rawDocTitle = (document.title || "").replace(/^\(\d+\)\s*/, "").trim();
      sendResponse({
        pageTitle: (ogTitle && ogTitle.length > 4 ? ogTitle : rawDocTitle) || rawDocTitle,
        poster,
        videoPosters,
        videoRect
      });
      return true;
    }
  });
})();
