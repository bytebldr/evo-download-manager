// EDM YouTube Main World Helper
// Runs in the main page world context to access YouTube player API and window variables directly without CSP restrictions.
(function () {
  function getYouTubeStreamingData() {
    try {
      const player: any =
        document.getElementById("movie_player") ||
        document.querySelector(".html5-video-player");
      let streamData = null;
      let qualityLevels: string[] = [];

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

      if (!streamData && (window as any).ytInitialPlayerResponse?.streamingData) {
        streamData = (window as any).ytInitialPlayerResponse.streamingData;
      }

      return { streamData, qualityLevels };
    } catch {
      return { streamData: null, qualityLevels: [] };
    }
  }

  function sanitizeStreamFormats(formats: any): any[] {
    if (!Array.isArray(formats)) return [];
    return formats.slice(0, 120).map((f) => ({
      height: typeof f?.height === "number" ? f.height : undefined,
      qualityLabel: typeof f?.qualityLabel === "string" ? f.qualityLabel : undefined,
      contentLength:
        typeof f?.contentLength === "string" || typeof f?.contentLength === "number"
          ? String(f.contentLength)
          : undefined,
      fps: typeof f?.fps === "number" ? f.fps : undefined,
      mimeType: typeof f?.mimeType === "string" ? f.mimeType : undefined,
    }));
  }

  function sanitizeStreamingData(streamData: any) {
    if (!streamData || typeof streamData !== "object") return null;
    return {
      formats: sanitizeStreamFormats(streamData.formats),
      adaptiveFormats: sanitizeStreamFormats(streamData.adaptiveFormats),
    };
  }

  let latestStreamData: ReturnType<typeof sanitizeStreamingData> = null;
  let latestQualityLevels: string[] = [];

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
          qualityLevels: latestQualityLevels,
        },
        targetOrigin
      );
    }
  }

  // Initial scan (kept strictly in memory + scoped postMessage; never written to DOM attributes)
  refreshAndBroadcast(false);

  // Listen for request from EDM content script
  window.addEventListener("message", (event) => {
    const targetOrigin = window.location.origin;
    if (
      targetOrigin &&
      targetOrigin !== "null" &&
      event.source === window &&
      event.origin === targetOrigin &&
      event.data?.type === "EDM_REQUEST_STREAM_DATA"
    ) {
      refreshAndBroadcast(true);
    }
  });

  // Post update whenever video changes (SPA navigation)
  window.addEventListener("yt-navigate-finish", () => {
    latestStreamData = null;
    latestQualityLevels = [];
    setTimeout(() => refreshAndBroadcast(false), 200);
    setTimeout(() => refreshAndBroadcast(false), 800);
  });
})();
