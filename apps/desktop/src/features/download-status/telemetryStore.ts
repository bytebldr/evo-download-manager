export interface PersistedTelemetrySnapshot {
  speedHistory: number[];
  uploadHistory: number[];
  peakSpeedBps: number;
  elapsedSeconds: number;
  uploadedBytes: number;
  updatedAt: number;
}

const TELEMETRY_CACHE_KEY = "edm_telemetry_snapshots_v1";
const CACHE_FLUSH_DEBOUNCE_MS = 3000;

// In-memory cache avoids localStorage.getItem + JSON.parse on every 1.5s sync tick.
let memoryCache: Record<string, PersistedTelemetrySnapshot> | null = null;
let flushTimer: number | null = null;

function ensureCacheLoaded(): Record<string, PersistedTelemetrySnapshot> {
  if (memoryCache !== null) return memoryCache;
  try {
    const raw = localStorage.getItem(TELEMETRY_CACHE_KEY);
    memoryCache = raw ? JSON.parse(raw) : {};
  } catch {
    memoryCache = {};
  }
  return memoryCache!;
}

function flushCacheToStorage() {
  if (flushTimer !== null) {
    window.clearTimeout(flushTimer);
    flushTimer = null;
  }
  if (memoryCache === null) return;
  try {
    localStorage.setItem(TELEMETRY_CACHE_KEY, JSON.stringify(memoryCache));
  } catch {
    // Ignore storage quota errors
  }
}

export function loadTelemetryCacheMap(): Record<string, PersistedTelemetrySnapshot> {
  return ensureCacheLoaded();
}

export function getPersistedTelemetryEntry(id: string): PersistedTelemetrySnapshot | undefined {
  return ensureCacheLoaded()[id];
}

export function removePersistedTelemetryEntry(id: string) {
  const map = ensureCacheLoaded();
  if (!(id in map)) return;
  delete map[id];
  if (typeof window !== "undefined" && flushTimer === null) {
    flushTimer = window.setTimeout(flushCacheToStorage, CACHE_FLUSH_DEBOUNCE_MS);
  }
}

export function savePersistedTelemetryEntry(
  id: string,
  entry: Omit<PersistedTelemetrySnapshot, "updatedAt">,
  flushNow = false
) {
  const map = ensureCacheLoaded();
  map[id] = { ...entry, updatedAt: Date.now() };
  const keys = Object.keys(map);
  if (keys.length > 100) {
    keys
      .sort((a, b) => (map[a].updatedAt || 0) - (map[b].updatedAt || 0))
      .slice(0, keys.length - 100)
      .forEach((k) => delete map[k]);
  }
  if (flushNow || typeof window === "undefined") {
    flushCacheToStorage();
  } else if (flushTimer === null) {
    flushTimer = window.setTimeout(flushCacheToStorage, CACHE_FLUSH_DEBOUNCE_MS);
  }
}

export interface ResolveTelemetryInput {
  isDownloading: boolean;
  isCompleted: boolean;
  currentSpeedBps: number;
  existing?: {
    speedHistory?: number[];
    uploadHistory?: number[];
    peakSpeedBps?: number;
    elapsedSeconds?: number;
    uploadedBytes?: number;
  };
  cached?: PersistedTelemetrySnapshot;
  backend?: {
    speed_history?: number[] | null;
    upload_history?: number[] | null;
    peak_speed_bps?: number | null;
    elapsed_seconds?: number | null;
    uploaded_bytes?: number | null;
    created_at?: string | null;
    completed_at?: string | null;
  };
}

export interface ResolvedTelemetry {
  speedHistory: number[];
  uploadHistory: number[];
  peakSpeedBps: number;
  elapsedSeconds: number;
  uploadedBytes: number;
}

/**
 * Merges live, SQLite-persisted, and localStorage telemetry while guaranteeing that
 * completed downloads freeze their final graph curve and elapsed time without drifting.
 */
export function resolveDownloadTelemetry(input: ResolveTelemetryInput): ResolvedTelemetry {
  const { isDownloading, isCompleted, currentSpeedBps, existing, cached, backend } = input;
  const backendHist = backend?.speed_history && backend.speed_history.length > 0 ? backend.speed_history : undefined;
  const existingHist = existing?.speedHistory;
  const cachedHist = cached?.speedHistory;

  const hasPositive = (arr?: number[]) => Boolean(arr && arr.some((v) => v > 0));
  const baseSpeedHist = hasPositive(existingHist)
    ? existingHist
    : hasPositive(backendHist)
    ? backendHist
    : hasPositive(cachedHist)
    ? cachedHist
    : existingHist ?? backendHist ?? cachedHist;

  const speedHistory = isDownloading
    ? baseSpeedHist
      ? [...baseSpeedHist.slice(-59), currentSpeedBps]
      : [currentSpeedBps]
    : baseSpeedHist && baseSpeedHist.length > 0
    ? baseSpeedHist
    : [0];

  const uploadHistory =
    existing?.uploadHistory && existing.uploadHistory.length > 0
      ? existing.uploadHistory
      : backend?.upload_history && backend.upload_history.length > 0
      ? backend.upload_history
      : cached?.uploadHistory ?? [];

  const peakSpeedBps = Math.max(
    existing?.peakSpeedBps ?? 0,
    backend?.peak_speed_bps ?? 0,
    cached?.peakSpeedBps ?? 0,
    isDownloading ? currentSpeedBps : 0
  );

  // Prefer the real SQLite-persisted elapsed_seconds first for completed items so timers never drift.
  const backendElapsed = typeof backend?.elapsed_seconds === "number" && backend.elapsed_seconds > 0
    ? backend.elapsed_seconds
    : 0;
  const createdMs = backend?.created_at ? new Date(backend.created_at).getTime() : 0;
  const completedMs = backend?.completed_at ? new Date(backend.completed_at).getTime() : 0;
  const dbSpanElapsed =
    isCompleted && createdMs > 0 && completedMs >= createdMs
      ? Math.round((completedMs - createdMs) / 1000)
      : 0;

  const elapsedSeconds = isCompleted
    ? (backendElapsed || existing?.elapsedSeconds || cached?.elapsedSeconds || dbSpanElapsed)
    : Math.max(existing?.elapsedSeconds ?? 0, cached?.elapsedSeconds ?? 0, backendElapsed);

  const uploadedBytes = Math.max(
    backend?.uploaded_bytes ?? 0,
    existing?.uploadedBytes ?? 0,
    cached?.uploadedBytes ?? 0
  );

  return {
    speedHistory,
    uploadHistory,
    peakSpeedBps,
    elapsedSeconds,
    uploadedBytes,
  };
}

export const generateSpeedSvgPath = (history: number[] = [], peakBps: number = 0) => {
  const VIEW_WIDTH = 100;
  const TOP_PAD = 4;
  const BOTTOM_PAD = 38;
  const USABLE_H = BOTTOM_PAD - TOP_PAD;

  if (!history || history.length === 0) {
    return {
      linePath: `M 0,${BOTTOM_PAD} L ${VIEW_WIDTH},${BOTTOM_PAD}`,
      areaPath: `M 0,${BOTTOM_PAD} L ${VIEW_WIDTH},${BOTTOM_PAD} L ${VIEW_WIDTH},${BOTTOM_PAD} L 0,${BOTTOM_PAD} Z`,
    };
  }

  const data = history.length > 60 ? history.slice(-60) : [...history];
  const maxVal = Math.max(peakBps, ...data, 1024);
  const n = data.length;

  if (n === 1) {
    const ratio = Math.max(0, Math.min(1, data[0] / maxVal));
    const y = BOTTOM_PAD - ratio * USABLE_H;
    return {
      linePath: `M 0,${y.toFixed(2)} L ${VIEW_WIDTH},${y.toFixed(2)}`,
      areaPath: `M 0,${y.toFixed(2)} L ${VIEW_WIDTH},${y.toFixed(2)} L ${VIEW_WIDTH},${BOTTOM_PAD} L 0,${BOTTOM_PAD} Z`,
    };
  }

  const points = data.map((val, idx) => {
    const x = (idx / (n - 1)) * VIEW_WIDTH;
    const ratio = Math.max(0, Math.min(1, val / maxVal));
    const y = BOTTOM_PAD - ratio * USABLE_H;
    return { x, y };
  });

  let linePath = `M ${points[0].x.toFixed(2)},${points[0].y.toFixed(2)}`;
  for (let i = 0; i < n - 1; i++) {
    const p0 = points[Math.max(0, i - 1)];
    const p1 = points[i];
    const p2 = points[i + 1];
    const p3 = points[Math.min(n - 1, i + 2)];

    const cp1x = p1.x + (p2.x - p0.x) / 6;
    const cp1y = Math.max(TOP_PAD, Math.min(BOTTOM_PAD, p1.y + (p2.y - p0.y) / 6));
    const cp2x = p2.x - (p3.x - p1.x) / 6;
    const cp2y = Math.max(TOP_PAD, Math.min(BOTTOM_PAD, p2.y - (p3.y - p1.y) / 6));

    linePath += ` C ${cp1x.toFixed(2)},${cp1y.toFixed(2)} ${cp2x.toFixed(2)},${cp2y.toFixed(2)} ${p2.x.toFixed(2)},${p2.y.toFixed(2)}`;
  }

  // Close area at the 0 B/s baseline (BOTTOM_PAD) so no fill ever bleeds below zero.
  const areaPath = `${linePath} L ${VIEW_WIDTH},${BOTTOM_PAD} L 0,${BOTTOM_PAD} Z`;
  return { linePath, areaPath };
};
