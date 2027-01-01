import { compareVersions } from "../utils/version";
import { isValidToken } from "../utils/token";
import { isAllowedDownloadUrl, shouldAttachCookies } from "../utils/url";
import { cleanUrl, mediaKey, resolveGroupDownloadTarget } from "./mediaHelpers";
import { getCookiesForUrl } from "./downloadFilters";
import { detectCurrentBrowser } from "./nmhHelpers";

const PRIVILEGED_ACTIONS = new Set([
  "wake_desktop",
  "update_token",
  "test_token",
  "auto_detect_token",
  "refresh_task",
  "get_detected_media",
  "capture_tab_preview",
  "probe_media",
  "check_update",
  "reload_extension",
]);

export function registerRuntimeMessages(deps: any, detectedMediaByTab: Map<number, any[]>, tabUrlByTab: Map<number, string>, tabMediaLocks: Map<number, Promise<void>>) {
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
      const cookies = shouldAttachCookies(rawUrl, isExtensionSender, _sender?.tab?.url)
        ? await getCookiesForUrl(rawUrl, storeId)
        : [];
      const res = await deps.sendWsCreateTask({
        type: "create_task",
        req_id,
        url: rawUrl,
        referrer: isExtensionSender ? rawUrl : (_sender?.tab?.url || rawUrl),
        user_agent: navigator.userAgent,
        cookies,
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
    }, 4000);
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
      fontFamily: deps.getCurrentFontFamily(),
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
    let testToken = (msg.token && typeof msg.token === "string") ? msg.token.trim() : "";
    const start = Date.now();
    let testWs: WebSocket | null = null;
    let finished = false;

    (async () => {
      // 1. If testToken is empty, fall back to storage or auto-detect
      if (!isValidToken(testToken)) {
        testToken = await deps.getToken();
      }

      // 2. If EDM is not connected or asleep, auto-wake via NMH before testing
      if (deps.getConnectionStatus() === "asleep" || deps.getConnectionStatus() === "disconnected" || (!deps.getSocket() && !deps.isNmhBridgeActive()) || (deps.getSocket() && deps.getSocket().readyState !== WebSocket.OPEN && !deps.isNmhBridgeActive())) {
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
        } catch (err: any) {
          sendResponse({ ok: false, error: err?.message || "Failed to wake EDM Desktop" });
          return;
        }
      }

      // On Firefox NMH bridge mode, verify live roundtrip over NMH so Test Link succeeds even when WS is blocked.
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
              extension_id: chrome.runtime.id,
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
                // Ensure saved token matches the tested working token
                if (testToken && testToken.length >= 32) {
                  chrome.storage.local.set({ edm_ws_token: testToken });
                }
                sendResponse({ ok: true, latency });
              }
            } catch {}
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
      } catch (e: any) {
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
          error: "Could not auto-detect token from EDM Desktop. Please ensure EDM Desktop application is running.",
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
      const cookies = shouldAttachCookies(targetUrl, isExtensionSender, _sender?.tab?.url)
        ? await getCookiesForUrl(targetUrl, storeId)
        : [];
      const res = await deps.sendWsCreateTask({
        type: "create_task",
        req_id,
        url: targetUrl,
        filename: isExtensionSender ? msg.filename : (typeof msg.filename === "string" ? msg.filename.slice(0, 255) : undefined),
        referrer: isExtensionSender ? msg.referrer : (_sender?.tab?.url || ""),
        user_agent: navigator.userAgent,
        cookies,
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
      const validMedia = msg.media
        .slice(0, 50)
        .filter(
          (m: any) => m && typeof m.url === "string" && /^https?:\/\//i.test(m.url)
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
              title: typeof m.title === "string" ? m.title.slice(0, 200) : undefined,
              size: typeof m.size === "number" && Number.isFinite(m.size) ? m.size : undefined,
              format: typeof m.format === "string" ? m.format.slice(0, 32) : undefined,
              quality: typeof m.quality === "string" ? m.quality.slice(0, 32) : undefined,
              duration: typeof m.duration === "number" && Number.isFinite(m.duration) ? m.duration : undefined,
              tracks: [{ url: cleaned, size: m.size, kind: isAudio ? "audio" : "video" }],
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
      const lookups: Promise<any>[] = [];
      for (const g of media) {
        if (g?.key && !g.thumbnail) lookups.push(deps.scheduleFindThumb(tabId, g.key));
      }
      if (lookups.length > 0) {
        await Promise.race([
          Promise.allSettled(lookups),
          new Promise((r) => setTimeout(r, 350)),
        ]);
      }
      sendResponse({ ok: true, media: detectedMediaByTab.get(tabId) || media });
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
    const requestUpdateCheckFn = Reflect.get(chrome.runtime, "requestUpdateCheck") as
      | ((cb: (status: string, details?: { version?: string }) => void) => void)
      | undefined;
    if (typeof requestUpdateCheckFn !== "function") {
      chrome.storage.local.set({
        expected_extension_version: currentVer,
        edm_update_status: "latest",
      });
      sendResponse({ ok: true, status: "no_update", version: currentVer });
      return true;
    }
    try {
      requestUpdateCheckFn.call(chrome.runtime, (status, details) => {
        if (chrome.runtime.lastError) {
          chrome.storage.local.set({
            expected_extension_version: currentVer,
            edm_update_status: "latest",
          });
          sendResponse({ ok: true, status: "no_update", version: currentVer });
        } else {
          const nextVer = details?.version || currentVer;
          const hasUpdate = status === "update_available" && compareVersions(currentVer, nextVer) < 0;
          chrome.storage.local.set({
            expected_extension_version: hasUpdate ? nextVer : currentVer,
            edm_update_status: hasUpdate ? "update_available" : "latest",
          });
          sendResponse({
            ok: true,
            status: hasUpdate ? "update_available" : "no_update",
            version: hasUpdate ? nextVer : currentVer,
          });
        }
      });
    } catch {
      chrome.storage.local.set({
        expected_extension_version: currentVer,
        edm_update_status: "latest",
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

// Clean up detected media cache on tab close, activation, or navigation
chrome.tabs.onRemoved.addListener((tabId) => {
  detectedMediaByTab.delete(tabId);
  tabUrlByTab.delete(tabId);
  tabMediaLocks.delete(tabId);
  try {
    chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {});
  } catch {}
  deps.persistVolatileState?.();
  deps.syncActionBadge();
});
chrome.tabs.onActivated.addListener(() => {
  deps.syncActionBadge();
});
chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.url) {
    tabUrlByTab.set(tabId, changeInfo.url);
    detectedMediaByTab.delete(tabId);
    try {
      chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {});
    } catch {}
    deps.persistVolatileState?.();
    deps.syncActionBadge();
  }
});

}
