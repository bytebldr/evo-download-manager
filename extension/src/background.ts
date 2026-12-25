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

// Shared state
let latestTasks: WsTaskItem[] = [];
let currentEpoch: string = "";
let currentRev: number = 0;
let currentTheme: string = "dark";
let currentPalette: string = "blue";
let currentFontFamily: string = "system";
let currentDeletePreference: string = "always_ask";

// Synchronous filter/power cache so Firefox's blocking webRequest.onHeadersReceived can decide with zero async wait.
let cachedExtEnabled = true;
let cachedInterceptionEnabled = true;
let cachedMinSizeKb = 0;
let cachedExcludedDomains: string[] = [];
let cachedAllowedExtensions: string[] = [];

function applyCachedSettings(res: Record<string, any> | undefined) {
  if (!res) return;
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
    applyCachedSettings(res);
    syncExtensionPowerBadge(cachedExtEnabled);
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

function cleanUrl(raw: string): string {
  try {
    const u = new URL(raw);
    u.searchParams.delete("bytestart");
    u.searchParams.delete("byteend");
    return u.href;
  } catch {
    return raw;
  }
}

function parseFbcdnEfg(u: URL): Record<string, any> | null {
  try {
    const rawEfg = u.searchParams.get("efg");
    if (!rawEfg) return null;
    let b64 = rawEfg.replace(/-/g, "+").replace(/_/g, "/");
    while (b64.length % 4) b64 += "=";
    return JSON.parse(atob(b64));
  } catch {
    return null;
  }
}

// One key per video, so all its pieces collapse into one row
function mediaKey(raw: string): string {
  try {
    const u = new URL(raw);
    const x =
      u.hostname.endsWith("twimg.com") &&
      u.pathname.match(/(?:ext_tw_video|amplify_video|tweet_video|dm_video)[a-z0-9_]*\/([\w-]+)/i);
    if (x) return "x:" + x[1];
    if (u.hostname === "v.redd.it") {
      const rm = u.pathname.match(/^(?:\/link\/[^/]+\/asset)?\/([^/]+)/);
      if (rm && rm[1]) return "reddit:" + rm[1];
    }
    if (u.hostname.endsWith("fbcdn.net") || u.hostname.endsWith("cdninstagram.com")) {
      const meta = parseFbcdnEfg(u);
      // Use post-level video/media IDs only; xpv_asset_id differs per quality rendition on Facebook
      const postId =
        meta?.video_id ||
        meta?.media_id ||
        meta?.ig_media_id ||
        meta?.fb_video_id ||
        u.searchParams.get("video_id");
      if (postId) return "fb:" + postId;
      if (meta && (meta.duration_s || meta.vi_usecase_id || meta.client_name === "ig")) {
        const oeRaw = u.searchParams.get("oe") || "";
        const oeDay = oeRaw ? Math.floor((parseInt(oeRaw, 16) || 0) / 86400) : 0;
        return `ig:${meta.vi_usecase_id || 0}:${meta.duration_s || 0}:${oeDay}`;
      }
      return "fb-path:" + u.pathname;
    }
    return u.origin + u.pathname;
  } catch {
    return raw.split("?")[0];
  }
}

function scoreVideoQuality(url: string, vencodeTag: string, size: number): { score: number; label?: string } {
  const path = url.split("?")[0];
  const isM3u8 = path.toLowerCase().endsWith(".m3u8");
  const isVariantM3u8 = /\/\d+x\d+\//.test(path);
  if (isM3u8 && !isVariantM3u8) {
    return { score: 2_000_000_000_000 + size, label: undefined };
  }
  const resMatch =
    /\/(\d{3,4})x(\d{3,4})\//.exec(path) ||
    /(?:CMAF_|DASH_|m2-res_|_)(\d{3,4})p?(?:\.|_|$)/i.exec(path) ||
    /(\d{3,4})p/i.exec(vencodeTag);
  const res = resMatch ? Math.max(parseInt(resMatch[1], 10), parseInt(resMatch[2] || "0", 10)) : 0;
  // Prioritize actual byte size (high MB = high quality) when resolution isn't explicitly higher
  const score = res * 100_000_000_000 + size;
  return { score, label: res >= 144 ? `${res}p` : undefined };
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

function isPrivateOrLoopbackHostname(rawUrl: string): boolean {
  try {
    const u = new URL(rawUrl);
    if (u.protocol !== "http:" && u.protocol !== "https:") return true;
    const h = u.hostname.toLowerCase().replace(/^\[|\]$/g, "");
    if (
      h === "localhost" ||
      h === "0.0.0.0" ||
      h === "::1" ||
      h.endsWith(".localhost") ||
      h.endsWith(".internal") ||
      h === "metadata.google.internal" ||
      /^127\./.test(h) ||
      /^10\./.test(h) ||
      /^192\.168\./.test(h) ||
      /^169\.254\./.test(h) ||
      /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(h) ||
      /^172\.(1[6-9]|2\d|3[01])\./.test(h) ||
      /^f[cd][0-9a-f]{2}:/i.test(h) ||
      /^fe80:/i.test(h)
    ) {
      return true;
    }
    return false;
  } catch {
    return true;
  }
}

async function toThumb(src: string): Promise<string> {
  if (src.startsWith("data:")) return src;
  if (src.startsWith("blob:")) throw new Error("blob poster unreachable from SW");
  // Prevent untrusted page video posters from causing SW-context SSRF to loopback/private hosts.
  if (isPrivateOrLoopbackHostname(src)) throw new Error("blocked poster URL");
  const res = await fetch(src);
  if (!res.ok) throw new Error("poster " + res.status);
  const img = await createImageBitmap(await res.blob());
  const h = Math.max(48, Math.round((160 * img.height) / Math.max(1, img.width)));
  const canvas = new OffscreenCanvas(160, h);
  canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
  const blob = await canvas.convertToBlob({ type: "image/jpeg", quality: 0.72 });
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  return "data:image/jpeg;base64," + btoa(bin);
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

function mergeMediaGroup(target: any, dup: any) {
  for (const u of dup.urls || []) {
    if (u && !target.urls.includes(u)) target.urls.push(u);
  }
  for (const t of dup.tracks || []) {
    const existing = target.tracks?.find((x: any) => x.url === t.url);
    if (existing) {
      if ((t.size || 0) > (existing.size || 0)) existing.size = t.size;
    } else {
      target.tracks = target.tracks || [];
      target.tracks.push(t);
    }
  }
  if ((dup.qualityScore || 0) > (target.qualityScore || 0)) {
    target.qualityScore = dup.qualityScore;
    target.url = dup.url;
    target.size = dup.size || target.size;
    target.title = dup.title || target.title;
    if (dup.quality) target.quality = dup.quality;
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

async function resolveGroupDownloadTarget(group: any): Promise<{ url: string; audioUrl?: string }> {
  const urls: string[] = Array.isArray(group?.urls) && group.urls.length ? group.urls : [group?.url].filter(Boolean);
  const hlsUrls = urls.filter((u) => /\.m3u8(\?|$)/i.test(u.split("?")[0]) || group?.format?.includes("HLS"));
  if (hlsUrls.length > 1) {
    for (const candidate of hlsUrls.slice(0, 6)) {
      try {
        const res = await fetch(candidate);
        if (res.ok) {
          const text = await res.text();
          if (text.includes("#EXT-X-STREAM-INF")) return { url: candidate };
        }
      } catch {}
    }
  }

  const tracks: Array<{ url: string; size?: number; kind?: string }> = Array.isArray(group?.tracks) ? group.tracks : [];
  const videoTracks = tracks
    .filter((t) => t.kind !== "audio")
    .sort((a, b) => scoreVideoQuality(b.url, "", b.size || 0).score - scoreVideoQuality(a.url, "", a.size || 0).score);
  const audioTracks = tracks
    .filter((t) => t.kind === "audio")
    .sort((a, b) => (b.size || 0) - (a.size || 0));

  return {
    url: videoTracks[0]?.url || urls[0] || group.url,
    audioUrl: audioTracks[0]?.url,
  };
}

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

function mapNmhStateToWs(state: string): WsTaskItem["status"] {
  switch (state) {
    case "downloading":
    case "probing":
    case "verifying":
      return "downloading";
    case "paused":
      return "paused";
    case "completed":
      return "completed";
    case "failed":
    case "cancelled":
    case "link_expired":
    case "needs_attention":
      return "failed";
    default:
      return "queued";
  }
}

const ACTIVE_TASK_STATUSES = new Set(["downloading", "probing", "connecting", "allocating", "queued", "finishing"]);

function hasActiveTasks(tasks: WsTaskItem[]): boolean {
  return tasks.some((t) => ACTIVE_TASK_STATUSES.has(t.status));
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

async function checkNmhHealth(): Promise<{ ok: boolean; reason?: string; report?: any }> {
  if (connectionStatus === "connected") {
    nmhHealth = { ok: true };
    return nmhHealth;
  }
  return new Promise((resolve) => {
    try {
      const extId = getActiveExtId();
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
    // If user explicitly clicked Open EDM while a background wake is already running, still request show_window.
    if (showWindow) {
      try {
        if (detectCurrentBrowser() === "firefox" && firefoxWakePort) {
          firefoxWakePort.postMessage({ type: "wake", show_window: true });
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
    isWaking = true;
    connectionStatus = "waking";
    notifyPopupPorts();
    try {
      const res = detectCurrentBrowser() === "firefox"
        ? await wakeViaPersistentPort(showWindow)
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

      if (res && !res.ok && detectCurrentBrowser() === "firefox") {
        const runningCheck = await checkIfEdmRunning();
        if (runningCheck.running) {
          nmhHealth = { ok: true };
          res.ok = true;
          res.token = res.token || runningCheck.token;
        } else if (res.error) {
          nmhHealth = { ok: false, reason: res.error };
        }
      }

      if (res && res.ok) {
        nmhHealth = { ok: true };
        if (res.token && typeof res.token === "string" && res.token.length >= 32) {
          await chrome.storage.local.set({ edm_ws_token: res.token });
        }
        // On Firefox, cap the WS wait to 2.5s so blocked loopback WebSockets (code 1006)
        // fall back quickly to the verified NMH HTTP bridge instead of stalling downloads for 20s.
        const wsWaitMs = detectCurrentBrowser() === "firefox" ? 2500 : 20000;
        const connected = await connectWebSocketPromise(wsWaitMs, res.token);
        if (connected) {
          nmhBridgeActive = false;
          stopNmhPolling();
          connectionStatus = "connected";
          notifyPopupPorts();
          return { ok: true, token: res.token };
        }
        // Fallback: if EDM is live and reachable over NMH (zero WS/CORS), keep Firefox working cleanly.
        if (detectCurrentBrowser() === "firefox") {
          const st = await queryNmhRunning();
          if (st.running) {
            nmhBridgeActive = true;
            lastWsError = null;
            connectionStatus = "connected";
            if (popupPorts.size > 0 || hasActiveTasks(latestTasks)) startNmhPolling();
            notifyPopupPorts();
            return { ok: true, token: st.token || res.token };
          }
        }
        connectionStatus = "asleep";
        notifyPopupPorts();
        return { ok: false, error: "Wake succeeded but WebSocket failed to connect within timeout" };
      } else {
        // Secondary check: Did EDM start anyway?
        const runningCheck = await checkIfEdmRunning();
        if (runningCheck.running) {
          nmhHealth = { ok: true };
          if (runningCheck.token) {
            await chrome.storage.local.set({ edm_ws_token: runningCheck.token });
          }
          const connected = await connectWebSocketPromise(5000, runningCheck.token);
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

let connectPending = false;

async function connectWebSocketPromise(timeoutMs = 8000, overrideToken?: string): Promise<boolean> {
  if (socket && socket.readyState === WebSocket.OPEN && connectionStatus === "connected") {
    return true;
  }
  connectWebSocket(true, overrideToken);
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (socket && socket.readyState === WebSocket.OPEN && connectionStatus === "connected") {
      return true;
    }
    if (!connectPending && (!socket || socket.readyState === WebSocket.CLOSED)) {
      connectWebSocket(false, overrideToken);
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  return socket !== null && socket.readyState === WebSocket.OPEN && connectionStatus === "connected";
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
    const extId = getActiveExtId();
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

// 3. Connect to Desktop App WebSocket Server
async function connectWebSocket(force = false, overrideToken?: string) {
  if (socket) {
    if (socket.readyState === WebSocket.OPEN && connectionStatus === "connected") {
      return;
    }
    if (!force && (socket.readyState === WebSocket.CONNECTING || socket.readyState === WebSocket.OPEN)) {
      return;
    }
    disconnectSocket();
  }
  if (connectPending && !force) {
    return;
  }

  const mySeq = ++connectSeq;
  connectPending = true;
  connectionStatus = "connecting";
  socketAuthenticated = false;
  notifyPopupPorts();

  let token: string;
  try {
    token = (overrideToken && isValidToken(overrideToken))
      ? overrideToken.trim()
      : await getToken(force);
  } finally {
    if (mySeq === connectSeq) {
      connectPending = false;
    }
  }

  // Superseded by a newer connectWebSocket() call while awaiting getToken().
  if (mySeq !== connectSeq) {
    return;
  }

  disconnectSocket();

  let ws: WebSocket;
  try {
    ws = new WebSocket(WS_URL);
    socket = ws;
  } catch (e: any) {
    socket = null;
    lastWsError = `ctor: ${e?.message || String(e)}`;
    connectionStatus = "asleep";
    notifyPopupPorts();
    return;
  }

  let opened = false;
  const handshakeTimer = setTimeout(() => {
    if (socket === ws && connectionStatus !== "connected") {
      lastWsError = opened ? "hello_timeout (5s waiting for ready)" : "connect_timeout (5s waiting for open)";
      try {
        ws.close();
      } catch {}
    }
  }, 5000);

  ws.onopen = () => {
    opened = true;
    reconnectAttempts = 0;
    if (reconnectTimer) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
    // Phase 1 Invariant: First frame MUST be hello { token }
    if (socket === ws && ws.readyState === WebSocket.OPEN) {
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
        lastWsError = `hello_send: ${e?.message || String(e)}`;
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
          socketAuthenticated = true;
          lastWsError = null;
          nmhBridgeActive = false;
          stopNmhPolling();
          connectionStatus = "connected";
          nmhHealth = { ok: true };
          if (typeof data.extension_version === "string") {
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
          if (typeof data.extension_version === "string") {
            checkAndPerformAutoReload(data.extension_version);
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
          if (epoch !== currentEpoch) {
            currentEpoch = epoch;
            currentRev = rev;
            if (validTasks) {
              latestTasks = validTasks;
              tasksUpdated = true;
            }
          } else if (rev >= currentRev) {
            currentRev = rev;
            if (validTasks) {
              latestTasks = validTasks;
              tasksUpdated = true;
            }
          }

          if (tasksUpdated && Array.isArray(latestTasks)) {
            notifyTaskTransitions(latestTasks);
          }
          if (data.theme) {
            currentTheme = data.theme;
            chrome.storage.local.set({ edm_theme: data.theme });
          }
          if (data.palette) {
            currentPalette = data.palette;
            chrome.storage.local.set({ edm_palette: data.palette });
          }
          if (data.font_family) {
            currentFontFamily = data.font_family;
            chrome.storage.local.set({ edm_font_family: data.font_family });
          }
          if (data.lifecycle_state) {
            latestLifecycleState = data.lifecycle_state;
          }
          if (typeof data.delete_preference === "string" && data.delete_preference) {
            currentDeletePreference = data.delete_preference;
            chrome.storage.local.set({ deletePreference: data.delete_preference });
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

  ws.onclose = async (event) => {
    clearTimeout(handshakeTimer);
    const failedBeforeReady = !socketAuthenticated;
    socketAuthenticated = false;
    if (failedBeforeReady) {
      const reason = event?.reason ? ` (${event.reason})` : "";
      lastWsError = `closed code=${event?.code ?? "?"} clean=${Boolean(event?.wasClean)} opened=${opened}${reason}`;
      console.warn("[EDM Extension] WS closed before ready:", lastWsError);
    }
    if (socket === ws) {
      socket = null;
    }
    for (const [reqId, pending] of pendingAcks) {
      clearTimeout(pending.timer);
      pending.resolve({ ok: false, error: "WebSocket connection closed" });
      pendingAcks.delete(reqId);
    }
    connectionStatus = "asleep";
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
      if (detectCurrentBrowser() === "firefox" && failedBeforeReady) {
        // Keep Firefox functional via NMH bridge cleanly and stop retrying the blocked WS loop.
        nmhBridgeActive = true;
        lastWsError = null;
        connectionStatus = "connected";
        if (reconnectTimer) {
          clearTimeout(reconnectTimer);
          reconnectTimer = null;
        }
        reconnectAttempts = 0;
        if (popupPorts.size > 0 || hasActiveTasks(latestTasks)) startNmhPolling();
        notifyPopupPorts();
        return;
      }
      let freshToken = st.token;
      if (freshToken && isValidToken(freshToken)) {
        await chrome.storage.local.set({ edm_ws_token: freshToken });
      } else if (failedBeforeReady) {
        // Cached token was likely rejected by EDM (e.g., after restart); clear & refresh via NMH.
        await chrome.storage.local.remove("edm_ws_token");
        freshToken = (await autoDetectAndSetToken()) || undefined;
      }
      reconnectAttempts++;
      const delay = Math.min(1000 * Math.pow(2, Math.min(reconnectAttempts, 5)), 30000);
      if (reconnectTimer) clearTimeout(reconnectTimer);
      reconnectTimer = setTimeout(() => {
        if (connectionStatus !== "connected") {
          connectWebSocket(failedBeforeReady, freshToken);
        }
      }, delay);
    } else {
      nmhBridgeActive = false;
      stopNmhPolling();
      // Safe to release persistent Firefox wake port once EDM has actually exited.
      if (firefoxWakePort && !isWaking) {
        releaseFirefoxWakePort();
      }
      if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      reconnectAttempts = 0;
    }
  };

  ws.onerror = (ev) => {
    clearTimeout(handshakeTimer);
    if (!socketAuthenticated && !lastWsError) {
      lastWsError = opened ? "ws_error after open" : "ws_error before open (blocked or refused)";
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

// 4. Send Create Task request and wait for ACK (falls back to NMH bridge if WS is blocked)
async function sendWsCreateTask(payload: {
  type: "create_task";
  req_id: string;
  url: string;
  cookies?: Array<{ name: string; value: string; domain?: string; path?: string }>;
  referrer?: string;
  user_agent?: string;
  filename?: string;
}, timeoutMs = 5000): Promise<{ ok: boolean; id?: string; error?: string }> {
  const sendViaNmh = async (): Promise<{ ok: boolean; id?: string; error?: string }> => {
    const nmhCookies = (payload.cookies || []).map((c) => ({
      name: c.name,
      value: c.value,
      domain: c.domain ?? null,
      path: c.path ?? null,
    }));
    const resp = await sendNmhRequest({
      type: "add_download",
      url: payload.url,
      referrer: payload.referrer || null,
      userAgent: payload.user_agent || navigator.userAgent,
      cookies: nmhCookies,
      filename: payload.filename || null,
      source: detectCurrentBrowser(),
    });
    if (resp && resp.type === "accepted") {
      nmhBridgeActive = true;
      connectionStatus = "connected";
      // Kick NMH polling even when the popup is closed so the toolbar badge count updates live.
      startNmhPolling(true);
      return { ok: true, id: resp.id };
    }
    return { ok: false, error: resp?.message || resp?.reason || "NMH add_download rejected" };
  };

  if (!socket || socket.readyState !== WebSocket.OPEN || !socketAuthenticated) {
    if (nmhBridgeActive && detectCurrentBrowser() === "firefox") {
      const nmhRes = await sendViaNmh();
      if (nmhRes.ok) return nmhRes;
    }
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
    if ((!socket || socket.readyState !== WebSocket.OPEN || !socketAuthenticated) && detectCurrentBrowser() === "firefox") {
      return sendViaNmh();
    }
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      if (detectCurrentBrowser() === "firefox") {
        sendViaNmh().then(resolve);
        return;
      }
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
    const resp = await sendNmhRequest(msg);
    if (resp && resp.type === "success") {
      if (popupPorts.size > 0) syncTasksViaNmh();
      return { ok: true };
    }
    return { ok: false, error: resp?.message || "NMH action failed" };
  };

  if (!socket || socket.readyState !== WebSocket.OPEN || !socketAuthenticated) {
    if (nmhBridgeActive && detectCurrentBrowser() === "firefox") {
      return sendActionViaNmh();
    }
    const wake = await wakeDesktop(false);
    if (!wake.ok) return { ok: false, error: wake.error || "EDM Desktop is not running" };
    if ((!socket || socket.readyState !== WebSocket.OPEN || !socketAuthenticated) && detectCurrentBrowser() === "firefox") {
      return sendActionViaNmh();
    }
  }

  return new Promise((resolve) => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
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
    }, 16000);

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
    if (nmhBridgeActive) {
      startNmhPolling(true);
    } else if (socket && socket.readyState === WebSocket.OPEN && socketAuthenticated) {
      try {
        socket.send(JSON.stringify({ type: "subscribe" }));
      } catch {}
    } else {
      // Service worker may have just woken from suspension; probe & reconnect immediately.
      checkIfEdmRunning().then((st) => {
        if (st.running) {
          if (st.token) chrome.storage.local.set({ edm_ws_token: st.token });
          connectWebSocket(false, st.token);
        }
      });
    }

    // Instantly receive last snapshot and connection status on connect
    port.postMessage({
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
          const ack = await sendWsCreateTask({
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
        sendWsRefreshTask(msg.task_id, msg.new_url, req_id).then((ack) => {
          try {
            port.postMessage({ type: "ack", ...ack, req_id });
          } catch {}
        });
      } else if (msg.type === "reconnect") {
        connectWebSocket();
      } else if (msg.type === "wake_desktop") {
        wakeDesktop(!!msg.show_window).then((res) => {
          try {
            port.postMessage({ type: "wake_result", ...res });
          } catch {}
        });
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
      if (popupPorts.size === 0 && !hasActiveTasks(latestTasks)) stopNmhPolling();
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

const recentInterceptedUrls = new Map<string, number>();

function markUrlIntercepted(url: string) {
  const now = Date.now();
  recentInterceptedUrls.set(url, now);
  if (recentInterceptedUrls.size > 200) {
    for (const [k, ts] of recentInterceptedUrls) {
      if (now - ts > 15000) recentInterceptedUrls.delete(k);
    }
  }
}

function wasRecentlyIntercepted(url: string): boolean {
  const ts = recentInterceptedUrls.get(url);
  if (!ts) return false;
  if (Date.now() - ts > 10000) {
    recentInterceptedUrls.delete(url);
    return false;
  }
  return true;
}

function isDomainExcluded(url: string, excludedList: string[]): boolean {
  if (!excludedList.length) return false;
  try {
    const host = new URL(url).hostname.toLowerCase();
    return excludedList.some(
      (d) => host === d || host.endsWith("." + d) || (d.startsWith("*.") && host.endsWith(d.slice(1)))
    );
  } catch {
    return false;
  }
}

function isAllowedExtensionFilter(filename: string | undefined, allowedList: string[]): boolean {
  if (!allowedList.length || !filename) return true;
  const fileExt = filename.split(".").pop()?.toLowerCase() || "";
  return allowedList.includes(fileExt);
}

function extractFilenameFromUrl(url: string): string | undefined {
  try {
    const u = new URL(url);
    const last = u.pathname.split("/").pop();
    if (last && last.includes(".")) return decodeURIComponent(last);
  } catch {}
  return undefined;
}

const DOWNLOAD_CONTENT_TYPES = new Set([
  "application/octet-stream",
  "binary/octet-stream",
  "application/x-bittorrent",
  "application/x-msdownload",
  "application/x-msi",
  "application/x-ms-installer",
  "application/vnd.microsoft.portable-executable",
  "application/x-apple-diskimage",
  "application/x-iso9660-image",
  "application/zip",
  "application/x-zip-compressed",
  "application/x-rar-compressed",
  "application/vnd.rar",
  "application/x-7z-compressed",
  "application/x-tar",
  "application/gzip",
  "application/x-gzip",
  "application/x-bzip2",
  "application/x-xz",
  "application/zstd",
  "application/x-deb",
  "application/x-rpm",
  "application/x-executable",
  "application/vnd.android.package-archive",
]);

async function getCookiesForUrl(url: string, storeId?: string) {
  let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
  try {
    const query: { url: string; storeId?: string } = storeId ? { url, storeId } : { url };
    const rawCookies = await chrome.cookies.getAll(query);
    cookies = rawCookies.map((c) => ({
      name: c.name,
      value: c.value,
      domain: c.domain,
      path: c.path,
    }));
  } catch (e) {
    console.warn("[EDM Extension] Cookie retrieval failed:", e);
  }
  return cookies;
}

async function handoffPreemptedDownload(opts: {
  url: string;
  filename?: string;
  referrer?: string;
  storeId?: string;
}) {
  const { url, filename, referrer = "", storeId } = opts;
  const fallbackToBrowser = () => {
    bypassNextDownload = true;
    setTimeout(() => {
      bypassNextDownload = false;
    }, 4000);
    try {
      chrome.downloads.download({ url, filename });
    } catch {
      try {
        chrome.downloads.download({ url });
      } catch {}
    }
  };

  activeHandoffsCount++;
  try {
    const cookies = await getCookiesForUrl(url, storeId);
    const req_id = crypto.randomUUID();
    const wsReady = Boolean(socket && socket.readyState === WebSocket.OPEN && socketAuthenticated);
    const bridgeReady = nmhBridgeActive && detectCurrentBrowser() === "firefox";

    if (!wsReady && !bridgeReady) {
      const wakeRes = await wakeDesktop(false);
      if (!wakeRes.ok) {
        console.warn("[EDM Extension] NMH wake failed on preempted download:", wakeRes.error);
        fallbackToBrowser();
        try {
          chrome.notifications.create("edm-wake-fail", {
            type: "basic",
            iconUrl: "logo.png",
            title: "EDM Wake Failed — Download Handled by Browser",
            message: `${wakeRes.error || "EDM could not be woken"}. Browser download started. Click to view Diagnostics.`,
          });
        } catch {}
        return;
      }
    }

    const ack = await sendWsCreateTask(
      {
        type: "create_task",
        req_id,
        url,
        cookies,
        referrer,
        user_agent: navigator.userAgent,
        filename,
      },
      5000
    );
    if (!ack || !ack.ok) {
      console.warn("[EDM Extension] App rejected preempted task; falling back to browser download.");
      fallbackToBrowser();
    }
  } catch (err) {
    console.warn("[EDM Extension] Preempted download handoff failed:", err);
    fallbackToBrowser();
  } finally {
    activeHandoffsCount = Math.max(0, activeHandoffsCount - 1);
    onHandoffSettle();
  }
}

// 7. Download Interception Engine (Chromium: onDeterminingFilename, Firefox: blocking webRequest + onCreated fallback)
function handleInterceptedDownload(
  item: chrome.downloads.DownloadItem,
  safeSuggest: (options?: { filename?: string; conflictAction?: string }) => void
): boolean {
  const url = item.finalUrl || item.url;
  // Avoid duplicate handling when Firefox blocking webRequest or an earlier event already grabbed this download
  if (handledDownloadIds.has(item.id) || (url && wasRecentlyIntercepted(url))) {
    safeSuggest();
    return false;
  }

  // In Firefox onCreated fallback, pause immediately so fewer bytes download while checks run.
  const isFallbackOnCreated = !onDeterminingFilenameApi;
  if (isFallbackOnCreated && cachedExtEnabled && cachedInterceptionEnabled && !bypassNextDownload) {
    safeDownloadPause(item.id);
  }

  // Record ID synchronously before awaiting storage so concurrent events cannot double-intercept.
  handledDownloadIds.add(item.id);
  if (handledDownloadIds.size > 500) {
    const first = handledDownloadIds.values().next().value;
    if (first !== undefined) handledDownloadIds.delete(first);
  }
  if (url) markUrlIntercepted(url);

  activeHandoffsCount++;

  (async () => {
    // 1. Check master extension toggle, interception toggle, and filters
    const store = await chrome.storage.local.get([
      "edm_extension_enabled",
      "edm_interception_enabled",
      "edm_min_size",
      "edm_excluded_domains",
      "edm_file_extensions",
    ]);
    applyCachedSettings(store);
    if (!cachedExtEnabled || !cachedInterceptionEnabled) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // Check if this is a .torrent file to ensure BitTorrent downloads are never skipped by min-size
    const isTorrentFile =
      (item.filename && item.filename.toLowerCase().endsWith(".torrent")) ||
      (url && url.toLowerCase().split("?")[0].endsWith(".torrent")) ||
      item.mime === "application/x-bittorrent";

    // Min file size check (in KB) - bypassed for .torrent metadata
    if (!isTorrentFile && cachedMinSizeKb > 0 && typeof item.fileSize === "number" && item.fileSize > 0) {
      if (item.fileSize < cachedMinSizeKb * 1024) {
        if (isFallbackOnCreated) await safeDownloadResume(item.id);
        safeSuggest();
        return;
      }
    }

    // 2. Shift-click / Alt bypass
    if (bypassNextDownload) {
      bypassNextDownload = false;
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // 3. Skip non-http(s) URLs
    if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    // Excluded domains check
    if (isDomainExcluded(url, cachedExcludedDomains)) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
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
      filename = extractFilenameFromUrl(url) || filename;
    }

    // Custom allowed file extensions check (if configured)
    if (!isAllowedExtensionFilter(filename, cachedAllowedExtensions)) {
      if (isFallbackOnCreated) await safeDownloadResume(item.id);
      safeSuggest();
      return;
    }

    const cookies = await getCookiesForUrl(url, (item as any).cookieStoreId);

    const referrer = item.referrer || "";
    const userAgent = navigator.userAgent;
    const req_id = crypto.randomUUID();

    // 4b. If desktop is offline / asleep (and not bridged via NMH), pause download and wake via NMH
    const wsReady = Boolean(socket && socket.readyState === WebSocket.OPEN && socketAuthenticated);
    const bridgeReady = nmhBridgeActive && detectCurrentBrowser() === "firefox";
    if (!wsReady && !bridgeReady) {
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
    } else if (bridgeReady) {
      await safeDownloadPause(item.id);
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
}

const onDeterminingFilenameApi = Reflect.get(chrome.downloads, "onDeterminingFilename") as
  | {
      addListener: (
        cb: (
          item: chrome.downloads.DownloadItem,
          suggest: (options?: { filename?: string; conflictAction?: string }) => void
        ) => boolean | void
      ) => void;
    }
  | undefined;

if (onDeterminingFilenameApi && typeof onDeterminingFilenameApi.addListener === "function") {
  onDeterminingFilenameApi.addListener((item, suggest) => {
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
    return handleInterceptedDownload(item, safeSuggest);
  });
} else if (chrome.downloads?.onCreated) {
  // Firefox lacks downloads.onDeterminingFilename, so preempt HTTP(S) downloads via blocking
  // webRequest.onHeadersReceived before Firefox opens its download panel or writes temp bytes.
  if (chrome.webRequest?.onHeadersReceived) {
    chrome.webRequest.onHeadersReceived.addListener(
      (details) => {
        if (!cachedExtEnabled || !cachedInterceptionEnabled) return;
        if (details.method !== "GET" || details.statusCode < 200 || details.statusCode >= 300) return;
        if (details.statusCode === 204 || details.statusCode === 205) return;
        const url = details.url;
        if (!url || (!url.startsWith("http://") && !url.startsWith("https://"))) return;
        if (wasRecentlyIntercepted(url)) return;
        if (bypassNextDownload) {
          bypassNextDownload = false;
          return;
        }
        if (isDomainExcluded(url, cachedExcludedDomains)) return;

        let contentType = "";
        let contentDisposition = "";
        let contentLength = 0;
        let dispFilename: string | undefined;
        for (const h of details.responseHeaders || []) {
          const name = h.name.toLowerCase();
          const val = h.value || "";
          if (name === "content-type") contentType = val.split(";")[0].trim().toLowerCase();
          else if (name === "content-disposition") {
            contentDisposition = val.toLowerCase();
            const m = /filename\*?=(?:UTF-8'')?["']?([^"';\r\n]+)["']?/i.exec(val);
            if (m && m[1]) {
              try {
                dispFilename = decodeURIComponent(m[1]).trim().split(/[\\/]/).pop();
              } catch {
                dispFilename = m[1].trim().split(/[\\/]/).pop();
              }
            }
          } else if (name === "content-length") contentLength = parseInt(val, 10) || 0;
        }

        const isAttachment = /\battachment\b/.test(contentDisposition);
        const isBinaryMime = DOWNLOAD_CONTENT_TYPES.has(contentType);
        if (!isAttachment && !isBinaryMime) return;

        const filename = dispFilename || extractFilenameFromUrl(url);
        const isTorrent =
          contentType === "application/x-bittorrent" ||
          Boolean(filename && filename.toLowerCase().endsWith(".torrent")) ||
          url.toLowerCase().split("?")[0].endsWith(".torrent");

        if (!isTorrent && cachedMinSizeKb > 0 && contentLength > 0 && contentLength < cachedMinSizeKb * 1024) {
          return;
        }
        if (!isAllowedExtensionFilter(filename, cachedAllowedExtensions)) return;

        markUrlIntercepted(url);
        const referrer =
          (details as any).documentUrl ||
          (details as any).originUrl ||
          (details.tabId >= 0 ? tabUrlByTab.get(details.tabId) : "") ||
          "";
        handoffPreemptedDownload({
          url,
          filename,
          referrer,
          storeId: (details as any).cookieStoreId,
        });
        return { cancel: true };
      },
      { urls: ["http://*/*", "https://*/*"], types: ["main_frame", "sub_frame"] },
      ["blocking", "responseHeaders"]
    );
  }

  // Fallback for downloads not intercepted by response headers (e.g., POST or special triggers).
  chrome.downloads.onCreated.addListener((item) => {
    if (item.state && item.state !== "in_progress") return;
    let settled = false;
    const safeDone = () => {
      if (!settled) {
        settled = true;
        activeHandoffsCount = Math.max(0, activeHandoffsCount - 1);
        onHandoffSettle();
      }
    };
    handleInterceptedDownload(item, safeDone);
  });
}

const DEFAULT_ICON_PATHS = {
  16: "icons/icon-16.png",
  32: "icons/icon-32.png",
  48: "icons/icon-48.png",
  128: "icons/icon-128.png",
};
let cachedOffIconImageData: Record<number, ImageData> | null = null;

async function getOffIconImageData(): Promise<Record<number, ImageData> | null> {
  if (cachedOffIconImageData) return cachedOffIconImageData;
  if (typeof OffscreenCanvas === "undefined" || typeof createImageBitmap === "undefined") {
    return null;
  }
  try {
    const out: Record<number, ImageData> = {};
    for (const size of [16, 32, 48] as const) {
      const resp = await fetch(chrome.runtime.getURL(`icons/icon-${size}.png`));
      const bitmap = await createImageBitmap(await resp.blob());
      const canvas = new OffscreenCanvas(size, size);
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      ctx.drawImage(bitmap, 0, 0, size, size);

      // Draw a crisp red status dot in the top-right corner instead of covering the icon with "OFF".
      const r = Math.max(3, Math.round(size * 0.22));
      const ring = Math.max(1, Math.round(size * 0.06));
      const cx = size - r - Math.max(0, Math.floor(ring * 0.5));
      const cy = r + Math.max(0, Math.floor(ring * 0.5));

      ctx.beginPath();
      ctx.arc(cx, cy, r + ring, 0, Math.PI * 2);
      ctx.fillStyle = "#0F172A";
      ctx.fill();

      ctx.beginPath();
      ctx.arc(cx, cy, r, 0, Math.PI * 2);
      ctx.fillStyle = "#EF4444";
      ctx.fill();

      out[size] = ctx.getImageData(0, 0, size, size);
    }
    cachedOffIconImageData = out;
    return out;
  } catch {
    return null;
  }
}

function syncExtensionPowerBadge(enabled: boolean) {
  cachedExtEnabled = enabled;
  try {
    if (enabled) {
      chrome.action.setIcon({ path: DEFAULT_ICON_PATHS });
      syncActionBadge();
      return;
    }
    // Always clear any text badge so only the corner dot indicates OFF.
    chrome.action.setBadgeText({ text: "" });
    getOffIconImageData().then((imageData) => {
      if (cachedExtEnabled) return;
      if (imageData) {
        chrome.action.setIcon({ imageData });
      }
    });
  } catch {}
}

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
    syncExtensionPowerBadge(cachedExtEnabled);
  }
});

const PRIVILEGED_ACTIONS = new Set([
  "wake_desktop",
  "update_token",
  "test_token",
  "auto_detect_token",
  "refresh_task",
  "get_detected_media",
  "capture_tab_preview",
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

  if (msg?.type === "edm-download" && typeof msg.pageUrl === "string") {
    const rawUrl = msg.pageUrl.trim();
    if (!/^https?:\/\//i.test(rawUrl)) {
      sendResponse({ ok: false, error: "Invalid URL" });
      return true;
    }
    const req_id = crypto.randomUUID();
    (async () => {
      const res = await sendWsCreateTask({
        type: "create_task",
        req_id,
        url: rawUrl,
        referrer: _sender?.tab?.url || rawUrl,
        user_agent: navigator.userAgent,
      });
      sendResponse(res);
    })();
    return true;
  }

  if (msg.action === "wake_desktop") {
    wakeDesktop(!!msg.show_window).then((res) => {
      sendResponse(res);
    });
    return true;
  }
  if (msg.action === "bypass_next") {
    if (!isExtensionSender && _sender?.id !== chrome.runtime.id) {
      sendResponse({ ok: false, error: "Unauthorized sender" });
      return true;
    }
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
      fontFamily: currentFontFamily,
    });
    return true;
  }

  if (msg.action === "update_token") {
    if (msg.token) {
      chrome.storage.local.set({ edm_ws_token: msg.token }).then(() => {
        connectWebSocket(true, msg.token);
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
      if (connectionStatus === "asleep" || connectionStatus === "disconnected" || (!socket && !nmhBridgeActive) || (socket && socket.readyState !== WebSocket.OPEN && !nmhBridgeActive)) {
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

      // On Firefox NMH bridge mode, verify live roundtrip over NMH so Test Link succeeds even when WS is blocked.
      if (detectCurrentBrowser() === "firefox" && nmhBridgeActive && (!socket || socket.readyState !== WebSocket.OPEN)) {
        const resp = await sendNmhRequest({ type: "get_status" });
        if (resp && resp.type === "status" && resp.running) {
          sendResponse({ ok: true, latency: Date.now() - start });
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
        connectWebSocket(true, token);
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
      let targetUrl = rawUrl;
      if (typeof msg.media_key === "string" && typeof msg.tabId === "number") {
        const list = await loadTabMedia(msg.tabId);
        const group = list.find((g) => g.key === msg.media_key);
        if (group) {
          const resolved = await resolveGroupDownloadTarget(group);
          if (resolved.url) targetUrl = resolved.url;
        }
      }
      let cookies: Array<{ name: string; value: string; domain?: string; path?: string }> = [];
      if (isExtensionSender && /^https?:\/\//i.test(targetUrl)) {
        try {
          const rawCookies = await chrome.cookies.getAll({ url: targetUrl });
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
        url: targetUrl,
        filename: isExtensionSender ? msg.filename : (typeof msg.filename === "string" ? msg.filename.slice(0, 255) : undefined),
        referrer: isExtensionSender ? msg.referrer : (_sender?.tab?.url || ""),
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
      const videoOnly = msg.media.filter(
        (m: any) => m && m.type !== "audio" && typeof m.url === "string" && /^https?:\/\//i.test(m.url)
      );
      withTabMediaLock(tabId, (list) => {
        for (const m of videoOnly) {
          if (!m?.url) continue;
          const cleaned = cleanUrl(m.url);
          const key = mediaKey(cleaned);
          const existing = list.find((g) => g.key === key);
          if (existing) {
            if (!existing.urls.includes(cleaned)) existing.urls.push(cleaned);
            if (!existing.thumbnail) scheduleFindThumb(tabId, key);
          } else {
            list.push({
              ...m,
              key,
              url: cleaned,
              urls: [cleaned],
              tracks: [{ url: cleaned, size: m.size, kind: "video" }],
            });
            scheduleFindThumb(tabId, key);
          }
        }
      });
    }
    sendResponse({ ok: true });
    return true;
  }

  if (msg.action === "get_detected_media") {
    const tabId = msg.tabId;
    if (!tabId) {
      sendResponse({ ok: true, media: [] });
      return true;
    }
    loadTabMedia(tabId).then(async (media) => {
      const lookups: Promise<any>[] = [];
      for (const g of media) {
        if (g?.key && !g.thumbnail) lookups.push(scheduleFindThumb(tabId, g.key));
      }
      if (lookups.length > 0) {
        await Promise.race([
          Promise.allSettled(lookups),
          new Promise((r) => setTimeout(r, 350)),
        ]);
      }
      sendResponse({ ok: true, media: detectedMediaByTab.get(tabId) || media });
    });
    return true;
  }

  if (msg.action === "capture_tab_preview") {
    const windowId = typeof msg.windowId === "number" ? msg.windowId : chrome.windows.WINDOW_ID_CURRENT;
    chrome.tabs.captureVisibleTab(windowId, { format: "jpeg", quality: 72 }, (dataUrl) => {
      if (chrome.runtime.lastError || !dataUrl) {
        sendResponse({ ok: false });
      } else {
        sendResponse({ ok: true, dataUrl });
      }
    });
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
    const requestUpdateCheckFn = Reflect.get(chrome.runtime, "requestUpdateCheck") as
      | ((cb: (status: string, details?: { version?: string }) => void) => void)
      | undefined;
    if (typeof requestUpdateCheckFn !== "function") {
      chrome.storage.local.set({
        expected_extension_version: currentVer,
        edm_update_status: "latest",
      });
      sendResponse({ ok: true, status: "no_update", version: currentVer });
      return true;
    }
    try {
      requestUpdateCheckFn.call(chrome.runtime, (status, details) => {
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
  tabUrlByTab.delete(tabId);
  tabMediaLocks.delete(tabId);
  try {
    chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {});
  } catch {}
  syncActionBadge();
});
chrome.tabs.onActivated.addListener(() => {
  syncActionBadge();
});
chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.url) {
    tabUrlByTab.set(tabId, changeInfo.url);
    detectedMediaByTab.delete(tabId);
    try {
      chrome.storage.session?.remove(`edm_media_${tabId}`).catch?.(() => {});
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
          if (m && m[1]) {
            try {
              dispFilename = decodeURIComponent(m[1]).trim();
            } catch {
              dispFilename = m[1].trim();
            }
          }
        }
      }

      // Capture X video poster image requests directly at network layer for exact x:<id> grouping
      if (
        cleanPath.includes("pbs.twimg.com/") &&
        /(?:ext_tw_video_thumb|amplify_video_thumb|tweet_video_thumb)\/[\w-]+/.test(cleanPath)
      ) {
        const xKey = mediaKey(url);
        if (xKey.startsWith("x:")) {
          knownThumbsByKey.set(xKey, url);
          if (knownThumbsByKey.size > 120) {
            const firstKey = knownThumbsByKey.keys().next().value;
            if (firstKey) knownThumbsByKey.delete(firstKey);
          }
          withTabMediaLock(details.tabId, (list) => {
            const group = list.find((m) => m.key === xKey);
            if (group && !group.thumbnail) scheduleFindThumb(details.tabId, xKey);
          });
        }
        return;
      }

      const isHls =
        cleanPath.endsWith(".m3u8") ||
        contentType === "application/vnd.apple.mpegurl" ||
        contentType === "application/x-mpegurl";
      const isDash = cleanPath.endsWith(".mpd") || contentType === "application/dash+xml";
      const isMetaCdn = cleanPath.includes("fbcdn.net") || cleanPath.includes("cdninstagram.com");
      const isAudioTrack = contentType.startsWith("audio/");
      const isVideoStream =
        (contentType.startsWith("video/") && contentType !== "video/mp2t") ||
        /\.(mp4|mkv|webm|mov|m4v|flv|ogv)(\?|$)/i.test(cleanPath) ||
        /\.(mp4|mkv|webm|mov|m4v|flv|ogv|m3u8|mpd)$/i.test(dispFilename);

      if (!isHls && !isDash && !isVideoStream && !(isMetaCdn && isAudioTrack)) return;
      if (!isHls && !isDash && !isMetaCdn && contentLength > 0 && contentLength < 128 * 1024) return;
      // Ignore small (<700KB) low-quality/init chunks on Facebook & Instagram so only high-MB video tracks surface
      if (!isHls && !isDash && isMetaCdn && !isAudioTrack && contentLength > 0 && contentLength < 700 * 1024) return;

      const cleanedUrl = cleanUrl(url);
      let key = mediaKey(cleanedUrl);
      const efgMeta = isMetaCdn ? parseFbcdnEfg(new URL(cleanedUrl)) : null;
      const vencodeTag = String(efgMeta?.vencode_tag || "").toLowerCase();
      const trackKind: "audio" | "video" | "hls" | "dash" =
        isAudioTrack ||
        vencodeTag.includes("audio") ||
        vencodeTag.includes("heaac") ||
        vencodeTag.includes("mp4a") ||
        /(?:cmaf_audio|dash_audio|\/cmaf_96\.mp4)/i.test(cleanPath)
          ? "audio"
          : isHls
          ? "hls"
          : isDash
          ? "dash"
          : "video";

      const qualityInfo =
        trackKind !== "audio" ? scoreVideoQuality(cleanedUrl, vencodeTag, contentLength) : { score: 0 };

      const format = isHls
        ? "HLS (m3u8)"
        : isDash
        ? "DASH (mpd)"
        : contentType.split("/")[1]?.toUpperCase() || "VIDEO";
      const title =
        dispFilename ||
        cleanPath.split("/").pop() ||
        `Stream (${format})`;

      withTabMediaLock(details.tabId, async (list) => {
        if (isMetaCdn && !tabUrlByTab.has(details.tabId)) {
          await new Promise<void>((resolve) => {
            chrome.tabs.get(details.tabId, (tab) => {
              if (!chrome.runtime.lastError && tab?.url) tabUrlByTab.set(details.tabId, tab.url);
              resolve();
            });
          });
        }
        const cachedTabUrl = tabUrlByTab.get(details.tabId) || "";
        const isFacebookTab = /facebook\.com|fb\.com/i.test(cachedTabUrl);
        if (isMetaCdn && !key.startsWith("fb:")) {
          if (/\/(reel|reels|p|videos|watch|share\/[rv])|permalink\.php|story\.php/i.test(cachedTabUrl)) {
            key = `meta-single:${details.tabId}`;
          } else if (isFacebookTab || key.startsWith("fb-path:")) {
            // Collapse Facebook/Meta feed renditions arriving within 60s playback window into one highest-MB row
            key = `fb-feed:${details.tabId}:${Math.floor(Date.now() / 60000)}`;
          }
        }
        const existing = list.find((m) => m.key === key);

        if (existing) {
          if (!existing.urls.includes(cleanedUrl)) existing.urls.push(cleanedUrl);
          const existingTrack = existing.tracks?.find((t: any) => t.url === cleanedUrl);
          if (existingTrack) {
            if (contentLength > (existingTrack.size || 0)) existingTrack.size = contentLength;
          } else {
            existing.tracks = existing.tracks || [];
            existing.tracks.push({ url: cleanedUrl, size: contentLength || undefined, kind: trackKind });
          }
          if (trackKind !== "audio" && qualityInfo.score > (existing.qualityScore || 0)) {
            existing.qualityScore = qualityInfo.score;
            existing.size = contentLength || existing.size;
            existing.url = cleanedUrl;
            existing.title = title;
            if (qualityInfo.label) existing.quality = qualityInfo.label;
          }
          if (!existing.thumbnail) scheduleFindThumb(details.tabId, key);
        } else {
          if (trackKind === "audio") return; // Wait for video track to create the visible group
          const entry = {
            key,
            url: cleanedUrl,
            urls: [cleanedUrl],
            tracks: [{ url: cleanedUrl, size: contentLength > 0 ? contentLength : undefined, kind: trackKind }],
            title,
            quality: qualityInfo.label,
            qualityScore: qualityInfo.score,
            type: "video",
            format,
            size: contentLength > 0 ? contentLength : undefined,
            source: "webRequest",
          };
          list.unshift(entry);
          scheduleFindThumb(details.tabId, key);
        }
      }).then(() => {
        chrome.tabs.get(details.tabId, (tab) => {
          if (chrome.runtime.lastError || !tab) return;
          if (tab.url) tabUrlByTab.set(details.tabId, tab.url);
          const tabTitle = tab.title?.trim();
          const currentList = detectedMediaByTab.get(details.tabId);
          if (!currentList) return;
          const target = currentList.find((m) => m.key === key);
          if (target && tabTitle) {
            target.tabTitle = tabTitle;
            persistTabMedia(details.tabId);
          }
        });
      });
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

  // If EDM is asleep or disconnected (and not bridged via NMH), wake desktop first
  const wsReady = Boolean(socket && socket.readyState === WebSocket.OPEN && socketAuthenticated);
  const bridgeReady = nmhBridgeActive && detectCurrentBrowser() === "firefox";
  if (!wsReady && !bridgeReady) {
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
