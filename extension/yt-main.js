"use strict";
(() => {
  // src/yt-main.ts
  (function() {
    function getYouTubeStreamingData() {
      try {
        const player = document.getElementById("movie_player") || document.querySelector(".html5-video-player");
        let streamData = null;
        let qualityLevels = [];
        if (player) {
          if (typeof player.getStreamingData === "function") {
            streamData = player.getStreamingData();
          } else if (typeof player.getPlayerResponse === "function") {
            streamData = player.getPlayerResponse()?.streamingData;
          }
          if (typeof player.getAvailableQualityLevels === "function") {
            qualityLevels = player.getAvailableQualityLevels() || [];
          }
        }
        if (!streamData && window.ytInitialPlayerResponse?.streamingData) {
          streamData = window.ytInitialPlayerResponse.streamingData;
        }
        return { streamData, qualityLevels };
      } catch {
        return { streamData: null, qualityLevels: [] };
      }
    }
    function sanitizeStreamFormats(formats) {
      if (!Array.isArray(formats)) return [];
      return formats.slice(0, 120).map((f) => ({
        height: typeof f?.height === "number" ? f.height : void 0,
        qualityLabel: typeof f?.qualityLabel === "string" ? f.qualityLabel : void 0,
        contentLength: typeof f?.contentLength === "string" || typeof f?.contentLength === "number" ? String(f.contentLength) : void 0,
        fps: typeof f?.fps === "number" ? f.fps : void 0,
        mimeType: typeof f?.mimeType === "string" ? f.mimeType : void 0
      }));
    }
    function sanitizeStreamingData(streamData) {
      if (!streamData || typeof streamData !== "object") return null;
      return {
        formats: sanitizeStreamFormats(streamData.formats),
        adaptiveFormats: sanitizeStreamFormats(streamData.adaptiveFormats)
      };
    }
    let latestStreamData = null;
    let latestQualityLevels = [];
    function refreshAndBroadcast(forcePost = false) {
      const targetOrigin = window.location.origin;
      if (!targetOrigin || targetOrigin === "null") return;
      const res = getYouTubeStreamingData();
      const sanitized = sanitizeStreamingData(res.streamData);
      if (sanitized) latestStreamData = sanitized;
      if (Array.isArray(res.qualityLevels) && res.qualityLevels.length > 0) {
        latestQualityLevels = res.qualityLevels.filter((q) => typeof q === "string").slice(0, 32);
      }
      if (forcePost || latestStreamData || latestQualityLevels.length > 0) {
        window.postMessage(
          {
            type: "EDM_STREAM_DATA_RESPONSE",
            payload: latestStreamData,
            qualityLevels: latestQualityLevels
          },
          targetOrigin
        );
      }
    }
    refreshAndBroadcast(false);
    window.addEventListener("message", (event) => {
      const targetOrigin = window.location.origin;
      if (targetOrigin && targetOrigin !== "null" && event.source === window && event.origin === targetOrigin && event.data?.type === "EDM_REQUEST_STREAM_DATA") {
        refreshAndBroadcast(true);
      }
    });
    window.addEventListener("yt-navigate-finish", () => {
      latestStreamData = null;
      latestQualityLevels = [];
      setTimeout(() => refreshAndBroadcast(false), 200);
      setTimeout(() => refreshAndBroadcast(false), 800);
    });
  })();
})();
