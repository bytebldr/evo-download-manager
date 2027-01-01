// EDM Background Service Worker (Manifest V3)
// Direct High-Performance Local WebSocket Client for 127.0.0.1:14370

import { compareVersions } from "./utils/version";
import { autoDetectToken, isValidToken } from "./utils/token";
import {
  cleanUrl,
  parseFbcdnEfg,
  mediaKey,
  scoreVideoQuality,
  isPrivateOrLoopbackHostname,
  toThumb,
  mergeMediaGroup,
  resolveGroupDownloadTarget,
} from "./background/mediaHelpers";
import {
  safeDownloadCancel,
  safeDownloadErase,
  safeDownloadPause,
  safeDownloadResume,
  markUrlIntercepted,
  wasRecentlyIntercepted,
  isDomainExcluded,
  isAllowedExtensionFilter,
  extractFilenameFromUrl,
  getCookiesForUrl,
  DOWNLOAD_CONTENT_TYPES,
} from "./background/downloadFilters";
import {
  ACTIVE_TASK_STATUSES,
  detectCurrentBrowser,
  mapNmhStateToWs,
  hasActiveTasks,
} from "./background/nmhHelpers";
import { syncExtensionPowerBadge } from "./background/iconBadge";
import { registerContextMenus } from "./background/contextMenus";
import { registerDownloadInterception } from "./background/downloadInterception";
import { registerRuntimeMessages } from "./background/runtimeMessages";
import { registerPopupPort } from "./background/popupPort";
import { createWsActions } from "./background/wsActions";
import { createNmhHealth } from "./background/nmhHealth";
import { createWsConnect } from "./background/wsConnect";

interface WsTaskItem {
  id: string;
  filename: string;
  total: number | null;
  downloaded: number;
  speed: number;
  status: "queued" | "downloading" | "paused" | "completed" | "failed";
  scan_status?: string | null;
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
const bypassUrls = new Map<string, number>();

function markBypassUrl(url: string) {
  const now = Date.now();
  for (const [k, exp] of bypassUrls) {
    if (exp <= now) bypassUrls.delete(k);
  }
  bypassUrls.set(url, now + 4000);
}

function consumeBypass(url?: string): boolean {
  const now = Date.now();
  if (url) {
    const exp = bypassUrls.get(url);
    if (exp !== undefined) {
      bypassUrls.delete(url);
      if (exp > now) return true;
    }
  }
  if (bypassNextDownload) {
    bypassNextDownload = false;
    return true;
  }
  return false;
}

// Shared state
let latestTasks: WsTaskItem[] = [];
let currentEpoch: string = "";
let currentRev: number = 0;
let currentTheme: string = "dark";
let currentPalette: string = "blue";
let currentFontFamily: string = "system";
let currentDeletePreference: string = "always_ask";

// Synchronous filter/power cache so Firefox's blocking webRequest.onHeadersReceived can decide with zero async wait.
let settingsHydrated = false;
let cachedExtEnabled = true;
let cachedInterceptionEnabled = true;
let cachedMinSizeKb = 0;
let cachedExcludedDomains: string[] = [];
let cachedAllowedExtensions: string[] = [];

let resolveSettingsHydrated!: () => void;
const settingsReadyPromise = new Promise<void>((resolve) => {
  resolveSettingsHydrated = resolve;
});

function markSettingsHydrated() {
  if (!settingsHydrated) {
    settingsHydrated = true;
    resolveSettingsHydrated();
  }
}

function applyCachedSettings(res: Record<string, any> | undefined) {
  if (!res) return;
  markSettingsHydrated();
  if ("edm_extension_enabled" in res) cachedExtEnabled = res.edm_extension_enabled !== false;
  if ("edm_interception_enabled" in res) cachedInterceptionEnabled = res.edm_interception_enabled !== false;
  if ("edm_min_size" in res) cachedMinSizeKb = Number(res.edm_min_size || 0) || 0;
  if ("edm_excluded_domains" in res) {
    cachedExcludedDomains = String(res.edm_excluded_domains || "")
      .split("\n")
      .map((d) => d.trim().toLowerCase())
      .filter(Boolean);
  }
  if ("edm_file_extensions" in res) {
    cachedAllowedExtensions = String(res.edm_file_extensions || "")
      .split(",")
      .map((x) => x.trim().toLowerCase().replace(/^\./, ""))
      .filter(Boolean);
  }
}

chrome.storage.local.get(
  [
    "edm_theme",
    "edm_palette",
    "edm_font_family",
    "edm_extension_enabled",
    "edm_interception_enabled",
    "edm_min_size",
    "edm_excluded_domains",
    "edm_file_extensions",
  ],
  (res) => {
    if (typeof res?.edm_theme === "string" && res.edm_theme) currentTheme = res.edm_theme;
    if (typeof res?.edm_palette === "string" && res.edm_palette) currentPalette = res.edm_palette;
    if (typeof res?.edm_font_family === "string" && res.edm_font_family) currentFontFamily = res.edm_font_family;
    applyCachedSettings(res || {});
    markSettingsHydrated();
    syncExtensionPowerBadge(cachedExtEnabled, syncActionBadge, () => cachedExtEnabled);
  }
);
const pendingAcks = new Map<string, PendingAck>();
const popupPorts = new Set<chrome.runtime.Port>();
const previousTaskStates = new Map<string, string>();
const detectedMediaByTab = new Map<number, any[]>();
const thumbLookupPending = new Map<string, Promise<string | null>>();
const tabMediaLocks = new Map<number, Promise<void>>();
const knownThumbsByKey = new Map<string, string>();
const tabUrlByTab = new Map<number, string>();
const SW_SESSION_STATE_KEY = "edm_sw_state";

function persistVolatileState() {
  try {
    if (!chrome.storage?.session?.set) return;
    const prevStates: Record<string, string> = {};
    for (const [k, v] of Array.from(previousTaskStates.entries()).slice(-200)) {
      prevStates[k] = v;
    }
    const tabUrls: Array<[number, string]> = Array.from(tabUrlByTab.entries()).slice(-100);
    const handledIds = Array.from(handledDownloadIds).slice(-500);
    chrome.storage.session
      .set({
        [SW_SESSION_STATE_KEY]: {
          latestTasks: latestTasks.slice(0, 200),
          currentEpoch,
          currentRev,
          latestLifecycleState,
          nmhBridgeActive,
          previousTaskStates: prevStates,
          tabUrls,
          handledDownloadIds: handledIds,
        },
      })
      .catch?.(() => {});
  } catch {}
}

async function hydrateVolatileState() {
  try {
    if (!chrome.storage?.session?.get) return;
    const res = await chrome.storage.session.get(SW_SESSION_STATE_KEY);
    const s = res?.[SW_SESSION_STATE_KEY];
    if (!s || typeof s !== "object") return;
    if (Array.isArray(s.latestTasks) && latestTasks.length === 0) {
      latestTasks = s.latestTasks;
    }
    if (typeof s.currentEpoch === "string" && !currentEpoch) currentEpoch = s.currentEpoch;
    if (typeof s.currentRev === "number" && currentRev === 0) currentRev = s.currentRev;
    if (typeof s.latestLifecycleState === "string") latestLifecycleState = s.latestLifecycleState;
    if (typeof s.nmhBridgeActive === "boolean" && !nmhBridgeActive) nmhBridgeActive = s.nmhBridgeActive;
    if (s.previousTaskStates && typeof s.previousTaskStates === "object" && previousTaskStates.size === 0) {
      for (const [k, v] of Object.entries(s.previousTaskStates)) {
        if (typeof v === "string") previousTaskStates.set(k, v);
      }
    }
    if (Array.isArray(s.tabUrls) && tabUrlByTab.size === 0) {
      for (const entry of s.tabUrls) {
        if (Array.isArray(entry) && typeof entry[0] === "number" && typeof entry[1] === "string") {
          tabUrlByTab.set(entry[0], entry[1]);
        }
      }
    }
    if (Array.isArray(s.handledDownloadIds)) {
      for (const id of s.handledDownloadIds) {
        if (typeof id === "number") handledDownloadIds.add(id);
      }
    }
  } catch {}
}

function withTabMediaLock(tabId: number, fn: (list: any[]) => Promise<void> | void): Promise<void> {
  const prev = tabMediaLocks.get(tabId) || Promise.resolve();
  const next = prev
    .catch(() => {})
    .then(async () => {
      const list = await loadTabMedia(tabId);
      await fn(list);
      detectedMediaByTab.set(tabId, list.slice(0, 50));
      persistTabMedia(tabId);
      syncActionBadge();
    });
  tabMediaLocks.set(tabId, next);
  return next;
}


function persistTabMedia(tabId: number) {
  const list = detectedMediaByTab.get(tabId) || [];
  try {
    chrome.storage.session?.set({ [`edm_media_${tabId}`]: list }).catch?.(() => {});
  } catch {}
}

async function loadTabMedia(tabId: number): Promise<any[]> {
  const mem = detectedMediaByTab.get(tabId);
  if (mem && mem.length > 0) return mem;
  try {
    const key = `edm_media_${tabId}`;
    const res = await chrome.storage.session?.get(key);
    const stored = res?.[key];
    if (Array.isArray(stored) && stored.length > 0) {
      detectedMediaByTab.set(tabId, stored);
      return stored;
    }
  } catch {}
  return mem || [];
}


async function findThumb(tabId: number, key: string): Promise<string | null> {
  const knownUrl = knownThumbsByKey.get(key);
  if (knownUrl) {
    try {
      return await toThumb(knownUrl);
    } catch {
      return knownUrl;
    }
  }
  try {
    const videos: Array<{ src?: string; poster?: string; frame?: string | null; playing?: boolean; area?: number; boxArea?: number }> =
      await chrome.tabs.sendMessage(tabId, { type: "edm-videos" });
    if (!Array.isArray(videos) || videos.length === 0) return null;
    const withMedia = videos.filter((v) => v.frame || v.poster);
    const match =
      withMedia.find((v) => (v.poster && mediaKey(v.poster) === key) || (v.src && mediaKey(v.src) === key)) ||
      withMedia.filter((v) => v.playing).sort((a, b) => (b.area || 0) - (a.area || 0))[0] ||
      withMedia.filter((v) => (v.area || 0) > 0).sort((a, b) => (b.area || 0) - (a.area || 0))[0] ||
      withMedia.sort((a, b) => (b.boxArea || 0) - (a.boxArea || 0))[0];
    const src = match && (match.frame || match.poster);
    if (!src) return null;
    try {
      return await toThumb(src);
    } catch {
      return /^https?:\/\//i.test(src) ? src : null;
    }
  } catch {
    return null;
  }
}


function scheduleFindThumb(tabId: number, key: string): Promise<string | null> {
  const lock = `${tabId}:${key}`;
  const existingPromise = thumbLookupPending.get(lock);
  if (existingPromise) return existingPromise;
  const p = findThumb(tabId, key)
    .then((thumb) => {
      if (!thumb) return null;
      const list = detectedMediaByTab.get(tabId);
      const groupIdx = list ? list.findIndex((g) => g.key === key) : -1;
      const group = groupIdx >= 0 ? list![groupIdx] : null;
      if (group && !group.thumbnail) {
        group.thumbnail = thumb;
        // Collapse duplicate Meta CDN groups on feeds that resolve to the exact same frame thumbnail
        const isMeta = /fbcdn\.net|cdninstagram\.com/i.test(group.url || "");
        if (isMeta && list) {
          const dupTarget = list.find(
            (other, i) => i !== groupIdx && other.thumbnail === thumb && /fbcdn\.net|cdninstagram\.com/i.test(other.url || "")
          );
          if (dupTarget) {
            mergeMediaGroup(dupTarget, group);
            list.splice(groupIdx, 1);
          }
        }
        persistTabMedia(tabId);
        for (const port of popupPorts) {
          try {
            port.postMessage({ type: "media_updated", tabId, media: list });
          } catch {}
        }
      }
      return thumb;
    })
    .finally(() => {
      thumbLookupPending.delete(lock);
    });
  thumbLookupPending.set(lock, p);
  return p;
}


let activeHandoffsCount = 0;
let isWaking = false;
let pendingReload = false;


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

function getFallbackExtId(): string {
  return detectCurrentBrowser() === "firefox" ? "edm@suvesh.dev" : "ginpdimhcdbojbhemgjedghkeolbcmgj";
}

function getActiveExtId(): string {
  return (typeof chrome !== "undefined" && chrome.runtime?.id) ? chrome.runtime.id : getFallbackExtId();
}

let lastWsError: string | null = null;
let socketAuthenticated = false;
let connectSeq = 0;
let nmhBridgeActive = false;
let nmhPollTimer: any = null;
let firefoxWakePort: chrome.runtime.Port | null = null;
let firefoxWakePending: {
  resolve: (resp: any) => void;
  timer: any;
} | null = null;

function releaseFirefoxWakePort() {
  if (firefoxWakePending) {
    clearTimeout(firefoxWakePending.timer);
    firefoxWakePending.resolve({ ok: false, error: "Native wake port closed" });
    firefoxWakePending = null;
  }
  if (firefoxWakePort) {
    try {
      firefoxWakePort.disconnect();
    } catch {}
    firefoxWakePort = null;
  }
}

function wakeViaPersistentPort(showWindow: boolean): Promise<any> {
  // Firefox on Windows kills child processes spawned by sendNativeMessage when the host exits
  // on stdin EOF (Job Object). Keeping a connectNative port open keeps EDM.exe alive on older
  // edm-nmh.exe binaries that lack CREATE_BREAKAWAY_FROM_JOB.
  return new Promise((resolve) => {
    try {
      if (!firefoxWakePort) {
        const port = chrome.runtime.connectNative("com.edm.nmh");
        firefoxWakePort = port;
        port.onMessage.addListener((response: any) => {
          if (firefoxWakePending) {
            const p = firefoxWakePending;
            firefoxWakePending = null;
            clearTimeout(p.timer);
            p.resolve(response || { ok: false, error: "No response from NMH" });
          }
        });
        port.onDisconnect.addListener(() => {
          const err = chrome.runtime.lastError?.message || "Native wake port disconnected";
          if (firefoxWakePort === port) {
            firefoxWakePort = null;
          }
          if (firefoxWakePending) {
            const p = firefoxWakePending;
            firefoxWakePending = null;
            clearTimeout(p.timer);
            p.resolve({ ok: false, error: err });
          }
        });
      }

      if (firefoxWakePending) {
        firefoxWakePort.postMessage({ type: "wake", show_window: showWindow });
        return resolve({ ok: true });
      }

      const timer = setTimeout(() => {
        if (firefoxWakePending) {
          firefoxWakePending = null;
          resolve({ ok: false, error: "Timeout waiting for EDM desktop to wake" });
        }
      }, 22000);

      firefoxWakePending = { resolve, timer };
      firefoxWakePort.postMessage({ type: "wake", show_window: showWindow });
    } catch (err: any) {
      releaseFirefoxWakePort();
      resolve({ ok: false, error: err?.message || "Failed to connect native wake port" });
    }
  });
}

function sendNmhRequest(msg: Record<string, any>): Promise<any> {
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage("com.edm.nmh", msg, (response) => {
        if (chrome.runtime.lastError) {
          return resolve({ type: "error", message: chrome.runtime.lastError.message || "NMH error" });
        }
        resolve(response || { type: "error", message: "Empty NMH response" });
      });
    } catch (e: any) {
      resolve({ type: "error", message: e?.message || "Failed to call NMH" });
    }
  });
}


function notifyTaskTransitions(tasks: WsTaskItem[]) {
  if (!Array.isArray(tasks)) return;
  chrome.storage.local.get(["edm_notify_complete", "edm_notify_fail"]).then((st) => {
    const notifyComplete = st.edm_notify_complete !== false;
    const notifyFail = st.edm_notify_fail !== false;

    for (const t of tasks) {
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
    const activeIds = new Set(tasks.map((t) => t.id));
    for (const id of previousTaskStates.keys()) {
      if (!activeIds.has(id)) previousTaskStates.delete(id);
    }
    persistVolatileState();
  });
}

async function syncTasksViaNmh() {
  if (!nmhBridgeActive || (popupPorts.size === 0 && !hasActiveTasks(latestTasks))) {
    // Allow one immediate sync right after an NMH add_download even when popup is closed
    if (!nmhBridgeActive || !nmhForceSyncOnce) {
      stopNmhPolling();
      return;
    }
  }
  nmhForceSyncOnce = false;
  const resp = await sendNmhRequest({ type: "list_downloads", filter: "all" });
  if (resp && resp.type === "download_list" && Array.isArray(resp.downloads)) {
    latestTasks = resp.downloads.map((d: any) => ({
      id: d.id,
      url: d.url,
      filename: d.filename,
      save_dir: d.save_dir,
      category: d.category,
      total: d.size_total ?? null,
      downloaded: d.size_done ?? 0,
      speed: d.speed_bytes_per_sec ?? 0,
      status: mapNmhStateToWs(d.state),
      created_at: d.created_at,
      error_msg: d.error_msg ?? null,
      scan_status: d.scan_status ?? null,
    }));
    notifyTaskTransitions(latestTasks);
    persistVolatileState();
    notifyPopupPorts();
    if (popupPorts.size === 0 && !hasActiveTasks(latestTasks)) {
      stopNmhPolling();
    }
  } else if (resp && resp.type === "error") {
    const st = await queryNmhRunning();
    if (!st.running) {
      nmhBridgeActive = false;
      stopNmhPolling();
      if (firefoxWakePort && !isWaking) releaseFirefoxWakePort();
      if (connectionStatus !== "connected" || !socket) {
        connectionStatus = "asleep";
        notifyPopupPorts();
      }
    }
  }
}

let nmhForceSyncOnce = false;

function startNmhPolling(forceOnce = false) {
  if (forceOnce) nmhForceSyncOnce = true;
  if (!nmhBridgeActive) return;
  if (!forceOnce && popupPorts.size === 0 && !hasActiveTasks(latestTasks)) return;
  syncTasksViaNmh();
  if (nmhPollTimer) return;
  nmhPollTimer = setInterval(() => {
    if (!nmhBridgeActive || (popupPorts.size === 0 && !hasActiveTasks(latestTasks))) {
      stopNmhPolling();
      return;
    }
    syncTasksViaNmh();
  }, 2000);
}

function stopNmhPolling() {
  if (nmhPollTimer) {
    clearInterval(nmhPollTimer);
    nmhPollTimer = null;
  }
}

function disconnectSocket() {
  if (!socket) return;
  const old = socket;
  socket = null;
  try {
    old.onclose = null;
    old.onerror = null;
    old.onopen = null;
    old.onmessage = null;
    old.close();
  } catch {}
}

async function getToken(forceRefresh = false): Promise<string> {
  if (forceRefresh) {
    const detected = await autoDetectAndSetToken();
    if (detected) {
      return detected;
    }
  }

  const store = await chrome.storage.local.get("edm_ws_token");
  if (!forceRefresh && store && isValidToken(store.edm_ws_token)) {
    return store.edm_ws_token.trim();
  }

  // Attempt automatic detection from running desktop application
  const detected = await autoDetectAndSetToken();
  if (detected) {
    return detected;
  }

  return "";
}

// 2. Broadcast snapshot and status to open popup ports
function notifyPopupPorts() {
  const msg = {
    type: "snapshot",
    tasks: latestTasks,
    connectionStatus,
    lifecycleState: latestLifecycleState,
    nmhHealth,
    nmhBridgeActive,
    lastWsError,
    diagnosticsReport: latestDiagnosticsReport,
    epoch: currentEpoch,
    rev: currentRev,
    theme: currentTheme,
    palette: currentPalette,
    fontFamily: currentFontFamily,
    delete_preference: currentDeletePreference,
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
  if (!cachedExtEnabled) {
    try {
      chrome.action.setBadgeText({ text: "" });
    } catch {}
    return;
  }
  const activeCount = latestTasks.filter((t) => ACTIVE_TASK_STATUSES.has(t.status)).length;
  try {
    const setBadgeTextColor = Reflect.get(chrome.action, "setBadgeTextColor") as
      | ((details: { color: string }) => void)
      | undefined;
    if (typeof setBadgeTextColor === "function") {
      setBadgeTextColor.call(chrome.action, { color: "#FFFFFF" });
    }
  } catch {}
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

let connectPending = false;
let expectedDesktopVersion: string | undefined = undefined;
const bgCtx: any = {
  get socket() { return socket; }, set socket(v) { socket = v; },
  get socketAuthenticated() { return socketAuthenticated; }, set socketAuthenticated(v) { socketAuthenticated = v; },
  get connectionStatus() { return connectionStatus; }, set connectionStatus(v) { connectionStatus = v; },
  get lastWsError() { return lastWsError; }, set lastWsError(v) { lastWsError = v; },
  get nmhBridgeActive() { return nmhBridgeActive; }, set nmhBridgeActive(v) { nmhBridgeActive = v; },
  get latestTasks() { return latestTasks; }, set latestTasks(v) { latestTasks = v; },
  get connectPending() { return connectPending; }, set connectPending(v) { connectPending = v; },
  get isWaking() { return isWaking; }, set isWaking(v) { isWaking = v; },
  get nmhHealth() { return nmhHealth; }, set nmhHealth(v) { nmhHealth = v; },
  get latestLifecycleState() { return latestLifecycleState; }, set latestLifecycleState(v) { latestLifecycleState = v; },
  get latestDiagnosticsReport() { return latestDiagnosticsReport; }, set latestDiagnosticsReport(v) { latestDiagnosticsReport = v; },
  get currentEpoch() { return currentEpoch; }, set currentEpoch(v) { currentEpoch = v; },
  get currentRev() { return currentRev; }, set currentRev(v) { currentRev = v; },
  get pingInterval() { return pingInterval; }, set pingInterval(v) { pingInterval = v; },
  get reconnectTimer() { return reconnectTimer; }, set reconnectTimer(v) { reconnectTimer = v; },
  get reconnectAttempts() { return reconnectAttempts; }, set reconnectAttempts(v) { reconnectAttempts = v; },
  get expectedDesktopVersion() { return expectedDesktopVersion; }, set expectedDesktopVersion(v) { expectedDesktopVersion = v; },
  get WS_URL() { return WS_URL; },
  popupPorts, pendingAcks,
  getActiveExtId, getFallbackExtId, getToken, wakeViaPersistentPort, releaseFirefoxWakePort,
  disconnectSocket, notifyPopupPorts, syncActionBadge, syncTasksViaNmh, startNmhPolling,
  stopNmhPolling, sendNmhRequest, notifyTaskTransitions, checkAndPerformAutoReload,
  get connectSeq() { return connectSeq; }, set connectSeq(v) { connectSeq = v; },
  get firefoxWakePort() { return firefoxWakePort; }, set firefoxWakePort(v) { firefoxWakePort = v; },
  get currentTheme() { return currentTheme; }, set currentTheme(v) { currentTheme = v; },
  get currentPalette() { return currentPalette; }, set currentPalette(v) { currentPalette = v; },
  get currentFontFamily() { return currentFontFamily; }, set currentFontFamily(v) { currentFontFamily = v; },
  get currentDeletePreference() { return currentDeletePreference; }, set currentDeletePreference(v) { currentDeletePreference = v; },
  onHandoffSettle, autoDetectAndSetToken, persistVolatileState,
  checkIfEdmRunning: () => checkIfEdmRunning(),
  connectWebSocket: (force?: boolean, tok?: string) => connectWebSocket(force, tok),
  checkNmhHealth: () => checkNmhHealth(),
};
const { checkNmhHealth, wakeDesktop, connectWebSocketPromise, queryNmhRunning, checkIfEdmRunning } = createNmhHealth(bgCtx);
const { connectWebSocket, startPingInterval, stopPingInterval } = createWsConnect(bgCtx);

// 4. Send Create Task request and wait for ACK (falls back to NMH bridge if WS is blocked)
const { sendWsCreateTask, sendWsTaskAction, sendWsRefreshTask, sendWsProbeMedia } = createWsActions({
  getConnectionStatus: () => connectionStatus,
  setConnectionStatus: (v: typeof connectionStatus) => { connectionStatus = v; },
  isNmhBridgeActive: () => nmhBridgeActive,
  setNmhBridgeActive: (v: boolean) => { nmhBridgeActive = v; },
  getLatestTasks: () => latestTasks,
  setLatestTasks: (v: typeof latestTasks) => { latestTasks = v; },
  getPopupPorts: () => popupPorts,
  wakeDesktop: (show?: boolean) => wakeDesktop(show),
  isSocketAuthenticated: () => socketAuthenticated,
  getSocket: () => socket,
  connectWebSocketPromise,
  connectWebSocket,
  sendNmhRequest,
  startNmhPolling,
  syncTasksViaNmh,
  notifyPopupPorts,
}, pendingAcks);
registerPopupPort({
  getConnectionStatus: () => connectionStatus,
  getLastWsError: () => lastWsError,
  isNmhBridgeActive: () => nmhBridgeActive,
  getLatestTasks: () => latestTasks,
  isSocketAuthenticated: () => socketAuthenticated,
  getSocket: () => socket,
  getCurrentTheme: () => currentTheme,
  getCurrentPalette: () => currentPalette,
  getCurrentFontFamily: () => currentFontFamily,
  startNmhPolling,
  stopNmhPolling,
  syncTasksViaNmh,
  sendWsCreateTask,
  sendWsTaskAction,
  wakeDesktop,
  connectWebSocket,
  notifyPopupPorts,
  sendNmhRequest,
  getActiveExtId,
  checkNmhHealth,
  checkIfEdmRunning,
  sendWsRefreshTask,
  getLatestLifecycleState: () => latestLifecycleState,
  getNmhHealth: () => nmhHealth,
  getLatestDiagnosticsReport: () => latestDiagnosticsReport,
  getCurrentEpoch: () => currentEpoch,
  getCurrentRev: () => currentRev,
}, popupPorts);

// Track handled download IDs to prevent duplicate interceptions
const handledDownloadIds = new Set<number>();


registerDownloadInterception({
  incHandoffs: () => { activeHandoffsCount++; },
  decHandoffs: () => { activeHandoffsCount = Math.max(0, activeHandoffsCount - 1); },
  getBypassNextDownload: () => bypassNextDownload,
  setBypassNextDownload: (v: boolean) => { bypassNextDownload = v; },
  markBypassUrl,
  consumeBypass,
  getSettingsHydrated: () => settingsHydrated,
  waitForSettingsHydrated: () => settingsReadyPromise,
  getCachedExtEnabled: () => cachedExtEnabled,
  getCachedInterceptionEnabled: () => cachedInterceptionEnabled,
  getCachedMinSizeKb: () => cachedMinSizeKb,
  getCachedExcludedDomains: () => cachedExcludedDomains,
  getCachedAllowedExtensions: () => cachedAllowedExtensions,
  isNmhBridgeActive: () => nmhBridgeActive,
  isSocketAuthenticated: () => socketAuthenticated,
  getSocket: () => socket,
  applyCachedSettings,
  persistVolatileState,
  onHandoffSettle,
  sendWsCreateTask,
  wakeDesktop,
}, handledDownloadIds, tabUrlByTab);
chrome.storage.onChanged.addListener((changes, areaName) => {
  if (areaName !== "local") return;
  const patch: Record<string, any> = {};
  for (const key of [
    "edm_extension_enabled",
    "edm_interception_enabled",
    "edm_min_size",
    "edm_excluded_domains",
    "edm_file_extensions",
  ]) {
    if (key in changes) patch[key] = changes[key].newValue;
  }
  if (Object.keys(patch).length > 0) {
    applyCachedSettings(patch);
  }
  if (changes.edm_extension_enabled) {
    syncExtensionPowerBadge(cachedExtEnabled, syncActionBadge, () => cachedExtEnabled);
  }
});

// 8. Runtime Messages from Content Script & Extension Pages
registerRuntimeMessages({
  getBypassNextDownload: () => bypassNextDownload,
  setBypassNextDownload: (v: boolean) => { bypassNextDownload = v; },
  markBypassUrl,
  getConnectionStatus: () => connectionStatus,
  getLatestTasks: () => latestTasks,
  getCurrentTheme: () => currentTheme,
  getCurrentPalette: () => currentPalette,
  getCurrentFontFamily: () => currentFontFamily,
  isNmhBridgeActive: () => nmhBridgeActive,
  getSocket: () => socket,
  getWsUrl: () => WS_URL,
  sendWsCreateTask,
  sendWsRefreshTask,
  sendWsProbeMedia,
  wakeDesktop,
  connectWebSocket,
  loadTabMedia,
  withTabMediaLock,
  scheduleFindThumb,
  getToken,
  sendNmhRequest,
  autoDetectAndSetToken,
  persistVolatileState,
  syncActionBadge,
}, detectedMediaByTab, tabUrlByTab, tabMediaLocks);
registerContextMenus({
  sendWsCreateTask,
  wakeDesktop,
  isNmhBridgeActive: () => nmhBridgeActive,
  isWsReady: () => Boolean(socket && socket.readyState === WebSocket.OPEN && socketAuthenticated),
  knownThumbsByKey,
  tabUrlByTab,
  detectedMediaByTab,
  withTabMediaLock,
  scheduleFindThumb,
  persistTabMedia,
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
  await hydrateVolatileState();
  const pref = await chrome.storage.local.get("edm_auto_reconnect");
  if (pref && pref.edm_auto_reconnect === false) {
    connectionStatus = "asleep";
    notifyPopupPorts();
    return;
  }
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

// MV3 keepalive: wake suspended service worker / background script to verify WS sync.
if (typeof chrome !== "undefined" && chrome.alarms) {
  chrome.alarms.create("edm-ws-keepalive", { periodInMinutes: 0.5 });
  chrome.alarms.onAlarm.addListener((alarm) => {
    if (alarm.name !== "edm-ws-keepalive") return;
    if (socket && socket.readyState === WebSocket.OPEN && socketAuthenticated) {
      try {
        socket.send(JSON.stringify({ type: "ping" }));
      } catch {}
      return;
    }
    if (nmhBridgeActive) {
      syncTasksViaNmh();
      return;
    }
    chrome.storage.local.get("edm_auto_reconnect").then((pref) => {
      if (pref && pref.edm_auto_reconnect === false) return;
      checkIfEdmRunning().then((st) => {
        if (st.running) {
          if (st.token) chrome.storage.local.set({ edm_ws_token: st.token });
          connectWebSocket(false, st.token);
        }
      });
    });
  });
}
