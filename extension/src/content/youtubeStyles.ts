export function ensureYoutubeCustomStyles() {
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

