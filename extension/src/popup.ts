// EDM Live Download Dashboard - Main Popup Controller

import { compareVersions } from "./utils/version";
import { autoDetectToken } from "./utils/token";
import {
  setSafeHtml,
  appendSvgMarkup,
  SVG_ICONS,
  CATEGORY_SVGS,
  formatBytes,
  formatSpeed,
  formatEta,
  escapeHtml,
  sanitizeUrl,
  type DownloadItem,
} from "./popup/helpers";
import * as mediaView from "./popup/mediaView";
import * as tasksView from "./popup/tasksView";
import * as tasksEvents from "./popup/tasksEvents";
import * as settingsView from "./popup/settingsView";
import * as diagnosticsView from "./popup/diagnosticsView";

class PopupController {
  private activeTab: "tasks" | "media" | "settings" = "tasks";
  private taskFilter: "all" | "active" | "completed" | "failed" = "all";
  private searchQuery: string = "";
  private isAddFormOpen: boolean = false;
  private newUrlInput: string = "";
  private newFileNameInput: string = "";

  private downloads: DownloadItem[] = [];
  private detectedMedia: Array<{
    key?: string;
    url: string;
    title: string;
    tabTitle?: string;
    thumbnail?: string;
    favIconUrl?: string;
    type: string;
    format?: string;
    duration?: number;
    quality?: string;
    size?: number;
  }> = [];
  private activeTabId?: number;
  private pageMediaMeta: {
    pageTitle?: string;
    pageUrl?: string;
    poster?: string;
    favIconUrl?: string;
    windowId?: number;
    videoPosters?: Array<{ src: string; poster: string }>;
    videoRect?: { left: number; top: number; width: number; height: number; vw: number; vh: number };
    capturedPreview?: boolean;
  } = {};
  private videoThumbCache: Map<string, string> = new Map();
  private videoThumbPending: Set<string> = new Set();
  private connectionState: string = "connecting";
  private lifecycleState: string = "active";
  private nmhHealth: { ok: boolean; reason?: string } = { ok: true };
  private nmhBridgeActive: boolean = false;
  private lastWsError: string | null = null;
  private diagnosticsReport: any = null;
  private isRepairing: boolean = false;
  private latencyMs: number = 0;
  private token: string = "";
  private interceptionEnabled: boolean = true;
  private extensionEnabled: boolean = true;
  private autoReconnect: boolean = true;
  private notifyComplete: boolean = true;
  private notifyFail: boolean = true;
  private youtubePillEnabled: boolean = true;
  private auditLogs: string[] = ["Popup initialized"];
  private currentVersion: string = "0.2.6";
  private expectedVersion: string = "";
  private updateStatus: string = "latest";
  private detectedBrowser: string = "browser";

  private pollInterval: any = null;
  private refreshRateMs: number = 500;
  private port: chrome.runtime.Port | null = null;
  private deletePreference: "always_ask" | "list_only" | "delete_file" = "always_ask";
  private pendingBatchLinks: Array<{ url: string; text: string; ext: string }> = [];
  private selectedBatchUrls: Set<string> = new Set();
  private batchFilterText: string = "";
  private batchCategory: string = "all";
  private batchReferrer: string = "";

  constructor() {
    try {
      this.currentVersion = chrome.runtime.getManifest().version;
    } catch {
      this.currentVersion = "0.2.6";
    }
    const verBadge = document.getElementById("extVersionBadge");
    if (verBadge) verBadge.textContent = `v${this.currentVersion}`;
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
    } catch {}
    this.init();
  }

  private async init() {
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
      const res: any = await new Promise((resolve) =>
        chrome.storage.local.get(["pending_batch_links"], resolve)
      );
      if (res?.pending_batch_links?.links?.length) {
        this.pendingBatchLinks = res.pending_batch_links.links;
        this.batchReferrer = res.pending_batch_links.referrer || "";
        this.selectedBatchUrls = new Set(
          this.pendingBatchLinks
            .filter((l) => l.ext && l.ext !== ".html" && l.ext !== ".htm")
            .map((l) => l.url)
        );
        if (this.selectedBatchUrls.size === 0) {
          this.selectedBatchUrls = new Set(this.pendingBatchLinks.map((l) => l.url));
        }
      }
    } catch {}
    this.render();
  }

  private connectPort() {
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
          if ("nmhBridgeActive" in msg) {
            this.nmhBridgeActive = Boolean(msg.nmhBridgeActive);
          }
          if ("lastWsError" in msg) {
            this.lastWsError = msg.lastWsError || null;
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
          if (msg.connectionStatus === "connected") {
            if (msg.palette) {
              document.documentElement.setAttribute("data-palette", msg.palette);
            }
            if (msg.fontFamily) {
              this.applyExtensionFont(msg.fontFamily);
            }
            if (msg.theme) {
              document.documentElement.setAttribute("data-theme", msg.theme);
            }
          }
          if (Array.isArray(msg.tasks)) {
            const deduped = new Map<string, DownloadItem>();
            for (const t of msg.tasks) {
              if (!t || typeof t.id !== "string") continue;
              deduped.set(t.id, {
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
                error_msg: t.error_msg || null,
                scan_status: typeof t.scan_status === "string" ? t.scan_status : null,
              });
            }
            this.downloads = Array.from(deduped.values());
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
                setSafeHtml(diagCard, this.renderDiagnosticsTab());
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
              setSafeHtml(diagCard, this.renderDiagnosticsTab());
              this.attachDiagnosticsEvents();
            }
          }
        } else if (msg.type === "wake_result") {
          const openBtn = document.getElementById("openEdmBtn") as HTMLButtonElement | null;
          if (openBtn) openBtn.disabled = false;
          if (!msg.ok) {
            this.nmhHealth = { ok: false, reason: msg.error || "Wake failed" };
            this.updateConnectionPill();
          }
        } else if (msg.type === "media_updated") {
          if (msg.tabId === this.activeTabId && Array.isArray(msg.media)) {
            this.detectedMedia = msg.media;
            this.syncMediaBadge();
            if (this.activeTab === "media") this.render();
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

  private updateAllCounters() {
    const isDone = (d: DownloadItem) => d.state === "completed";
    const activeDownloads = this.downloads.filter(
      (d) =>
        (d.state === "downloading" ||
          d.state === "probing" ||
          d.state === "connecting" ||
          d.state === "allocating" ||
          d.state === "queued" ||
          d.state === "finishing") &&
        !isDone(d)
    );
    const completedCount = this.downloads.filter((d) => isDone(d)).length;
    const failedCount = this.downloads.filter((d) => d.state === "failed" || d.state === "cancelled").length;
    const aggSpeed = activeDownloads.reduce((sum, d) => sum + (d.speed_bytes_per_sec || 0), 0);

    // Header badge matches All tasks count so badge, filter chips, and list always agree
    const badge = document.getElementById("tasksBadge");
    if (badge) {
      badge.innerText = String(this.downloads.length);
    }

    // Filter pills
    const pillAll = document.querySelector('.filter-pill[data-filter="all"]');
    if (pillAll) pillAll.textContent = `All (${this.downloads.length})`;

    const pillActive = document.querySelector('.filter-pill[data-filter="active"]');
    if (pillActive) pillActive.textContent = `Active (${activeDownloads.length})`;

    const pillDone = document.querySelector('.filter-pill[data-filter="completed"]');
    if (pillDone) pillDone.textContent = `Done (${completedCount})`;

    const pillFailed = document.querySelector('.filter-pill[data-filter="failed"]');
    if (pillFailed) pillFailed.textContent = `Failed${failedCount > 0 ? ` (${failedCount})` : ""}`;

    // Aggregate strip
    const strip = document.querySelector(".aggregate-strip");
    if (strip) {
      setSafeHtml(
        strip,
        `<span>Active: <span style="color: var(--accent); font-weight:600;">${activeDownloads.length}</span> · Completed: ${completedCount}</span>
         <span class="aggregate-speed">${formatSpeed(aggSpeed)} Total</span>`
      );
    }
  }

  private sendTaskAction(id: string, action: string, deleteFile: boolean = false) {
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
        req_id: crypto.randomUUID(),
      });
    }
  }

  private async loadSettings() {
    const data = await chrome.storage.local.get([
      "edm_refresh_rate",
      "edm_theme",
      "edm_palette",
      "edm_font_family",
      "edm_ws_token",
      "edm_extension_enabled",
      "edm_interception_enabled",
      "edm_auto_reconnect",
      "edm_notify_complete",
      "edm_notify_fail",
      "edm_youtube_pill_enabled",
      "deletePreference",
      "edm_delete_preference",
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
    if (data.edm_font_family) {
      this.applyExtensionFont(data.edm_font_family);
    }
    if (data.edm_theme) {
      document.documentElement.setAttribute("data-theme", data.edm_theme);
    }
    this.extensionEnabled = data.edm_extension_enabled !== false;
    this.updatePowerToggleButton();
    this.interceptionEnabled = data.edm_interception_enabled !== false;
    this.autoReconnect = data.edm_auto_reconnect !== false;
    this.notifyComplete = data.edm_notify_complete !== false;
    this.notifyFail = data.edm_notify_fail !== false;
    this.youtubePillEnabled = data.edm_youtube_pill_enabled !== false;

    if (data.edm_ws_token && data.edm_ws_token.length >= 32 && !data.edm_ws_token.startsWith("ed0000000000")) {
      this.token = data.edm_ws_token;
    } else {
      // Auto-detect token silently from desktop app
      this.detectTokenSilently();
    }
    this.fetchDetectedMedia();
  }

  private applyExtensionFont(fontId?: string) {
    const sys = '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif';
    const stacks: Record<string, string> = {
      system: sys,
      poppins: `"Poppins", ${sys}`,
      "open-sans": `"Open Sans", ${sys}`,
      "space-grotesk": `"Space Grotesk", ${sys}`,
      quicksand: `"Quicksand", ${sys}`,
      ubuntu: `"Ubuntu", ${sys}`,
      urbanist: `"Urbanist", ${sys}`,
    };
    const stack = (fontId && stacks[fontId]) || sys;
    document.documentElement.style.setProperty("--font-ui", stack);
    document.body.style.fontFamily = stack;
  }

  private fetchDetectedMedia() {
    chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
      const activeTab = tabs && tabs[0];
      if (activeTab && activeTab.id) {
        this.activeTabId = activeTab.id;
        if (activeTab.title) {
          this.pageMediaMeta.pageTitle = activeTab.title.trim();
        }
        if (activeTab.url) {
          this.pageMediaMeta.pageUrl = activeTab.url;
        }
        if (activeTab.favIconUrl) {
          this.pageMediaMeta.favIconUrl = activeTab.favIconUrl;
        }
        if (typeof activeTab.windowId === "number") {
          this.pageMediaMeta.windowId = activeTab.windowId;
        }
        if (activeTab.url && !this.pageMediaMeta.poster) {
          try {
            const u = new URL(activeTab.url);
            const ytId =
              u.hostname.includes("youtube.com")
                ? u.searchParams.get("v")
                : u.hostname === "youtu.be"
                ? u.pathname.replace(/^\//, "").split("/")[0]
                : "";
            if (ytId) {
              this.pageMediaMeta.poster = `https://i.ytimg.com/vi/${encodeURIComponent(ytId)}/hqdefault.jpg`;
            }
          } catch {}
        }

        const isHttpTab = Boolean(activeTab.url && /^https?:\/\//i.test(activeTab.url));
        try {
          chrome.tabs.sendMessage(activeTab.id, { action: "get_page_media_meta" }, (meta) => {
            if (!chrome.runtime.lastError && meta) {
              this.pageMediaMeta = {
                ...this.pageMediaMeta,
                pageTitle: meta.pageTitle || activeTab.title || this.pageMediaMeta.pageTitle,
                poster: meta.poster || this.pageMediaMeta.poster,
                videoPosters: Array.isArray(meta.videoPosters) ? meta.videoPosters : this.pageMediaMeta.videoPosters,
                videoRect: meta.videoRect || this.pageMediaMeta.videoRect,
              };
              if (this.activeTab === "media") this.render();
            }
            if (isHttpTab && !this.pageMediaMeta.poster && !this.pageMediaMeta.capturedPreview) {
              this.captureTabVideoThumbnail();
            }
          });
        } catch {
          if (isHttpTab && !this.pageMediaMeta.poster && !this.pageMediaMeta.capturedPreview) {
            this.captureTabVideoThumbnail();
          }
        }

        chrome.runtime.sendMessage({ action: "get_detected_media", tabId: activeTab.id }, (resp) => {
          if (resp && resp.ok && Array.isArray(resp.media)) {
            this.detectedMedia = resp.media;
            this.syncMediaBadge();
            if (this.activeTab === "media") {
              this.render();
            }
          }
        });
      }
    });
  }

  private captureTabVideoThumbnail() {
    if (this.pageMediaMeta.capturedPreview) return;
    this.pageMediaMeta.capturedPreview = true;
    chrome.runtime.sendMessage(
      { action: "capture_tab_preview", windowId: this.pageMediaMeta.windowId },
      (resp) => {
        if (!resp || !resp.ok || typeof resp.dataUrl !== "string") return;
        const img = new Image();
        img.onload = () => {
          try {
            const canvas = document.createElement("canvas");
            canvas.width = 148;
            canvas.height = 92;
            const ctx = canvas.getContext("2d");
            if (!ctx) return;
            const rect = this.pageMediaMeta.videoRect;
            if (rect && rect.vw > 0 && rect.vh > 0 && rect.width >= 80 && rect.height >= 50) {
              const scaleX = img.naturalWidth / rect.vw;
              const scaleY = img.naturalHeight / rect.vh;
              ctx.drawImage(
                img,
                Math.max(0, rect.left * scaleX),
                Math.max(0, rect.top * scaleY),
                Math.min(img.naturalWidth, rect.width * scaleX),
                Math.min(img.naturalHeight, rect.height * scaleY),
                0,
                0,
                148,
                92
              );
            } else {
              const targetAspect = 148 / 92;
              const srcW = Math.min(img.naturalWidth, Math.round(img.naturalHeight * targetAspect));
              const srcH = Math.min(img.naturalHeight, Math.round(srcW / targetAspect));
              const sx = Math.max(0, Math.round((img.naturalWidth - srcW) / 2));
              const sy = Math.max(0, Math.round((img.naturalHeight - srcH) / 3));
              ctx.drawImage(img, sx, sy, srcW, srcH, 0, 0, 148, 92);
            }
            const cropped = canvas.toDataURL("image/jpeg", 0.72);
            if (cropped.startsWith("data:image/jpeg")) {
              this.pageMediaMeta.poster = cropped;
              if (this.activeTab === "media") this.render();
            }
          } catch {}
        };
        img.src = resp.dataUrl;
      }
    );
  }

  private async resolveAutoDetectedToken(): Promise<{ token: string | null; error?: string }> {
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

  private async detectTokenSilently() {
    const { token } = await this.resolveAutoDetectedToken();
    if (token) {
      this.token = token;
      const input = document.getElementById("popupWsTokenInput") as HTMLInputElement;
      if (input) input.value = token;
    }
  }

  private bindHeaderNav() {
    const openEdmBtn = document.getElementById("openEdmBtn") as HTMLButtonElement | null;
    if (openEdmBtn) {
      openEdmBtn.addEventListener("click", () => {
        if (openEdmBtn.disabled || this.connectionState === "waking") return;
        openEdmBtn.disabled = true;
        this.connectionState = "waking";
        this.updateConnectionPill();
        if (this.port) {
          this.port.postMessage({ type: "wake_desktop", show_window: true });
        } else {
          chrome.runtime.sendMessage({ action: "wake_desktop", show_window: true }, (res) => {
            openEdmBtn.disabled = false;
            if (!res?.ok) {
              this.nmhHealth = { ok: false, reason: res?.error || "Wake failed" };
              this.updateConnectionPill();
            }
          });
        }
      });
    }

    document.querySelectorAll(".tab-btn").forEach((btn) => {
      btn.addEventListener("click", () => {
        const tab = btn.getAttribute("data-tab") as any;
        if (tab) {
          this.activeTab = tab;
          document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
          btn.classList.add("active");
          this.render();
          if (tab === "media") this.fetchDetectedMedia();
        }
      });
    });

    const toggleAddBtn = document.getElementById("toggleAddBtn");
    if (toggleAddBtn) {
      toggleAddBtn.addEventListener("click", () => {
        if (this.activeTab !== "tasks") {
          this.activeTab = "tasks";
          document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
          document.querySelector('.tab-btn[data-tab="tasks"]')?.classList.add("active");
          this.isAddFormOpen = true;
        } else {
          this.isAddFormOpen = !this.isAddFormOpen;
        }
        this.render();
      });
    }

    const powerBtn = document.getElementById("extPowerToggleBtn");
    if (powerBtn) {
      powerBtn.addEventListener("click", async () => {
        this.extensionEnabled = !this.extensionEnabled;
        await chrome.storage.local.set({ edm_extension_enabled: this.extensionEnabled });
        this.updatePowerToggleButton();
      });
    }

    // Global custom EDM tooltip for all [data-tooltip] elements
    let tipEl = document.getElementById("edmGlobalTooltip");
    if (!tipEl) {
      tipEl = document.createElement("div");
      tipEl.id = "edmGlobalTooltip";
      document.body.appendChild(tipEl);
    }
    let activeTarget: HTMLElement | null = null;
    const hideTip = () => {
      activeTarget = null;
      tipEl?.classList.remove("is-visible");
    };
    document.addEventListener("mouseover", (e) => {
      const target = (e.target as HTMLElement | null)?.closest<HTMLElement>("[data-tooltip]");
      if (!target || !tipEl) return;
      const msg = target.getAttribute("data-tooltip");
      if (!msg) return;
      activeTarget = target;
      tipEl.textContent = msg;
      tipEl.classList.add("is-visible");
      const rect = target.getBoundingClientRect();
      const tipRect = tipEl.getBoundingClientRect();
      let left = rect.left + rect.width / 2 - tipRect.width / 2;
      left = Math.max(8, Math.min(left, window.innerWidth - tipRect.width - 8));
      let top = rect.bottom + 6;
      if (top + tipRect.height > window.innerHeight - 6) {
        top = Math.max(6, rect.top - tipRect.height - 6);
      }
      tipEl.style.left = `${Math.round(left)}px`;
      tipEl.style.top = `${Math.round(top)}px`;
    });
    document.addEventListener("mouseout", (e) => {
      if (!activeTarget) return;
      const related = e.relatedTarget as Node | null;
      if (!related || !activeTarget.contains(related)) {
        hideTip();
      }
    });
    document.addEventListener("scroll", hideTip, true);
    document.addEventListener("mousedown", hideTip, true);
  }

  private updatePowerToggleButton() {
    const btn = document.getElementById("extPowerToggleBtn");
    const text = document.getElementById("extPowerToggleText");
    if (!btn || !text) return;
    btn.classList.toggle("is-on", this.extensionEnabled);
    btn.classList.toggle("is-off", !this.extensionEnabled);
    text.textContent = this.extensionEnabled ? "ON" : "OFF";
    btn.setAttribute(
      "data-tooltip",
      this.extensionEnabled ? "Turn extension OFF" : "Turn extension ON"
    );
  }

  private updateConnectionPill() {
    const pill = document.getElementById("connectionPill");
    const dot = document.getElementById("connectionDot");
    const text = document.getElementById("connectionText");
    if (!pill || !dot || !text) return;

    pill.style.cursor = "pointer";
    pill.setAttribute("data-tooltip", "Click to view Settings & Diagnostics");
    pill.onclick = () => {
      this.activeTab = "settings";
      document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
      document.querySelector('[data-tab="settings"]')?.classList.add("active");
      this.render();
      setTimeout(() => {
        document.getElementById("settings-diagnostics-card")?.scrollIntoView({ behavior: "smooth" });
      }, 50);
    };

    const openBtn = document.getElementById("openEdmBtn") as HTMLButtonElement | null;
    if (openBtn) openBtn.disabled = this.connectionState === "waking";
    dot.className = "status-dot";
    if (this.connectionState === "connected") {
      if (this.lifecycleState === "listener_sleep" || this.lifecycleState === "warm") {
        dot.classList.add("dot-asleep");
        text.innerText = "Connected (sleeping)";
      } else if (this.nmhBridgeActive) {
        dot.classList.add("dot-connected");
        text.innerText = "Connected";
        pill.title = "Connected via Native Messaging bridge (local WebSocket unavailable in this browser).";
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

  private render() {
    const app = document.getElementById("app");
    if (!app) return;

    const savedScrollTop = app.scrollTop;

    if (this.activeTab === "tasks") {
      setSafeHtml(app, this.renderTasksTab() + this.renderBatchModal());
      this.attachTasksEvents();
      this.attachBatchModalEvents();
    } else if (this.activeTab === "media") {
      setSafeHtml(app, this.renderMediaTab());
      this.attachMediaEvents();
    } else {
      setSafeHtml(app, this.renderSettingsTab());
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
  private getDisplayMediaList() {
    const raw = this.detectedMedia || [];
    const hasLargeMeta = raw.some((m) => /fbcdn\.net|cdninstagram\.com/i.test(m.url) && (m.size || 0) >= 700 * 1024);
    const out: typeof raw = [];
    const metaBestByVisual = new Map<string, number>();

    for (const m of raw) {
      const isMeta = /fbcdn\.net|cdninstagram\.com/i.test(m.url || "");
      if (isMeta && hasLargeMeta && m.size && m.size < 700 * 1024) continue;
      if (isMeta) {
        const sig = `${(m.tabTitle || this.pageMediaMeta.pageTitle || "").trim()}|${m.thumbnail || this.pageMediaMeta.poster || ""}`;
        const existingIdx = metaBestByVisual.get(sig);
        if (existingIdx !== undefined) {
          if ((m.size || 0) > (out[existingIdx].size || 0)) out[existingIdx] = m;
          continue;
        }
        metaBestByVisual.set(sig, out.length);
      }
      out.push(m);
    }
    return out;
  }

  private syncMediaBadge() {
    const count = this.getDisplayMediaList().length;
    const badge = document.getElementById("mediaBadge");
    if (badge) {
      badge.textContent = String(count);
      badge.style.display = count > 0 ? "inline-block" : "none";
    }
  }

  private renderMediaTab(): string { return mediaView.renderMediaTab.call(this); }
  private resolveBlobSourceForFrame(videoUrl: string): Promise<string | null> { return mediaView.resolveBlobSourceForFrame.call(this, videoUrl); }
  private extractFirstFrameFromUrl(videoUrl: string) { return mediaView.extractFirstFrameFromUrl.call(this, videoUrl); }
  private attachMediaEvents() { return mediaView.attachMediaEvents.call(this); }

  private renderTasksTab(): string { return tasksView.renderTasksTab.call(this); }
  private getFilteredBatchLinks() { return tasksView.getFilteredBatchLinks.call(this); }
  private renderBatchModal(): string { return tasksView.renderBatchModal.call(this); }
  private attachBatchModalEvents() { return tasksView.attachBatchModalEvents.call(this); }
  private getFilteredDownloads(): any[] { return tasksView.getFilteredDownloads.call(this); }
  private getCardMetaHtml(
    item: DownloadItem,
    isDownloading: boolean,
    isCompleted: boolean,
    isPaused: boolean,
    isQueued: boolean,
    total: number,
    done: number,
    pct: number
  ): string {
    return tasksView.getCardMetaHtml.call(this, item, isDownloading, isCompleted, isPaused, isQueued, total, done, pct);
  }
  private getCardActionsHtml(
    item: DownloadItem,
    isDownloading: boolean,
    isPaused: boolean,
    isQueued: boolean,
    isCompleted: boolean,
    isFailed: boolean
  ): string {
    return tasksView.getCardActionsHtml.call(this, item, isDownloading, isPaused, isQueued, isCompleted, isFailed);
  }
  private patchDownloadCard(card: HTMLElement, item: any) { return tasksView.patchDownloadCard.call(this, card, item); }
  private renderTasksListHtml(): string { return tasksView.renderTasksListHtml.call(this); }
  private renderTasksListOnly() { return tasksView.renderTasksListOnly.call(this); }

  private attachTasksEvents() { return tasksEvents.attachTasksEvents.call(this); }
  private attachCardActions() { return tasksEvents.attachCardActions.call(this); }

  private renderCustomDropdown(
    id: string,
    options: Array<{ value: string; label: string }>,
    selectedValue: string
  ): string {
    return settingsView.renderCustomDropdown.call(this, id, options, selectedValue);
  }
  private bindCustomDropdown(id: string, onSelect: (value: string) => void | Promise<void>) {
    return settingsView.bindCustomDropdown.call(this, id, onSelect);
  }
  private renderSettingsTab(): string { return settingsView.renderSettingsTab.call(this); }
  private attachSettingsEvents() { return settingsView.attachSettingsEvents.call(this); }

  private renderDiagnosticsTab(): string { return diagnosticsView.renderDiagnosticsTab.call(this); }
  private attachDiagnosticsEvents() { return diagnosticsView.attachDiagnosticsEvents.call(this); }
}

// Instantiate on popup load
if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", () => {
    (window as any).__app = new PopupController();
  });
} else {
  (window as any).__app = new PopupController();
}
