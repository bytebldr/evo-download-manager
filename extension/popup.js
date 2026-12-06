"use strict";
(() => {
  // src/utils/version.ts
  function parseSemver(v) {
    if (!v || typeof v !== "string") return null;
    const clean = v.trim().replace(/^[vV]/, "");
    const core = clean.split(/[-+]/)[0].trim();
    const parts = core.split(".");
    if (parts.length < 3) return null;
    const major = parseInt(parts[0], 10);
    const minor = parseInt(parts[1], 10);
    const patch = parseInt(parts[2], 10);
    if (Number.isNaN(major) || Number.isNaN(minor) || Number.isNaN(patch)) {
      return null;
    }
    return { major, minor, patch };
  }
  function compareVersions(a, b) {
    const va = parseSemver(a);
    const vb = parseSemver(b);
    if (va && vb) {
      if (va.major !== vb.major) return va.major > vb.major ? 1 : -1;
      if (va.minor !== vb.minor) return va.minor > vb.minor ? 1 : -1;
      if (va.patch !== vb.patch) return va.patch > vb.patch ? 1 : -1;
      return 0;
    }
    const sa = (a || "").trim().replace(/^[vV]/, "");
    const sb = (b || "").trim().replace(/^[vV]/, "");
    if (sa === sb) return 0;
    return sa > sb ? 1 : -1;
  }

  // src/utils/token.ts
  var DUMMY_TOKEN_PREFIX = "ed0000000000";
  var LOOPBACK_TOKEN_URLS = [
    "http://127.0.0.1:14370/token",
    "http://localhost:14370/token"
  ];
  function isValidToken(token) {
    return typeof token === "string" && token.trim().length >= 32 && !token.trim().startsWith(DUMMY_TOKEN_PREFIX);
  }
  async function autoDetectToken() {
    try {
      const nmhToken = await new Promise((resolve) => {
        chrome.runtime.sendNativeMessage("com.edm.nmh", { type: "get_token" }, (response) => {
          if (chrome.runtime.lastError || !response) {
            return resolve(null);
          }
          resolve(isValidToken(response.token) ? response.token.trim() : null);
        });
      });
      if (nmhToken) {
        await chrome.storage.local.set({ edm_ws_token: nmhToken });
        return nmhToken;
      }
    } catch {
    }
    const headers = {
      "X-EDM-Client": "extension"
    };
    if (typeof chrome !== "undefined" && chrome.runtime?.id) {
      headers["X-EDM-Extension-Id"] = chrome.runtime.id;
    }
    for (const url of LOOPBACK_TOKEN_URLS) {
      try {
        const resp = await fetch(url, {
          method: "GET",
          headers,
          cache: "no-store"
        });
        if (resp.ok) {
          const data = await resp.json();
          if (data && isValidToken(data.token)) {
            const token = data.token.trim();
            await chrome.storage.local.set({ edm_ws_token: token });
            return token;
          }
        }
      } catch {
      }
    }
    return null;
  }

  // src/popup.ts
  var SVG_ICONS = {
    play: `<svg viewBox="0 0 24 24" fill="currentColor"><polygon points="7 4 20 12 7 20 7 4"></polygon></svg>`,
    pause: `<svg viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"></rect><rect x="14" y="4" width="4" height="16" rx="1"></rect></svg>`,
    cancel: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>`,
    retry: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67"/></svg>`,
    openFile: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="12" y1="18" x2="12" y2="12"></line><line x1="9" y1="15" x2="15" y2="15"></line></svg>`,
    openFolder: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path></svg>`,
    copy: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg>`,
    trash: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>`,
    check: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>`,
    clock: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><polyline points="12 6 12 12 16 14"></polyline></svg>`
  };
  var CATEGORY_SVGS = {
    video: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"></rect><line x1="7" y1="2" x2="7" y2="22"></line><line x1="17" y1="2" x2="17" y2="22"></line><line x1="2" y1="12" x2="22" y2="12"></line><line x1="2" y1="7" x2="7" y2="7"></line><line x1="2" y1="17" x2="7" y2="17"></line><line x1="17" y1="17" x2="22" y2="17"></line><line x1="17" y1="7" x2="22" y2="7"></line></svg>`,
    music: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle></svg>`,
    compressed: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="21 8 21 21 3 21 3 8"></polyline><rect x="1" y="3" width="22" height="5"></rect><line x1="10" y1="12" x2="14" y2="12"></line></svg>`,
    document: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="16" y1="13" x2="8" y2="13"></line><line x1="16" y1="17" x2="8" y2="17"></line></svg>`,
    pictures: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"></rect><circle cx="8.5" cy="8.5" r="1.5"></circle><polyline points="21 15 16 10 5 21"></polyline></svg>`,
    programs: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"></polyline><polyline points="8 6 2 12 8 18"></polyline></svg>`
  };
  function formatBytes(bytes) {
    if (!bytes || bytes <= 0) return "0 B";
    const k = 1024;
    const sizes = ["B", "KB", "MB", "GB", "TB"];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return (bytes / Math.pow(k, i)).toFixed(1) + " " + sizes[i];
  }
  function formatSpeed(bytesPerSec) {
    if (!bytesPerSec || bytesPerSec <= 0) return "0 B/s";
    return formatBytes(bytesPerSec) + "/s";
  }
  function formatEta(total, done, speedBps) {
    if (total <= 0 || done === 0 && speedBps === 0) return "Probing...";
    if (total > 0 && done >= total) return "Finishing...";
    const remainingBytes = total - done;
    if (speedBps <= 0) return "Connecting...";
    const secs = Math.ceil(remainingBytes / speedBps);
    if (secs < 60) return `${secs}s remaining`;
    const mins = Math.floor(secs / 60);
    const remSecs = secs % 60;
    return `${mins}m ${remSecs}s remaining`;
  }
  function escapeHtml(str) {
    if (!str) return "";
    return String(str).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#039;");
  }
  var PopupController = class {
    constructor() {
      this.activeTab = "tasks";
      this.taskFilter = "all";
      this.searchQuery = "";
      this.isAddFormOpen = false;
      this.newUrlInput = "";
      this.newFileNameInput = "";
      this.downloads = [];
      this.detectedMedia = [];
      this.connectionState = "connecting";
      this.lifecycleState = "active";
      this.nmhHealth = { ok: true };
      this.diagnosticsReport = null;
      this.isRepairing = false;
      this.latencyMs = 0;
      this.token = "";
      this.interceptionEnabled = true;
      this.autoReconnect = true;
      this.notifyComplete = true;
      this.notifyFail = true;
      this.youtubePillEnabled = true;
      this.auditLogs = ["Popup initialized"];
      this.currentVersion = "0.0.14";
      this.expectedVersion = "";
      this.updateStatus = "latest";
      this.detectedBrowser = "browser";
      this.pollInterval = null;
      this.refreshRateMs = 500;
      this.port = null;
      this.deletePreference = "always_ask";
      this.pendingBatchLinks = [];
      this.selectedBatchUrls = /* @__PURE__ */ new Set();
      this.batchFilterText = "";
      this.batchCategory = "all";
      this.batchReferrer = "";
      try {
        this.currentVersion = chrome.runtime.getManifest().version;
      } catch {
        this.currentVersion = "0.1.5";
      }
      this.expectedVersion = this.currentVersion;
      try {
        if (typeof chrome !== "undefined" && chrome.storage?.local) {
          chrome.storage.local.get(["expected_extension_version", "edm_update_status"], (res) => {
            if (res && res.edm_update_status) {
              this.updateStatus = res.edm_update_status;
            }
            if (res && res.expected_extension_version && res.edm_update_status === "update_available") {
              this.expectedVersion = res.expected_extension_version;
            } else {
              this.expectedVersion = this.currentVersion;
            }
          });
        }
      } catch {
      }
      this.init();
    }
    async init() {
      const proBadge = document.querySelector(".pro-badge");
      if (proBadge) proBadge.textContent = `v${this.currentVersion}`;
      this.bindHeaderNav();
      const isExtensionEnv = typeof chrome !== "undefined" && !!chrome.runtime?.id;
      if (!isExtensionEnv) {
        this.connectionState = "disconnected";
        this.downloads = [];
        this.updateConnectionPill();
        this.render();
        return;
      }
      this.connectPort();
      await this.loadSettings();
      try {
        const res = await new Promise(
          (resolve) => chrome.storage.local.get(["pending_batch_links"], resolve)
        );
        if (res?.pending_batch_links?.links?.length) {
          this.pendingBatchLinks = res.pending_batch_links.links;
          this.batchReferrer = res.pending_batch_links.referrer || "";
          this.selectedBatchUrls = new Set(
            this.pendingBatchLinks.filter((l) => l.ext && l.ext !== ".html" && l.ext !== ".htm").map((l) => l.url)
          );
          if (this.selectedBatchUrls.size === 0) {
            this.selectedBatchUrls = new Set(this.pendingBatchLinks.map((l) => l.url));
          }
        }
      } catch {
      }
      this.render();
    }
    connectPort() {
      try {
        this.port = chrome.runtime.connect({ name: "popup" });
        this.port.onMessage.addListener((msg) => {
          if (msg.type === "snapshot") {
            this.connectionState = msg.connectionStatus || "asleep";
            if (msg.lifecycleState) {
              this.lifecycleState = msg.lifecycleState;
            }
            if (msg.nmhHealth) {
              this.nmhHealth = msg.nmhHealth;
            }
            if (msg.diagnosticsReport) {
              this.diagnosticsReport = msg.diagnosticsReport;
            }
            if (msg.currentVersion) {
              this.currentVersion = msg.currentVersion;
            }
            if (msg.browser) {
              this.detectedBrowser = msg.browser;
            }
            if (msg.delete_preference) {
              this.deletePreference = msg.delete_preference;
            } else if (msg.deletePreference) {
              this.deletePreference = msg.deletePreference;
            }
            this.updateConnectionPill();
            if (msg.palette) {
              document.documentElement.setAttribute("data-palette", msg.palette);
            }
            if (msg.theme) {
              document.documentElement.setAttribute("data-theme", msg.theme);
            }
            if (Array.isArray(msg.tasks)) {
              this.downloads = msg.tasks.map((t) => ({
                id: t.id,
                url: t.url || "",
                filename: t.filename,
                save_dir: t.save_dir || "Downloads",
                category: t.category || "General",
                state: t.status,
                size_total: t.total,
                size_done: t.downloaded,
                resumable: true,
                speed_bytes_per_sec: t.speed,
                connections: 8,
                created_at: Number(t.created_at) || (t.created_at ? Date.parse(t.created_at) : 0) || Date.now(),
                error_msg: t.error_msg || null
              }));
              this.downloads.sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
              this.updateAllCounters();
              if (this.activeTab === "tasks") {
                this.renderTasksListOnly();
              }
            }
          } else if (msg.type === "diagnostics_report") {
            if (msg.report) {
              this.diagnosticsReport = msg.report;
              if (this.activeTab === "settings") {
                const diagCard = document.getElementById("settings-diagnostics-card");
                if (diagCard) {
                  diagCard.innerHTML = this.renderDiagnosticsTab();
                  this.attachDiagnosticsEvents();
                }
              }
            }
          } else if (msg.type === "repair_result") {
            this.isRepairing = false;
            if (msg.report) {
              this.diagnosticsReport = msg.report;
            }
            if (this.activeTab === "settings") {
              const diagCard = document.getElementById("settings-diagnostics-card");
              if (diagCard) {
                diagCard.innerHTML = this.renderDiagnosticsTab();
                this.attachDiagnosticsEvents();
              }
            }
          }
        });
        this.port.onDisconnect.addListener(() => {
          this.port = null;
          this.connectionState = "disconnected";
          this.updateConnectionPill();
        });
      } catch (e) {
        console.warn("Could not connect port to background:", e);
      }
    }
    updateAllCounters() {
      const isDone = (d) => d.state === "completed" || d.size_total != null && d.size_total > 0 && d.size_done >= d.size_total && d.speed_bytes_per_sec === 0 && d.state !== "paused" && d.state !== "failed" && d.state !== "queued";
      const activeDownloads = this.downloads.filter(
        (d) => (d.state === "downloading" || d.state === "probing" || d.state === "connecting" || d.state === "allocating" || d.state === "queued" || d.state === "finishing") && !isDone(d)
      );
      const completedCount = this.downloads.filter((d) => isDone(d)).length;
      const failedCount = this.downloads.filter((d) => d.state === "failed" || d.state === "cancelled").length;
      const aggSpeed = activeDownloads.reduce((sum, d) => sum + (d.speed_bytes_per_sec || 0), 0);
      const badge = document.getElementById("tasksBadge");
      if (badge) {
        badge.innerText = String(this.downloads.length);
      }
      const pillAll = document.querySelector('.filter-pill[data-filter="all"]');
      if (pillAll) pillAll.textContent = `All (${this.downloads.length})`;
      const pillActive = document.querySelector('.filter-pill[data-filter="active"]');
      if (pillActive) pillActive.textContent = `Active (${activeDownloads.length})`;
      const pillDone = document.querySelector('.filter-pill[data-filter="completed"]');
      if (pillDone) pillDone.textContent = `Done (${completedCount})`;
      const pillFailed = document.querySelector('.filter-pill[data-filter="failed"]');
      if (pillFailed) pillFailed.textContent = `Failed${failedCount > 0 ? ` (${failedCount})` : ""}`;
      const strip = document.querySelector(".aggregate-strip");
      if (strip) {
        strip.innerHTML = `
        <span>Active: <span style="color: var(--accent); font-weight:600;">${activeDownloads.length}</span> \xB7 Completed: ${completedCount}</span>
        <span class="aggregate-speed">${formatSpeed(aggSpeed)} Total</span>
      `;
      }
    }
    sendTaskAction(id, action, deleteFile = false) {
      if (action === "remove") {
        this.downloads = this.downloads.filter((d) => d.id !== id);
        this.updateAllCounters();
        this.renderTasksListOnly();
      }
      if (this.port) {
        this.port.postMessage({
          type: "task_action",
          id,
          action,
          delete_file: deleteFile,
          req_id: crypto.randomUUID()
        });
      }
    }
    async loadSettings() {
      const data = await chrome.storage.local.get([
        "edm_refresh_rate",
        "edm_theme",
        "edm_palette",
        "edm_ws_token",
        "edm_interception_enabled",
        "edm_auto_reconnect",
        "edm_notify_complete",
        "edm_notify_fail",
        "edm_youtube_pill_enabled",
        "deletePreference",
        "edm_delete_preference"
      ]);
      if (data.deletePreference === "always_ask" || data.deletePreference === "list_only" || data.deletePreference === "delete_file") {
        this.deletePreference = data.deletePreference;
      } else if (data.edm_delete_preference === "always_ask" || data.edm_delete_preference === "list_only" || data.edm_delete_preference === "delete_file") {
        this.deletePreference = data.edm_delete_preference;
      }
      if (data.edm_refresh_rate) {
        this.refreshRateMs = parseInt(data.edm_refresh_rate, 10);
      }
      if (data.edm_palette) {
        document.documentElement.setAttribute("data-palette", data.edm_palette);
      }
      if (data.edm_theme) {
        document.documentElement.setAttribute("data-theme", data.edm_theme);
      }
      this.interceptionEnabled = data.edm_interception_enabled !== false;
      this.autoReconnect = data.edm_auto_reconnect !== false;
      this.notifyComplete = data.edm_notify_complete !== false;
      this.notifyFail = data.edm_notify_fail !== false;
      this.youtubePillEnabled = data.edm_youtube_pill_enabled !== false;
      if (data.edm_ws_token && data.edm_ws_token.length >= 32 && !data.edm_ws_token.startsWith("ed0000000000")) {
        this.token = data.edm_ws_token;
      } else {
        this.detectTokenSilently();
      }
      this.fetchDetectedMedia();
    }
    fetchDetectedMedia() {
      chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
        const activeTab = tabs && tabs[0];
        if (activeTab && activeTab.id) {
          chrome.runtime.sendMessage({ action: "get_detected_media", tabId: activeTab.id }, (resp) => {
            if (resp && resp.ok && Array.isArray(resp.media)) {
              this.detectedMedia = resp.media;
              const badge = document.getElementById("mediaBadge");
              if (badge) {
                if (this.detectedMedia.length > 0) {
                  badge.textContent = String(this.detectedMedia.length);
                  badge.style.display = "inline-block";
                } else {
                  badge.style.display = "none";
                }
              }
              if (this.activeTab === "media") {
                this.render();
              }
            }
          });
        }
      });
    }
    async resolveAutoDetectedToken() {
      const detected = await autoDetectToken();
      if (detected) {
        chrome.runtime.sendMessage({ action: "update_token", token: detected });
        return { token: detected };
      }
      return new Promise((resolve) => {
        chrome.runtime.sendMessage({ action: "auto_detect_token" }, (resp) => {
          if (resp && resp.ok && resp.token) {
            resolve({ token: resp.token });
          } else {
            resolve({ token: null, error: resp?.error });
          }
        });
      });
    }
    async detectTokenSilently() {
      const { token } = await this.resolveAutoDetectedToken();
      if (token) {
        this.token = token;
        const input = document.getElementById("popupWsTokenInput");
        if (input) input.value = token;
      }
    }
    bindHeaderNav() {
      const openEdmBtn = document.getElementById("openEdmBtn");
      if (openEdmBtn) {
        openEdmBtn.addEventListener("click", () => {
          this.connectionState = "waking";
          this.updateConnectionPill();
          if (this.port) {
            this.port.postMessage({ type: "wake_desktop", show_window: true });
          } else {
            chrome.runtime.sendMessage({ action: "wake_desktop", show_window: true });
          }
        });
      }
      document.querySelectorAll(".tab-btn").forEach((btn) => {
        btn.addEventListener("click", () => {
          const tab = btn.getAttribute("data-tab");
          if (tab) {
            this.activeTab = tab;
            document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
            btn.classList.add("active");
            this.render();
          }
        });
      });
    }
    updateConnectionPill() {
      const pill = document.getElementById("connectionPill");
      const dot = document.getElementById("connectionDot");
      const text = document.getElementById("connectionText");
      if (!pill || !dot || !text) return;
      pill.style.cursor = "pointer";
      pill.title = "Click to view Settings & Diagnostics";
      pill.onclick = () => {
        this.activeTab = "settings";
        document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
        document.querySelector('[data-tab="settings"]')?.classList.add("active");
        this.render();
        setTimeout(() => {
          document.getElementById("settings-diagnostics-card")?.scrollIntoView({ behavior: "smooth" });
        }, 50);
      };
      dot.className = "status-dot";
      if (this.connectionState === "connected") {
        if (this.lifecycleState === "listener_sleep" || this.lifecycleState === "warm") {
          dot.classList.add("dot-asleep");
          text.innerText = "Connected (sleeping)";
        } else {
          dot.classList.add("dot-connected");
          text.innerText = "Connected";
        }
      } else if (this.connectionState === "waking") {
        dot.classList.add("dot-waking");
        text.innerText = "Waking EDM...";
        pill.title = "EDM is starting up in the background. Please wait...";
      } else if (this.connectionState === "connecting" || this.connectionState === "reconnecting") {
        dot.classList.add("dot-connecting");
        text.innerText = "Connecting...";
      } else if (!this.nmhHealth.ok) {
        dot.classList.add("dot-failed");
        const err = this.nmhHealth.reason || "Native host not registered";
        text.innerText = err.length > 25 ? `Wake error: ${err.slice(0, 18)}...` : `Wake error: ${err}`;
        pill.title = `NMH Error: ${err}. Click to open Diagnostics & Repair.`;
      } else {
        dot.classList.add("dot-asleep");
        text.innerText = "Asleep, wakes automatically";
        pill.title = "EDM is asleep and wakes automatically on download. Click to view Diagnostics.";
      }
    }
    render() {
      const app = document.getElementById("app");
      if (!app) return;
      const savedScrollTop = app.scrollTop;
      if (this.activeTab === "tasks") {
        app.innerHTML = this.renderTasksTab() + this.renderBatchModal();
        this.attachTasksEvents();
        this.attachBatchModalEvents();
      } else if (this.activeTab === "media") {
        app.innerHTML = this.renderMediaTab();
        this.attachMediaEvents();
      } else {
        app.innerHTML = this.renderSettingsTab();
        this.attachSettingsEvents();
        this.attachDiagnosticsEvents();
      }
      if (savedScrollTop > 0) {
        app.scrollTop = savedScrollTop;
      }
    }
    // ─────────────────────────────────────────────────────────────
    // MEDIA TAB
    // ─────────────────────────────────────────────────────────────
    renderMediaTab() {
      if (!this.detectedMedia || this.detectedMedia.length === 0) {
        return `
        <div class="empty-state">
          <div class="empty-icon-box">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"></rect>
              <line x1="7" y1="2" x2="7" y2="22"></line>
              <line x1="17" y1="2" x2="17" y2="22"></line>
              <line x1="2" y1="12" x2="22" y2="12"></line>
            </svg>
          </div>
          <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">No video streams detected</div>
          <div style="font-size: 11px; color: var(--text-muted); max-width: 260px; line-height: 1.4;">Play any video on the active tab to capture and accelerate via EDM.</div>
          <button id="btnRescanMedia" class="btn-3d" style="margin-top: 4px; padding: 6px 14px;">Rescan Current Tab</button>
        </div>
      `;
      }
      const itemsHtml = this.detectedMedia.map((m, idx) => {
        const isAudio = m.type === "audio";
        const icon = isAudio ? CATEGORY_SVGS.music : CATEGORY_SVGS.video;
        return `
        <div class="card-3d" style="padding: 10px 12px; margin-bottom: 8px; display: flex; align-items: center; justify-content: space-between; gap: 10px;">
          <div style="display: flex; align-items: center; gap: 10px; min-width: 0; flex: 1;">
            <div style="width: 28px; height: 28px; border-radius: 6px; background: rgba(59, 130, 246, 0.1); border: 1px solid rgba(59, 130, 246, 0.25); display: flex; align-items: center; justify-content: center; flex-shrink: 0; color: #60a5fa;">
              ${icon}
            </div>
            <div style="min-width: 0; flex: 1;">
              <div style="font-size: 12px; font-weight: 600; color: var(--text-primary); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;" title="${escapeHtml(m.title)}">
                ${escapeHtml(m.title)}
              </div>
              <div style="display: flex; align-items: center; gap: 6px; margin-top: 3px;">
                <span style="font-size: 9.5px; padding: 1px 5px; border-radius: 4px; background: rgba(255, 255, 255, 0.08); color: var(--text-secondary);">${escapeHtml(m.format || m.type.toUpperCase())}</span>
                ${m.size ? `<span style="font-size: 9.5px; color: var(--text-secondary); font-variant-numeric: tabular-nums;">${formatBytes(m.size)}</span>` : ""}
                ${m.quality ? `<span style="font-size: 9.5px; padding: 1px 5px; border-radius: 4px; background: rgba(16, 185, 129, 0.15); color: #34d399; font-weight: 600;">${escapeHtml(m.quality)}</span>` : ""}
                ${m.duration ? `<span style="font-size: 9.5px; color: var(--text-muted);">${Math.floor(m.duration / 60)}m ${m.duration % 60}s</span>` : ""}
              </div>
            </div>
          </div>
          <button class="btn-3d btn-primary act-download-media" data-idx="${idx}" style="flex-shrink: 0; padding: 5px 12px; font-size: 11px;">
            Download
          </button>
        </div>
      `;
      }).join("");
      return `
      <div style="padding: 12px;">
        <div style="display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px;">
          <span style="font-size: 11px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.05em; color: var(--text-muted);">
            Detected Streams (${this.detectedMedia.length})
          </span>
          <button id="btnRescanMedia" class="btn-3d" style="font-size: 10px; padding: 3px 8px;">Refresh</button>
        </div>
        ${itemsHtml}
      </div>
    `;
    }
    attachMediaEvents() {
      const rescanBtn = document.getElementById("btnRescanMedia");
      if (rescanBtn) {
        rescanBtn.addEventListener("click", () => {
          this.fetchDetectedMedia();
        });
      }
      document.querySelectorAll(".act-download-media").forEach((btn) => {
        btn.addEventListener("click", () => {
          const idx = Number(btn.getAttribute("data-idx"));
          const media = this.detectedMedia[idx];
          if (media && media.url) {
            btn.textContent = "Sent...";
            btn.disabled = true;
            chrome.runtime.sendMessage(
              {
                action: "create_task",
                url: media.url,
                filename: media.title,
                created_at: Date.now()
              },
              (resp) => {
                if (resp && resp.ok) {
                  btn.textContent = "Added \u2713";
                  setTimeout(() => {
                    this.activeTab = "tasks";
                    document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
                    document.querySelector('.tab-btn[data-tab="tasks"]')?.classList.add("active");
                    this.render();
                  }, 800);
                } else {
                  btn.textContent = "Error";
                  setTimeout(() => {
                    btn.textContent = "Download";
                    btn.disabled = false;
                  }, 1500);
                }
              }
            );
          }
        });
      });
    }
    // ─────────────────────────────────────────────────────────────
    // 1. TASKS TAB
    // ─────────────────────────────────────────────────────────────
    renderTasksTab() {
      const isDone = (d) => d.state === "completed" || d.size_total != null && d.size_total > 0 && d.size_done >= d.size_total && d.speed_bytes_per_sec === 0 && d.state !== "paused" && d.state !== "failed" && d.state !== "queued";
      const activeDownloads = this.downloads.filter(
        (d) => (d.state === "downloading" || d.state === "probing" || d.state === "connecting" || d.state === "allocating" || d.state === "queued" || d.state === "finishing") && !isDone(d)
      );
      const aggSpeed = activeDownloads.reduce((sum, d) => sum + (d.speed_bytes_per_sec || 0), 0);
      const completedCount = this.downloads.filter((d) => isDone(d)).length;
      return `
      <div class="tasks-toolbar">
        <div class="toolbar-row">
          <div class="filter-pills">
            <button class="filter-pill ${this.taskFilter === "all" ? "active" : ""}" data-filter="all">All (${this.downloads.length})</button>
            <button class="filter-pill ${this.taskFilter === "active" ? "active" : ""}" data-filter="active">Active (${activeDownloads.length})</button>
            <button class="filter-pill ${this.taskFilter === "completed" ? "active" : ""}" data-filter="completed">Done (${completedCount})</button>
            <button class="filter-pill ${this.taskFilter === "failed" ? "active" : ""}" data-filter="failed">Failed</button>
          </div>
          <button id="toggleAddBtn" class="btn-add-icon" title="Add Download URL" aria-label="Add Download URL">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" style="width:15px;height:15px;"><line x1="12" y1="5" x2="12" y2="19"></line><line x1="5" y1="12" x2="19" y2="12"></line></svg>
          </button>
        </div>

        <div class="toolbar-row">
          <input type="text" id="taskSearch" class="search-input" placeholder="Search files or links..." value="${escapeHtml(this.searchQuery)}">
        </div>

        ${this.isAddFormOpen ? `
          <div class="settings-group" style="margin-top: 4px; padding: 8px;">
            <div style="font-weight: 600; font-size: 11px; margin-bottom: 4px;">Add New Download</div>
            <input type="text" id="newUrlInput" placeholder="https://example.com/file.mp4" value="${escapeHtml(this.newUrlInput)}" style="width: 100%; margin-bottom: 6px;">
            <input type="text" id="newFileNameInput" placeholder="File name (optional, e.g. video.mp4)" value="${escapeHtml(this.newFileNameInput)}" style="width: 100%; margin-bottom: 6px;">
            <div style="display: flex; justify-content: flex-end; gap: 6px;">
              <button id="cancelAddBtn" class="btn-3d">Cancel</button>
              <button id="startAddBtn" class="btn-3d btn-primary">Start Download</button>
            </div>
          </div>
        ` : ""}

        <div class="aggregate-strip">
          <span>Active: <span style="color: #60A5FA; font-weight:600;">${activeDownloads.length}</span> \xB7 Completed: ${completedCount}</span>
          <span class="aggregate-speed">${formatSpeed(aggSpeed)} Total</span>
        </div>
      </div>

      <div id="tasksListContainer" class="downloads-list">
        ${this.renderTasksListHtml()}
      </div>
    `;
    }
    getFilteredBatchLinks() {
      const q = this.batchFilterText.trim().toLowerCase();
      return this.pendingBatchLinks.filter((l) => {
        if (q && !l.url.toLowerCase().includes(q) && !l.text.toLowerCase().includes(q)) return false;
        if (this.batchCategory === "archives") return /^\.(zip|rar|7z|tar|gz|xz|iso)$/.test(l.ext);
        if (this.batchCategory === "media") return /^\.(mp4|mkv|webm|mov|mp3|flac|wav|m3u8|mpd)$/.test(l.ext);
        if (this.batchCategory === "docs") return /^\.(pdf|epub|docx?|xlsx?|csv)$/.test(l.ext);
        if (this.batchCategory === "torrents") return l.ext === ".torrent" || l.ext === "magnet";
        return true;
      });
    }
    renderBatchModal() {
      if (!this.pendingBatchLinks || this.pendingBatchLinks.length === 0) return "";
      const filtered = this.getFilteredBatchLinks();
      const rows = filtered.slice(0, 100).map((l) => {
        const checked = this.selectedBatchUrls.has(l.url) ? "checked" : "";
        const label = l.text || l.url.split("/").pop()?.split("?")[0] || l.url;
        return `
          <label style="display:flex;align-items:center;gap:8px;padding:6px 8px;border-bottom:1px solid var(--border-dim);cursor:pointer;font-size:11px;">
            <input type="checkbox" class="batch-link-cb" data-url="${escapeHtml(l.url)}" ${checked}>
            <div style="min-width:0;flex:1;">
              <div style="color:var(--text-primary);white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${escapeHtml(label)}</div>
              <div style="color:var(--text-muted);font-size:9.5px;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${escapeHtml(l.url)}</div>
            </div>
            ${l.ext ? `<span style="font-size:9.5px;padding:1px 5px;border-radius:4px;background:rgba(255,255,255,0.06);color:var(--text-secondary);">${escapeHtml(l.ext)}</span>` : ""}
          </label>
        `;
      }).join("");
      return `
      <div class="modal-overlay" id="batchModalOverlay">
        <div class="modal-dialog" style="max-width:390px;max-height:500px;">
          <div style="display:flex;align-items:center;justify-content:space-between;">
            <div class="modal-title">Download All Links (${this.selectedBatchUrls.size} selected)</div>
            <button id="batchCloseBtn" class="btn-3d" style="padding:3px 7px;">Close</button>
          </div>
          <input type="text" id="batchSearchInput" placeholder="Filter links by name or URL..." value="${escapeHtml(this.batchFilterText)}" style="width:100%;">
          <div class="filter-pills" style="flex-wrap:wrap;">
            ${["all", "archives", "media", "docs", "torrents"].map(
        (cat) => `<button class="filter-pill batch-cat-pill ${this.batchCategory === cat ? "active" : ""}" data-cat="${cat}">${cat.charAt(0).toUpperCase() + cat.slice(1)}</button>`
      ).join("")}
          </div>
          <div style="overflow-y:auto;max-height:240px;border:1px solid var(--border-subtle);border-radius:8px;background:var(--bg-chassis);">
            ${rows || `<div style="padding:16px;text-align:center;color:var(--text-muted);font-size:11px;">No matching links</div>`}
          </div>
          <div class="modal-buttons" style="justify-content:space-between;">
            <div style="display:flex;gap:6px;">
              <button id="batchSelectAllBtn" class="btn-3d">Select All</button>
              <button id="batchSelectNoneBtn" class="btn-3d">None</button>
            </div>
            <button id="batchStartBtn" class="btn-3d btn-primary">Download (${this.selectedBatchUrls.size})</button>
          </div>
        </div>
      </div>
    `;
    }
    attachBatchModalEvents() {
      if (this.pendingBatchLinks.length === 0) return;
      document.getElementById("batchCloseBtn")?.addEventListener("click", () => {
        this.pendingBatchLinks = [];
        chrome.storage.local.remove("pending_batch_links");
        this.render();
      });
      document.getElementById("batchSearchInput")?.addEventListener("input", (e) => {
        this.batchFilterText = e.target.value;
        this.render();
        const inp = document.getElementById("batchSearchInput");
        if (inp) {
          inp.focus();
          inp.setSelectionRange(inp.value.length, inp.value.length);
        }
      });
      document.querySelectorAll(".batch-cat-pill").forEach((btn) => {
        btn.addEventListener("click", () => {
          this.batchCategory = btn.getAttribute("data-cat") || "all";
          this.render();
        });
      });
      document.querySelectorAll(".batch-link-cb").forEach((cb) => {
        cb.addEventListener("change", () => {
          const url = cb.getAttribute("data-url") || "";
          if (cb.checked) this.selectedBatchUrls.add(url);
          else this.selectedBatchUrls.delete(url);
          const startBtn = document.getElementById("batchStartBtn");
          if (startBtn) startBtn.textContent = `Download (${this.selectedBatchUrls.size})`;
        });
      });
      document.getElementById("batchSelectAllBtn")?.addEventListener("click", () => {
        for (const l of this.getFilteredBatchLinks()) this.selectedBatchUrls.add(l.url);
        this.render();
      });
      document.getElementById("batchSelectNoneBtn")?.addEventListener("click", () => {
        for (const l of this.getFilteredBatchLinks()) this.selectedBatchUrls.delete(l.url);
        this.render();
      });
      document.getElementById("batchStartBtn")?.addEventListener("click", () => {
        const urls = Array.from(this.selectedBatchUrls);
        for (const url of urls) {
          chrome.runtime.sendMessage({
            action: "create_task",
            url,
            referrer: this.batchReferrer,
            created_at: Date.now()
          });
        }
        this.pendingBatchLinks = [];
        this.selectedBatchUrls.clear();
        chrome.storage.local.remove("pending_batch_links");
        this.render();
      });
    }
    getFilteredDownloads() {
      const sorted = this.downloads.slice().sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
      return sorted.filter((d) => {
        const matchesSearch = d.filename.toLowerCase().includes(this.searchQuery.toLowerCase()) || d.url.toLowerCase().includes(this.searchQuery.toLowerCase());
        const isDone = d.state === "completed" || d.size_total != null && d.size_total > 0 && d.size_done >= d.size_total && d.speed_bytes_per_sec === 0 && d.state !== "paused" && d.state !== "failed" && d.state !== "queued";
        const matchesFilter = this.taskFilter === "all" || this.taskFilter === "active" && (d.state === "downloading" || d.state === "probing" || d.state === "connecting" || d.state === "allocating" || d.state === "queued" || d.state === "finishing") && !isDone || this.taskFilter === "completed" && isDone || this.taskFilter === "failed" && (d.state === "failed" || d.state === "cancelled");
        return matchesSearch && matchesFilter;
      });
    }
    getCardMetaHtml(item, isDownloading, isCompleted, isPaused, isQueued, total, done, pct) {
      if (isDownloading) {
        return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>\u2022</span>
        <span style="color: var(--accent); font-weight: 600;">${formatSpeed(item.speed_bytes_per_sec)}</span>
        <span>\u2022</span>
        <span>${formatEta(total, done, item.speed_bytes_per_sec)}</span>
      `;
      } else if (isCompleted) {
        return `
        <span>${formatBytes(done || total)}</span>
        <span>\u2022</span>
        <span>${escapeHtml(item.category || "General")}</span>
        <span>\u2022</span>
        <span style="color: #34D399; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
          <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.check}</span> Finished
        </span>
      `;
      } else if (isPaused) {
        return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>\u2022</span>
        <span style="color: #FBBF24; font-weight: 600;">Paused</span>
      `;
      } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
        return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>\u2022</span>
        <span style="color: #F59E0B; font-weight: 600;">Link Expired</span>
      `;
      } else if (isQueued) {
        return `
        <span>${formatBytes(total || done)}</span>
        <span>\u2022</span>
        <span style="color: #60A5FA; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
          <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.clock}</span> Queued
        </span>
      `;
      } else {
        const failReason = item.error_msg ? escapeHtml(item.error_msg) : "Download failed or link expired";
        return `
        <span>${formatBytes(done)}</span>
        <span>\u2022</span>
        <span style="color: #F87171; font-weight: 600;" title="${failReason}">
          Failed${item.error_msg ? `: ${failReason}` : ""}
        </span>
      `;
      }
    }
    getCardActionsHtml(item, isDownloading, isPaused, isQueued, isCompleted, isFailed) {
      const isSyncable = this.connectionState === "connected";
      const disAttr = isSyncable ? "" : "disabled";
      const disStyle = isSyncable ? "" : 'style="opacity: 0.35; pointer-events: none; cursor: not-allowed;"';
      let primaryHtml = "";
      let pillHtml = "";
      if (isDownloading) {
        primaryHtml = `<button class="btn-circle btn-circle-accent act-pause" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Pause Download">${SVG_ICONS.pause}</button>`;
        pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Cancel Download">${SVG_ICONS.cancel}</button>`;
      } else if (isPaused) {
        primaryHtml = `<button class="btn-circle btn-circle-amber act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Resume Download">${SVG_ICONS.play}</button>`;
        pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Cancel Download">${SVG_ICONS.cancel}</button>`;
      } else if (isQueued) {
        primaryHtml = `<button class="btn-circle btn-circle-zinc act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Start Download">${SVG_ICONS.play}</button>`;
        pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Cancel Download">${SVG_ICONS.cancel}</button>`;
      } else if (isCompleted) {
        primaryHtml = `<button class="btn-circle btn-circle-emerald act-open-file" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Open File">${SVG_ICONS.openFile}</button>`;
        pillHtml += `<button class="btn-pill-icon act-open-folder" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Reveal in Explorer">${SVG_ICONS.openFolder}</button>`;
      } else if (isFailed) {
        primaryHtml = `<button class="btn-circle btn-circle-danger act-retry" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Retry Download">${SVG_ICONS.retry}</button>`;
      } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
        primaryHtml = `<button class="btn-circle btn-circle-amber act-refresh-link" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" title="Refresh Expired Link">${SVG_ICONS.retry}</button>`;
      }
      pillHtml += `
      <button class="btn-pill-icon act-copy" ${disAttr} ${disStyle} data-url="${escapeHtml(item.url || item.filename)}" title="Copy URL">${SVG_ICONS.copy}</button>
      <button class="btn-pill-icon btn-icon-danger act-delete" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-name="${escapeHtml(item.filename)}" title="Delete Task">${SVG_ICONS.trash}</button>
    `;
      return `${primaryHtml}<div class="actions-pill">${pillHtml}</div>`;
    }
    patchDownloadCard(card, item) {
      const total = item.size_total || 0;
      const done = item.size_done || 0;
      const pct = total > 0 ? Math.min(100, Math.round(done / total * 100)) : 0;
      const isCompleted = item.state === "completed" || total > 0 && done >= total && item.speed_bytes_per_sec === 0 && item.state !== "paused" && item.state !== "failed" && item.state !== "queued";
      const isDownloading = (item.state === "downloading" || item.state === "probing" || item.state === "allocating" || item.state === "finishing") && !isCompleted;
      const isPaused = item.state === "paused";
      const isQueued = item.state === "queued" || item.state === "connecting";
      const isFailed = item.state === "failed" || item.state === "cancelled";
      const expectedClass = isCompleted ? "card-completed" : isQueued ? "card-queued" : isDownloading ? "card-downloading" : "";
      const hasExactStateClass = expectedClass ? card.classList.contains(expectedClass) : !card.classList.contains("card-completed") && !card.classList.contains("card-queued") && !card.classList.contains("card-downloading");
      const prevState = card.getAttribute("data-state");
      if (!hasExactStateClass || prevState !== item.state) {
        card.setAttribute("data-state", item.state);
        card.classList.remove("card-completed", "card-queued", "card-downloading");
        if (expectedClass) card.classList.add(expectedClass);
        const actionsEl = card.querySelector(".card-actions-cluster");
        if (actionsEl) {
          actionsEl.innerHTML = this.getCardActionsHtml(
            item,
            isDownloading,
            isPaused,
            isQueued,
            isCompleted,
            isFailed
          );
          this.attachCardActions();
        }
      }
      const metaEl = card.querySelector(".card-meta-row");
      if (metaEl) {
        const newMeta = this.getCardMetaHtml(
          item,
          isDownloading,
          isCompleted,
          isPaused,
          isQueued,
          total,
          done,
          pct
        );
        if (metaEl.innerHTML !== newMeta) {
          metaEl.innerHTML = newMeta;
        }
      }
      const trackEl = card.querySelector(".card-progress-track");
      if (trackEl) {
        if (isQueued && pct === 0) {
          if (!trackEl.querySelector(".sweep-zinc") || trackEl.querySelector(".card-progress-fill")) {
            trackEl.innerHTML = `<div class="card-progress-sweep sweep-zinc"></div>`;
          }
        } else {
          const fillColorClass = isCompleted ? "fill-emerald" : isPaused ? "fill-amber" : isFailed ? "fill-rose" : "fill-accent";
          const targetPct = isCompleted ? 100 : pct;
          const targetWidth = `${targetPct}%`;
          let fillEl = trackEl.querySelector(".card-progress-fill");
          if (!fillEl) {
            trackEl.innerHTML = `<div class="card-progress-fill ${fillColorClass}" style="width:${targetWidth};"></div>`;
            fillEl = trackEl.querySelector(".card-progress-fill");
          } else {
            if (!fillEl.classList.contains(fillColorClass)) {
              fillEl.classList.remove("fill-emerald", "fill-amber", "fill-rose", "fill-accent");
              fillEl.classList.add(fillColorClass);
            }
            if (fillEl.style.width !== targetWidth) {
              fillEl.style.width = targetWidth;
            }
          }
          const shouldSweep = (isDownloading || isPaused) && targetPct < 100;
          let sweepWin = trackEl.querySelector(".card-sweep-window");
          if (shouldSweep) {
            const sweepClass = isPaused ? "sweep-amber" : "sweep-accent";
            if (!sweepWin) {
              sweepWin = document.createElement("div");
              sweepWin.className = "card-sweep-window";
              sweepWin.innerHTML = `<div class="card-progress-sweep ${sweepClass}"></div>`;
              trackEl.appendChild(sweepWin);
            } else {
              const sweepInner = sweepWin.querySelector(".card-progress-sweep");
              if (sweepInner && !sweepInner.classList.contains(sweepClass)) {
                sweepInner.classList.remove("sweep-amber", "sweep-accent", "sweep-zinc");
                sweepInner.classList.add(sweepClass);
              }
            }
            if (sweepWin.style.left !== targetWidth) {
              sweepWin.style.left = targetWidth;
            }
          } else if (sweepWin) {
            sweepWin.remove();
          }
        }
      }
    }
    renderTasksListHtml() {
      const filtered = this.getFilteredDownloads();
      if (filtered.length === 0) {
        if (this.connectionState === "connection_failed" || this.connectionState === "application_not_running") {
          return `
          <div class="empty-state">
            <div class="empty-icon-box" style="color: #F87171;">
              <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
                <path d="M12 22v-5"></path><path d="M9 8V2"></path><path d="M15 8V2"></path><path d="M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"></path>
              </svg>
            </div>
            <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">EDM Desktop App Not Reachable</div>
            <div style="font-size: 11px; color: var(--text-muted); max-width: 280px; line-height: 1.4;">Ensure the EDM Desktop application or Native Host is running on your system.</div>
            <button id="retryConnectBtn" class="btn-3d btn-primary" style="margin-top: 6px; padding: 6px 14px;">Retry Connection</button>
          </div>
        `;
        }
        return `
        <div class="empty-state">
          <div class="empty-icon-box">
            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
              <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
              <polyline points="7 10 12 15 17 10"></polyline>
              <line x1="12" y1="15" x2="12" y2="3"></line>
            </svg>
          </div>
          <div style="font-weight: 500; font-size: 13px; color: var(--text-primary);">No downloads found</div>
          <div style="font-size: 11px; color: var(--text-muted); max-width: 260px; line-height: 1.4;">Downloads added in the browser or EDM desktop will appear here.</div>
        </div>
      `;
      }
      const staleBanner = this.connectionState !== "connected" ? `
        <div class="stale-notice" style="display: flex; align-items: center; gap: 7px; padding: 7px 12px; border-bottom: 1px solid var(--border-dim); font-size: 10.5px; font-weight: 500; background: var(--bg-card); color: var(--text-secondary);">
          <span style="display: inline-block; width: 6px; height: 6px; border-radius: 50%; background: var(--accent); flex-shrink: 0;"></span>
          <span>EDM is asleep. Showing last known state (actions disabled until connected).</span>
        </div>
      ` : "";
      return staleBanner + filtered.map((item) => {
        const total = item.size_total || 0;
        const done = item.size_done || 0;
        const pct = total > 0 ? Math.min(100, Math.round(done / total * 100)) : 0;
        const isCompleted = item.state === "completed" || total > 0 && done >= total && item.speed_bytes_per_sec === 0 && item.state !== "paused" && item.state !== "failed" && item.state !== "queued";
        const isDownloading = (item.state === "downloading" || item.state === "probing" || item.state === "allocating" || item.state === "finishing") && !isCompleted;
        const isPaused = item.state === "paused";
        const isQueued = item.state === "queued" || item.state === "connecting";
        const isFailed = item.state === "failed" || item.state === "cancelled";
        let catClass = "tile-programs";
        let catSvg = CATEGORY_SVGS.programs;
        const ext = item.filename.split(".").pop()?.toLowerCase() || "";
        if ([
          "mp4",
          "mkv",
          "webm",
          "avi",
          "mov",
          "flv",
          "m4v",
          "ts",
          "mts",
          "m2ts",
          "vob",
          "ogv",
          "3gp",
          "3g2",
          "rm",
          "rmvb",
          "divx",
          "asf"
        ].includes(ext)) {
          catClass = "tile-video";
          catSvg = CATEGORY_SVGS.video;
        } else if ([
          "mp3",
          "flac",
          "wav",
          "m4a",
          "aac",
          "ogg",
          "wma",
          "opus",
          "aiff",
          "alac",
          "mid",
          "midi",
          "ape",
          "ac3",
          "dts",
          "amr"
        ].includes(ext)) {
          catClass = "tile-music";
          catSvg = CATEGORY_SVGS.music;
        } else if ([
          "zip",
          "rar",
          "7z",
          "tar",
          "gz",
          "iso",
          "bin",
          "7zip",
          "bz2",
          "xz",
          "dmg",
          "img",
          "vhd",
          "vhdx",
          "tgz",
          "tbz2",
          "cab",
          "cpio",
          "z",
          "lzma",
          "pkg",
          "deb",
          "rpm"
        ].includes(ext)) {
          catClass = "tile-compressed";
          catSvg = CATEGORY_SVGS.compressed;
        } else if ([
          "jpg",
          "jpeg",
          "png",
          "gif",
          "webp",
          "avif",
          "svg",
          "bmp",
          "ico",
          "tiff",
          "tif",
          "psd",
          "ai",
          "raw",
          "cr2",
          "nef",
          "heic",
          "heif",
          "dng"
        ].includes(ext)) {
          catClass = "tile-pictures";
          catSvg = CATEGORY_SVGS.pictures;
        } else if ([
          "pdf",
          "doc",
          "docx",
          "txt",
          "xlsx",
          "pptx",
          "epub",
          "csv",
          "rtf",
          "odt",
          "ods",
          "odp",
          "tsv",
          "md",
          "mobi",
          "azw3",
          "djvu",
          "pages",
          "numbers",
          "key"
        ].includes(ext)) {
          catClass = "tile-document";
          catSvg = CATEGORY_SVGS.document;
        }
        const metaHtml = this.getCardMetaHtml(
          item,
          isDownloading,
          isCompleted,
          isPaused,
          isQueued,
          total,
          done,
          pct
        );
        const actionsHtml = this.getCardActionsHtml(
          item,
          isDownloading,
          isPaused,
          isQueued,
          isCompleted,
          isFailed
        );
        const progressBarHtml = isQueued && pct === 0 ? `<div class="card-progress-track"><div class="card-progress-sweep sweep-zinc"></div></div>` : `<div class="card-progress-track">
                   <div class="card-progress-fill ${isCompleted ? "fill-emerald" : isPaused ? "fill-amber" : isFailed ? "fill-rose" : "fill-accent"}" style="width:${isCompleted ? 100 : pct}%;"></div>
                   ${(isDownloading || isPaused) && pct < 100 ? `<div class="card-sweep-window" style="left:${pct}%;"><div class="card-progress-sweep ${isPaused ? "sweep-amber" : "sweep-accent"}"></div></div>` : ""}
                 </div>`;
        return `
            <div class="download-card ${isCompleted ? "card-completed" : isQueued ? "card-queued" : "card-downloading"}" data-id="${escapeHtml(item.id)}">
              <div class="card-inner">
                <div class="card-icon-tile ${catClass}">
                  ${catSvg}
                </div>
                <div class="card-content">
                  <div class="card-title-row">
                    <div class="file-name" title="${escapeHtml(item.filename)}">${escapeHtml(item.filename)}</div>
                  </div>
                  ${progressBarHtml}
                  <div class="card-meta-row">
                    ${metaHtml}
                  </div>
                </div>
                <div class="card-actions-cluster">
                  ${actionsHtml}
                </div>
              </div>
            </div>
          `;
      }).join("");
    }
    renderTasksListOnly() {
      const app = document.getElementById("app");
      const container = document.getElementById("tasksListContainer");
      if (!container) return;
      const filtered = this.getFilteredDownloads();
      const existingCards = container.querySelectorAll(".download-card");
      let canPatch = existingCards.length === filtered.length && filtered.length > 0;
      if (canPatch) {
        for (let i = 0; i < filtered.length; i++) {
          if (existingCards[i].getAttribute("data-id") !== filtered[i].id) {
            canPatch = false;
            break;
          }
        }
      }
      if (canPatch) {
        for (let i = 0; i < filtered.length; i++) {
          this.patchDownloadCard(existingCards[i], filtered[i]);
        }
        return;
      }
      const savedScrollTop = app ? app.scrollTop : 0;
      container.innerHTML = this.renderTasksListHtml();
      this.attachCardActions();
      if (app && savedScrollTop > 0) {
        app.scrollTop = savedScrollTop;
      }
    }
    attachTasksEvents() {
      document.querySelectorAll(".filter-pill").forEach((pill) => {
        pill.addEventListener("click", () => {
          this.taskFilter = pill.getAttribute("data-filter");
          document.querySelectorAll(".filter-pill").forEach((p) => p.classList.remove("active"));
          pill.classList.add("active");
          this.renderTasksListOnly();
        });
      });
      const searchInp = document.getElementById("taskSearch");
      if (searchInp) {
        searchInp.addEventListener("input", (e) => {
          this.searchQuery = e.target.value;
          this.renderTasksListOnly();
        });
      }
      const toggleAddBtn = document.getElementById("toggleAddBtn");
      if (toggleAddBtn) {
        toggleAddBtn.addEventListener("click", () => {
          this.isAddFormOpen = !this.isAddFormOpen;
          this.render();
        });
      }
      const cancelAddBtn = document.getElementById("cancelAddBtn");
      if (cancelAddBtn) {
        cancelAddBtn.addEventListener("click", () => {
          this.isAddFormOpen = false;
          this.newUrlInput = "";
          this.newFileNameInput = "";
          this.render();
        });
      }
      const startAddBtn = document.getElementById("startAddBtn");
      if (startAddBtn) {
        startAddBtn.addEventListener("click", () => {
          const urlInp = document.getElementById("newUrlInput");
          const fileInp = document.getElementById("newFileNameInput");
          const url = urlInp?.value.trim();
          const filename = fileInp?.value.trim();
          if (!url) return;
          if (this.port) {
            this.port.postMessage({
              type: "create_task",
              url,
              filename: filename || void 0,
              created_at: Date.now()
            });
          }
          this.isAddFormOpen = false;
          this.newUrlInput = "";
          this.newFileNameInput = "";
          this.render();
        });
      }
      const retryBtn = document.getElementById("retryConnectBtn");
      if (retryBtn) {
        retryBtn.addEventListener("click", () => {
          if (this.port) {
            this.port.postMessage({ type: "reconnect" });
          }
          this.connectionState = "reconnecting";
          this.updateConnectionPill();
        });
      }
      this.attachCardActions();
    }
    attachCardActions() {
      document.querySelectorAll(".act-pause").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (id) {
            this.sendTaskAction(id, "pause");
          }
        });
      });
      document.querySelectorAll(".act-resume").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (id) {
            this.sendTaskAction(id, "resume");
          }
        });
      });
      document.querySelectorAll(".act-cancel").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          const card = btn.closest(".download-card");
          if (!id || !card) return;
          document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
          const bar = document.createElement("div");
          bar.className = "inline-action-bar";
          bar.innerHTML = `
          <span class="inline-action-label">Cancel this download?</span>
          <div class="inline-action-btns">
            <button type="button" class="inline-btn inline-btn-danger" data-inline="confirm">Confirm</button>
            <button type="button" class="inline-btn" data-inline="dismiss">Keep</button>
          </div>
        `;
          bar.addEventListener("click", (ev) => ev.stopPropagation());
          bar.querySelector('[data-inline="confirm"]')?.addEventListener("click", () => {
            bar.remove();
            this.sendTaskAction(id, "cancel");
          });
          bar.querySelector('[data-inline="dismiss"]')?.addEventListener("click", () => {
            bar.remove();
          });
          card.appendChild(bar);
        });
      });
      document.querySelectorAll(".act-retry").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (id) {
            this.sendTaskAction(id, "resume");
          }
        });
      });
      document.querySelectorAll(".act-open-file").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (id) this.sendTaskAction(id, "open_file");
        });
      });
      document.querySelectorAll(".act-open-folder").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (id) this.sendTaskAction(id, "open_folder");
        });
      });
      document.querySelectorAll(".act-copy").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const url = btn.getAttribute("data-url");
          if (url) {
            navigator.clipboard.writeText(url);
            const orig = btn.innerHTML;
            btn.innerHTML = "\u2713";
            setTimeout(() => {
              btn.innerHTML = orig;
            }, 1200);
          }
        });
      });
      document.querySelectorAll(".act-refresh-link").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          const card = btn.closest(".download-card");
          if (!id || !card) return;
          document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
          const bar = document.createElement("div");
          bar.className = "inline-action-bar inline-action-refresh";
          bar.innerHTML = `
          <input type="url" class="inline-url-input" placeholder="https://... (new download URL)" />
          <div class="inline-action-btns">
            <button type="button" class="inline-btn inline-btn-primary" data-inline="submit">Update</button>
            <button type="button" class="inline-btn" data-inline="dismiss">Cancel</button>
          </div>
        `;
          bar.addEventListener("click", (ev) => ev.stopPropagation());
          const urlInput = bar.querySelector(".inline-url-input");
          const submitRefresh = () => {
            const freshUrl = urlInput.value.trim();
            if (!/^https?:\/\//i.test(freshUrl)) {
              urlInput.style.borderColor = "#EF4444";
              urlInput.focus();
              return;
            }
            chrome.runtime.sendMessage({
              action: "refresh_task",
              task_id: id,
              new_url: freshUrl
            });
            bar.remove();
          };
          bar.querySelector('[data-inline="submit"]')?.addEventListener("click", submitRefresh);
          bar.querySelector('[data-inline="dismiss"]')?.addEventListener("click", () => bar.remove());
          urlInput.addEventListener("keydown", (ev) => {
            if (ev.key === "Enter") submitRefresh();
            if (ev.key === "Escape") bar.remove();
          });
          card.appendChild(bar);
          urlInput.focus();
        });
      });
      document.querySelectorAll(".act-delete").forEach((btn) => {
        btn.addEventListener("click", (e) => {
          e.stopPropagation();
          const id = btn.getAttribute("data-id");
          if (!id) return;
          this.sendTaskAction(id, "remove", this.deletePreference === "delete_file");
        });
      });
    }
    // ─────────────────────────────────────────────────────────────
    // 2. UNIFIED SETTINGS TAB
    // ─────────────────────────────────────────────────────────────
    renderSettingsTab() {
      return `
      <div class="settings-pane" style="padding: 12px; display: flex; flex-direction: column; gap: 12px;">
        <!-- WebSocket Authentication Token Card (matches user design) -->
        <div class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          <div class="settings-group-title" style="font-size: 13.5px; font-weight: 700; color: #FFFFFF; margin-bottom: 6px;">WebSocket Authentication Token</div>
          <div class="setting-desc" style="font-size: 11px; color: #8fa0be; line-height: 1.5; margin-bottom: 12px;">
            Copy this token from the EDM Desktop app: Settings &rarr; Network &amp; Browser Integration &rarr; Extension WebSocket Authentication Token.
          </div>
          <div style="display: flex; gap: 8px; align-items: center;">
            <input type="text" id="popupWsTokenInput" value="${escapeHtml(this.token || "")}" placeholder="Paste 64-character token here" style="flex: 1; height: 38px; background: #040914; border: 1px solid #1a2a44; border-radius: 8px; color: #FFFFFF; padding: 0 12px; font-family: monospace; font-size: 11.5px; outline: none;" spellcheck="false" autocomplete="off" />
            <button id="popupBtnAutoDetectToken" class="btn-3d" style="height: 38px; padding: 0 10px; font-size: 11px; white-space: nowrap;" title="Auto-detect token from EDM Desktop app">Auto-Detect</button>
            <button id="popupBtnSaveToken" class="btn-3d btn-primary" style="height: 38px; padding: 0 16px; font-size: 12px; font-weight: 600; white-space: nowrap; background: #2563EB;">Save</button>
          </div>
          <div id="popupTokenFeedback" style="font-size: 11px; margin-top: 8px; min-height: 16px;"></div>
        </div>

        <!-- Extension Updates & Hot Reload Card -->
        <div class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          <div class="settings-group-title" style="font-size: 13.5px; font-weight: 700; color: #FFFFFF; margin-bottom: 6px;">Extension Version &amp; App Sync</div>
          <div style="display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; font-size: 11px;">
            <span style="color: #8fa0be;">Installed Version: <strong style="color: #FFFFFF;">v${this.currentVersion}</strong></span>
            <span style="color: #8fa0be;">Expected: <strong style="color: #FFFFFF;">v${this.expectedVersion || this.currentVersion}</strong></span>
          </div>
          ${(() => {
        const cmp = compareVersions(this.currentVersion, this.expectedVersion || this.currentVersion);
        let badgeBg = "#065F46";
        let statusText = "Up to Date";
        let tooltip = "Installed extension matches desktop application version.";
        if (cmp < 0) {
          badgeBg = "#B45309";
          statusText = `Update Available (v${this.expectedVersion})`;
          tooltip = `A newer extension version is provided by EDM Desktop v${this.expectedVersion}.`;
        } else if (cmp > 0) {
          badgeBg = "#2563EB";
          statusText = `Ahead of app (v${this.expectedVersion || this.currentVersion})`;
          tooltip = `Installed extension (v${this.currentVersion}) is newer than desktop application (v${this.expectedVersion}).`;
        }
        return `
              <div style="font-size: 11px; margin-bottom: 12px; display: flex; align-items: center; gap: 6px;">
                <span style="color: #8fa0be;">Status:</span>
                <span title="${escapeHtml(tooltip)}" style="display: inline-block; padding: 2px 8px; border-radius: 4px; font-size: 10.5px; font-weight: 600; background: ${badgeBg}; color: #FFFFFF; cursor: help;">
                  ${escapeHtml(statusText)}
                </span>
                <span style="color: #64748B; font-size: 10px; margin-left: auto; text-transform: capitalize;">${escapeHtml(this.detectedBrowser)}</span>
              </div>
            `;
      })()}
          <div style="display: flex; gap: 8px; align-items: center;">
            <button id="popupBtnCheckUpdate" class="btn-3d" style="height: 34px; padding: 0 12px; font-size: 11px;">Check for Updates</button>
            <button id="popupBtnReloadExt" class="btn-3d btn-primary" style="height: 34px; padding: 0 12px; font-size: 11px; background: #2563EB;">Reload Extension</button>
          </div>
          <div id="popupUpdateFeedback" style="font-size: 11px; margin-top: 8px; min-height: 16px;"></div>
        </div>

        <!-- Download Interception Toggle -->
        <div class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          <div class="settings-group-title" style="font-size: 13.5px; font-weight: 700; color: #FFFFFF; margin-bottom: 6px;">Download Interception</div>
          <div class="setting-row" style="display: flex; justify-content: space-between; align-items: center;">
            <div>
              <div class="setting-label" style="font-size: 12px; font-weight: 600;">Automatic Interception</div>
              <div class="setting-desc" style="font-size: 11px; color: #8fa0be;">Route browser downloads to EDM accelerator</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="popupInterceptionToggle" ${this.interceptionEnabled ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
          <div style="font-size: 10.5px; color: #718096; margin-top: 8px; line-height: 1.4;">
            Tip: Hold <kbd style="background:#1e293b; padding:1px 4px; border-radius:3px; font-size:10px;">Shift</kbd> or <kbd style="background:#1e293b; padding:1px 4px; border-radius:3px; font-size:10px;">Alt</kbd> while clicking a link to bypass EDM and download via browser.
          </div>
        </div>

        <!-- Platform & Site Integrations -->
        <div class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          <div class="settings-group-title" style="font-size: 13.5px; font-weight: 700; color: #FFFFFF; margin-bottom: 6px;">Platform Integrations</div>
          <div class="setting-row" style="display: flex; justify-content: space-between; align-items: center;">
            <div>
              <div class="setting-label" style="font-size: 12px; font-weight: 600;">YouTube Quick Download Pill</div>
              <div class="setting-desc" style="font-size: 11px; color: #8fa0be;">Show quick download pill next to Subscribe on YouTube with quality &amp; audio extraction</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="youtubePillToggle" ${this.youtubePillEnabled ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
        </div>

        <!-- Download Deletion Policy -->
        <div class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          <div class="settings-group-title" style="font-size: 13.5px; font-weight: 700; color: #FFFFFF; margin-bottom: 6px;">Download Deletion Policy</div>
          <div class="setting-row" style="display: flex; justify-content: space-between; align-items: center;">
            <div>
              <div class="setting-label" style="font-size: 12px; font-weight: 600;">When removing a download</div>
              <div class="setting-desc" style="font-size: 11px; color: #8fa0be;">Choose default action when deleting downloads from list</div>
            </div>
            <select id="deletePrefSelect" style="background: #040914; border: 1px solid #1a2a44; border-radius: 8px; color: #FFFFFF; font-size: 11.5px; padding: 6px 10px;">
              <option value="always_ask" ${this.deletePreference === "always_ask" ? "selected" : ""}>Always ask (Show confirmation)</option>
              <option value="list_only" ${this.deletePreference === "list_only" ? "selected" : ""}>Remove from list only</option>
              <option value="delete_file" ${this.deletePreference === "delete_file" ? "selected" : ""}>Delete file &amp; remove (Recycle Bin / fallback)</option>
            </select>
          </div>
        </div>

        <!-- Desktop Connection & Bridge -->
        <div class="settings-group">
          <div class="settings-group-title">Desktop Connection &amp; Bridge</div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Connection Status</div>
              <div class="setting-desc">Live WebSocket link on 127.0.0.1:14370</div>
            </div>
            <button id="testConnBtn" class="btn-3d">Test Connection</button>
          </div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Auto-Reconnect</div>
              <div class="setting-desc">Automatically retry connection on drop</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="autoReconnectToggle" ${this.autoReconnect ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
        </div>

        <!-- Interface & Appearance -->
        <div class="settings-group">
          <div class="settings-group-title">Interface &amp; Appearance</div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Telemetry Refresh Rate</div>
              <div class="setting-desc">Live progress update frequency</div>
            </div>
            <select id="rateSelect">
              <option value="250" ${this.refreshRateMs === 250 ? "selected" : ""}>250 ms (Real-time)</option>
              <option value="500" ${this.refreshRateMs === 500 ? "selected" : ""}>500 ms (Standard)</option>
              <option value="1000" ${this.refreshRateMs === 1e3 ? "selected" : ""}>1000 ms (Relaxed)</option>
              <option value="2000" ${this.refreshRateMs === 2e3 ? "selected" : ""}>2000 ms (Battery Saver)</option>
            </select>
          </div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Theme Palette</div>
              <div class="setting-desc">Matches EDM desktop chassis</div>
            </div>
            <select id="themeSelect">
              <option value="dark" selected>Obsidian Dark (#000000)</option>
              <option value="blue">Deep Blue (#050B14)</option>
            </select>
          </div>
        </div>

        <!-- Browser Notifications -->
        <div class="settings-group">
          <div class="settings-group-title">Browser Notifications</div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Download Completed</div>
              <div class="setting-desc">Notify when a file finishes downloading</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="notifyCompleteToggle" ${this.notifyComplete ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
          <div class="setting-row">
            <div>
              <div class="setting-label">Download Failed / Error</div>
              <div class="setting-desc">Notify on network failure or stalled task</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="notifyFailToggle" ${this.notifyFail ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
        </div>

        <!-- Host Diagnostics Card -->
        <div id="settings-diagnostics-card" class="settings-group" style="padding: 14px; background: #070e1b; border: 1px solid #1a273e; border-radius: 10px;">
          ${this.renderDiagnosticsTab()}
        </div>
      </div>
    `;
    }
    attachSettingsEvents() {
      const tokenInput = document.getElementById("popupWsTokenInput");
      const btnSave = document.getElementById("popupBtnSaveToken");
      const btnAutoDetect = document.getElementById("popupBtnAutoDetectToken");
      const tokenFeedback = document.getElementById("popupTokenFeedback");
      const btnCheckUpdate = document.getElementById("popupBtnCheckUpdate");
      const btnReloadExt = document.getElementById("popupBtnReloadExt");
      const updateFeedback = document.getElementById("popupUpdateFeedback");
      const toggleInterception = document.getElementById("popupInterceptionToggle");
      if (toggleInterception) {
        toggleInterception.addEventListener("change", async () => {
          this.interceptionEnabled = toggleInterception.checked;
          await chrome.storage.local.set({ edm_interception_enabled: this.interceptionEnabled });
        });
      }
      const autoReconnectToggle = document.getElementById("autoReconnectToggle");
      if (autoReconnectToggle) {
        autoReconnectToggle.addEventListener("change", async () => {
          this.autoReconnect = autoReconnectToggle.checked;
          await chrome.storage.local.set({ edm_auto_reconnect: this.autoReconnect });
        });
      }
      const notifyCompleteToggle = document.getElementById("notifyCompleteToggle");
      if (notifyCompleteToggle) {
        notifyCompleteToggle.addEventListener("change", async () => {
          this.notifyComplete = notifyCompleteToggle.checked;
          await chrome.storage.local.set({ edm_notify_complete: this.notifyComplete });
        });
      }
      const notifyFailToggle = document.getElementById("notifyFailToggle");
      if (notifyFailToggle) {
        notifyFailToggle.addEventListener("change", async () => {
          this.notifyFail = notifyFailToggle.checked;
          await chrome.storage.local.set({ edm_notify_fail: this.notifyFail });
        });
      }
      const youtubePillToggle = document.getElementById("youtubePillToggle");
      if (youtubePillToggle) {
        youtubePillToggle.addEventListener("change", async () => {
          this.youtubePillEnabled = youtubePillToggle.checked;
          await chrome.storage.local.set({ edm_youtube_pill_enabled: this.youtubePillEnabled });
        });
      }
      const deletePrefSelect = document.getElementById("deletePrefSelect");
      if (deletePrefSelect) {
        deletePrefSelect.addEventListener("change", async () => {
          const val = deletePrefSelect.value;
          this.deletePreference = val;
          await chrome.storage.local.set({
            deletePreference: val,
            edm_delete_preference: val
          });
        });
      }
      if (btnSave && tokenInput) {
        btnSave.addEventListener("click", () => {
          const token = tokenInput.value.trim();
          if (token.length < 32) {
            if (tokenFeedback) {
              tokenFeedback.style.color = "#EF4444";
              tokenFeedback.textContent = "Token must be at least 32 characters long.";
            }
            return;
          }
          chrome.runtime.sendMessage({ action: "update_token", token }, (resp) => {
            if (resp && resp.ok) {
              this.token = token;
              if (tokenFeedback) {
                tokenFeedback.style.color = "#10B981";
                tokenFeedback.textContent = "Token saved! Reconnecting...";
                setTimeout(() => {
                  if (tokenFeedback) tokenFeedback.textContent = "";
                }, 2500);
              }
            } else if (tokenFeedback) {
              tokenFeedback.style.color = "#EF4444";
              tokenFeedback.textContent = "Failed to update token.";
            }
          });
        });
      }
      if (btnAutoDetect && tokenInput) {
        btnAutoDetect.addEventListener("click", async () => {
          if (tokenFeedback) {
            tokenFeedback.style.color = "#8FA0BE";
            tokenFeedback.textContent = "Auto-detecting token from EDM Desktop app...";
          }
          btnAutoDetect.disabled = true;
          const { token, error } = await this.resolveAutoDetectedToken();
          btnAutoDetect.disabled = false;
          if (token) {
            this.token = token;
            tokenInput.value = token;
            if (tokenFeedback) {
              tokenFeedback.style.color = "#10B981";
              tokenFeedback.textContent = "Token auto-detected and synchronized successfully!";
              setTimeout(() => {
                if (tokenFeedback) tokenFeedback.textContent = "";
              }, 3e3);
            }
          } else if (tokenFeedback) {
            tokenFeedback.style.color = "#EF4444";
            tokenFeedback.textContent = error || "Could not auto-detect token. Ensure EDM Desktop is running.";
          }
        });
      }
      if (btnCheckUpdate) {
        btnCheckUpdate.addEventListener("click", () => {
          if (updateFeedback) {
            updateFeedback.style.color = "#8FA0BE";
            updateFeedback.textContent = "Checking for extension updates against EDM Desktop...";
          }
          btnCheckUpdate.disabled = true;
          chrome.runtime.sendMessage({ action: "check_update" }, (resp) => {
            btnCheckUpdate.disabled = false;
            if (resp && resp.ok) {
              const cmp = compareVersions(this.currentVersion, resp.version);
              if (cmp < 0) {
                if (updateFeedback) {
                  updateFeedback.style.color = "#10B981";
                  updateFeedback.textContent = `Update available (v${resp.version})! Click Reload Extension to apply.`;
                }
              } else if (cmp > 0) {
                if (updateFeedback) {
                  updateFeedback.style.color = "#60A5FA";
                  updateFeedback.textContent = `Installed extension (v${this.currentVersion}) is ahead of running app (v${resp.version}).`;
                }
              } else if (updateFeedback) {
                updateFeedback.style.color = "#10B981";
                updateFeedback.textContent = `Extension is up to date (v${this.currentVersion}).`;
              }
            } else if (updateFeedback) {
              updateFeedback.style.color = "#EF4444";
              updateFeedback.textContent = resp?.error || "Couldn't reach EDM Desktop. Ensure EDM application is running.";
            }
          });
        });
      }
      if (btnReloadExt) {
        btnReloadExt.addEventListener("click", () => {
          if (updateFeedback) {
            updateFeedback.style.color = "#10B981";
            updateFeedback.textContent = "Extension reloaded. Reopen popup.";
          }
          chrome.runtime.sendMessage({ action: "reload_extension" });
          setTimeout(() => {
            window.close();
          }, 300);
        });
      }
      const testBtn = document.getElementById("testConnBtn");
      if (testBtn) {
        testBtn.addEventListener("click", () => {
          testBtn.innerText = "Pinging...";
          const token = this.token || tokenInput?.value.trim();
          chrome.runtime.sendMessage({ action: "test_token", token }, (resp) => {
            if (resp && resp.ok) {
              testBtn.innerText = `Connected (${resp.latency}ms)`;
              testBtn.style.color = "#34D399";
              this.latencyMs = resp.latency;
            } else {
              testBtn.innerText = "Failed";
              testBtn.style.color = "#F87171";
            }
            setTimeout(() => {
              testBtn.innerText = "Test Connection";
              testBtn.style.color = "";
            }, 2e3);
          });
        });
      }
      const rateSelect = document.getElementById("rateSelect");
      if (rateSelect) {
        rateSelect.addEventListener("change", async () => {
          const val = parseInt(rateSelect.value, 10);
          this.refreshRateMs = val;
          await chrome.storage.local.set({ edm_refresh_rate: val });
        });
      }
      const themeSelect = document.getElementById("themeSelect");
      if (themeSelect) {
        themeSelect.addEventListener("change", async () => {
          const val = themeSelect.value;
          document.documentElement.setAttribute("data-theme", val);
          await chrome.storage.local.set({ edm_theme: val });
        });
      }
      this.attachDiagnosticsEvents();
    }
    // ─────────────────────────────────────────────────────────────
    // 3. DIAGNOSTICS TAB
    // ─────────────────────────────────────────────────────────────
    renderDiagnosticsTab() {
      const rep = this.diagnosticsReport;
      if (!rep) {
        if (this.port) {
          this.port.postMessage({ type: "get_diagnostics" });
        }
        return `
        <div class="diag-view">
          <div class="empty-state">
            <div class="empty-icon">\u23F3</div>
            <div style="font-weight:600; font-size:12px;">Querying Native Messaging Host...</div>
            <div style="font-size:11px; color:var(--text-muted);">Inspecting system registry &amp; helper state</div>
          </div>
        </div>
      `;
      }
      const myExtId = typeof chrome !== "undefined" && chrome.runtime?.id ? chrome.runtime.id : "ginpdimhcdbojbhemgjedghkeolbcmgj";
      const browsers = rep.browsers || [];
      const helperOk = rep.helper_path && rep.browsers.some((b) => b.helper_registered && b.manifest_exists);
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
        wakeTimeDisplay = "\u2014 (Wake Failed)";
      } else if (rep.time_to_ready_ms !== null && rep.time_to_ready_ms !== void 0) {
        wakeTimeDisplay = `${rep.time_to_ready_ms} ms`;
      }
      return `
      <div class="diag-view">
        <div class="diag-header">
          <div style="font-size:12px; font-weight:700;">Host &amp; Wake Diagnostics</div>
          <div class="diag-actions">
            <button id="btnCopyDiag" class="btn-3d" style="font-size:10px; padding:3px 8px;">\u{1F4CB} Copy report</button>
            <button id="btnTestWakeDiag" class="btn-3d" style="font-size:10px; padding:3px 8px;">\u26A1 Test Wake</button>
            <button id="btnRepairDiag" class="btn-3d btn-primary" style="font-size:10px; padding:3px 8px;" ${this.isRepairing ? "disabled" : ""}>
              ${this.isRepairing ? "Repairing..." : "\u{1F527} Repair"}
            </button>
          </div>
        </div>

        <div id="diagToast" style="display:none; padding:4px 8px; border-radius:4px; font-size:10.5px; text-align:center;"></div>

        <!-- 1. System & Engine Overview -->
        <div class="diag-card">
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
          ${rep.app_exe_path ? `<div class="diag-row"><span class="diag-label">App Executable</span><span class="diag-val" title="${rep.app_exe_path}">${rep.app_exe_path.split(/[\\/]/).pop()}</span></div>` : ""}

          <div class="diag-row">
            <span class="diag-label">Native Messaging Helper</span>
            <span class="diag-badge ${helperOk ? "diag-badge-ok" : "diag-badge-err"}">${helperOk ? "Available" : "Missing / Unregistered"}</span>
          </div>
          ${rep.helper_path ? `<div class="diag-row"><span class="diag-label">Helper Executable</span><span class="diag-val" title="${rep.helper_path}">${rep.helper_path.split(/[\\/]/).pop()}</span></div>` : ""}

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

          <div class="diag-row">
            <span class="diag-label">Cold-Start Wake Time</span>
            <span class="diag-val">${wakeTimeDisplay}</span>
          </div>

          <div class="diag-row">
            <span class="diag-label">Last Wake Result</span>
            <span class="diag-badge ${rep.last_wake_error ? "diag-badge-err" : "diag-badge-ok"}">
              ${rep.last_wake_error ? `Failed: ${rep.last_wake_error}` : "OK / Ready"}
            </span>
          </div>
          ${rep.last_wake_timestamp ? `<div class="diag-row"><span class="diag-label">Last Wake Attempt</span><span class="diag-val">${new Date(rep.last_wake_timestamp).toLocaleTimeString()}</span></div>` : ""}
        </div>

        <!-- 2. Browser Registrations -->
        <div class="diag-card">
          <div class="diag-card-title">Browser Registrations (HKCU)</div>
          ${browsers.map((b) => {
        const browserName = b.browser.toUpperCase();
        const allOk = b.helper_registered && b.manifest_exists && b.helper_exists;
        return `
              <div style="border-bottom: 1px solid var(--border-subtle); padding-bottom: 6px; margin-bottom: 6px;">
                <div class="diag-row" style="margin-bottom: 4px;">
                  <strong style="color:var(--text-primary); font-size:11px;">${browserName}</strong>
                  <span class="diag-badge ${allOk ? "diag-badge-ok" : "diag-badge-err"}">
                    ${allOk ? "Registered" : "Incomplete"}
                  </span>
                </div>
                <div class="diag-row"><span class="diag-label">Manifest Key:</span><span class="diag-badge ${b.helper_registered ? "diag-badge-ok" : "diag-badge-err"}">${b.helper_registered ? "Present" : "Missing"}</span></div>
                <div class="diag-row"><span class="diag-label">Manifest File:</span><span class="diag-badge ${b.manifest_exists ? "diag-badge-ok" : "diag-badge-err"}">${b.manifest_exists ? "Exists" : "Missing"}</span></div>
                <div class="diag-row"><span class="diag-label">Helper Binary:</span><span class="diag-badge ${b.helper_exists ? "diag-badge-ok" : "diag-badge-err"}">${b.helper_exists ? "Exists" : "Missing"}</span></div>
                <div class="diag-row"><span class="diag-label">Extension Match:</span><span class="diag-badge ${b.origin_matched ? "diag-badge-ok" : "diag-badge-warn"}">${b.origin_matched ? "Matched" : "Unmatched"}</span></div>
                ${b.connected_extension_id ? `<div class="diag-row"><span class="diag-label">Connected ID:</span><span class="diag-val" style="font-size:10px;">${b.connected_extension_id}</span></div>` : ""}
              </div>
            `;
      }).join("")}
        </div>

        <!-- 3. Extension Identity -->
        <div class="diag-card">
          <div class="diag-card-title">Extension Environment</div>
          <div class="diag-row">
            <span class="diag-label">Active Extension ID</span>
            <span class="diag-val" title="${myExtId}">${myExtId}</span>
          </div>
          ${rep.connected_extension_id ? `
          <div class="diag-row">
            <span class="diag-label">Connected Extension ID</span>
            <span class="diag-val" style="color:var(--accent);" title="${rep.connected_extension_id}">${rep.connected_extension_id}</span>
          </div>
          ` : ""}
          <div class="diag-row">
            <span class="diag-label">Extension Version</span>
            <span class="diag-val">v${this.currentVersion || "0.0.14"}</span>
          </div>
          <div class="diag-row">
            <span class="diag-label">Operating System</span>
            <span class="diag-val">${rep.os || "Windows"}</span>
          </div>
        </div>
      </div>
    `;
    }
    attachDiagnosticsEvents() {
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
              toast.innerText = "\u2713 Diagnostics report copied to clipboard!";
              setTimeout(() => {
                toast.style.display = "none";
              }, 2500);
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
            btnTestWake.innerText = "\u26A1 Test Wake";
            if (resp && resp.ok) {
              if (toast) {
                toast.style.border = "1px solid rgba(16, 185, 129, 0.4)";
                toast.style.color = "#34D399";
                toast.innerText = "\u2713 EDM Desktop woken successfully! WebSocket port 14370 ready.";
                setTimeout(() => {
                  toast.style.display = "none";
                }, 3500);
              }
            } else if (toast) {
              toast.style.border = "1px solid rgba(239, 68, 68, 0.4)";
              toast.style.color = "#F87171";
              toast.innerText = `\u26A0 Wake test failed: ${resp?.error || "Timeout waiting for EDM desktop"}`;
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
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => {
      window.__app = new PopupController();
    });
  } else {
    window.__app = new PopupController();
  }
})();
