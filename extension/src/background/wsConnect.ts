import { compareVersions } from "../utils/version";
import { isValidToken } from "../utils/token";
import { detectCurrentBrowser, hasActiveTasks } from "./nmhHelpers";

type WsTaskItem = any;

export function createWsConnect(d: any) {
async function connectWebSocket(force = false, overrideToken?: string) {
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

  let token: string;
  try {
    token = (overrideToken && isValidToken(overrideToken))
      ? overrideToken.trim()
      : await d.getToken(force);
  } finally {
    if (mySeq === d.connectSeq) {
      d.connectPending = false;
    }
  }

  // Superseded by a newer connectWebSocket() call while awaiting d.getToken().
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

  let ws: WebSocket;
  try {
    ws = new WebSocket(d.WS_URL);
    d.socket = ws;
  } catch (e: any) {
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
      } catch {}
    }
  }, 5000);

  ws.onopen = () => {
    opened = true;
    d.reconnectAttempts = 0;
    if (d.reconnectTimer) {
      clearTimeout(d.reconnectTimer);
      d.reconnectTimer = null;
    }
    // Phase 1 Invariant: First frame MUST be hello { token }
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
            extension_id: chrome.runtime.id,
          })
        );
      } catch (e: any) {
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
          // Phase 4 Invariant: Send subscribe after ready
          if (d.socket && d.socket.readyState === WebSocket.OPEN) {
            d.socket.send(JSON.stringify({ type: "subscribe" }));
          }
          startPingInterval();
          d.notifyPopupPorts();
          break;
        }

        case "pong": {
          // Keep-alive acknowledged
          break;
        }

        case "snapshot": {
          if (typeof data.extension_version === "string") {
            d.checkAndPerformAutoReload(data.extension_version);
          }
          const epoch = typeof data.epoch === "string" ? data.epoch : "";
          const rev = typeof data.rev === "number" ? data.rev : 0;
          let tasksUpdated = false;
          let validTasks: WsTaskItem[] | null = null;
          if (Array.isArray(data.tasks)) {
            const deduped = new Map<string, WsTaskItem>();
            for (const t of data.tasks) {
              if (
                t &&
                typeof t === "object" &&
                typeof (t as any).id === "string" &&
                typeof (t as any).status === "string"
              ) {
                deduped.set((t as any).id, t as WsTaskItem);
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
              // Stale event, ignore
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
            const pending = d.pendingAcks.get(data.req_id)!;
            clearTimeout(pending.timer);
            d.pendingAcks.delete(data.req_id);
            pending.resolve({
              ok: !!data.ok,
              id: data.id,
              error: data.error,
            });
          }
          break;
        }

        case "media_variants": {
          if (data.req_id && d.pendingAcks.has(data.req_id)) {
            const pending = d.pendingAcks.get(data.req_id)!;
            clearTimeout(pending.timer);
            d.pendingAcks.delete(data.req_id);
            pending.resolve({
              ok: true,
              variants: data.variants || [],
              is_drm: !!data.is_drm,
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
              timestamp: Date.now(),
            },
          });
          if (chrome.notifications) {
            chrome.notifications.create({
              type: "basic",
              iconUrl: "logo.png",
              title: "EDM: Link Expired",
              message: `${data.filename || "Your download"} expired mid-download. Refresh link in popup to resume.`,
              priority: 2,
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
    stopPingInterval();
    d.notifyPopupPorts();

    // Check if auto-reconnect is disabled by user preference
    const store = await chrome.storage.local.get("edm_auto_reconnect");
    if (store && store.edm_auto_reconnect === false) {
      return;
    }

    // Check helper once: only reconnect if EDM is running
    const st = await d.checkIfEdmRunning();
    if (st.running) {
      if (detectCurrentBrowser() === "firefox" && failedBeforeReady) {
        // Keep Firefox functional via NMH bridge cleanly and stop retrying the blocked WS loop.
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
        // Cached token was likely rejected by EDM (e.g., after restart); clear & refresh via NMH.
        await chrome.storage.local.remove("edm_ws_token");
        freshToken = (await d.autoDetectAndSetToken()) || undefined;
      }
      d.reconnectAttempts++;
      const delay = Math.min(1000 * Math.pow(2, Math.min(d.reconnectAttempts, 5)), 30000);
      if (d.reconnectTimer) clearTimeout(d.reconnectTimer);
      d.reconnectTimer = setTimeout(() => {
        if (d.connectionStatus !== "connected") {
          connectWebSocket(failedBeforeReady, freshToken);
        }
      }, delay);
    } else {
      d.nmhBridgeActive = false;
      d.stopNmhPolling();
      // Safe to release persistent Firefox wake port once EDM has actually exited.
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
    } catch {}
  };
}

function startPingInterval() {
  stopPingInterval();
  // Keep service worker alive: Send ping every 20 seconds
  d.pingInterval = setInterval(() => {
    if (d.socket && d.socket.readyState === WebSocket.OPEN) {
      d.socket.send(JSON.stringify({ type: "ping" }));
    }
  }, 20000);
}

function stopPingInterval() {
  if (d.pingInterval) {
    clearInterval(d.pingInterval);
    d.pingInterval = null;
  }
}
  return { connectWebSocket, startPingInterval, stopPingInterval };
}
