// Safe dynamic check for Tauri v2 runtime
export const isTauri = (): boolean => {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
};

export interface BackendProbeResult {
  url: string;
  final_url: string;
  filename: string | null;
  content_type: string | null;
  size_total: number | null;
  resumable: boolean;
  etag: string | null;
  last_modified: string | null;
}

export interface BackendTelemetry {
  download_id: string;
  total_bytes: number | null;
  downloaded_bytes: number;
  progress_pct: number;
  instant_throughput_bps: number;
  rolling_throughput_bps: number;
  upload_throughput_bps?: number;
  uploaded_bytes?: number;
  active_connections: number;
  target_connections?: number;
  live_workers?: number;
  max_allowed_connections: number;
  mode: "auto" | "optimizing" | "stable" | "limited" | "fallback_single_stream";
  phase?: string | null;
  bottleneck?: string;
  mirror_lanes?: Record<string, number>;
  server_cap?: number | null;
  server_cap_ttl_secs?: number | null;
  global_share?: number;
  slope?: number;
  fair_share_bps?: number;
  median_conn_bps?: number;
  warm_lanes?: number;
  guard_fired?: string | null;
  decision_log?: string[];
  eta_seconds: number | null;
  decision_reason: string;
  workers: Array<{
    idx: number;
    start: number;
    end: number;
    pos: number;
    bytes_downloaded: number;
    speed_bps: number;
    status: string;
    retry_count: number;
  }>;
  completed_ranges?: [number, number][];
}

export interface TorrentFileEntry {
  index: number;
  path: string;
  size_bytes: number;
}

export interface TorrentInspectionResult {
  name: string;
  total_bytes: number;
  files: TorrentFileEntry[];
}


export interface BackendDownloadItem {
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
  eta_seconds?: number | null;
  created_at: string;
  completed_at: string | null;
  error_msg: string | null;
  elapsed_seconds?: number | null;
  peak_speed_bps?: number | null;
  speed_history?: number[] | null;
  upload_history?: number[] | null;
  uploaded_bytes?: number | null;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_name: string;
  release_notes: string;
  published_at: string;
  download_url: string | null;
  asset_name: string | null;
  asset_size: number;
  html_url: string;
}

export interface OtaProgress {
  downloaded_bytes: number;
  total_bytes: number;
  percent: number;
  status: "downloading" | "ready" | string;
}


export interface DiskFreeSpace {
  drive: string;
  total_bytes: number;
  free_bytes: number;
  pct_free: number;
}


export interface SystemUserDirs {
  downloads: string;
  documents: string;
  music: string;
  pictures: string;
  videos: string;
  temp: string;
}


export interface ExistingInstallationInfo {
  is_installed: boolean;
  install_dir: string | null;
  version: string | null;
  publisher: string | null;
}


export interface NativeRepairReport {
  success: boolean;
  repaired_browser: boolean;
  repaired_shortcuts: boolean;
  verified_binaries: boolean;
  details: string[];
}


