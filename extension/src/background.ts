// EDM Background Service Worker (Manifest V3)
// Direct High-Performance Local WebSocket Client for 127.0.0.1:14370

import { compareVersions } from "./utils/version";
import { autoDetectToken, isValidToken } from "./utils/token";

interface WsTaskItem {
  id: string;
  filename: string;
  total: number | null;
  downloaded: number;
  speed: number;
  status: "queued" | "downloading" | "paused" | "completed" | "failed";
}

interface PendingAck {
  resolve: (ack: {
    ok: boolean;
    id?: string;
    error?: string;
    variants?: any[];
    is_drm?: boolean;
  }) => void;
  timer: any;
}

const WS_URL = "ws://127.0.0.1:14370";
let socket: WebSocket | null = null;
let connectionStatus: "connecting" | "connected" | "disconnected" | "waking" | "asleep" = "asleep";
let latestLifecycleState: string = "active";
let nmhHealth: { ok: boolean; reason?: string; report?: any } = { ok: true };
let latestDiagnosticsReport: any = null;
let reconnectTimer: any = null;
let reconnectAttempts = 0;
let pingInterval: any = null;
let bypassNextDownload = false;

// Shared state
let latestTasks: WsTaskItem[] = [];
let currentEpoch: string = "";
let currentRev: number = 0;
let currentTheme: string = "dark";
let currentPalette: string = "blue";
const pendingAcks = new Map<string, PendingAck>();
const popupPorts = new Set<chrome.runtime.Port>();
const previousTaskStates = new Map<string, string>();
const detectedMediaByTab = new Map<number, any[]>();

let activeHandoffsCount = 0;
let isWaking = false;
let pendingReload = false;

function detectCurrentBrowser(): string {
  const ua = navigator.userAgent;
  if (ua.includes("Edg/")) return "edge";
  if (ua.includes("Firefox/")) return "firefox";
  if ((navigator as any).brave && typeof (navigator as any).brave.isBrave === "function") return "brave";
  return "chrome";
}

function checkAndPerformAutoReload(_expectedVersion?: string) {
  const currentVersion = chrome.runtime.getManifest().version;
  pendingReload = false;
  // App and extension versions are independent; keep expected_extension_version aligned
  // with the extension's own manifest unless a real browser store update is discovered.
  chrome.storage.local.set({
    expected_extension_version: currentVersion,
    edm_update_status: "latest",
  });
}

function onHandoffSettle() {
  pendingReload = false;
}

// 1. Get Authentication Token from chrome.storage.local or auto-detect
async function autoDetectAndSetToken(): Promise<string | null> {
  return autoDetectToken();
}

async function getToken(): Promise<string> {
  const store = await chrome.storage.local.get("edm_ws_token");
  if (store && isValidToken(store.edm_ws_token)) {
    return store.edm_ws_token.trim();
  }

  // Attempt automatic detection from running desktop application
  const detected = await autoDetectAndSetToken();
  if (detected) {
    return detected;
  }

  return (store && store.edm_ws_token) || "ed00000000000000000000000000000000000000000000000000000000000000";
}

// 2. Broadcast snapshot and status to open popup ports
function notifyPopupPorts() {
  const msg = {
    type: "snapshot",
    tasks: latestTasks,
    connectionStatus,
    lifecycleState: latestLifecycleState,
    nmhHealth,
    diagnosticsReport: latestDiagnosticsReport,
    epoch: currentEpoch,
    rev: currentRev,
    theme: currentTheme,
    palette: currentPalette,
    currentVersion: chrome.runtime.getManifest().version,
    browser: detectCurrentBrowser(),
  };
  for (const port of popupPorts) {
    try {
      port.postMessage(msg);
    } catch {
      popupPorts.delete(port);
    }
  }

  // Update extension badge
  syncActionBadge();
}

function syncActionBadge() {
  const activeStatuses = new Set(["downloading", "probing", "connecting", "allocating", "queued", "finishing"]);
  const activeCount = latestTasks.filter((t) => activeStatuses.has(t.status)).length;
  for (const tabId of detectedMediaByTab.keys()) {
    try {
      chrome.action.setBadgeText({ text: null as any, tabId });
    } catch {}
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

async function checkNmhHealth(): Promise<{ ok: boolean; reason?: string; report?: any }> {
  if (connectionStatus === "connected") {
    nmhHealth = { ok: true };
    return nmhHealth;
  }
  return new Promise((resolve) => {
    try {
      const extId = (typeof chrome !== "undefined" && chrome.runtime?.id) ? chrome.runtime.id : "ginpdimhcdbojbhemgjedghkeolbcmgj";
      chrome.runtime.sendNativeMessage(
        "com.edm.nmh",
        { type: "get_diagnostics", extension_id: extId },
        async (response) => {
          if (chrome.runtime.lastError) {
            const st = await checkIfEdmRunning();
            if (st.running) {
              nmhHealth = { ok: true };
              notifyPopupPorts();
              return resolve(nmhHealth);
            }
            const err = chrome.runtime.lastError.message || "Native host not found";
            nmhHealth = { ok: false, reason: err };
            notifyPopupPorts();
            return resolve(nmhHealth);
          }
          if (response && response.type === "diagnostics" && response.report) {
            latestDiagnosticsReport = response.report;
            const rep = response.report;
            const myBrowser = rep.browsers.find((b: any) => b.origin_matched) || rep.browsers[0];
            if (!rep.app_installed) {
              nmhHealth = { ok: false, reason: "EDM desktop executable not found on disk", report: rep };
            } else if (myBrowser && !myBrowser.helper_registered) {
              nmhHealth = { ok: false, reason: `Native host not registered for ${myBrowser.browser}`, report: rep };
            } else if (myBrowser && !myBrowser.manifest_exists) {
              nmhHealth = { ok: false, reason: `Manifest file missing for ${myBrowser.browser}`, report: rep };
            } else {
              nmhHealth = { ok: true, report: rep };
            }
          } else {
            nmhHealth = { ok: true };
          }
          notifyPopupPorts();
          resolve(nmhHealth);
        }
      );
    } catch (e: any) {
      nmhHealth = { ok: false, reason: e?.message || "Failed to contact host" };
      notifyPopupPorts();
      resolve(nmhHealth);
    }
  });
}

let inFlightWakePromise: Promise<{ ok: boolean; token?: string; error?: string }> | null = null;

// 2b. Complete Wake Routine via Native Messaging Host
async function wakeDesktop(showWindow = false): Promise<{ ok: boolean; token?: string; error?: string }> {
  if (inFlightWakePromise) {
    return inFlightWakePromise;
  }
  inFlightWakePromise = (async () => {
    isWaking = true;
    connectionStatus = "waking";
    notifyPopupPorts();
    try {
      const res = await new Promise<any>((resolve) => {
        chrome.runtime.sendNativeMessage(
          "com.edm.nmh",
          { type: "wake", show_window: showWindow },
          async (response) => {
            if (chrome.runtime.lastError) {
              const err = chrome.runtime.lastError.message || "Failed to communicate with NMH";
              // Check if EDM is already alive via loopback before surfacing a wake error
              const runningCheck = await checkIfEdmRunning();
              if (runningCheck.running) {
                nmhHealth = { ok: true };
                return resolve({ ok: true, token: runningCheck.token });
              }
              nmhHealth = { ok: false, reason: err };
              return resolve({ ok: false, error: err });
            }
            nmhHealth = { ok: true };
            resolve(response || { ok: false, error: "No response from NMH" });
          }
        );
      });

      if (res && res.ok) {
        nmhHealth = { ok: true };
        if (res.token && typeof res.token === "string" && res.token.length >= 32) {
          await chrome.storage.local.set({ edm_ws_token: res.token });
        }
        const connected = await connectWebSocketPromise(20000);
        if (connected) {
          connectionStatus = "connected";
          notifyPopupPorts();
          return { ok: true, token: res.token };
        } else {
          connectionStatus = "asleep";
          notifyPopupPorts();
          return { ok: false, error: "Wake succeeded but WebSocket failed to connect within timeout" };
        }
      } else {
        // Secondary check: Did EDM start anyway?
        const runningCheck = await checkIfEdmRunning();
        if (runningCheck.running) {
          nmhHealth = { ok: true };
          if (runningCheck.token) {
            await chrome.storage.local.set({ edm_ws_token: runningCheck.token });
          }
          const connected = await connectWebSocketPromise(5000);
          if (connected) {
            connectionStatus = "connected";
            notifyPopupPorts();
            return { ok: true, token: runningCheck.token };
          }
        }
        connectionStatus = "asleep";
        if (res && res.error) {
          nmhHealth = { ok: false, reason: res.error };
        }
        notifyPopupPorts();
        return { ok: false, error: res?.error || "Wake failed" };
      }
    } catch (err: any) {
      connectionStatus = "asleep";
      nmhHealth = { ok: false, reason: err?.message || String(err) };
      notifyPopupPorts();
      return { ok: false, error: err?.message || String(err) };
    } finally {
      isWaking = false;
      inFlightWakePromise = null;
      onHandoffSettle();
    }
  })();

  return inFlightWakePromise;
}

async function connectWebSocketPromise(timeoutMs = 8000): Promise<boolean> {
  if (socket && socket.readyState === WebSocket.OPEN && connectionStatus === "connected") {
    return true;
  }
  connectWebSocket();
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (socket && socket.readyState === WebSocket.OPEN && connectionStatus === "connected") {
      return true;
    }
    if (!socket || socket.readyState === WebSocket.CLOSED) {
      connectWebSocket();
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  return socket !== null && socket.readyState === WebSocket.OPEN && connectionStatus === "connected";
}

async function checkIfEdmRunning(): Promise<{ running: boolean; token?: string }> {
  // 1. Direct HTTP loopback check on port 14370 (fastest, 100% reliable when desktop app is alive)
  try {
    const extId = (typeof chrome !== "undefined" && chrome.runtime?.id) ? chrome.runtime.id : "ginpdimhcdbojbhemgjedghkeolbcmgj";
    const headers = {
      "X-EDM-Client": "extension",
      "X-EDM-Extension-Id": extId,
    };
    const ctrl = new AbortController();
    const timer = setTimeout(() => ctrl.abort(), 600);
    const resp = await fetch("http://127.0.0.1:14370/token", {
      method: "GET",
      headers,
      signal: ctrl.signal,
      cache: "no-store",
    });
    clearTimeout(timer);
    if (resp.ok) {
      const data = await resp.json();
      if (data && data.token && typeof data.token === "string" && data.token.length >= 32) {
        return { running: true, token: data.token };
      }
    }
  } catch {}

  // 2. Query Native Messaging Host
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_status" }, (res) => {
        if (chrome.runtime.lastError || !res) {
          return resolve({ running: false });
        }
        if (res.running || res.status === "running" || res.status === "connected") {
          return resolve({ running: true, token: res.token });
        }
        return resolve({ running: false });
      });
    } catch {
      resolve({ running: false });
    }
  });
}

// 3. Connect to Desktop App WebSocket Server
async function connectWebSocket() {
  if (socket && (socket.readyState === WebSocket.CONNECTING || socket.readyState === WebSocket.OPEN)) {
    return;
  }

  connectionStatus = "connecting";
  notifyPopupPorts();

  const token = await getToken();

  try {
    socket = new WebSocket(WS_URL);
  } catch {
    return;
  }

  socket.onopen = () => {
    reconnectAttempts = 0;
    if (reconnectTimer) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    // Phase 1 Invariant: First frame MUST be hello { token }
    if (socket && socket.readyState === WebSocket.OPEN) {
      const manifest = chrome.runtime.getManifest();
      const browser = detectCurrentBrowser();
      socket.send(
        JSON.stringify({
          type: "hello",
          token,
          browser,
          version: manifest.version,
          extension_id: chrome.runtime.id,
        })
      );
    }
  };

  socket.onmessage = (event) => {
    try {
      const data = JSON.parse(event.data);
      switch (data.type) {
        case "ready": {
          connectionStatus = "connected";
          nmhHealth = { ok: true };
          if (data.extension_version) {
            checkAndPerformAutoReload(data.extension_version);
          }
          // Phase 4 Invariant: Send subscribe after ready
          if (socket && socket.readyState === WebSocket.OPEN) {
            socket.send(JSON.stringify({ type: "subscribe" }));
          }
          startPingInterval();
          notifyPopupPorts();
          break;
        }

        case "pong": {
          // Keep-alive acknowledged
          break;
        }

        case "snapshot": {
          if (data.extension_version) {
            checkAndPerformAutoReload(data.extension_version);
          }
          const epoch = data.epoch || "";
          const rev = typeof data.rev === "number" ? data.rev : 0;
          let tasksUpdated = false;
          if (epoch !== currentEpoch) {
            currentEpoch = epoch;
            currentRev = rev;
            if (Array.isArray(data.tasks)) {
              latestTasks = data.tasks;
              tasksUpdated = true;
            }
          } else if (rev >= currentRev) {
            currentRev = rev;
            if (Array.isArray(data.tasks)) {
              latestTasks = data.tasks;
              tasksUpdated = true;
            }
          }

          if (tasksUpdated && Array.isArray(latestTasks)) {
            chrome.storage.local.get(["edm_notify_complete", "edm_notify_fail"]).then((st) => {
              const notifyComplete = st.edm_notify_complete !== false;
              const notifyFail = st.edm_notify_fail !== false;

              for (const t of latestTasks) {
                const currentStatus = t.status || (t as any).state;
                const prev = previousTaskStates.get(t.id);
                if (prev && prev !== currentStatus) {
                  if (currentStatus === "completed" && notifyComplete) {
                    chrome.notifications.create({
                      type: "basic",
                      iconUrl: "logo.png",
                      title: "EDM: Download Completed",
                      message: `${t.filename || "File"} has finished downloading.`,
                    });
                  } else if ((String(currentStatus) === "error" || currentStatus === "failed") && notifyFail) {
                    chrome.notifications.create({
                      type: "basic",
                      iconUrl: "logo.png",
                      title: "EDM: Download Error",
                      message: `${t.filename || "File"} failed or was interrupted.`,
                    });
                  }
                }
                previousTaskStates.set(t.id, currentStatus);
              }
            });
          }
          if (data.theme) {
            currentTheme = data.theme;
            chrome.storage.local.set({ edm_theme: data.theme });
          }
          if (data.palette) {
            currentPalette = data.palette;
            chrome.storage.local.set({ edm_palette: data.palette });
          }
          if (data.lifecycle_state) {
            latestLifecycleState = data.lifecycle_state;
          }
          notifyPopupPorts();
          break;
        }

        case "task_removed": {
          if (data.id) {
            if (data.epoch && data.epoch === currentEpoch && typeof data.rev === "number" && data.rev < currentRev) {
              // Stale event, ignore
              break;
            }
            if (data.epoch && data.epoch !== currentEpoch) {
              currentEpoch = data.epoch;
            }
            if (typeof data.rev === "number") {
              currentRev = data.rev;
            }
            latestTasks = latestTasks.filter((t) => t.id !== data.id);
            notifyPopupPorts();
          }
          break;
        }

        case "ack": {
          if (data.req_id && pendingAcks.has(data.req_id)) {
            const pending = pendingAcks.get(data.req_id)!;
            clearTimeout(pending.timer);
            pendingAcks.delete(data.req_id);
            pending.resolve({
              ok: !!data.ok,
              id: data.id,
              error: data.error,
            });
          }
          break;
        }

        case "media_variants": {
          if (data.req_id && pendingAcks.has(data.req_id)) {
            const pending = pendingAcks.get(data.req_id)!;
            clearTimeout(pending.timer);
            pendingAcks.delete(data.req_id);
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
          notifyPopupPorts();
          break;
        }

        case "power_countdown": {
          notifyPopupPorts();
          break;
        }

        default:
          break;
      }
    } catch (e) {
      console.warn("[EDM Extension] Error handling inbound message:", e);
    }
  };

  socket.onclose = async () => {
    connectionStatus = "asleep";
    socket = null;
    stopPingInterval();
    notifyPopupPorts();

    // Check if auto-reconnect is disabled by user preference
    const store = await chrome.storage.local.get("edm_auto_reconnect");
    if (store && store.edm_auto_reconnect === false) {
      return;
    }

    // Check helper once: only reconnect if EDM is running
    const st = await checkIfEdmRunning();
    if (st.running) {
      if (st.token) {
        await chrome.storage.local.set({ edm_ws_token: st.token });
      }
      reconnectAttempts++;
      const delay = Math.min(1000 * Math.pow(2, Math.min(reconnectAttempts, 5)), 30000);
      if (reconnectTimer) clearTimeout(reconnectTimer);
      reconnectTimer = setTimeout(() => {
        if (connectionStatus !== "connected") {
          connectWebSocket();
        }
      }, delay);
    } else {
      if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      reconnectAttempts = 0;
    }
  };

  socket.onerror = () => {
    if (socket) {
      socket.close();
    }
  };
}

function startPingInterval() {
  stopPingInterval();
  // Keep service worker alive: Send ping every 20 seconds
  pingInterval = setInterval(() => {
    if (socket && socket.readyState === WebSocket.OPEN) {
      socket.send(JSON.stringify({ type: "ping" }));
    }
  }, 20000);
}

function stopPingInterval() {
  if (pingInterval) {
    clearInterval(pingInterval);
    pingInterval = null;
  }
}

// 4. Send Create Task request and wait for ACK (with configurable timeout)
async function sendWsCreateTask(payload: {
  type: "create_task";
  req_id: string;
  url: string;
  cookies?: Array<{ name: string; value: string; domain?: string; path?: string }>;
  referrer?: string;
  user_agent?: string;
  filename?: string;
}, timeoutMs = 5000): Promise<{ ok: boolean; id?: string; error?: string }> {
  if (connectionStatus === "asleep" || !socket || socket.readyState !== WebSocket.OPEN) {
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(payload.req_id);
      resolve({ ok: false, error: "Timeout waiting for EDM desktop ack" });
    }, timeoutMs);

    pendingAcks.set(payload.req_id, { resolve, timer });
    socket.send(JSON.stringify(payload));
  });
}

// 5. Send Task Action (pause, resume, cancel, remove, open_file, open_folder)
async function sendWsTaskAction(
  id: string,
  action: string,
  delete_file?: boolean,
  req_id?: string
): Promise<{ ok: boolean; error?: string }> {
  const rId = req_id || crypto.randomUUID();
  if (action === "remove") {
    // Optimistic removal from latestTasks in background memory
    latestTasks = latestTasks.filter((t) => t.id !== id);
    notifyPopupPorts();
  }

  if (connectionStatus === "asleep" || !socket || socket.readyState !== WebSocket.OPEN) {
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Action timeout waiting for EDM Desktop" });
    }, 4000);

    pendingAcks.set(rId, { resolve, timer });
    socket.send(
      JSON.stringify({
        type: "task_action",
        req_id: rId,
        id,
        action,
        delete_file: !!delete_file,
      })
    );
  });
}

// 5b. Send Refresh Task (expired link renewal)
async function sendWsRefreshTask(
  taskId: string,
  newUrl: string,
  reqId?: string
): Promise<{ ok: boolean; error?: string }> {
  const rId = reqId || crypto.randomUUID();

  if (connectionStatus === "asleep" || !socket || socket.readyState !== WebSocket.OPEN) {
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Refresh task timeout waiting for EDM Desktop" });
    }, 5000);

    pendingAcks.set(rId, { resolve, timer });
    socket.send(
      JSON.stringify({
        type: "refresh_task",
        req_id: rId,
        task_id: taskId,
        new_url: newUrl,
      })
    );
  });
}

// 5c. Send Probe Media (YouTube & Universal extractor inspection)
async function sendWsProbeMedia(
  url: string,
  reqId?: string
): Promise<{ ok: boolean; variants?: any[]; error?: string }> {
  const rId = reqId || crypto.randomUUID();

  if (connectionStatus === "asleep" || !socket || socket.readyState !== WebSocket.OPEN) {
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Probe timeout waiting for EDM Desktop" });
    }, 12000);

    pendingAcks.set(rId, {
      resolve: (ack: any) => resolve(ack),
      timer,
    });

    socket.send(
      JSON.stringify({
        type: "probe_media",
        req_id: rId,
        media_url: url,
      })
    );
  });
}

// 6. Connect with Popup UI via Port
chrome.runtime.onConnect.addListener((port) => {
  if (port.name === "popup") {
    popupPorts.add(port);
    checkNmhHealth();

    // Instantly receive last snapshot and connection status on connect
    port.postMessage({
      type: "snapshot",
      tasks: latestTasks,
      connectionStatus,
      lifecycleState: latestLifecycleState,
      nmhHealth,
      diagnosticsReport: latestDiagnosticsReport,
      epoch: currentEpoch,
      rev: currentRev,
      theme: currentTheme,
      palette: currentPalette,
      currentVersion: chrome.runtime.getManifest().version,
      browser: detectCurrentBrowser(),
    });

    port.onMessage.addListener((msg) => {
      if (msg.type === "task_action" && msg.id && msg.action) {
        sendWsTaskAction(msg.id, msg.action, msg.delete_file, msg.req_id).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id: msg.req_id || "" });
          } catch {}
        });
      } else if (msg.type === "create_task") {
        const req_id = msg.req_id || crypto.randomUUID();
        sendWsCreateTask({ ...msg, req_id }).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id });
          } catch {}
        });
      } else if (msg.type === "refresh_task") {
        const req_id = msg.req_id || crypto.randomUUID();
        sendWsRefreshTask(msg.task_id, msg.new_url, req_id).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id });
          } catch {}
        });
      } else if (msg.type === "reconnect") {
        connectWebSocket();
      } else if (msg.type === "wake_desktop") {
        wakeDesktop(!!msg.show_window);
      } else if (msg.type === "get_diagnostics") {
        checkNmhHealth().then((h) => {
          try {
            port.postMessage({ type: "diagnostics_report", report: h.report || latestDiagnosticsReport });
          } catch {}
        });
      } else if (msg.type === "repair_registration") {
        chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "repair_registration" }, (resp) => {
          checkNmhHealth().then((h) => {
            try {
              port.postMessage({
                type: "repair_result",
                ok: !!resp?.ok,
                message: resp?.message || "Repair completed",
                report: h.report || latestDiagnosticsReport,
              });
            } catch {}
          });
        });
      }
    });

    port.onDisconnect.addListener(() => {
      popupPorts.delete(port);
    });
  }
});

// Track handled download IDs to prevent duplicate interceptions
const handledDownloadIds = new Set<number>();

function safeDownloadCancel(downloadId: number): Promise<void> {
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

function safeDownloadErase(query: chrome.downloads.DownloadQuery): Promise<void> {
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

function safeDownloadPause(downloadId: number): Promise<void> {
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

function safeDownloadResume(downloadId: number): Promise<void> {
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

// 7. Download Interception Engine (MV3 downloads.onDeterminingFilename)
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  let suggested = false;
  const safeSuggest = (options?: { filename?: string; conflictAction?: string }) => {
    if (!suggested) {
      suggested = true;
      activeHandoffsCount = Math.max(0, activeHandoffsCount - 1);
      onHandoffSettle();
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

  // Avoid duplicate handling for the same download ID
  if (handledDownloadIds.has(item.id)) {
    safeSuggest();
    return false;
  }

  activeHandoffsCount++;

  (async () => {
    // 1. Check interception toggle and filters
    const store = await chrome.storage.local.get([
      "edm_interception_enabled",
      "edm_min_size",
      "edm_excluded_domains",
      "edm_file_extensions",
    ]);
    if (store && store.edm_interception_enabled === false) {
      safeSuggest();
      return;
    }

    const url = item.finalUrl || item.url;

    // Check if this is a .torrent file to ensure BitTorrent downloads are never skipped by min-size
    const isTorrentFile =
      (item.filename && item.filename.toLowerCase().endsWith(".torrent")) ||
      (url && url.toLowerCase().split("?")[0].endsWith(".torrent")) ||
      item.mime === "application/x-bittorrent";

    // Min file size check (in KB) - bypassed for .torrent metadata
    const minSizeKb = Number(store?.edm_min_size || 0);
    if (!isTorrentFile && minSizeKb > 0 && typeof item.fileSize === "number" && item.fileSize > 0) {
      if (item.fileSize < minSizeKb * 1024) {
        safeSuggest();
        return;
      }
    }

    // 2. Shift-click / Alt bypass
    if (bypassNextDownload) {
      bypassNextDownload = false;
      safeSuggest();
      return;
    }

    // 3. Skip non-http(s) URLs
    if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) {
      safeSuggest();
      return;
    }

    // Excluded domains check
    if (store?.edm_excluded_domains) {
      try {
        const host = new URL(url).hostname.toLowerCase();
        const domains = String(store.edm_excluded_domains)
          .split("\n")
          .map((d: string) => d.trim().toLowerCase())
          .filter(Boolean);
        if (
          domains.some(
            (d: string) =>
              host === d ||
              host.endsWith("." + d) ||
              (d.startsWith("*.") && host.endsWith(d.slice(1)))
          )
        ) {
          safeSuggest();
          return;
        }
      } catch {}
    }

    handledDownloadIds.add(item.id);
    if (handledDownloadIds.size > 500) {
      const first = handledDownloadIds.values().next().value;
      if (first !== undefined) handledDownloadIds.delete(first);
    }

    // 4. Gather metadata: suggested filename (basename only), mime, fileSize, referrer, cookies, user_agent
    let filename: string | undefined = undefined;
    if (item.filename) {
      const base = item.filename.split(/[\\/]/).pop();
      if (base && base !== "download" && base !== "download.bin") {
        filename = base;
      }
    }
    if (!filename || !filename.includes(".")) {
      try {
        const u = new URL(url);
        const last = u.pathname.split("/").pop();
        if (last && last.includes(".")) {
          filename = decodeURIComponent(last);
        }
      } catch {}
    }

    // Custom allowed file extensions check (if configured)
    if (store?.edm_file_extensions && filename) {
      const allowed = String(store.edm_file_extensions)
        .split(",")
        .map((x: string) => x.trim().toLowerCase().replace(/^\./, ""))
        .filter(Boolean);
      if (allowed.length > 0) {
        const fileExt = filename.split(".").pop()?.toLowerCase() || "";
        if (!allowed.includes(fileExt)) {
          safeSuggest();
          return;
        }
      }
    }

    let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
    try {
      const rawCookies = await chrome.cookies.getAll({ url });
      cookies = rawCookies.map((c) => ({
        name: c.name,
        value: c.value,
        domain: c.domain,
        path: c.path,
      }));
    } catch (e) {
      console.warn("[EDM Extension] Cookie retrieval failed:", e);
    }

    const referrer = item.referrer || "";
    const userAgent = navigator.userAgent;
    const req_id = crypto.randomUUID();

    // 4b. If desktop is offline / asleep, pause download and wake via NMH
    if (!socket || socket.readyState !== WebSocket.OPEN || connectionStatus !== "connected") {
      await safeDownloadPause(item.id);

      const wakeRes = await wakeDesktop(false);
      if (!wakeRes.ok) {
        console.warn("[EDM Extension] NMH wake failed or timed out:", wakeRes.error);
        await safeDownloadResume(item.id);
        safeSuggest();
        try {
          chrome.notifications.create("edm-wake-fail", {
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM Wake Failed — Download Handled by Browser",
            message: `${wakeRes.error || "EDM could not be woken"}. Browser download resumed. Click to view Diagnostics.`,
            priority: 2,
          });
        } catch {}
        return;
      }
    }

    try {
      const ack = await sendWsCreateTask(
        {
          type: "create_task",
          req_id,
          url,
          cookies,
          referrer,
          user_agent: userAgent,
          filename,
        },
        5000
      );

      if (ack && ack.ok) {
        // Cancel and erase browser download, then call suggest so browser never opens Save-As dialog
        await safeDownloadCancel(item.id);
        await safeDownloadErase({ id: item.id });
        safeSuggest();
      } else {
        console.warn("[EDM Extension] App rejected task or ack timeout. Calling suggest for normal browser download.");
        await safeDownloadResume(item.id);
        safeSuggest();
      }
    } catch (err) {
      console.warn("[EDM Extension] create_task failed, falling back to browser download:", err);
      await safeDownloadResume(item.id);
      safeSuggest();
    }
  })();

  // Return true to indicate asynchronous suggest() invocation
  return true;
});

const PRIVILEGED_ACTIONS = new Set([
  "wake_desktop",
  "update_token",
  "test_token",
  "auto_detect_token",
  "refresh_task",
  "get_detected_media",
  "probe_media",
  "check_update",
  "reload_extension",
]);

// 8. Runtime Messages from Content Script & Extension Pages
chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  const isExtensionSender = !_sender?.tab && _sender?.id === chrome.runtime.id;

  if (PRIVILEGED_ACTIONS.has(msg?.action) && !isExtensionSender) {
    sendResponse({ ok: false, error: "Unauthorized sender" });
    return true;
  }

  if (msg.action === "wake_desktop") {
    wakeDesktop(!!msg.show_window).then((res) => {
      sendResponse(res);
    });
    return true;
  }
  if (msg.action === "bypass_next") {
    bypassNextDownload = true;
    setTimeout(() => {
      bypassNextDownload = false;
    }, 4000);
    sendResponse({ ok: true });
    return true;
  }

  if (msg.action === "get_status") {
    sendResponse({
      connectionStatus,
      tasksCount: latestTasks.length,
      activeTasks: latestTasks.filter((t) => t.status === "downloading").length,
      theme: currentTheme,
      palette: currentPalette,
    });
    return true;
  }

  if (msg.action === "update_token") {
    if (msg.token) {
      chrome.storage.local.set({ edm_ws_token: msg.token }).then(() => {
        if (socket) {
          socket.close();
        }
        connectWebSocket();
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
        testToken = await getToken();
      }

      // 2. If EDM is not connected or asleep, auto-wake via NMH before testing
      if (connectionStatus === "asleep" || connectionStatus === "disconnected" || !socket || socket.readyState !== WebSocket.OPEN) {
        try {
          const wakeRes = await wakeDesktop(false);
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

      const timer = setTimeout(() => {
        if (!finished) {
          finished = true;
          if (testWs) testWs.close();
          sendResponse({ ok: false, error: "Connection timed out after 3 seconds" });
        }
      }, 3500);

      try {
        testWs = new WebSocket(WS_URL);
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
    autoDetectAndSetToken().then((token) => {
      if (token) {
        if (socket) {
          socket.close();
        }
        connectWebSocket();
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
    sendWsRefreshTask(msg.task_id, msg.new_url).then((res) => {
      sendResponse(res);
    });
    return true;
  }

  if (msg.action === "create_task") {
    const rawUrl = typeof msg.url === "string" ? msg.url.trim() : "";
    if (!/^(https?:\/\/|magnet:)/i.test(rawUrl)) {
      sendResponse({ ok: false, error: "Invalid or unsupported URL scheme" });
      return true;
    }

    const req_id = crypto.randomUUID();
    (async () => {
      let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
      if (isExtensionSender && /^https?:\/\//i.test(rawUrl)) {
        try {
          const rawCookies = await chrome.cookies.getAll({ url: rawUrl });
          cookies = rawCookies.map((c) => ({
            name: c.name,
            value: c.value,
            domain: c.domain,
            path: c.path,
          }));
        } catch {}
      }
      const res = await sendWsCreateTask({
        type: "create_task",
        req_id,
        url: rawUrl,
        filename: msg.filename,
        referrer: msg.referrer,
        user_agent: navigator.userAgent,
        cookies,
      });
      sendResponse(res);
    })();
    return true;
  }

  if (msg.action === "media_detected") {
    const tabId = _sender.tab?.id;
    if (tabId && Array.isArray(msg.media)) {
      const videoOnly = msg.media.filter((m: any) => m && m.type !== "audio");
      const existing = detectedMediaByTab.get(tabId) || [];
      const merged = [...videoOnly];
      for (const item of existing) {
        if (item?.url && !merged.some((m) => m.url === item.url)) {
          merged.push(item);
        }
      }
      detectedMediaByTab.set(tabId, merged.slice(0, 50));
      syncActionBadge();
    }
    sendResponse({ ok: true });
    return true;
  }

  if (msg.action === "get_detected_media") {
    const tabId = msg.tabId;
    const media = (tabId ? detectedMediaByTab.get(tabId) : []) || [];
    sendResponse({ ok: true, media });
    return true;
  }

  if (msg.action === "probe_media") {
    sendWsProbeMedia(msg.url).then((res) => {
      sendResponse(res);
    });
    return true;
  }

  if (msg.action === "check_update") {
    const currentVer = chrome.runtime.getManifest().version;
    try {
      chrome.runtime.requestUpdateCheck((status, details) => {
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
  syncActionBadge();
});
chrome.tabs.onActivated.addListener(({ tabId }) => {
  try {
    chrome.action.setBadgeText({ text: null as any, tabId });
  } catch {}
  syncActionBadge();
});
chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.url) {
    detectedMediaByTab.delete(tabId);
    try {
      chrome.action.setBadgeText({ text: null as any, tabId });
    } catch {}
    syncActionBadge();
  }
});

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
          if (m && m[1]) dispFilename = decodeURIComponent(m[1]).trim();
        }
      }

      const isHls =
        cleanPath.endsWith(".m3u8") ||
        contentType === "application/vnd.apple.mpegurl" ||
        contentType === "application/x-mpegurl";
      const isDash = cleanPath.endsWith(".mpd") || contentType === "application/dash+xml";
      const isVideoStream =
        (contentType.startsWith("video/") && contentType !== "video/mp2t") ||
        /\.(mp4|mkv|webm|mov)(\?|$)/i.test(cleanPath);

      if (!isHls && !isDash && !isVideoStream) return;
      if (!isHls && !isDash && contentLength > 0 && contentLength < 64 * 1024) return;

      const format = isHls
        ? "HLS (m3u8)"
        : isDash
        ? "DASH (mpd)"
        : contentType.split("/")[1]?.toUpperCase() || "VIDEO";
      const title =
        dispFilename ||
        cleanPath.split("/").pop() ||
        `Stream (${format})`;

      const list = detectedMediaByTab.get(details.tabId) || [];
      const existingIdx = list.findIndex((m) => m.url === url);
      const entry = {
        url,
        title,
        type: "video",
        format,
        size: contentLength > 0 ? contentLength : undefined,
        source: "webRequest",
      };
      if (existingIdx >= 0) {
        list[existingIdx] = { ...list[existingIdx], ...entry };
      } else {
        list.unshift(entry);
      }
      detectedMediaByTab.set(details.tabId, list.slice(0, 50));
      syncActionBadge();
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

  // If EDM is asleep or disconnected, wake desktop first
  if (!socket || socket.readyState !== WebSocket.OPEN || connectionStatus !== "connected") {
    const wakeRes = await wakeDesktop(false);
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

  const ack = await sendWsCreateTask({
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

chrome.notifications.onClicked.addListener((notifId) => {
  if (notifId === "edm-wake-fail") {
    if (chrome.runtime.openOptionsPage) {
      chrome.runtime.openOptionsPage();
    }
  }
});

// Check helper status before initiating connection on worker start
async function initOnStartup() {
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
