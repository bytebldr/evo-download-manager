import { formatBytes } from "./mediaUtils";
import { ensureYoutubeCustomStyles } from "./youtubeStyles";
import { openSmartMenu } from "./smartMenu";
let pillAbortController: AbortController | null = null;


export function removeYoutubePill() {
  pillAbortController?.abort();
  pillAbortController = null;
  document.querySelectorAll(".edm-yt-pill-wrapper").forEach((el) => el.remove());
  document.getElementById("edm-yt-dropdown-portal")?.remove();
}


let cachedStreamData: any = null;



export function injectYoutubePillIfNeeded(
  isMasterExtensionEnabled = true,
  isYoutubePillEnabled = true
) {
  if (window.top !== window.self) return;
  if (!isMasterExtensionEnabled || !isYoutubePillEnabled) {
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

  // Check if pill already exists on page and is still connected
  const existing = document.getElementById("edm-yt-download-pill");
  if (existing && document.body.contains(existing)) {
    return;
  }

  // Find Subscribe button container on watch page or shorts
  const subscribeContainer =
    document.querySelector("#owner #subscribe-button") ||
    document.querySelector("ytd-watch-metadata #owner #subscribe-button") ||
    document.querySelector("#subscribe-button-shape") ||
    document.querySelector("ytd-reel-player-header-renderer #subscribe-button") ||
    document.querySelector("#actions #subscribe-button") ||
    document.querySelector("#owner #sponsor-button") ||
    document.querySelector("#owner ytd-button-renderer");

  if (!subscribeContainer || !subscribeContainer.parentElement) {
    return;
  }

  // Create wrapper
  const wrapper = document.createElement("div");
  wrapper.id = "edm-yt-download-pill";
  wrapper.className = "edm-yt-pill-wrapper";
  wrapper.style.display = "inline-flex";
  wrapper.style.alignItems = "center";
  wrapper.style.marginLeft = "10px";
  wrapper.style.verticalAlign = "middle";
  wrapper.style.position = "relative";
  wrapper.style.fontFamily = "Roboto, Arial, sans-serif";

  // Create button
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

  // Dropdown menu (Top-layer popover portal immune to YouTube parent overflow/contain)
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

  let closeMenu: (() => void) | null = null;
  signal.addEventListener("abort", () => closeMenu?.());

  function getCleanVideoTitle(): string {
    const titleEl =
      document.querySelector("h1.ytd-watch-metadata yt-formatted-string") ||
      document.querySelector("h1.title yt-formatted-string") ||
      document.querySelector("#title h1");
    if (titleEl && titleEl.textContent && titleEl.textContent.trim().length > 1) {
      return titleEl.textContent.trim().replace(/[\\/:*?"<>|]/g, "_");
    }
    return document.title.replace(" - YouTube", "").trim().replace(/[\\/:*?"<>|]/g, "_") || "YouTube_Video";
  }

  function extractStreamingDataFromDOM(): any {
    try {
      // 1. Check if yt-main.js cached data in DOM
      const cacheEl = document.getElementById("edm-yt-stream-cache");
      if (cacheEl) {
        const streamAttr = cacheEl.getAttribute("data-stream");
        if (streamAttr) {
          const parsed = JSON.parse(streamAttr);
          if (parsed?.formats || parsed?.adaptiveFormats) {
            return parsed;
          }
        }
      }

      // 2. Scan document.scripts for embedded player response (Synchronous, zero CSP violation)
      const scripts = Array.from(document.scripts);
      for (const script of scripts) {
        const text = script.textContent;
        if (!text || text.length < 50) continue;

        if (text.includes("ytInitialPlayerResponse")) {
          const m =
            text.match(/ytInitialPlayerResponse\s*=\s*(\{.+?\});/s) ||
            text.match(/var\s+ytInitialPlayerResponse\s*=\s*(\{.+?\});/s) ||
            text.match(/ytInitialPlayerResponse\s*=\s*(\{.+\})/);
          if (m && m[1]) {
            try {
              const obj = JSON.parse(m[1]);
              if (obj?.streamingData) return obj.streamingData;
            } catch {}
          }
        }

        if (text.includes('"streamingData"')) {
          const m =
            text.match(/"streamingData"\s*:\s*(\{.+?\})\s*,\s*"playbackTracking"/s) ||
            text.match(/"streamingData"\s*:\s*(\{.+?\})\s*,\s*"/s);
          if (m && m[1]) {
            try {
              const obj = JSON.parse(m[1]);
              if (obj?.formats || obj?.adaptiveFormats) return obj;
            } catch {}
          }
        }
      }
    } catch {}
    return null;
  }

  function requestPageStreamData(): Promise<any> {
    const immediate = extractStreamingDataFromDOM();
    if (immediate) {
      return Promise.resolve(immediate);
    }

    return new Promise((resolve) => {
      let resolved = false;
      const handler = (event: MessageEvent) => {
        if (
          event.source === window &&
          event.origin === window.location.origin &&
          event.data?.type === "EDM_STREAM_DATA_RESPONSE"
        ) {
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

  async function triggerDownload(formatTag: string, customTitleSuffix: string, isAudio = false) {
    const title = getCleanVideoTitle();
    const ext = isAudio ? (formatTag.includes("m4a") ? "m4a" : "mp3") : "mp4";
    const filename = `${title}${customTitleSuffix}.${ext}`;

    const label = btn.querySelector(".edm-yt-btn-label") as HTMLSpanElement;
    if (label) {
      label.textContent = "Adding...";
      label.style.color = "#60a5fa";
    }

    // Always use canonical YouTube watch URL with quality fragment for EDM's YtDlp pack
    // Raw googlevideo.com URLs are throttled by YouTube to 64KB/s and lack merged audio
    const cleanWatchUrl = window.location.href.split("#")[0];
    const downloadUrl = isAudio
      ? `${cleanWatchUrl}#${formatTag || "audio"}`
      : formatTag
      ? `${cleanWatchUrl}#${formatTag}`
      : cleanWatchUrl;

    chrome.runtime.sendMessage(
      {
        action: "create_task",
        url: downloadUrl,
        filename,
        referrer: window.location.href,
      },
      (resp) => {
        if (label) {
          if (resp && resp.ok) {
            label.textContent = "Added ✓";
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

  function createMenuItem(iconSvg: string, title: string, subtitle: string, onClick: () => void): HTMLDivElement {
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
      // Ignore malformed icon SVG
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

  function renderMenuContent(streamData?: any) {
    menu.replaceChildren();

    // Header (Compact layout strictly within 310px container)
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
    titleEl.title = rawTitle; // Tooltip shows full unabbreviated title on hover
    header.appendChild(titleEl);

    menu.appendChild(header);

    // Section 1: Video Qualities
    const videoSecTitle = document.createElement("div");
    videoSecTitle.className = "edm-yt-sec-header";
    videoSecTitle.textContent = "Video Qualities";
    menu.appendChild(videoSecTitle);

    const videoIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#60a5fa" stroke-width="2.2"><rect x="2" y="2" width="20" height="20" rx="2.18"></rect><line x1="7" y1="2" x2="7" y2="22"></line><line x1="17" y1="2" x2="17" y2="22"></line><line x1="2" y1="12" x2="22" y2="12"></line></svg>`;

    // Always provide Best Available Quality
    menu.appendChild(
      createMenuItem(videoIcon, "Best Available Quality", "Auto-select maximum resolution + audio", () => {
        triggerDownload("", "");
      })
    );

    // Parse streaming formats if available
    const formats: any[] = streamData && Array.isArray(streamData.formats) ? streamData.formats : [];
    const adaptive: any[] = streamData && Array.isArray(streamData.adaptiveFormats) ? streamData.adaptiveFormats : [];
    const allFormats = [...formats, ...adaptive];

    const qualityTiers = [
      {
        tag: "4320p",
        title: "8K Ultra HD (4320p)",
        minH: 4320,
        maxH: 9999,
        suffix: " [4320p 8K]",
        defaultSub: "Supreme 8K resolution (Max fidelity)",
      },
      {
        tag: "2160p",
        title: "4K Ultra HD (2160p)",
        minH: 2160,
        maxH: 4319,
        suffix: " [2160p 4K]",
        defaultSub: "Ultra-crisp 2160p (Max detail)",
      },
      {
        tag: "1440p",
        title: "2K Quad HD (1440p)",
        minH: 1440,
        maxH: 2159,
        suffix: " [1440p 2K]",
        defaultSub: "High-res 1440p (Sharp detail)",
      },
      {
        tag: "1080p",
        title: "1080p Full HD",
        minH: 1080,
        maxH: 1439,
        suffix: " [1080p]",
        defaultSub: "Crisp 1080p MP4 with merged audio",
      },
      {
        tag: "720p",
        title: "720p HD",
        minH: 720,
        maxH: 1079,
        suffix: " [720p]",
        defaultSub: "Standard 720p MP4 (Fast download)",
      },
      {
        tag: "480p",
        title: "480p Standard",
        minH: 480,
        maxH: 719,
        suffix: " [480p]",
        defaultSub: "Standard 480p MP4",
      },
      {
        tag: "360p",
        title: "360p Medium",
        minH: 360,
        maxH: 479,
        suffix: " [360p]",
        defaultSub: "Standard 360p MP4 (Data saver)",
      },
      {
        tag: "240p",
        title: "240p Low Quality",
        minH: 240,
        maxH: 359,
        suffix: " [240p]",
        defaultSub: "Low bandwidth 240p stream",
      },
      {
        tag: "144p",
        title: "144p Data Saver",
        minH: 144,
        maxH: 239,
        suffix: " [144p]",
        defaultSub: "Minimum file size 144p stream",
      },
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

          const fpsStr = best.fps && best.fps > 30 ? ` • ${best.fps}fps` : "";
          const sub = `${tier.defaultSub}${fpsStr}`;

          menu.appendChild(
            createMenuItem(videoIcon, tier.title, sub, () => {
              triggerDownload(tier.tag, tier.suffix);
            })
          );
        }
      }
    } else {
      // Pending DOM analysis: show detecting indicator rather than phantom qualities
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

    // Section 2: Audio Only
    const audioSecTitle = document.createElement("div");
    audioSecTitle.className = "edm-yt-sec-header";
    audioSecTitle.style.borderTop = "1px solid rgba(255, 255, 255, 0.08)";
    audioSecTitle.style.marginTop = "4px";
    audioSecTitle.textContent = "Audio Only";
    menu.appendChild(audioSecTitle);

    const audioIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="#34d399" stroke-width="2.2"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle></svg>`;

    const audioStreams = allFormats.filter((f) => f.mimeType && f.mimeType.startsWith("audio/"));
    const m4aStream = audioStreams.find((f) => f.mimeType && f.mimeType.includes("mp4a"));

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
          triggerDownload("audio#m4a", "", true);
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
      // Keep existing menu render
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
      requestPageStreamData()
        .then((data) => {
          if (data) cachedStreamData = data;
        })
        .catch(() => {});
    }
  });

  btn.addEventListener("mouseleave", () => {
    btn.style.background = "linear-gradient(180deg, rgba(255, 255, 255, 0.12) 0%, rgba(255, 255, 255, 0.04) 100%), #141414";
    btn.style.borderColor = "rgba(255, 255, 255, 0.18)";
    btn.style.transform = "translateY(0)";
  });

  wrapper.appendChild(btn);
  (document.documentElement || document.body).appendChild(menu);

  // Insert right after Subscribe button
  subscribeContainer.insertAdjacentElement("afterend", wrapper);
}


export function clearCachedStreamData() { cachedStreamData = null; }

