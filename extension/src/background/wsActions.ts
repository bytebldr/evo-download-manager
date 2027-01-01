import { detectCurrentBrowser } from "./nmhHelpers";

export function createWsActions(d: any, pendingAcks: Map<string, any>) {
  async function sendWsCreateTask(payload: {
  type: "create_task";
  req_id: string;
  url: string;
  cookies?: Array<{ name: string; value: string; domain?: string; path?: string }>;
  referrer?: string;
  user_agent?: string;
  filename?: string;
}, timeoutMs = 5000): Promise<{ ok: boolean; id?: string; error?: string; timedOut?: boolean }> {
  const sendViaNmh = async (): Promise<{ ok: boolean; id?: string; error?: string }> => {
    const nmhCookies = (payload.cookies || []).map((c) => ({
      name: c.name,
      value: c.value,
      domain: c.domain ?? null,
      path: c.path ?? null,
    }));
    const resp = await d.sendNmhRequest({
      type: "add_download",
      url: payload.url,
      referrer: payload.referrer || null,
      userAgent: payload.user_agent || navigator.userAgent,
      cookies: nmhCookies,
      filename: payload.filename || null,
      source: detectCurrentBrowser(),
    });
    if (resp && resp.type === "accepted") {
      d.setNmhBridgeActive(true);
      d.setConnectionStatus("connected");
      // Kick NMH polling even when the popup is closed so the toolbar badge count updates live.
      d.startNmhPolling(true);
      return { ok: true, id: resp.id };
    }
    return { ok: false, error: resp?.message || resp?.reason || "NMH add_download rejected" };
  };

  if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
    if (d.isNmhBridgeActive() && detectCurrentBrowser() === "firefox") {
      const nmhRes = await sendViaNmh();
      if (nmhRes.ok) return nmhRes;
    }
    const wake = await d.wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
    if ((!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) && detectCurrentBrowser() === "firefox") {
      return sendViaNmh();
    }
  }

  return new Promise((resolve) => {
    if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
      if (detectCurrentBrowser() === "firefox") {
        sendViaNmh().then(resolve);
        return;
      }
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(payload.req_id);
      resolve({ ok: false, error: "Timeout waiting for EDM desktop ack", timedOut: true });
    }, timeoutMs);

    pendingAcks.set(payload.req_id, { resolve, timer });
    d.getSocket().send(JSON.stringify(payload));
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
    // Optimistic removal from d.getLatestTasks() in background memory
    d.setLatestTasks(d.getLatestTasks().filter((t: any) => t.id !== id));
    d.notifyPopupPorts();
  }

  const sendActionViaNmh = async (): Promise<{ ok: boolean; error?: string }> => {
    const typeMap: Record<string, string> = {
      pause: "pause_download",
      resume: "resume_download",
      cancel: "cancel_download",
      retry: "retry_download",
      open_file: "open_downloaded_file",
      open_folder: "open_download_folder",
      remove: "remove_download_history",
    };
    const nmhType = typeMap[action];
    if (!nmhType) return { ok: false, error: `Unsupported NMH action: ${action}` };
    const msg: Record<string, any> = { type: nmhType, id };
    if (action === "remove") msg.delete_file = !!delete_file;
    const resp = await d.sendNmhRequest(msg);
    if (resp && resp.type === "success") {
      if (d.getPopupPorts().size > 0) d.syncTasksViaNmh();
      return { ok: true };
    }
    return { ok: false, error: resp?.message || "NMH action failed" };
  };

  if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
    if (d.isNmhBridgeActive() && detectCurrentBrowser() === "firefox") {
      return sendActionViaNmh();
    }
    const wake = await d.wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
    if ((!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) && detectCurrentBrowser() === "firefox") {
      return sendActionViaNmh();
    }
  }

  return new Promise((resolve) => {
    if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
      if (detectCurrentBrowser() === "firefox") {
        sendActionViaNmh().then(resolve);
        return;
      }
      return resolve({ ok: false, error: "WebSocket not connected to EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Action timeout waiting for EDM Desktop" });
    }, 4000);

    pendingAcks.set(rId, { resolve, timer });
    d.getSocket().send(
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

  if (d.getConnectionStatus() === "asleep" || !d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
    const wake = await d.wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
      return resolve({ ok: false, error: "WebSocket not connected or authenticated with EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Refresh task timeout waiting for EDM Desktop" });
    }, 16000);

    pendingAcks.set(rId, { resolve, timer });
    try {
      d.getSocket().send(
        JSON.stringify({
          type: "refresh_task",
          req_id: rId,
          task_id: taskId,
          new_url: newUrl,
        })
      );
    } catch (err: any) {
      clearTimeout(timer);
      pendingAcks.delete(rId);
      resolve({ ok: false, error: err?.message || "Failed to send refresh_task" });
    }
  });
}

// 5c. Send Probe Media (YouTube & Universal extractor inspection)
  async function sendWsProbeMedia(
  url: string,
  reqId?: string
): Promise<{ ok: boolean; variants?: any[]; error?: string }> {
  const rId = reqId || crypto.randomUUID();

  if (d.getConnectionStatus() === "asleep" || !d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN) {
    const wake = await d.wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
  }

  return new Promise((resolve) => {
    if (!d.getSocket() || d.getSocket().readyState !== WebSocket.OPEN || !d.isSocketAuthenticated()) {
      return resolve({ ok: false, error: "WebSocket not connected or authenticated with EDM Desktop" });
    }

    const timer = setTimeout(() => {
      pendingAcks.delete(rId);
      resolve({ ok: false, error: "Probe timeout waiting for EDM Desktop" });
    }, 12000);

    pendingAcks.set(rId, {
      resolve: (ack: any) => resolve(ack),
      timer,
    });

    try {
      d.getSocket().send(
        JSON.stringify({
          type: "probe_media",
          req_id: rId,
          media_url: url,
        })
      );
    } catch (err: any) {
      clearTimeout(timer);
      pendingAcks.delete(rId);
      resolve({ ok: false, error: err?.message || "Failed to send probe_media" });
    }
  });
}

  return { sendWsCreateTask, sendWsTaskAction, sendWsRefreshTask, sendWsProbeMedia };
}
