import { detectCurrentBrowser, hasActiveTasks } from "./nmhHelpers";

export function registerPopupPort(d: any, popupPorts: Set<chrome.runtime.Port>) {
chrome.runtime.onConnect.addListener((port) => {
  if (port.name === "popup") {
    // Reject content scripts or external senders; only extension popup/pages may control tasks.
    if (port.sender?.id !== chrome.runtime.id || port.sender?.tab) {
      try {
        port.disconnect();
      } catch {}
      return;
    }
    popupPorts.add(port);
    d.checkNmhHealth();
    if (d.isNmhBridgeActive()) {
      d.startNmhPolling(true);
    } else if (d.getSocket() && d.getSocket().readyState === WebSocket.OPEN && d.isSocketAuthenticated()) {
      try {
        d.getSocket().send(JSON.stringify({ type: "subscribe" }));
      } catch {}
    } else {
      // Service worker may have just woken from suspension; probe & reconnect immediately.
      d.checkIfEdmRunning().then((st) => {
        if (st.running) {
          if (st.token) chrome.storage.local.set({ edm_ws_token: st.token });
          d.connectWebSocket(false, st.token);
        }
      });
    }

    // Instantly receive last snapshot and connection status on connect
    port.postMessage({
      type: "snapshot",
      tasks: d.getLatestTasks(),
      connectionStatus: d.getConnectionStatus(),
      lifecycleState: d.getLatestLifecycleState(),
      nmhHealth: d.getNmhHealth(),
      nmhBridgeActive: d.isNmhBridgeActive(),
      lastWsError: d.getLastWsError(),
      diagnosticsReport: d.getLatestDiagnosticsReport(),
      epoch: d.getCurrentEpoch(),
      rev: d.getCurrentRev(),
      theme: d.getCurrentTheme(),
      palette: d.getCurrentPalette(),
      fontFamily: d.getCurrentFontFamily(),
      currentVersion: chrome.runtime.getManifest().version,
      browser: detectCurrentBrowser(),
    });

    port.onMessage.addListener((msg) => {
      if (msg.type === "task_action" && msg.id && msg.action) {
        d.sendWsTaskAction(msg.id, msg.action, msg.delete_file, msg.req_id).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id: msg.req_id || "" });
          } catch {}
        });
      } else if (msg.type === "create_task") {
        const req_id = msg.req_id || crypto.randomUUID();
        const rawUrl = typeof msg.url === "string" ? msg.url.trim() : "";
        if (!/^(https?:\/\/|magnet:)/i.test(rawUrl)) {
          try {
            port.postMessage({ type: "ack", ok: false, error: "Invalid or unsupported URL scheme", req_id });
          } catch {}
          return;
        }
        (async () => {
          let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
          if (/^https?:\/\//i.test(rawUrl)) {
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
          const ack = await d.sendWsCreateTask({
            ...msg,
            url: rawUrl,
            cookies: msg.cookies || cookies,
            user_agent: msg.user_agent || navigator.userAgent,
            req_id,
          });
          try {
            port.postMessage({ type: "ack", ...ack, req_id });
          } catch {}
        })();
      } else if (msg.type === "refresh_task") {
        const req_id = msg.req_id || crypto.randomUUID();
        const newUrl = typeof msg.new_url === "string" ? msg.new_url.trim() : "";
        if (!/^https?:\/\//i.test(newUrl)) {
          try {
            port.postMessage({ type: "ack", ok: false, error: "Invalid refresh URL scheme", req_id });
          } catch {}
          return;
        }
        d.sendWsRefreshTask(msg.task_id, newUrl, req_id).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id });
          } catch {}
        });
      } else if (msg.type === "reconnect") {
        d.connectWebSocket();
      } else if (msg.type === "wake_desktop") {
        d.wakeDesktop(!!msg.show_window).then((res) => {
          try {
            port.postMessage({ type: "wake_result", ...res });
          } catch {}
        });
      } else if (msg.type === "get_diagnostics") {
        d.checkNmhHealth().then((h) => {
          try {
            port.postMessage({ type: "diagnostics_report", report: h.report || d.getLatestDiagnosticsReport() });
          } catch {}
        });
      } else if (msg.type === "repair_registration") {
        chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "repair_registration" }, (resp) => {
          d.checkNmhHealth().then((h) => {
            try {
              port.postMessage({
                type: "repair_result",
                ok: !!resp?.ok,
                message: resp?.message || "Repair completed",
                report: h.report || d.getLatestDiagnosticsReport(),
              });
            } catch {}
          });
        });
      }
    });

    port.onDisconnect.addListener(() => {
      popupPorts.delete(port);
      if (popupPorts.size === 0 && !hasActiveTasks(d.getLatestTasks())) d.stopNmhPolling();
    });
  }
});
}
