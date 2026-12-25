// EDM Live Download Dashboard - Main Popup Controller

import { compareVersions } from "./utils/version";
import { autoDetectToken } from "./utils/token";

function setSafeHtml(el: Element, html: string) {
  const doc = new DOMParser().parseFromString(html, "text/html");
  el.replaceChildren(...Array.from(doc.body.childNodes));
}

function appendSvgMarkup(el: Element, svgMarkup: string) {
  const svgEl = new DOMParser().parseFromString(svgMarkup, "image/svg+xml").documentElement;
  if (svgEl && svgEl.tagName.toLowerCase() === "svg") {
    el.appendChild(document.importNode(svgEl, true));
  }
}

interface DownloadItem {
  id: string;
  url: string;
  filename: string;
  save_dir: string;
  category: string;
  state: string;
  size_total: number | null;
  size_done: number;
  resumable: boolean;
  speed_bytes_per_sec: number;
  connections: number;
  created_at: number;
  completed_at?: string | null;
  error_msg?: string | null;
  scan_status?: string | null;
}

const SVG_ICONS = {
  play: `<svg viewBox="0 0 24 24" fill="currentColor"><polygon points="7 4 20 12 7 20 7 4"></polygon></svg>`,
  pause: `<svg viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16" rx="1"></rect><rect x="14" y="4" width="4" height="16" rx="1"></rect></svg>`,
  cancel: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>`,
  retry: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21.5 2v6h-6M21.34 15.57a10 10 0 1 1-.57-8.38l5.67-5.67"/></svg>`,
  openFile: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="12" y1="18" x2="12" y2="12"></line><line x1="9" y1="15" x2="15" y2="15"></line></svg>`,
  openFolder: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path></svg>`,
  copy: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg>`,
  trash: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>`,
  check: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>`,
  clock: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><polyline points="12 6 12 12 16 14"></polyline></svg>`,
};

const CATEGORY_SVGS = {
  video: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="20" rx="2.18" ry="2.18"></rect><line x1="7" y1="2" x2="7" y2="22"></line><line x1="17" y1="2" x2="17" y2="22"></line><line x1="2" y1="12" x2="22" y2="12"></line><line x1="2" y1="7" x2="7" y2="7"></line><line x1="2" y1="17" x2="7" y2="17"></line><line x1="17" y1="17" x2="22" y2="17"></line><line x1="17" y1="7" x2="22" y2="7"></line></svg>`,
  music: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle></svg>`,
  compressed: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="21 8 21 21 3 21 3 8"></polyline><rect x="1" y="3" width="22" height="5"></rect><line x1="10" y1="12" x2="14" y2="12"></line></svg>`,
  document: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="16" y1="13" x2="8" y2="13"></line><line x1="16" y1="17" x2="8" y2="17"></line></svg>`,
  pictures: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"></rect><circle cx="8.5" cy="8.5" r="1.5"></circle><polyline points="21 15 16 10 5 21"></polyline></svg>`,
  programs: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"></polyline><polyline points="8 6 2 12 8 18"></polyline></svg>`,
};

// Format helpers
function formatBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return "0 B";
  const k = 1024;
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return (bytes / Math.pow(k, i)).toFixed(1) + " " + sizes[i];
}

function formatSpeed(bytesPerSec: number): string {
  if (!bytesPerSec || bytesPerSec <= 0) return "0 B/s";
  return formatBytes(bytesPerSec) + "/s";
}

function formatEta(total: number, done: number, speedBps: number): string {
  if (total <= 0 || (done === 0 && speedBps === 0)) return "Probing...";
  if (total > 0 && done >= total) return "Finishing...";
  const remainingBytes = total - done;
  if (speedBps <= 0) return "Connecting...";
  const secs = Math.ceil(remainingBytes / speedBps);
  if (secs < 60) return `${secs}s remaining`;
  const mins = Math.floor(secs / 60);
  const remSecs = secs % 60;
  return `${mins}m ${remSecs}s remaining`;
}

// Security: Prevent Stored XSS / DOM Injection from unvetted network inputs
function escapeHtml(str: string | null | undefined): string {
  if (!str) return "";
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

function sanitizeUrl(rawUrl: string | null | undefined): string {
  if (!rawUrl) return "about:blank";
  try {
    const parsed = new URL(rawUrl);
    if (parsed.protocol === "http:" || parsed.protocol === "https:") {
      return parsed.href;
    }
  } catch {}
  return "about:blank";
}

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
  private currentVersion: string = "0.2.0";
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
      this.currentVersion = "0.2.0";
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

  private renderMediaTab(): string {
    const displayMedia = this.getDisplayMediaList();
    this.syncMediaBadge();
    if (displayMedia.length === 0) {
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

    const cleanTabLabel = (raw: string | undefined): string =>
      (raw || "").replace(/^\(\d+\)\s*/, "").trim();

    const itemsHtml = displayMedia.map((m, idx) => {
      const isAudio = m.type === "audio";
      const icon = isAudio ? CATEGORY_SVGS.music : CATEGORY_SVGS.video;
      const rawTitle = (m.title || "").split("?")[0].trim();
      const stem = rawTitle.replace(/\.[a-z0-9]{1,5}$/i, "");
      const isOpaqueToken =
        (/^[a-z0-9_.-]{16,}$/i.test(stem) && !/[a-z]{3,}\s+[a-z]{3,}/i.test(stem)) ||
        /^[0-9a-f]{14,}$/i.test(stem);
      const genericStreamName =
        !rawTitle ||
        isOpaqueToken ||
        /^(master|index|playlist|videoplayback|chunk|segment|media|stream|video|audio)(\.[a-z0-9]+)?$/i.test(rawTitle);

      const pageTitle = cleanTabLabel(m.tabTitle) || cleanTabLabel(this.pageMediaMeta.pageTitle);
      let urlHost = "";
      try {
        urlHost = new URL(m.url).hostname.replace(/^www\./, "");
      } catch {}

      const displayTitle =
        (!genericStreamName && rawTitle) ||
        pageTitle ||
        (urlHost ? `${urlHost} Stream` : "Detected Media");
      const subLabel =
        !genericStreamName && rawTitle && rawTitle !== displayTitle
          ? rawTitle
          : genericStreamName && urlHost && !displayTitle.includes(urlHost)
          ? urlHost
          : "";

      const cachedThumb = this.videoThumbCache.get(m.url);
      const matchedPoster =
        this.pageMediaMeta.videoPosters?.find((vp) => vp.src && vp.src === m.url)?.poster || "";
      const thumbUrl = m.thumbnail || cachedThumb || matchedPoster || this.pageMediaMeta.poster || "";
      if (!m.thumbnail && !cachedThumb && !isAudio && !/\.mpd(\?|$)/i.test(m.url)) {
        this.extractFirstFrameFromUrl(m.url);
      }
      const thumbHtml = thumbUrl
        ? `<img class="edm-media-thumb-img" referrerpolicy="no-referrer" src="${escapeHtml(thumbUrl)}" alt="" loading="lazy" />${
            isAudio
              ? ""
              : `<span class="edm-media-play-badge"><svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor"><polygon points="6 4 20 12 6 20 6 4"/></svg></span>`
          }<span class="edm-media-thumb-fallback" style="display:none;">${icon}</span>`
        : `<span class="edm-media-thumb-fallback">${icon}</span>`;

      return `
        <div class="edm-media-card">
          <div style="display: flex; align-items: center; gap: 10px; min-width: 0; flex: 1;">
            <div class="edm-media-thumb">
              ${thumbHtml}
            </div>
            <div style="min-width: 0; flex: 1;">
              <div style="font-size: 12px; font-weight: 600; color: var(--text-primary); white-space: nowrap; overflow: hidden; text-overflow: ellipsis;" data-tooltip="${escapeHtml(displayTitle)}">
                ${escapeHtml(displayTitle)}
              </div>
              ${
                subLabel
                  ? `<div style="font-size: 10px; color: var(--text-muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin-top: 1px;">${escapeHtml(subLabel)}</div>`
                  : ""
              }
              <div style="display: flex; align-items: center; gap: 6px; margin-top: 4px; flex-wrap: wrap;">
                <span style="font-size: 9.5px; padding: 1px 6px; border-radius: 4px; background: var(--accent-badge-bg); border: 1px solid var(--accent-badge-border); color: var(--accent-badge-text); font-weight: 600;">${escapeHtml(m.format || m.type.toUpperCase())}</span>
                ${m.size ? `<span style="font-size: 9.5px; color: var(--text-secondary); font-variant-numeric: tabular-nums;">${formatBytes(m.size)}</span>` : ""}
                ${m.quality ? `<span style="font-size: 9.5px; padding: 1px 5px; border-radius: 4px; background: rgba(16, 185, 129, 0.15); color: #34d399; font-weight: 600;">${escapeHtml(m.quality)}</span>` : ""}
                ${m.duration ? `<span style="font-size: 9.5px; color: var(--text-muted);">${Math.floor(m.duration / 60)}m ${m.duration % 60}s</span>` : ""}
              </div>
            </div>
          </div>
          <button class="edm-btn edm-btn-primary act-download-media" data-idx="${idx}" style="height:30px;padding:0 12px;font-size:11px;">
            Download
          </button>
        </div>
      `;
    }).join("");

    return `
      <div style="padding: 12px;">
        <div style="display: flex; align-items: center; justify-content: space-between; margin-bottom: 10px;">
          <span style="font-size: 11px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.05em; color: var(--text-muted);">
            Detected Streams (${displayMedia.length})
          </span>
          <button id="btnRescanMedia" class="btn-3d" style="font-size: 10px; padding: 3px 8px;">Refresh</button>
        </div>
        ${itemsHtml}
      </div>
    `;
  }

  private async resolveBlobSourceForFrame(videoUrl: string): Promise<string | null> {
    try {
      const cleanPath = videoUrl.split("?")[0].toLowerCase();
      if (cleanPath.endsWith(".m3u8")) {
        let playlistUrl = videoUrl;
        let text = await (await fetch(playlistUrl)).text();
        if (text.includes("#EXT-X-STREAM-INF")) {
          // Pick lowest-bandwidth variant playlist for fast first-frame decode
          const lines = text.split(/\r?\n/);
          let bestUri = "";
          let bestBw = Infinity;
          for (let i = 0; i < lines.length; i++) {
            if (lines[i].startsWith("#EXT-X-STREAM-INF")) {
              const bw = Number(/BANDWIDTH=(\d+)/.exec(lines[i])?.[1] || Infinity);
              const nextLine = (lines[i + 1] || "").trim();
              if (nextLine && !nextLine.startsWith("#") && bw < bestBw) {
                bestBw = bw;
                bestUri = nextLine;
              }
            }
          }
          if (!bestUri) return null;
          playlistUrl = new URL(bestUri, playlistUrl).href;
          text = await (await fetch(playlistUrl)).text();
        }
        const mapMatch = /#EXT-X-MAP:URI="([^"]+)"/i.exec(text);
        const segLine = text.split(/\r?\n/).find((l) => l.trim() && !l.trim().startsWith("#"));
        if (!mapMatch || !segLine) return null; // Only fMP4 HLS can be played directly as video/mp4 blob
        const initBuf = await (await fetch(new URL(mapMatch[1], playlistUrl).href)).arrayBuffer();
        const segBuf = await (await fetch(new URL(segLine.trim(), playlistUrl).href)).arrayBuffer();
        const blob = new Blob([initBuf, segBuf], { type: "video/mp4" });
        return URL.createObjectURL(blob);
      }
      // Instagram DASH-fMP4 endpoints use ?bytestart=&byteend= natively rather than HTTP Range headers
      const parsedHost = new URL(videoUrl).hostname.toLowerCase();
      if (parsedHost.includes("instagram.") || parsedHost.endsWith("cdninstagram.com")) {
        try {
          const igUrl = new URL(videoUrl);
          igUrl.searchParams.set("bytestart", "0");
          igUrl.searchParams.set("byteend", "1572863");
          const igRes = await fetch(igUrl.href);
          if (igRes.ok) {
            const igBuf = await igRes.arrayBuffer();
            if (igBuf.byteLength >= 1024) {
              return URL.createObjectURL(new Blob([igBuf], { type: "video/mp4" }));
            }
          }
        } catch {}
      }
      // For MP4 / fbcdn segmented streams, fetch first 1.5MB via extension <all_urls> (bypasses CORS tainting)
      const res = await fetch(videoUrl, { headers: { Range: "bytes=0-1572863" } });
      if (!res.ok) return null;
      const buf = await res.arrayBuffer();
      if (buf.byteLength < 1024) return null;
      return URL.createObjectURL(new Blob([buf], { type: "video/mp4" }));
    } catch {
      return null;
    }
  }

  private extractFirstFrameFromUrl(videoUrl: string) {
    if (!videoUrl || this.videoThumbCache.has(videoUrl) || this.videoThumbPending.has(videoUrl)) return;
    if (this.videoThumbPending.size >= 3) return;
    this.videoThumbPending.add(videoUrl);

    const decodeFromSrc = (src: string, isBlob: boolean): Promise<string | null> =>
      new Promise((resolve) => {
        const video = document.createElement("video");
        video.muted = true;
        video.playsInline = true;
        video.preload = "auto";
        if (!isBlob) video.crossOrigin = "anonymous";

        let finished = false;
        const finish = (val: string | null) => {
          if (finished) return;
          finished = true;
          window.clearTimeout(timer);
          video.removeAttribute("src");
          video.load();
          if (isBlob) URL.revokeObjectURL(src);
          resolve(val);
        };
        const timer = window.setTimeout(() => finish(null), 3500);

        const capture = () => {
          if (finished || video.videoWidth <= 0 || video.videoHeight <= 0) return;
          try {
            const canvas = document.createElement("canvas");
            canvas.width = 148;
            canvas.height = 92;
            const ctx = canvas.getContext("2d");
            if (ctx) {
              ctx.drawImage(video, 0, 0, 148, 92);
              const dataUrl = canvas.toDataURL("image/jpeg", 0.72);
              if (dataUrl.startsWith("data:image/jpeg")) return finish(dataUrl);
            }
          } catch {}
          finish(null);
        };

        video.addEventListener("loadeddata", () => {
          try {
            if (video.duration && video.duration > 0.3 && video.currentTime < 0.05) {
              video.currentTime = 0.15;
              return;
            }
          } catch {}
          capture();
        });
        video.addEventListener("seeked", capture);
        video.addEventListener("error", () => finish(null));
        video.src = src;
      });

    (async () => {
      try {
        let frame: string | null = null;
        const blobUrl = await this.resolveBlobSourceForFrame(videoUrl);
        if (blobUrl) {
          frame = await decodeFromSrc(blobUrl, true);
        }
        // Fallback for moov-at-end MP4s (<10MB) where Range 0..1.5MB lacks metadata
        if (!frame && !videoUrl.split("?")[0].toLowerCase().endsWith(".m3u8")) {
          try {
            const fullRes = await fetch(videoUrl);
            const len = Number(fullRes.headers.get("content-length") || 0);
            if (fullRes.ok && (len === 0 || len <= 10 * 1024 * 1024)) {
              const fullBlobUrl = URL.createObjectURL(new Blob([await fullRes.arrayBuffer()], { type: "video/mp4" }));
              frame = await decodeFromSrc(fullBlobUrl, true);
            }
          } catch {}
        }
        if (!frame && !videoUrl.split("?")[0].toLowerCase().endsWith(".m3u8")) {
          frame = await decodeFromSrc(videoUrl, false);
        }
        if (frame) {
          this.videoThumbCache.set(videoUrl, frame);
          if (this.activeTab === "media") this.render();
        }
      } finally {
        this.videoThumbPending.delete(videoUrl);
      }
    })();
  }

  private attachMediaEvents() {
    document.querySelectorAll<HTMLImageElement>(".edm-media-thumb-img").forEach((img) => {
      img.addEventListener("error", () => {
        img.style.display = "none";
        const parent = img.parentElement;
        const badge = parent?.querySelector<HTMLElement>(".edm-media-play-badge");
        if (badge) badge.style.display = "none";
        const fallback = parent?.querySelector<HTMLElement>(".edm-media-thumb-fallback");
        if (fallback) fallback.style.display = "flex";
        if (!this.pageMediaMeta.capturedPreview) {
          this.captureTabVideoThumbnail();
        }
      });
    });

    const rescanBtn = document.getElementById("btnRescanMedia");
    if (rescanBtn) {
      rescanBtn.addEventListener("click", () => {
        this.pageMediaMeta.capturedPreview = false;
        this.pageMediaMeta.poster = undefined;
        this.fetchDetectedMedia();
      });
    }

    document.querySelectorAll(".act-download-media").forEach((btn) => {
      btn.addEventListener("click", () => {
        const idx = Number(btn.getAttribute("data-idx"));
        const media = this.getDisplayMediaList()[idx];
        if (media && media.url) {
          btn.textContent = "Sent...";
          (btn as HTMLButtonElement).disabled = true;
          chrome.runtime.sendMessage(
            {
              action: "create_task",
              url: media.url,
              media_key: media.key,
              tabId: this.activeTabId,
              filename: media.title,
              created_at: Date.now(),
            },
            (resp) => {
              if (resp && resp.ok) {
                btn.textContent = "Added ✓";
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
                  (btn as HTMLButtonElement).disabled = false;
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
  private renderTasksTab(): string {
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
    const aggSpeed = activeDownloads.reduce((sum, d) => sum + (d.speed_bytes_per_sec || 0), 0);
    const completedCount = this.downloads.filter((d) => isDone(d)).length;

    return `
      <div class="tasks-toolbar">
        <div class="toolbar-row">
          <input type="text" id="taskSearch" class="search-input" placeholder="Search files or links..." value="${escapeHtml(this.searchQuery)}">
        </div>

        ${
          this.isAddFormOpen
            ? `
          <div class="settings-group" style="margin-top: 4px; padding: 8px;">
            <div style="font-weight: 600; font-size: 11px; margin-bottom: 4px;">Add New Download</div>
            <input type="text" id="newUrlInput" placeholder="https://example.com/file.mp4" value="${escapeHtml(this.newUrlInput)}" style="width: 100%; margin-bottom: 6px;">
            <input type="text" id="newFileNameInput" placeholder="File name (optional, e.g. video.mp4)" value="${escapeHtml(this.newFileNameInput)}" style="width: 100%; margin-bottom: 6px;">
            <div style="display: flex; justify-content: flex-end; gap: 6px;">
              <button id="cancelAddBtn" class="btn-3d">Cancel</button>
              <button id="startAddBtn" class="btn-3d btn-primary">Start Download</button>
            </div>
          </div>
        `
            : ""
        }

        <div class="aggregate-strip">
          <span>Active: <span style="color: #60A5FA; font-weight:600;">${activeDownloads.length}</span> · Completed: ${completedCount}</span>
          <span class="aggregate-speed">${formatSpeed(aggSpeed)} Total</span>
        </div>
      </div>

      <div id="tasksListContainer" class="downloads-list">
        ${this.renderTasksListHtml()}
      </div>
    `;
  }

  private getFilteredBatchLinks() {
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

  private renderBatchModal(): string {
    if (!this.pendingBatchLinks || this.pendingBatchLinks.length === 0) return "";
    const filtered = this.getFilteredBatchLinks();
    const rows = filtered
      .slice(0, 100)
      .map((l) => {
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
      })
      .join("");

    return `
      <div class="modal-overlay" id="batchModalOverlay">
        <div class="modal-dialog" style="max-width:390px;max-height:500px;">
          <div style="display:flex;align-items:center;justify-content:space-between;">
            <div class="modal-title">Download All Links (${this.selectedBatchUrls.size} selected)</div>
            <button id="batchCloseBtn" class="btn-3d" style="padding:3px 7px;">Close</button>
          </div>
          <input type="text" id="batchSearchInput" placeholder="Filter links by name or URL..." value="${escapeHtml(this.batchFilterText)}" style="width:100%;">
          <div class="filter-pills" style="flex-wrap:wrap;">
            ${["all", "archives", "media", "docs", "torrents"]
              .map(
                (cat) =>
                  `<button class="filter-pill batch-cat-pill ${this.batchCategory === cat ? "active" : ""}" data-cat="${cat}">${cat.charAt(0).toUpperCase() + cat.slice(1)}</button>`
              )
              .join("")}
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

  private attachBatchModalEvents() {
    if (this.pendingBatchLinks.length === 0) return;
    document.getElementById("batchCloseBtn")?.addEventListener("click", () => {
      this.pendingBatchLinks = [];
      chrome.storage.local.remove("pending_batch_links");
      this.render();
    });
    document.getElementById("batchSearchInput")?.addEventListener("input", (e) => {
      this.batchFilterText = (e.target as HTMLInputElement).value;
      this.render();
      const inp = document.getElementById("batchSearchInput") as HTMLInputElement | null;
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
        if ((cb as HTMLInputElement).checked) this.selectedBatchUrls.add(url);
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
          created_at: Date.now(),
        });
      }
      this.pendingBatchLinks = [];
      this.selectedBatchUrls.clear();
      chrome.storage.local.remove("pending_batch_links");
      this.render();
    });
  }

  private getFilteredDownloads(): DownloadItem[] {
    const sorted = this.downloads
      .slice()
      .sort((a, b) => (b.created_at || 0) - (a.created_at || 0));
    return sorted.filter((d) => {
      const matchesSearch =
        d.filename.toLowerCase().includes(this.searchQuery.toLowerCase()) ||
        d.url.toLowerCase().includes(this.searchQuery.toLowerCase());
      const isDone = d.state === "completed";
      const matchesFilter =
        this.taskFilter === "all" ||
        (this.taskFilter === "active" &&
          (d.state === "downloading" ||
            d.state === "probing" ||
            d.state === "connecting" ||
            d.state === "allocating" ||
            d.state === "queued" ||
            d.state === "finishing") &&
          !isDone) ||
        (this.taskFilter === "completed" && isDone) ||
        (this.taskFilter === "failed" &&
          (d.state === "failed" || d.state === "cancelled"));
      return matchesSearch && matchesFilter;
    });
  }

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
    if (isDownloading) {
      return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>•</span>
        <span style="color: var(--accent); font-weight: 600;">${formatSpeed(item.speed_bytes_per_sec)}</span>
        <span>•</span>
        <span>${formatEta(total, done, item.speed_bytes_per_sec)}</span>
      `;
    } else if (isCompleted) {
      let scanBadge = "";
      if (item.scan_status === "clean") {
        scanBadge = ` <span>•</span> <span style="color: #34D399; font-weight: 600;">Clean</span>`;
      } else if (item.scan_status === "scanning") {
        scanBadge = ` <span>•</span> <span style="color: #60A5FA; font-weight: 600;">Scanning...</span>`;
      } else if (item.scan_status === "quarantined") {
        scanBadge = ` <span>•</span> <span style="color: #F87171; font-weight: 600;">Quarantined</span>`;
      } else if (item.scan_status === "threat_detected") {
        scanBadge = ` <span>•</span> <span style="color: #F87171; font-weight: 600;">Threat detected</span>`;
      } else if (item.scan_status === "not_scanned") {
        scanBadge = ` <span>•</span> <span style="color: var(--text-muted);">Not scanned</span>`;
      }
      return `
        <span>${formatBytes(done || total)}</span>
        <span>•</span>
        <span>${escapeHtml(item.category || "General")}</span>
        <span>•</span>
        <span style="color: #34D399; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
          <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.check}</span> Finished
        </span>${scanBadge}
      `;
    } else if (isPaused) {
      return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>•</span>
        <span style="color: #FBBF24; font-weight: 600;">Paused</span>
      `;
    } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
      return `
        <span>${total > 0 ? `${formatBytes(done)} / ${formatBytes(total)} (${pct}%)` : `${formatBytes(done)}`}</span>
        <span>•</span>
        <span style="color: #F59E0B; font-weight: 600;">Link Expired</span>
      `;
    } else if (isQueued) {
      return `
        <span>${formatBytes(total || done)}</span>
        <span>•</span>
        <span style="color: #60A5FA; font-weight: 600; display: inline-flex; align-items: center; gap: 3px;">
          <span style="display: inline-block; width: 11px; height: 11px;">${SVG_ICONS.clock}</span> Queued
        </span>
      `;
    } else {
      const failReason = item.error_msg
        ? escapeHtml(item.error_msg)
        : "Download failed or link expired";
      return `
        <span>${formatBytes(done)}</span>
        <span>•</span>
        <span style="color: #F87171; font-weight: 600;" title="${failReason}">
          Failed${item.error_msg ? `: ${failReason}` : ""}
        </span>
      `;
    }
  }

  private getCardActionsHtml(
    item: DownloadItem,
    isDownloading: boolean,
    isPaused: boolean,
    isQueued: boolean,
    isCompleted: boolean,
    isFailed: boolean
  ): string {
    const isSyncable = this.connectionState === "connected";
    const disAttr = isSyncable ? "" : "disabled";
    const disStyle = isSyncable
      ? ""
      : 'style="opacity: 0.35; pointer-events: none; cursor: not-allowed;"';

    let primaryHtml = "";
    let pillHtml = "";

    if (isDownloading) {
      primaryHtml = `<button class="btn-circle btn-circle-accent act-pause" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Pause Download">${SVG_ICONS.pause}</button>`;
      pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
    } else if (isPaused) {
      primaryHtml = `<button class="btn-circle btn-circle-amber act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Resume Download">${SVG_ICONS.play}</button>`;
      pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
    } else if (isQueued) {
      primaryHtml = `<button class="btn-circle btn-circle-zinc act-resume" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Start Download">${SVG_ICONS.play}</button>`;
      pillHtml += `<button class="btn-pill-icon btn-icon-danger act-cancel" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Cancel Download">${SVG_ICONS.cancel}</button>`;
    } else if (isCompleted) {
      primaryHtml = `<button class="btn-circle btn-circle-emerald act-open-file" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Open File">${SVG_ICONS.openFile}</button>`;
      pillHtml += `<button class="btn-pill-icon act-open-folder" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Reveal in Explorer">${SVG_ICONS.openFolder}</button>`;
    } else if (isFailed) {
      primaryHtml = `<button class="btn-circle btn-circle-danger act-retry" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Retry Download">${SVG_ICONS.retry}</button>`;
    } else if (item.state === "needs_fresh_link" || item.state === "link_expired") {
      primaryHtml = `<button class="btn-circle btn-circle-amber act-refresh-link" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-tooltip="Refresh Expired Link">${SVG_ICONS.retry}</button>`;
    }

    pillHtml += `
      <button class="btn-pill-icon act-copy" ${disAttr} ${disStyle} data-url="${escapeHtml(item.url || item.filename)}" data-tooltip="Copy URL">${SVG_ICONS.copy}</button>
      <button class="btn-pill-icon btn-icon-danger act-delete" ${disAttr} ${disStyle} data-id="${escapeHtml(item.id)}" data-name="${escapeHtml(item.filename)}" data-tooltip="Delete Task">${SVG_ICONS.trash}</button>
    `;

    return `${primaryHtml}<div class="actions-pill">${pillHtml}</div>`;
  }

  private patchDownloadCard(card: HTMLElement, item: DownloadItem) {
    const total = item.size_total || 0;
    const done = item.size_done || 0;
    const isCompleted = item.state === "completed";
    const pct = isCompleted ? 100 : total > 0 ? Math.min(99, Math.floor((done / total) * 100)) : 0;
    const isDownloading =
      (item.state === "downloading" ||
        item.state === "probing" ||
        item.state === "allocating" ||
        item.state === "finishing") &&
      !isCompleted;
    const isPaused = item.state === "paused";
    const isQueued = item.state === "queued" || item.state === "connecting";
    const isFailed = item.state === "failed" || item.state === "cancelled";

    // 1. Update State Class & Actions if state transitioned
    const expectedClass = isCompleted
      ? "card-completed"
      : isQueued
      ? "card-queued"
      : isDownloading
      ? "card-downloading"
      : "";

    const hasExactStateClass = expectedClass
      ? card.classList.contains(expectedClass)
      : !card.classList.contains("card-completed") &&
        !card.classList.contains("card-queued") &&
        !card.classList.contains("card-downloading");
    const prevState = card.getAttribute("data-state");
    if (!hasExactStateClass || prevState !== item.state) {
      card.setAttribute("data-state", item.state);
      card.classList.remove("card-completed", "card-queued", "card-downloading");
      if (expectedClass) card.classList.add(expectedClass);

      const actionsEl = card.querySelector(".card-actions-cluster");
      if (actionsEl) {
        setSafeHtml(
          actionsEl,
          this.getCardActionsHtml(
            item,
            isDownloading,
            isPaused,
            isQueued,
            isCompleted,
            isFailed
          )
        );
        this.attachCardActions();
      }
    }

    // 2. Update Telemetry text in .card-meta-row
    const metaEl = card.querySelector<HTMLElement>(".card-meta-row");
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
      if (metaEl.dataset.metaHtml !== newMeta) {
        metaEl.dataset.metaHtml = newMeta;
        setSafeHtml(metaEl, newMeta);
      }
    }

    // 3. Update Live Progress Track (.card-progress-track / .card-progress-fill / .card-sweep-window)
    const trackEl = card.querySelector<HTMLElement>(".card-progress-track");
    if (trackEl) {
      if (isQueued && pct === 0) {
        if (!trackEl.querySelector(".sweep-zinc") || trackEl.querySelector(".card-progress-fill")) {
          const sweepEl = document.createElement("div");
          sweepEl.className = "card-progress-sweep sweep-zinc";
          trackEl.replaceChildren(sweepEl);
        }
      } else {
        const fillColorClass = isCompleted
          ? "fill-emerald"
          : isPaused
          ? "fill-amber"
          : isFailed
          ? "fill-rose"
          : "fill-accent";
        const targetPct = isCompleted ? 100 : pct;
        const targetWidth = `${targetPct}%`;

        let fillEl = trackEl.querySelector<HTMLElement>(".card-progress-fill");
        if (!fillEl) {
          fillEl = document.createElement("div");
          fillEl.className = `card-progress-fill ${fillColorClass}`;
          fillEl.style.width = targetWidth;
          trackEl.replaceChildren(fillEl);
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
        let sweepWin = trackEl.querySelector<HTMLElement>(".card-sweep-window");
        if (shouldSweep) {
          const sweepClass = isPaused ? "sweep-amber" : "sweep-accent";
          if (!sweepWin) {
            sweepWin = document.createElement("div");
            sweepWin.className = "card-sweep-window";
            const sweepInner = document.createElement("div");
            sweepInner.className = `card-progress-sweep ${sweepClass}`;
            sweepWin.replaceChildren(sweepInner);
            trackEl.appendChild(sweepWin);
          } else {
            const sweepInner = sweepWin.querySelector<HTMLElement>(".card-progress-sweep");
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

  private renderTasksListHtml(): string {
    const filtered = this.getFilteredDownloads();

    if (filtered.length === 0) {
      if (
        this.connectionState === "connection_failed" ||
        this.connectionState === "application_not_running"
      ) {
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

    const staleBanner =
      this.connectionState !== "connected"
        ? `
        <div class="stale-notice" style="display: flex; align-items: center; gap: 7px; padding: 7px 12px; border-bottom: 1px solid var(--border-dim); font-size: 10.5px; font-weight: 500; background: var(--bg-card); color: var(--text-secondary);">
          <span style="display: inline-block; width: 6px; height: 6px; border-radius: 50%; background: var(--accent); flex-shrink: 0;"></span>
          <span>EDM is asleep. Showing last known state (actions disabled until connected).</span>
        </div>
      `
        : "";

    return (
      staleBanner +
      filtered
        .map((item) => {
          const total = item.size_total || 0;
          const done = item.size_done || 0;
          const isCompleted = item.state === "completed";
          const pct = isCompleted ? 100 : total > 0 ? Math.min(99, Math.floor((done / total) * 100)) : 0;
          const isDownloading =
      (item.state === "downloading" ||
        item.state === "probing" ||
        item.state === "allocating" ||
        item.state === "finishing") &&
      !isCompleted;
          const isPaused = item.state === "paused";
          const isQueued = item.state === "queued" || item.state === "connecting";
          const isFailed = item.state === "failed" || item.state === "cancelled";

          let catClass = "tile-programs";
          let catSvg = CATEGORY_SVGS.programs;
          const ext = item.filename.split(".").pop()?.toLowerCase() || "";
          if (
            [
              "mp4", "mkv", "webm", "avi", "mov", "flv", "m4v", "ts", "mts", "m2ts",
              "vob", "ogv", "3gp", "3g2", "rm", "rmvb", "divx", "asf"
            ].includes(ext)
          ) {
            catClass = "tile-video";
            catSvg = CATEGORY_SVGS.video;
          } else if (
            [
              "mp3", "flac", "wav", "m4a", "aac", "ogg", "wma", "opus", "aiff", "alac",
              "mid", "midi", "ape", "ac3", "dts", "amr"
            ].includes(ext)
          ) {
            catClass = "tile-music";
            catSvg = CATEGORY_SVGS.music;
          } else if (
            [
              "zip", "rar", "7z", "tar", "gz", "iso", "bin", "7zip", "bz2", "xz",
              "dmg", "img", "vhd", "vhdx", "tgz", "tbz2", "cab", "cpio", "z", "lzma",
              "pkg", "deb", "rpm"
            ].includes(ext)
          ) {
            catClass = "tile-compressed";
            catSvg = CATEGORY_SVGS.compressed;
          } else if (
            [
              "jpg", "jpeg", "png", "gif", "webp", "avif", "svg", "bmp", "ico", "tiff",
              "tif", "psd", "ai", "raw", "cr2", "nef", "heic", "heif", "dng"
            ].includes(ext)
          ) {
            catClass = "tile-pictures";
            catSvg = CATEGORY_SVGS.pictures;
          } else if (
            [
              "pdf", "doc", "docx", "txt", "xlsx", "pptx", "epub", "csv", "rtf", "odt",
              "ods", "odp", "tsv", "md", "mobi", "azw3", "djvu", "pages", "numbers", "key"
            ].includes(ext)
          ) {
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

          const progressBarHtml =
            isQueued && pct === 0
              ? `<div class="card-progress-track"><div class="card-progress-sweep sweep-zinc"></div></div>`
              : `<div class="card-progress-track">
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
        })
        .join("")
    );
  }

  private renderTasksListOnly() {
    const app = document.getElementById("app");
    const container = document.getElementById("tasksListContainer");
    if (!container) return;

    const filtered = this.getFilteredDownloads();
    const existingCards = container.querySelectorAll<HTMLElement>(".download-card");

    // Fast In-Place Reconciliation:
    // If the list of visible cards in DOM matches the filtered tasks in order,
    // patch telemetry and progress without touching container.innerHTML or unmounting DOM.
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

    // Structural mutation (tasks added/removed or filter/search changed):
    // Synchronously preserve and restore scroll position.
    const savedScrollTop = app ? app.scrollTop : 0;
    setSafeHtml(container, this.renderTasksListHtml());
    this.attachCardActions();
    if (app && savedScrollTop > 0) {
      app.scrollTop = savedScrollTop;
    }
  }

  private attachTasksEvents() {
    // Filter pills
    document.querySelectorAll(".filter-pill").forEach((pill) => {
      pill.addEventListener("click", () => {
        this.taskFilter = pill.getAttribute("data-filter") as any;
        document.querySelectorAll(".filter-pill").forEach((p) => p.classList.remove("active"));
        pill.classList.add("active");
        this.renderTasksListOnly();
      });
    });

    // Search input
    const searchInp = document.getElementById("taskSearch") as HTMLInputElement;
    if (searchInp) {
      searchInp.addEventListener("input", (e) => {
        this.searchQuery = (e.target as HTMLInputElement).value;
        this.renderTasksListOnly();
      });
    }

    // Cancel Add form
    const cancelAddBtn = document.getElementById("cancelAddBtn");
    if (cancelAddBtn) {
      cancelAddBtn.addEventListener("click", () => {
        this.isAddFormOpen = false;
        this.newUrlInput = "";
        this.newFileNameInput = "";
        this.render();
      });
    }

    // Start Add
    const startAddBtn = document.getElementById("startAddBtn");
    if (startAddBtn) {
      startAddBtn.addEventListener("click", () => {
        const urlInp = document.getElementById("newUrlInput") as HTMLInputElement;
        const fileInp = document.getElementById("newFileNameInput") as HTMLInputElement;
        const url = urlInp?.value.trim();
        const filename = fileInp?.value.trim();
        if (!url) return;

        if (this.port) {
          this.port.postMessage({
            type: "create_task",
            url,
            filename: filename || undefined,
            created_at: Date.now(),
          });
        }

        this.isAddFormOpen = false;
        this.newUrlInput = "";
        this.newFileNameInput = "";
        this.render();
      });
    }

    // Retry connection button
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

  private attachCardActions() {
    // Pause
    document.querySelectorAll(".act-pause").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (id) {
          this.sendTaskAction(id, "pause");
        }
      });
    });

    // Resume
    document.querySelectorAll(".act-resume").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (id) {
          this.sendTaskAction(id, "resume");
        }
      });
    });

    // Cancel (inline confirmation)
    document.querySelectorAll(".act-cancel").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        const card = btn.closest(".download-card") as HTMLElement | null;
        if (!id || !card) return;

        document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
        const bar = document.createElement("div");
        bar.className = "inline-action-bar";
        setSafeHtml(
          bar,
          `<span class="inline-action-label">Cancel this download?</span>
          <div class="inline-action-btns">
            <button type="button" class="inline-btn inline-btn-danger" data-inline="confirm">Confirm</button>
            <button type="button" class="inline-btn" data-inline="dismiss">Keep</button>
          </div>`
        );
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

    // Retry
    document.querySelectorAll(".act-retry").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (id) {
          this.sendTaskAction(id, "resume");
        }
      });
    });

    // Open File
    document.querySelectorAll(".act-open-file").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (id) this.sendTaskAction(id, "open_file");
      });
    });

    // Open Folder
    document.querySelectorAll(".act-open-folder").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (id) this.sendTaskAction(id, "open_folder");
      });
    });

    // Copy URL
    document.querySelectorAll(".act-copy").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const url = btn.getAttribute("data-url");
        if (url) {
          navigator.clipboard.writeText(url);
          const origNodes = Array.from(btn.childNodes).map((n) => n.cloneNode(true));
          btn.textContent = "✓";
          setTimeout(() => { btn.replaceChildren(...origNodes); }, 1200);
        }
      });
    });

    // Refresh Expired Link (inline URL input)
    document.querySelectorAll(".act-refresh-link").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        const card = btn.closest(".download-card") as HTMLElement | null;
        if (!id || !card) return;

        document.querySelectorAll(".inline-action-bar").forEach((el) => el.remove());
        const bar = document.createElement("div");
        bar.className = "inline-action-bar inline-action-refresh";
        setSafeHtml(
          bar,
          `<input type="url" class="inline-url-input" placeholder="https://... (new download URL)" />
          <div class="inline-action-btns">
            <button type="button" class="inline-btn inline-btn-primary" data-inline="submit">Update</button>
            <button type="button" class="inline-btn" data-inline="dismiss">Cancel</button>
          </div>`
        );
        bar.addEventListener("click", (ev) => ev.stopPropagation());
        const urlInput = bar.querySelector(".inline-url-input") as HTMLInputElement;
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
            new_url: freshUrl,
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

    // Remove from list
    document.querySelectorAll(".act-delete").forEach((btn) => {
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        const id = btn.getAttribute("data-id");
        if (!id) return;

        const task = this.downloads.find((d) => d.id === id);
        const isIncomplete = !task || task.state !== "completed";
        this.sendTaskAction(id, "remove", isIncomplete || this.deletePreference === "delete_file");
      });
    });
  }

  // ─────────────────────────────────────────────────────────────
  // 2. UNIFIED SETTINGS TAB
  // ─────────────────────────────────────────────────────────────
  private renderCustomDropdown(
    id: string,
    options: Array<{ value: string; label: string }>,
    selectedValue: string
  ): string {
    const selected = options.find((o) => o.value === selectedValue) || options[0];
    const checkSvg = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;
    const chevSvg = `<svg class="edm-dropdown-chevron" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"/></svg>`;
    return `
      <div class="edm-dropdown" id="${id}" data-value="${escapeHtml(selected.value)}">
        <button type="button" class="edm-dropdown-trigger" aria-haspopup="listbox" aria-expanded="false">
          <span class="edm-dropdown-label">${escapeHtml(selected.label)}</span>
          ${chevSvg}
        </button>
        <div class="edm-dropdown-menu" role="listbox">
          ${options
            .map(
              (o) => `
            <button type="button" class="edm-dropdown-item ${o.value === selected.value ? "is-selected" : ""}" data-value="${escapeHtml(o.value)}" role="option" aria-selected="${o.value === selected.value}">
              <span>${escapeHtml(o.label)}</span>
              ${o.value === selected.value ? checkSvg : ""}
            </button>`
            )
            .join("")}
        </div>
      </div>
    `;
  }

  private bindCustomDropdown(id: string, onSelect: (value: string) => void | Promise<void>) {
    const root = document.getElementById(id);
    if (!root) return;
    const trigger = root.querySelector<HTMLButtonElement>(".edm-dropdown-trigger");
    const labelEl = root.querySelector<HTMLSpanElement>(".edm-dropdown-label");
    const items = Array.from(root.querySelectorAll<HTMLButtonElement>(".edm-dropdown-item"));
    const checkSvg = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>`;

    const closeAll = () => {
      document.querySelectorAll(".edm-dropdown.is-open").forEach((el) => {
        el.classList.remove("is-open");
        el.querySelector(".edm-dropdown-trigger")?.setAttribute("aria-expanded", "false");
      });
    };

    trigger?.addEventListener("click", (e) => {
      e.stopPropagation();
      const wasOpen = root.classList.contains("is-open");
      closeAll();
      if (!wasOpen) {
        root.classList.add("is-open");
        trigger.setAttribute("aria-expanded", "true");
      }
    });

    items.forEach((item) => {
      item.addEventListener("click", async (e) => {
        e.stopPropagation();
        const val = item.getAttribute("data-value") || "";
        const text = item.querySelector("span")?.textContent || "";
        if (labelEl) labelEl.textContent = text;
        root.setAttribute("data-value", val);
        items.forEach((it) => {
          const isSel = it === item;
          it.classList.toggle("is-selected", isSel);
          it.setAttribute("aria-selected", String(isSel));
          const existingSvg = it.querySelector("svg");
          if (existingSvg) existingSvg.remove();
          if (isSel) appendSvgMarkup(it, checkSvg);
        });
        closeAll();
        await onSelect(val);
      });
    });

    document.addEventListener("click", (e) => {
      if (!root.contains(e.target as Node)) {
        root.classList.remove("is-open");
        trigger?.setAttribute("aria-expanded", "false");
      }
    });
  }

  private renderSettingsTab(): string {
    const cmp = compareVersions(this.currentVersion, this.expectedVersion || this.currentVersion);
    let badgeBg = "rgba(16, 185, 129, 0.16)";
    let badgeColor = "#34D399";
    let badgeBorder = "rgba(16, 185, 129, 0.35)";
    let statusText = "Up to Date";
    let tooltip = "Installed extension matches desktop application version.";
    if (cmp < 0) {
      badgeBg = "rgba(245, 158, 11, 0.16)";
      badgeColor = "#FBBF24";
      badgeBorder = "rgba(245, 158, 11, 0.35)";
      statusText = `Update v${this.expectedVersion}`;
      tooltip = `A newer extension version is provided by EDM Desktop v${this.expectedVersion}.`;
    } else if (cmp > 0) {
      badgeBg = "rgba(59, 130, 246, 0.16)";
      badgeColor = "#60A5FA";
      badgeBorder = "rgba(59, 130, 246, 0.35)";
      statusText = `Ahead (v${this.expectedVersion || this.currentVersion})`;
      tooltip = `Installed extension (v${this.currentVersion}) is newer than desktop application (v${this.expectedVersion}).`;
    }

    const keyIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 2l-2 2m-7.61 7.61a5.5 5.5 0 1 1-7.778 7.778 5.5 5.5 0 0 1 7.777-7.777zm0 0L15.5 7.5m0 0l3 3L22 7l-3-3m-3.5 3.5L19 4"/></svg>`;
    const dlIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>`;
    const slidersIcon = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="21" x2="4" y2="14"/><line x1="4" y1="10" x2="4" y2="3"/><line x1="12" y1="21" x2="12" y2="12"/><line x1="12" y1="8" x2="12" y2="3"/><line x1="20" y1="21" x2="20" y2="16"/><line x1="20" y1="12" x2="20" y2="3"/><line x1="1" y1="14" x2="7" y2="14"/><line x1="9" y1="8" x2="15" y2="8"/><line x1="17" y1="16" x2="23" y2="16"/></svg>`;
    const refreshIcon = `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/></svg>`;

    return `
      <div class="edm-settings-wrap">
        <!-- 1. Connection & Authentication -->
        <section class="edm-card">
          <div class="edm-card-head">
            <div class="edm-card-title-group">
              <span class="edm-card-icon">${keyIcon}</span>
              <span class="edm-card-title">Connection &amp; Authentication</span>
            </div>
            <button id="testConnBtn" class="edm-btn edm-btn-secondary" style="height:28px;padding:0 10px;">Test Link</button>
          </div>
          <div class="edm-card-sub">
            Pair with EDM Desktop on <code>127.0.0.1:14370</code> using your WebSocket token.
          </div>
          <div class="edm-token-row">
            <input type="text" id="popupWsTokenInput" class="edm-token-input" value="${escapeHtml(this.token || "")}" placeholder="Paste 64-character token" spellcheck="false" autocomplete="off" />
            <button id="popupBtnAutoDetectToken" class="edm-btn edm-btn-secondary" data-tooltip="Auto-detect token from EDM Desktop">Auto-Detect</button>
            <button id="popupBtnSaveToken" class="edm-btn edm-btn-primary">Save</button>
          </div>
          <div id="popupTokenFeedback" class="edm-feedback"></div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Auto-Reconnect</div>
              <div class="edm-row-desc">Automatically restore WebSocket link on drop</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="autoReconnectToggle" ${this.autoReconnect ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
        </section>

        <!-- 2. Downloads & Interception -->
        <section class="edm-card">
          <div class="edm-card-head">
            <div class="edm-card-title-group">
              <span class="edm-card-icon">${dlIcon}</span>
              <span class="edm-card-title">Downloads &amp; Interception</span>
            </div>
          </div>
          <div class="edm-row" style="border-top:none;padding-top:2px;">
            <div class="edm-row-info">
              <div class="edm-row-title">Automatic Interception</div>
              <div class="edm-row-desc">Hold <kbd class="edm-kbd">Shift</kbd> or <kbd class="edm-kbd">Alt</kbd> on click to bypass EDM</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="popupInterceptionToggle" ${this.interceptionEnabled ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Social &amp; YouTube Quick Download</div>
              <div class="edm-row-desc">Show download buttons on YouTube, Reddit, X, Instagram &amp; Facebook</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="youtubePillToggle" ${this.youtubePillEnabled ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">When removing a download</div>
              <div class="edm-row-desc">Default deletion behavior</div>
            </div>
            ${this.renderCustomDropdown(
              "deletePrefSelect",
              [
                { value: "always_ask", label: "Always ask" },
                { value: "list_only", label: "Remove from list only" },
                { value: "delete_file", label: "Delete file & remove" },
              ],
              this.deletePreference
            )}
          </div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Completion Notifications</div>
              <div class="edm-row-desc">Notify when a download finishes</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="notifyCompleteToggle" ${this.notifyComplete ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Failure Notifications</div>
              <div class="edm-row-desc">Notify on network error or stalled task</div>
            </div>
            <label class="switch">
              <input type="checkbox" id="notifyFailToggle" ${this.notifyFail ? "checked" : ""}>
              <span class="slider"></span>
            </label>
          </div>
        </section>

        <!-- 3. Extension Sync & Appearance -->
        <section class="edm-card">
          <div class="edm-card-head">
            <div class="edm-card-title-group">
              <span class="edm-card-icon">${slidersIcon}</span>
              <span class="edm-card-title">Extension Sync &amp; Appearance</span>
            </div>
            <span data-tooltip="${escapeHtml(tooltip)}" style="padding:2px 8px;border-radius:9999px;font-size:10px;font-weight:600;background:${badgeBg};color:${badgeColor};border:1px solid ${badgeBorder};cursor:help;">
              ${escapeHtml(statusText)} &bull; ${escapeHtml(this.detectedBrowser)}
            </span>
          </div>
          <div style="display:flex;align-items:center;justify-content:space-between;gap:8px;">
            <span style="font-size:11px;color:#94A3B8;">Installed <strong style="color:#F1F5F9;">v${this.currentVersion}</strong> &middot; Expected v${this.expectedVersion || this.currentVersion}</span>
            <div style="display:flex;gap:6px;">
              <button id="popupBtnCheckUpdate" class="edm-btn edm-btn-secondary">Check Updates</button>
              <button id="popupBtnReloadExt" class="edm-btn edm-btn-primary">${refreshIcon} Reload</button>
            </div>
          </div>
          <div id="popupUpdateFeedback" class="edm-feedback"></div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Telemetry Refresh Rate</div>
              <div class="edm-row-desc">Live progress update frequency</div>
            </div>
            ${this.renderCustomDropdown(
              "rateSelect",
              [
                { value: "250", label: "250 ms (Real-time)" },
                { value: "500", label: "500 ms (Standard)" },
                { value: "1000", label: "1000 ms (Relaxed)" },
                { value: "2000", label: "2000 ms (Battery Saver)" },
              ],
              String(this.refreshRateMs)
            )}
          </div>
          <div class="edm-row">
            <div class="edm-row-info">
              <div class="edm-row-title">Theme Palette</div>
              <div class="edm-row-desc">Matches EDM desktop chassis</div>
            </div>
            ${this.renderCustomDropdown(
              "themeSelect",
              [
                { value: "dark", label: "Obsidian Dark (#000000)" },
                { value: "blue", label: "Deep Blue (#050B14)" },
              ],
              document.documentElement.getAttribute("data-theme") || "dark"
            )}
          </div>
        </section>

        <!-- 4. Host & Wake Diagnostics -->
        <section id="settings-diagnostics-card" class="edm-card">
          ${this.renderDiagnosticsTab()}
        </section>
      </div>
    `;
  }

  private attachSettingsEvents() {
    const tokenInput = document.getElementById("popupWsTokenInput") as HTMLInputElement;
    const btnSave = document.getElementById("popupBtnSaveToken");
    const btnAutoDetect = document.getElementById("popupBtnAutoDetectToken") as HTMLButtonElement;
    const tokenFeedback = document.getElementById("popupTokenFeedback");

    const btnCheckUpdate = document.getElementById("popupBtnCheckUpdate") as HTMLButtonElement;
    const btnReloadExt = document.getElementById("popupBtnReloadExt") as HTMLButtonElement;
    const updateFeedback = document.getElementById("popupUpdateFeedback");

    // Interception toggle
    const toggleInterception = document.getElementById("popupInterceptionToggle") as HTMLInputElement;
    if (toggleInterception) {
      toggleInterception.addEventListener("change", async () => {
        this.interceptionEnabled = toggleInterception.checked;
        await chrome.storage.local.set({ edm_interception_enabled: this.interceptionEnabled });
      });
    }

    // Auto-reconnect toggle
    const autoReconnectToggle = document.getElementById("autoReconnectToggle") as HTMLInputElement;
    if (autoReconnectToggle) {
      autoReconnectToggle.addEventListener("change", async () => {
        this.autoReconnect = autoReconnectToggle.checked;
        await chrome.storage.local.set({ edm_auto_reconnect: this.autoReconnect });
      });
    }

    // Browser notification toggles
    const notifyCompleteToggle = document.getElementById("notifyCompleteToggle") as HTMLInputElement;
    if (notifyCompleteToggle) {
      notifyCompleteToggle.addEventListener("change", async () => {
        this.notifyComplete = notifyCompleteToggle.checked;
        await chrome.storage.local.set({ edm_notify_complete: this.notifyComplete });
      });
    }

    const notifyFailToggle = document.getElementById("notifyFailToggle") as HTMLInputElement;
    if (notifyFailToggle) {
      notifyFailToggle.addEventListener("change", async () => {
        this.notifyFail = notifyFailToggle.checked;
        await chrome.storage.local.set({ edm_notify_fail: this.notifyFail });
      });
    }

    // YouTube pill toggle
    const youtubePillToggle = document.getElementById("youtubePillToggle") as HTMLInputElement;
    if (youtubePillToggle) {
      youtubePillToggle.addEventListener("change", async () => {
        this.youtubePillEnabled = youtubePillToggle.checked;
        await chrome.storage.local.set({ edm_youtube_pill_enabled: this.youtubePillEnabled });
      });
    }

    // Download deletion policy
    this.bindCustomDropdown("deletePrefSelect", async (raw) => {
      const val = raw as "always_ask" | "list_only" | "delete_file";
      this.deletePreference = val;
      await chrome.storage.local.set({
        deletePreference: val,
        edm_delete_preference: val,
      });
    });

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
            }, 3000);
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

    // Test Connection
    const testBtn = document.getElementById("testConnBtn");
    if (testBtn) {
      testBtn.addEventListener("click", () => {
        testBtn.innerText = "Pinging...";
        const token = this.token || (tokenInput?.value.trim());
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
            testBtn.innerText = "Test Link";
            testBtn.style.color = "";
          }, 2000);
        });
      });
    }

    // Rate
    this.bindCustomDropdown("rateSelect", async (raw) => {
      const val = parseInt(raw, 10);
      this.refreshRateMs = val;
      await chrome.storage.local.set({ edm_refresh_rate: val });
    });

    // Theme
    this.bindCustomDropdown("themeSelect", async (val) => {
      document.documentElement.setAttribute("data-theme", val);
      await chrome.storage.local.set({ edm_theme: val });
    });

    // Attach embedded diagnostics events
    this.attachDiagnosticsEvents();
  }

  // ─────────────────────────────────────────────────────────────
  // 3. DIAGNOSTICS TAB
  // ─────────────────────────────────────────────────────────────
  private renderDiagnosticsTab(): string {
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
          ${this.connectionState !== "connected" && this.lastWsError ? `<div class="diag-row"><span class="diag-label">Last WS Error</span><span class="diag-val" style="color:#F87171;" title="${escapeHtml(this.lastWsError)}">${escapeHtml(this.lastWsError)}</span></div>` : ""}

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

        <!-- 2. Extension Identity -->
        <div class="edm-diag-subcard">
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

  private attachDiagnosticsEvents() {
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
}

// Instantiate on popup load
if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", () => {
    (window as any).__app = new PopupController();
  });
} else {
  (window as any).__app = new PopupController();
}
