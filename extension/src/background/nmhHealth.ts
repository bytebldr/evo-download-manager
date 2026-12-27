import { isValidToken } from "../utils/token";
import { detectCurrentBrowser, hasActiveTasks } from "./nmhHelpers";

export function createNmhHealth(d: any) {
async function checkNmhHealth(): Promise<{ ok: boolean; reason?: string; report?: any }> {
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
            const st = await checkIfEdmRunning();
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
            const myBrowser = rep.browsers.find((b: any) => b.origin_matched) || rep.browsers[0];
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
    } catch (e: any) {
      d.nmhHealth = { ok: false, reason: e?.message || "Failed to contact host" };
      d.notifyPopupPorts();
      resolve(d.nmhHealth);
    }
  });
}

let inFlightWakePromise: Promise<{ ok: boolean; token?: string; error?: string }> | null = null;

// 2b. Complete Wake Routine via Native Messaging Host
async function wakeDesktop(showWindow = false): Promise<{ ok: boolean; token?: string; error?: string }> {
  if (inFlightWakePromise) {
    // If user explicitly clicked Open EDM while a background wake is already running, still request show_window.
    if (showWindow) {
      try {
        if (detectCurrentBrowser() === "firefox" && d.firefoxWakePort) {
          d.firefoxWakePort.postMessage({ type: "wake", show_window: true });
        } else {
          chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "wake", show_window: true }, () => {
            void chrome.runtime.lastError;
          });
        }
      } catch {}
    }
    return inFlightWakePromise;
  }
  inFlightWakePromise = (async () => {
    d.isWaking = true;
    d.connectionStatus = "waking";
    d.notifyPopupPorts();
    try {
      const res = detectCurrentBrowser() === "firefox"
        ? await d.wakeViaPersistentPort(showWindow)
        : await new Promise<any>((resolve) => {
            chrome.runtime.sendNativeMessage(
              "com.edm.nmh",
              { type: "wake", show_window: showWindow },
              async (response) => {
                if (chrome.runtime.lastError) {
                  const err = chrome.runtime.lastError.message || "Failed to communicate with NMH";
                  // Check if EDM is already alive via loopback before surfacing a wake error
                  const runningCheck = await checkIfEdmRunning();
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
        const runningCheck = await checkIfEdmRunning();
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
        // On Firefox, cap the WS wait to 2.5s so blocked loopback WebSockets (code 1006)
        // fall back quickly to the verified NMH HTTP bridge instead of stalling downloads for 20s.
        const wsWaitMs = detectCurrentBrowser() === "firefox" ? 2500 : 20000;
        const connected = await connectWebSocketPromise(wsWaitMs, res.token);
        if (connected) {
          d.nmhBridgeActive = false;
          d.stopNmhPolling();
          d.connectionStatus = "connected";
          d.notifyPopupPorts();
          return { ok: true, token: res.token };
        }
        // Fallback: if EDM is live and reachable over NMH (zero WS/CORS), keep Firefox working cleanly.
        if (detectCurrentBrowser() === "firefox") {
          const st = await queryNmhRunning();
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
        // Secondary check: Did EDM start anyway?
        const runningCheck = await checkIfEdmRunning();
        if (runningCheck.running) {
          d.nmhHealth = { ok: true };
          if (runningCheck.token) {
            await chrome.storage.local.set({ edm_ws_token: runningCheck.token });
          }
          const connected = await connectWebSocketPromise(5000, runningCheck.token);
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
    } catch (err: any) {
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


async function connectWebSocketPromise(timeoutMs = 8000, overrideToken?: string): Promise<boolean> {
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

function queryNmhRunning(): Promise<{ running: boolean; token?: string }> {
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
          // get_status often omits the WS auth token; fetch it directly over NMH (zero CORS).
          chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_token" }, (tokRes) => {
            const tok = !chrome.runtime.lastError && isValidToken(tokRes?.token)
              ? tokRes.token.trim()
              : undefined;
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

async function checkIfEdmRunning(): Promise<{ running: boolean; token?: string }> {
  // On Firefox, query NMH first to avoid CORS preflight failures on older EDM.exe binaries.
  if (detectCurrentBrowser() === "firefox") {
    const nmhStatus = await queryNmhRunning();
    if (nmhStatus.running) return nmhStatus;
  }

  // 1. Direct HTTP loopback check on port 14370 (fastest, 100% reliable when desktop app is alive)
  try {
    const extId = d.getActiveExtId();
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

  if (detectCurrentBrowser() === "firefox") {
    return { running: false };
  }

  // 2. Query Native Messaging Host
  return queryNmhRunning();
}
  return { checkNmhHealth, wakeDesktop, connectWebSocketPromise, queryNmhRunning, checkIfEdmRunning };
}
