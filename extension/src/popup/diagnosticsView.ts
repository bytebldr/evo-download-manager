import { setSafeHtml, escapeHtml } from "./helpers";

export function renderDiagnosticsTab(this: any): string {
  const rep = this.diagnosticsReport;
  if (!rep) {
    if (this.port) {
      this.port.postMessage({ type: "get_diagnostics" });
    }
    return `
      <div class="diag-view">
        <div class="empty-state">
          <div class="empty-icon">⏳</div>
          <div style="font-weight:600; font-size:12px;">Querying Native Messaging Host...</div>
          <div style="font-size:11px; color:var(--text-muted);">Inspecting system registry &amp; helper state</div>
        </div>
      </div>
    `;
  }

  const fallbackId = this.detectedBrowser === "firefox" ? "edm@suvesh.dev" : "ginpdimhcdbojbhemgjedghkeolbcmgj";
  const myExtId = (typeof chrome !== "undefined" && chrome.runtime?.id) ? chrome.runtime.id : fallbackId;
  const browsers: any[] = rep.browsers || [];

  const helperOk = rep.helper_path && rep.browsers.some((b: any) => b.helper_registered && b.manifest_exists);
  const appOk = rep.app_installed;
  const wsOk = rep.ws_port_ready || this.connectionState === "connected";
  const hasWakeError = Boolean(rep.last_wake_error);

  let coreStatusText = "HEALTHY";
  let coreBadgeClass = "diag-badge-ok";
  if (hasWakeError) {
    coreStatusText = "ATTENTION NEEDED";
    coreBadgeClass = "diag-badge-err";
  } else if (!appOk || !helperOk) {
    coreStatusText = "CONFIG ERROR";
    coreBadgeClass = "diag-badge-err";
  } else if (!wsOk) {
    coreStatusText = "STANDBY (SLEEPING)";
    coreBadgeClass = "diag-badge-warn";
  }

  let wakeTimeDisplay = "Standby (Wakes on download)";
  if (hasWakeError) {
    wakeTimeDisplay = "— (Wake Failed)";
  } else if (rep.time_to_ready_ms !== null && rep.time_to_ready_ms !== undefined) {
    wakeTimeDisplay = `${rep.time_to_ready_ms} ms`;
  }

  const activityIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/></svg>`;
  const copyIcon = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>`;
  const zapIcon = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>`;
  const wrenchIcon = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/></svg>`;

  return `
    <div style="display:flex;flex-direction:column;gap:10px;">
      <div class="edm-card-head">
        <div class="edm-card-title-group">
          <span class="edm-card-icon">${activityIcon}</span>
          <span class="edm-card-title">Host &amp; Wake Diagnostics</span>
        </div>
        <div class="edm-diag-actions">
          <button id="btnCopyDiag" class="edm-btn edm-btn-secondary" style="height:28px;padding:0 9px;font-size:10.5px;">${copyIcon} Copy</button>
          <button id="btnTestWakeDiag" class="edm-btn edm-btn-secondary" style="height:28px;padding:0 9px;font-size:10.5px;">${zapIcon} Wake</button>
          <button id="btnRepairDiag" class="edm-btn edm-btn-primary" style="height:28px;padding:0 9px;font-size:10.5px;" ${this.isRepairing ? "disabled" : ""}>
            ${wrenchIcon} ${this.isRepairing ? "Repairing..." : "Repair"}
          </button>
        </div>
      </div>

      <div id="diagToast" style="display:none; padding:6px 10px; border-radius:6px; font-size:10.5px; text-align:center;"></div>

      <!-- 1. System & Engine Overview -->
      <div class="edm-diag-subcard">
        <div class="diag-card-title">
          <span>Core Components</span>
          <span class="diag-badge ${coreBadgeClass}">
            ${coreStatusText}
          </span>
        </div>

        <div class="diag-row">
          <span class="diag-label">EDM Desktop App</span>
          <span class="diag-badge ${appOk ? "diag-badge-ok" : "diag-badge-err"}">${appOk ? "Installed" : "Not Found"}</span>
        </div>
        ${rep.app_exe_path ? `<div class="diag-row"><span class="diag-label">App Executable</span><span class="diag-val" title="${escapeHtml(rep.app_exe_path)}">${escapeHtml(rep.app_exe_path.split(/[\\/]/).pop() || "")}</span></div>` : ""}

        <div class="diag-row">
          <span class="diag-label">Native Messaging Helper</span>
          <span class="diag-badge ${helperOk ? "diag-badge-ok" : "diag-badge-err"}">${helperOk ? "Available" : "Missing / Unregistered"}</span>
        </div>
        ${rep.helper_path ? `<div class="diag-row"><span class="diag-label">Helper Executable</span><span class="diag-val" title="${escapeHtml(rep.helper_path)}">${escapeHtml(rep.helper_path.split(/[\\/]/).pop() || "")}</span></div>` : ""}

        <div class="diag-row">
          <span class="diag-label">WebSocket Engine (14370)</span>
          <span class="diag-badge ${wsOk ? "diag-badge-ok" : "diag-badge-warn"}">${wsOk ? "Listening (Ready)" : "Offline (Asleep)"}</span>
        </div>

        <div class="diag-row">
          <span class="diag-label">Live WebSocket Sync</span>
          <span class="diag-badge ${this.connectionState === "connected" ? "diag-badge-ok" : this.connectionState === "connecting" ? "diag-badge-warn" : "diag-badge-err"}">
            ${this.connectionState.toUpperCase()}
          </span>
        </div>
        ${this.connectionState !== "connected" && this.lastWsError ? `<div class="diag-row"><span class="diag-label">Last WS Error</span><span class="diag-val" style="color:#F87171;" title="${escapeHtml(this.lastWsError)}">${escapeHtml(this.lastWsError)}</span></div>` : ""}

        <div class="diag-row">
          <span class="diag-label">Cold-Start Wake Time</span>
          <span class="diag-val">${wakeTimeDisplay}</span>
        </div>

        <div class="diag-row">
          <span class="diag-label">Last Wake Result</span>
          <span class="diag-badge ${rep.last_wake_error ? "diag-badge-err" : "diag-badge-ok"}">
            ${rep.last_wake_error ? `Failed: ${escapeHtml(rep.last_wake_error)}` : "OK / Ready"}
          </span>
        </div>
        ${rep.last_wake_timestamp ? `<div class="diag-row"><span class="diag-label">Last Wake Attempt</span><span class="diag-val">${new Date(rep.last_wake_timestamp).toLocaleTimeString()}</span></div>` : ""}
      </div>

      <!-- 2. Extension Identity -->
      <div class="edm-diag-subcard">
        <div class="diag-card-title">Extension Environment</div>
        <div class="diag-row">
          <span class="diag-label">Active Extension ID</span>
          <span class="diag-val" title="${escapeHtml(myExtId)}">${escapeHtml(myExtId)}</span>
        </div>
        ${rep.connected_extension_id ? `
        <div class="diag-row">
          <span class="diag-label">Connected Extension ID</span>
          <span class="diag-val" style="color:var(--accent);" title="${escapeHtml(rep.connected_extension_id)}">${escapeHtml(rep.connected_extension_id)}</span>
        </div>
        ` : ""}
        <div class="diag-row">
          <span class="diag-label">Extension Version</span>
          <span class="diag-val">v${escapeHtml(this.currentVersion || "0.0.14")}</span>
        </div>
        <div class="diag-row">
          <span class="diag-label">Operating System</span>
          <span class="diag-val">${escapeHtml(rep.os || "Windows")}</span>
        </div>
      </div>
    </div>
  `;
}

export function attachDiagnosticsEvents(this: any) {
  const btnCopy = document.getElementById("btnCopyDiag");
  const btnTestWake = document.getElementById("btnTestWakeDiag");
  const btnRepair = document.getElementById("btnRepairDiag");
  const toast = document.getElementById("diagToast");

  if (btnCopy) {
    btnCopy.addEventListener("click", () => {
      const text = JSON.stringify(this.diagnosticsReport, null, 2);
      navigator.clipboard.writeText(text).then(() => {
        if (toast) {
          toast.style.display = "block";
          toast.style.background = "rgba(16, 185, 129, 0.2)";
          toast.style.border = "1px solid rgba(16, 185, 129, 0.4)";
          toast.style.color = "#34D399";
          toast.innerText = "✓ Diagnostics report copied to clipboard!";
          setTimeout(() => { toast.style.display = "none"; }, 2500);
        }
      });
    });
  }

  if (btnTestWake) {
    btnTestWake.addEventListener("click", () => {
      btnTestWake.setAttribute("disabled", "true");
      btnTestWake.innerText = "Waking...";
      if (toast) {
        toast.style.display = "block";
        toast.style.background = "rgba(37, 99, 235, 0.2)";
        toast.style.border = "1px solid rgba(37, 99, 235, 0.4)";
        toast.style.color = "#60A5FA";
        toast.innerText = "Sending wake signal to Native Messaging Host...";
      }

      chrome.runtime.sendMessage({ action: "wake_desktop", show_window: false }, (resp) => {
        btnTestWake.removeAttribute("disabled");
        btnTestWake.innerText = "⚡ Test Wake";
        if (resp && resp.ok) {
          if (toast) {
            toast.style.border = "1px solid rgba(16, 185, 129, 0.4)";
            toast.style.color = "#34D399";
            toast.innerText = "✓ EDM Desktop woken successfully! WebSocket port 14370 ready.";
            setTimeout(() => { toast.style.display = "none"; }, 3500);
          }
        } else if (toast) {
          toast.style.border = "1px solid rgba(239, 68, 68, 0.4)";
          toast.style.color = "#F87171";
          toast.innerText = `⚠ Wake test failed: ${resp?.error || "Timeout waiting for EDM desktop"}`;
        }
        if (this.port) {
          this.port.postMessage({ type: "get_diagnostics" });
        }
      });
    });
  }

  if (btnRepair) {
    btnRepair.addEventListener("click", () => {
      this.isRepairing = true;
      btnRepair.setAttribute("disabled", "true");
      btnRepair.innerText = "Repairing...";
      if (this.port) {
        this.port.postMessage({ type: "repair_registration" });
      } else {
        chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "repair_registration" }, (_resp) => {
          this.isRepairing = false;
          this.render();
        });
      }
      if (toast) {
        toast.style.display = "block";
        toast.style.background = "rgba(37, 99, 235, 0.2)";
        toast.style.border = "1px solid rgba(37, 99, 235, 0.4)";
        toast.style.color = "#60A5FA";
        toast.innerText = "Repairing Native Messaging registration...";
      }
    });
  }
}
