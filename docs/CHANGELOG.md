# Changelog

All notable changes to **Evo Download Manager (EDM)** are documented in this file.

## [v0.2.7] - 2027-01-01

### Added
- **`mimalloc` Global Allocator (`apps/desktop/src-tauri`)**: Enabled `mimalloc v0.1.52` (`#[global_allocator]`) for lower multi-threaded heap contention and faster RSS reclamation on Windows x64.
- **SQLite Memory Tuning & Eager Shrink**: Added `PRAGMA cache_size = -2048` (~2 MiB cap), `temp_store = MEMORY`, `mmap_size = 0`, `wal_autocheckpoint = 1000`, and `Store::shrink_memory()` invoked during `Store::checkpoint()`, minimize, and close-to-tray.
- **Post-Resume Concurrency Sync**: Added `AdaptiveController::sync_resumed_connections()` and capped directly spawned resumed workers to `effective_max_connections()` (queueing extra fragmented ranges) so multi-connection downloads no longer collapse to 1 stream after pause/resume.

### Changed
- **Lower Peak Buffer Memory**: Halved per-worker `WRITE_STAGING_THRESHOLD` from `256 KiB` to `128 KiB` with lazy `BytesMut::new()` allocation, scaled `PipelinedWriterHandle` byte budget to `total_size.clamp(512 KiB, 16 MiB)`, and bounded `archived_workers` to 32 entries.
- **Speed Chart & Worker Table Polish**: Clipped `SpeedChart` SVG at the `0 B/s` baseline (removing the bottom glow), matched distinct **Download** (`#10B981` emerald) and **Upload** (`#818CF8` indigo) colors (no area fill for idle `0 B/s` upload), returned only live workers in `get_telemetry_snapshot()`, and numbered rows cleanly `Worker #1..N`.
- **README Comparison**: Focused the comparison table on tech stack, speed/connections, and typical Windows RAM ranges across EDM, IDM, FDM, AB Download Manager, JDownloader 2, and standard browsers.

### Fixed
- **Window Dragging**: Removed duplicate React `onMouseDown`/`onDoubleClick` handlers racing with `data-tauri-drag-region`, added `pointer-events-none` on brand children (`pointer-events-auto` on Back button), and statically imported `invoke` in `windowAndUpdates.ts`.
- **Pause/Resume Race**: Guarded `handle_download_completion` against superseded task handles and `Queued` state so a late-exiting pause never reverts a newly resumed download back to `Paused`.
- **Peak Speed Spikes**: Switched `ActiveTelemetryRecorder` from `.max(instant_throughput_bps / 8)` to sustained throughput and ignored the first 2s initial burst flush.
- **Settings & Capability Wiring**: Added missing `autostart:allow-enable`, `autostart:allow-disable`, and `autostart:allow-is-enabled` permissions to `capabilities/default.json`; wired `segmentedDownloads: "aggressive"` to `AccelerationProfile::Aggressive`; propagated `minFileSizeForSegmentationMb` to `adaptive.tuning.min_chunk_bytes`; clamped `connectionTimeoutSeconds` to `5..=300`; bracketed bare IPv6 manual proxy hosts (`[::1]`); deduplicated proxy URL validation; and added `min={1} max={65535}` clamping on the UI proxy port input.
- **Secret Scan False Positive**: Replaced dummy sequential hex magnet fixtures in `apps/cli` and `core/bridge` unit tests with `"0".repeat(40)`.

## [v0.2.6] - 2027-01-01

### Added
- **Windows Sleep/Wake Power Handling**: Added `PowerRegisterSuspendResumeNotification` (S3 & Modern Standby) in `lifecycle/platform/windows.rs` to pause active downloads with a distinct sleep marker, checkpoint SQLite, and auto-resume after wake delay.
- **Per-Task `extra_headers`, `torrentPower`, & `queueId` Wiring**: Added `AdaptiveDownloadTask.extra_headers` with CRLF/framing validation and sticky `crossed_origin` stripping across redirects and third-party mirrors; wired optional `torrentPower` and `queueId` through `StartDownloadRequest` and desktop modals.
- **Shared Lightweight `edm-ipc` Helpers & Persistent CLI**: Added `sanitize_filename`, `is_private_or_loopback_host`, `category_for_extension`, and `is_safe_to_open_directly` in `core/protocol/src/common.rs`; added `Store::get_download` and `Store::requeue_download`; upgraded `apps/cli` with `-f`/`--filename`, persistent `cli-store.db`, `--no-adaptive`, `PackExecutor::execute` routing, request/proxy/rate-limit flags, and `SafeDnsResolver` on `probe`.
- **Diagnostic Bundle IPC & Supply-Chain Policy**: Registered `export_diagnostic_bundle` in Tauri IPC and wired it to Settings (with Windows peak RSS via `K32GetProcessMemoryInfo`); added `deny.toml`, `-NoInstall` flag on `scripts/build-release.ps1`, and `docs/SIGNING_AND_STORE_CHECKLIST.md`.

### Changed
- **Slimmer Native Messaging Host & Desktop Bundle**: Severed `edm-core` from `core/bridge/Cargo.toml` (removing `librqbit` from `edm-nmh.exe`), removed `recharts` (replaced `SpeedChart.tsx` with zero-dependency inline SVG, dropping ~360 kB raw / ~106 kB gzip from the desktop bundle), removed duplicate `WebView2Loader.dll` embeds and `powershell.exe` tray promotion, and deduplicated Win32 `FSCTL_SET_SPARSE` and `CreateToolhelp32Snapshot` helpers.
- **Honest Capability Reporting & Docs**: Removed vaporware `eD2k/Kad` pack entry, fake BitTorrent `PEX`/`sequential`/`Peer #N` rows, dead `aria2 JSON-RPC 2.0` UI controls, and untrusted GitHub proxy mirrors (`ghproxy.net`, `kgithub.com`, `gitclone.com`); wired `PacksSettingsTab.tsx` to live `get_feature_packs` IPC; aligned `README.md`, `THIRD_PARTY_NOTICES.md`, `docs/SECURITY.md`, and `site/` with shipped behavior.
- **Optimization & Memory Churn Reduction**: Aligned `useTelemetryPolling` graph sampling to 1 sample/sec (matching SQLite `ActiveTelemetryRecorder`), added in-memory caching + 3s debounced writes in `telemetryStore.ts` (with delete cleanup), pruned inactive `telemetrySmoothingRef` entries, replaced O(N²) update lookup with `Map`, raised idle missing-file reconciler poll from 5s to 30s, removed the redundant 30s queue ticker, and stopped the idle `requestAnimationFrame` loop in `site/nav-progress.js`.

### Fixed
- **Security & Data Safety**: Fixed Hugging Face OOMs (`resp.text()` HTTP-206/1025 B cap & streaming `MultiHasher`), `aria2` cross-origin mirror cookie leaks / unsanitized `"out"` / argv secret, `yt-dlp` `refresh_url()` / CLI cookie leak / `stderr` path containment, `SHA-512` pre-rename check, `:Zone.Identifier` CRLF stripping, `store.db` `PRAGMA user_version = 1` + `.pre-v1.bak` backup (no silent in-memory fallback), FAT32 `4 GiB - 1` preflight + `ERROR_FILE_TOO_LARGE` mapping, `SafeDnsResolver` pinning across probe/refresh/recorder/updater clients, exact `host:port` & strict CORS checks, updater monotonicity / `MAX_INSTALLER_BYTES` / `pending_update_version` / `VerifiedInstaller` launch lock / no `runas` on unsigned installers, `b_force_apps_closed = 0`, `maintenance.rs` exact candidate paths & no silent permanent unlink, `window.rs` 4.5s drain, and GNU/bsdtar `tar -tvf` parsing.
- **Download Status, Queues, FTP/Media & Extension**: Fixed `SpeedChart` timer/X-axis mismatch, paused/queued/failed `"Time left"` showing `"Finished"`, hidden-tab elapsed drift, worker row off-by-one (`Worker #2`), dual-stream audio drop in `AddDownloadModal`, `theme === "system"`, unified SQLite queues + `post_action` + category policies, fail-closed manual proxy, FTP `REST` resume, DASH `<ContentProtection>` DRM check & `seen_urls` cap, Metalink `<pieces>` separation, `edm-nmh` `RetryDownload` → `Queued`, `runtimeMessages.ts` content-script cookie scoping, `mediaView.ts` `redirect: "error"` + 512 KiB cap, widened MIME filters, Firefox cold-wake wait, MV3 `chrome.storage.session`, click-only Alt/Shift bypass, and `yt-main.ts` `postMessage` hygiene.

## [v0.2.5] - 2026-12-27

### Added
- **DNS-Pinned SSRF Protection & `yt-dlp` SHA-256 Pinning**: Added `SafeDnsResolver` to validate and pin resolved IPs at connect time across HTTP, redirects, and webhooks, and pinned `yt-dlp.exe` bootstrap (`2026.12.12`) with HTTPS-only redirects, 50 MiB limit, and SHA-256 verification.
- **Adaptive Engine & Controls**: Added proportional slow-start scaling (`>= 80%` efficiency guard), `Notify`-based zero-polling cancellation, dynamic split sizing, enforced `security.blockInsecureHttp`, silent Windows toast support (`playSound`), `<AnimatePresence>` settings tab transitions, and a reveal toggle for the masked WebSocket token.
- **Security, Wiring & Fault Test Suites**: Added `security_ssrf_pinning.rs`, `perf_and_fault_matrix.rs`, `pack_fault_matrix.rs`, `settings_wiring_tests.rs` (including SQLite WAL stress), and extension `security`/`faults` tests.

### Changed
- **Full Subsystem Wiring & Hygiene**: Wired domain proxy rules, per-task request overrides (SSRF-checked), completion/failure webhooks, and scheduler queue ticks; cleared unused/dead-code warnings across `edm-core`, `edm-desktop-app`, `edm-nmh`, and `edm-store`; kept `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` **blocking** in `.github/workflows/application.yml` (only `npm audit` in `.github/workflows/extension.yml` uses `continue-on-error: true`).
- **Modularization & Settings Cleanup**: Split monolithic Rust/TS modules into focused submodules, renamed `i18n/` → `languages/`, `ipc/` → `backend/`, and `ws/` → `websocket/`, reorganized Security/Downloads settings, removed unwired toggles, and pruned obsolete docs.

### Fixed
- **Security Hardening**: Tightened extension sender/URL/batch guards, blocked HTTPS→HTTP downgrades and `A → B → A` header re-attachment, bounded HTTP 206 overlap reads, fixed Zip-Slip `tar -tvf` parsing, added 5s WS HTTP read timeout, constant-time daemon auth, redacted `:Zone.Identifier` URLs, rejected CRLF/NUL headers, and stripped trailing dots in host checks.
- **Engine & Protocol Pack Hardening**: Rejected weak (`W/`) ETags for resume/206 stitching, drained FFmpeg `stderr` concurrently, added FTP filename sanitization & `.edmbak` swap, applied Mark-of-the-Web across packs, released M3U8 `key_cache` before `.await`, used per-task aria2 sessions, bounded `.torrent` fetches to 10 MiB, and contained `yt-dlp` output paths inside `save_dir`.
- **Correctness, Races & Packaging**: Fixed parallel queue `folderMode` collisions, monotonic `next_idx` worker IDs, `Failed` flush/cancel preservation, `proxyMode: "direct"`, double-bundled `edm-firefox.xpi`, `useTelemetryPolling` persistence, mojibake across desktop/extension, `AboutSettingsTab` Retry routing, `min_chunk_size` consistency, `speedLimit` startup hydration, `enable_pex`/LSD mapping, `librqbit` `[Sequential]` prefix, deep-merged settings imports, system theme resolution, and keyboard shortcuts.

## [v0.2.3] - 2026-12-25

### Added
- **Optional Post-Download Security Scan (`security_scan.rs`)**: Added a zero-idle-overhead post-download security scan dropdown (`Mark of the Web only` default, `Auto-detect` respecting 3rd-party AVs via Windows Security Center, `Windows Defender` via `MpCmdRun.exe -Scan -ScanType 3`, or `Off`). Runs strictly on completion, fails closed to `Not scanned` (never `Safe`/`Clean`), and surfaces scan status badges across the app, WebSocket, and Firefox NMH bridge.
- **Opt-In Archive Auto-Extraction (`os/archive.rs`)**: Added **Auto-extract downloaded archives** (off by default) and optional **Move archive to Recycle Bin after successful extraction** under **Settings → Downloads**, using system `tar.exe` with pre-flight Zip-Slip / path-traversal checks (`.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, `.txz`, `.tar.bz2`, `.tbz2`, `.7z`).
- **FTPS & SFTP Transfer Wiring**: Wired the existing injection-safe `sftp_ftps` client (`curl.exe --ssl-reqd` / `sftp.exe` with `CREATE_NO_WINDOW`) into `PackExecutor::execute_ftp()` and allowed `sftp://` in `validate_url_security()`.
- **BitTorrent DHT & PEX / LSD Controls**: Added `Enable DHT` and `Enable PEX / LSD` toggles directly in `TorrentPowerOptions`.
- **Persistent Download Status Telemetry**: Persisted real `completed_at` timestamps and bounded 60-sample speed/upload history snapshots (`elapsed_seconds`, `peak_speed_bps`, `speed_history`, `upload_history`, `uploaded_bytes`) in SQLite so the speed graph and elapsed timer survive app restarts and background completions.
- **Automatic Missing-File Reconciliation**: Added a startup/wake and periodic 5s check that removes completed entries only when the OS explicitly reports `ErrorKind::NotFound` inside an accessible folder—skipping disconnected drives, active/paused tasks, `scanning`, and `quarantined` entries.
- **Isolated `features/download-status/` Module**: Extracted `DownloadStatusModal.tsx`, `SpeedChart.tsx`, and `telemetryStore.ts` out of `App.tsx` and legacy `components/` so unrelated updates cannot regress the Download Status view.

### Changed
- **Feature Pack Upgrades**: Upgraded `librqbit` from `9.0.1` to `9.1.0` and aligned reported pack version strings for FFmpeg (`9.1.0`), yt-dlp (`2026.11.23`), and eD2k error messaging (`v0.2.3`).
- **Bulk Telemetry Lookup**: Added `Store::list_all_downloads_meta()` to eliminate N+1 SQLite queries in `ListDownloads` and loaded the frontend telemetry cache once per sync instead of per row.

### Fixed
- **Cross-Browser Extension Sync (Firefox & Brave)**: Added `chrome.alarms` keepalive permission & wake listener so suspended MV3 workers reconnect automatically, triggered fresh `subscribe` snapshot requests on popup open, sent recovery snapshots on broadcast lag (`RecvError::Lagged`), called `bump_rev()` in `WsManager::sync_from_store()`, synced `ws_manager` on pause/resume/cancel/retry across Tauri and bridge handlers, and forwarded `delete_preference` and `scan_status` to the popup.
- **Download Numbering Consistency**: Unified `isDone` logic between `updateAllCounters()` and `renderTasksTab()` and deduplicated task lists by `id` in both `background.ts` and `popup.ts`.
- **Download Status Graph & Timer Bugs**: Replaced fabricated `completed_at: Some(Utc::now())` timestamps in `extension_bridge.rs` and `core/bridge/src/handlers.rs` with real stored timestamps, fixed `SpeedChart` peak inflation from synthetic padding, zeroed stale upload speed when not downloading, fixed fallback worker `#2` off-by-one indexing, and clamped sub-second completed elapsed time to `>= 1s`.
- **CI, Docs & Dependency Hygiene**: Fixed `README.md` CI badge (`engine-ci.yml` → `application.yml`), updated `tests/v0_15_verification_suite.test.mjs` paths for `features/download-status/`, and resolved `apps/desktop` `npm audit` advisories (`0 vulnerabilities`).

## [v0.2.2] - 2026-12-23

### Added
- **Direct Firefox Add-ons Setup**: Pointed the Setup Wizard and desktop app directly to [Mozilla Add-ons (`addons.mozilla.org/en-GB/firefox/addon/edm/`)](https://addons.mozilla.org/en-GB/firefox/addon/edm/) so clicking Firefox opens the official listing immediately even without a local `.xpi`. Chromium store URLs remain blank (`None`) while under review, cleanly falling back to the unpacked install flow.
- **Consolidated GitHub Workflows**: Reduced CI/release workflows to `application.yml` (`Application (UI & Core Engine)`), `extension.yml` (`Extension`), and `pages.yml` (`Deploy GitHub Pages`), excluding `*.md`, `README*`, and `docs/**` from triggering CI builds.

### Fixed
- **Telemetry & Completion Accuracy**: Fixed 0-byte downloads missing `phase: Some("Completed")` in `AdaptiveTelemetry`, tightened WebSocket completion broadcasts so downloads never report `completed` or `100%` before finalization, capped incomplete UI progress bars at `99%`, and prevented cancelled tasks from being overwritten as `paused`.
- **Pause / Resume & Queued Status Sync**: Fixed downloads showing as `queued` while actively downloading after resume across the main app, Tray Flyout, and extension bridge; cleared stale speed/ETA/connection counts on pause/stop; and fixed `toggleDownloadState()` side effects.
- **Firefox Extension Parity & Bridge**: Cleared stale `Last WS Error` messages when Firefox uses the connected NMH bridge, removed the `(NMH)` suffix from the popup status pill, stopped background WS reconnect spam while NMH is active, preempted Firefox downloads via `webRequestBlocking`, restored badge count parity, and switched the OFF badge to a clean top-right red dot.
- **Engine, Database & OS Reliability**: Added per-statement SQLite migrations and `i64::MAX` segment bounds clamping, graceful quit flush window with `store.checkpoint()`, `Verifying` crash recovery, `.edmbak` backup-swap on file rename, flush-before-checkpoint in `adaptive/engine.rs`, Windows drive-removal/write-protect I/O error detection, and HLS temp directory cleanup on remux failure.
- **Security Hardening**: Tightened extension SSRF/sender/filename/URL guards and `decodeURIComponent` handling, enforced NMH-only token retrieval for Firefox (blocking wildcard `moz-extension://` `GET /token`), redacted query strings in logs and `:Zone.Identifier` `HostUrl`, expanded SSRF checks for webhooks/redirects, removed `.svg` direct-open, failed closed on missing update `SHA256SUMS.txt`, and removed unverified fallback copies on `hashes.json` mismatch.
- **CI & Verification Suite Alignment**: Updated `v0_14`/`v0_15` version parity tests and `progress.test.mjs`, and configured `npm audit` in `.github/workflows/extension.yml` with `continue-on-error: true` (`application.yml` keeps `npm audit --omit=dev --audit-level=high` blocking).

## [v0.2.1] - 2026-12-17

### Added
- **Per-Connection Debug Telemetry**: Added `http_version`, `last_status_code`, `longest_chunk_gap_ms`, `disk_write_wait_ms`, and raw `bytes_last_250ms` logging to `WorkerTelemetry` and `WorkScheduler` (`edm_core::adaptive::conn_telemetry`).
- **Even Mode (Opt-In Fairness Limiter)**: Added `even_mode` to `AdaptiveConfig` (default `false`) using a 100 ms-burst `TokenBucketLimiter` per worker capped at `1.25 ×` fair share once the controller settles in `Hold`, while keeping global speed limits refilled smoothly on top.
- **Queue & Engine Acceptance Tests**: Added end-to-end queue tests (max concurrent = 1 with cookies, expired-link refresh recovery, and app restart persistence) plus stalled-connection replacement and Even-mode benchmark tests.

### Changed
- **Transport & Writer**: Reduced the `PipelinedWriterHandle` bounded channel budget to `16 MiB`, required `Content-Range` on `206` responses, and rejected `200 OK` responses on ranged requests (`start > 0 || current_pos > 0`) to prevent overwrites.
- **Work-Stealing Scheduler**: Raised minimum split size to `1 MiB`, prioritized splitting the active segment with the most remaining bytes, immediately returned failed workers' uncompleted ranges to the pending queue, and flushed disk writes before 2 s atomic segment checkpoints.
- **Stall Watchdog & Linear Controller**: Lowered isolated stall timeout to `3 s` when other connections are actively receiving (preserving `>= 10 s` on network-wide slowdowns), tuned slow-lane replacement to `< 25%` of median speed for `5 s` with `10 s` per-segment cooldowns, and updated `AdaptiveController` to require beating `best_goodput_bps` by `3%` within `4` steps (`30 s` reprobe interval, `2` confirmation windows).
- **Smoothed Per-Connection UI Speed**: Smoothed `WorkerTelemetry` speed over a ~2 s EWMA window while keeping raw 250 ms samples in debug logs and surfacing reconnecting workers as stalled/reconnecting.

### Fixed
- **Queued Downloads Losing Cookies & Metadata**: Fixed `save_encrypted_cookies` running before `insert_download` (which updated 0 rows and caused queued cookie-authenticated downloads to fail with HTTP 401), persisted `selected_files` in SQLite across restarts, fixed filename conflict checks for 0-byte queued tasks, added probe retry backoff on transient errors, included HTTP `404` in `LinkExpired`, and verified `ETag`/`Last-Modified` on link refresh.
- **Elapsed Timer & Speed Graph Ticking After Completion**: Froze `smooth.elapsedSeconds` and `SpeedChartInteractive` as soon as a download completes (`phase === "Completed"`, `eta === "Finished"`, or `100%` progress).

## [v0.2.0] - 2026-12-17

### Added
- **Duplicate Download UI**: Added an in-app duplicate detection modal in the Desktop app (`Skip` / `Download Again`) when adding a URL or file that already exists in history/queue.
- **Automatic Partial Disk Cleanup**: Deleting an incomplete download from the Desktop UI, Tray Flyout, or Browser Extension automatically removes unfinished `.part` / partial target files on disk while preserving completed files.
- **Universal Media Frame & Stream Extraction**: Added cross-site video detection (including iframes via `all_frames: true`), first-frame canvas/poster thumbnail extraction, and `chrome.storage.session` persistence for Media tab streams.

### Changed
- **Smart YouTube Quality Menu**: Replaced static dropdown positioning with `openSmartMenu` (`popover="manual"` Top-Layer API) to open upward or downward dynamically based on available viewport space, constrain height, and reposition on scroll/resize.
- **Adaptive Core Engine & Scheduler**: Improved multi-connection balance and throughput stability with `pop_pending_chunk`, 4 KiB trickle-stall detection, ETA-ranked work stealing, `Hold` outlier replacement, `PosRollbackGuard`, settled `window_bps` speed calculation, and DB-backed elapsed time fallback (`completed_at - created_at`) for completed telemetry.
- **Extension UI & Theme Parity**: Synced desktop accent color and interface font into the extension popup, stabilized navigation layout, added inline `+ Add` and `ON`/`OFF` controls, and deduplicated X/Instagram/Facebook media groups to retain only the highest-bitrate stream.

### Fixed
- **Sleep-Mode Capture & Popups**: Fixed Add Download popup triggering when the desktop app wakes from sleep mode and improved anti-bot site pass-through (e.g. direct-stream fallback).
- **Security & Robustness**: Hardened SSRF IPv6/redirect checks, FTP directory creation and timeouts, WebSocket message validation, `link_expired` / `needs_attention` state mapping, speed limit persistence, and `find_duplicate` zero-byte edge cases.

## [v0.1.7] - 2026-12-06

### ⚡ Linear 1→64 Adaptive Engine, Multi-Mirror Lanes, Status Persistence & Extension Parity
- **Linear `1 → 64` Knee-Based Adaptive Engine (`core/engine/src/adaptive/`)**:
  - Replaced multi-jump probing, cold-socket efficiency false-positives, and 120s saturation locks with a deterministic `+1` linear ramp (`1 → 2 → 3 → … → 64`), warmup gating (`warmup_secs = 1.0s`, `max_warmup_wait_secs = 4.0s`), 4-step least-squares throughput slope, and `0.95 * peak_T` knee settling + `Hold`/`Reprobe` (`25s`).
  - Added evidence-only `server_cap` with `300s` TTL (HTTP `429` or `>= 2` immediate connect resets) in `AdaptiveController` and `HostCircuitState`, advisory-only RTT guard, and `PipelinedWriterTx::is_backpressured()` (`LocalDiskLimited` detection).
  - Added `PendingRangeQueue` in `WorkScheduler` with 64 KiB-aligned rate-proportional chunks (`256 KiB..16 MiB`), `close_slowest_worker_and_requeue` for knee step-down and slow-lane outlier replacement, and `host_gate` capacity checks on `try_hedge_tail`.
  - Wired `task.mirror_urls` as live simultaneous lanes with `Content-Length`/`repr_digest`/`206` validation, per-mirror caps & quarantine, and scoped `ServerIgnoredRange`/`RateLimited` handling.
  - Added `GlobalBudgetAllocator` with `Ramping`/`Holding`/`Limited` states and fair minimum floor, removed legacy `host_semaphores`, switched `ClientRegistry` from total-body `.timeout()` to `.read_timeout()`, and added `AdaptiveTuning`, `BottleneckClass`, `ControllerPhase`, and `decision_log` telemetry.
  - Added 11 deterministic simulator unit tests (`controller.rs`) and `core/engine/tests/adaptive_http_integration.rs`.
- **Desktop Status UI, Live Timer & Graph Persistence (`apps/desktop`)**:
  - Fixed `Elapsed` timer in `App.tsx` to use real wall-clock delta instead of fixed `0.25s` increments.
  - Persisted `speedHistory`, `uploadHistory`, `peakSpeedBps`, `elapsedSeconds`, and `uploadedBytes` in `localStorage` (`edm_telemetry_snapshots_v1`) so charts and elapsed time survive app close and PC restarts.
  - Added an independent Upload Y-axis (`yAxisId="ul"`) in `SpeedChartInteractive.tsx` so torrent upload curves stay visible alongside high-speed downloads, and refined the status card/legend and Downloads empty state (`App.tsx`).
- **Browser Extension UI Redesign & Core Parity (`extension/`)**:
  - Redesigned the extension popup shell (`popup.css`, `popup.ts`)—header, segmented tabs, toolbar, filters, modals, settings, and SVG empty states—to match the desktop app's flat-hairline dark UI while preserving the download list.
  - Added non-blocking `chrome.webRequest.onHeadersReceived` stream & header sniffing (`manifest*.json`, `background.ts`) for `.m3u8`, `.mpd`, and `video/*` streams with `Content-Length` / `Content-Disposition` extraction.
  - Added `"Download all links with EDM"` context menu and Batch Link Grabber modal (`popup.ts`) wired to `collect_page_links`.

## [v0.1.6] - 2026-12-05

### 🚀 Low-Memory UI/Tray Optimization, `EDM` Fixed Folder Routing, Torrent Folder Preservation & Core/Pack Upgrades
- **App & Tray Flyout Memory Optimization**:
  - Added WebView2 memory/process flags (`--disable-gpu`, `--renderer-process-limit=1`, `512 KiB` disk/media cache caps, `--js-flags=--max-old-space-size=48`, and disabled unused Chromium subsystems) in `apps/desktop/src-tauri/src/os/assets.rs`, plus delayed working-set trimming (`schedule_working_set_trim`) after opening `main` or `tray-flyout`.
  - Added `list_active_downloads` in `apps/desktop/src-tauri/src/commands/downloads.rs` so `TrayFlyout.tsx` polls only active/queued/paused transfers adaptively (1000 ms active / 2500 ms idle) and skips redundant React state updates.
  - Fixed `main.tsx` lifecycle wizard code-splitting so `TrayFlyout` and `AddDownloadPopup` no longer bundle the 50 kB lifecycle wizard chunk at startup.
- **Storage Strategy & Organized `EDM` Subfolder Tree**:
  - Swapped **Fixed Target Directory** to first place with the **Recommended** badge and set `"fixed"` as the default `folderMode` in `SettingsPage.tsx` and `settings.ts`.
  - In `"fixed"` mode, EDM now creates `<defaultDirectory>\EDM\{Programs, Video, Audio, Pictures, Documents, Archives}` (preventing duplicate `\EDM\EDM`) and routes every download into its matching category folder.
- **Extension-to-Folder Mapping Fixes (Archives vs. Programs)**:
  - Unified extension lists across `config.rs`, `constants.ts`, `settings.ts`, `AddDownloadModal.tsx`, `AddDownloadPopup.tsx`, and `core/bridge/src/handlers.rs`: moved `.bin` to `Programs`, expanded archive extensions (`bz2`, `xz`, `zst`, `lz4`, `dmg`, `img`, `vhd`, `vhdx`, `tgz`, `tbz2`, `txz`, `cab`, `cpio`, `z`, `lzma`, `pkg`, `deb`, `rpm`, `wim`), checked user-configured category rules before built-in fallbacks, and prevented `"fixed"` mode from falling through to `"auto"` folders.
- **Multi-File Torrents Without Zipping**:
  - Removed `maybe_zip_multifile_torrent` in `telemetry.rs` and largest-file collapsing in `bittorrent.rs` so multi-file torrent folders remain intact without zipping, with recursive directory sizing (`dir_size_recursive`).
- **Core Engine, Wrapper & Feature Pack Upgrades**:
  - Reduced `H2_POOL_SIZE` from `64` to `4` in `client_registry.rs` (keeping `h1_client`'s 64-connection pool intact) and enabled HTTP/2 keep-alive pings.
  - Added `Scout::race_endpoints_ranked` for TTFB-ordered mirror fallbacks in `HttpAdapter` and `HuggingFaceAdapter`, and added an explicit error if `ffmpeg` is missing during `DualParallelStream` muxing.
  - Added RTT-elevated suppression on double-step warmup jumps and `Baseline` peak tracking in `AdaptiveController`, plus host-circuit rate-limit sharing, idle slot stealing in `HoldStable`, and `PipelinedWriterTx::close_budget()` to prevent cancel-before-flush resume corruption in `engine.rs` / `pipeline_writer.rs`.
  - Upgraded `PackExecutor::execute_m3u8` and `execute_ftp` with header forwarding on playlists, `TokenBucketLimiter` enforcement, `512 KiB` buffered FTP writes (`128 KiB` read buffer), and 250 ms throttled bits/sec telemetry.

## [v0.1.5] - 2026-12-01

### 🛡️ Hardening, Observability, Daemon & Pack Reliability Release
- **YouTube Progress Bar Fix (`yt-dlp` & UI Telemetry)**: Fixed premature 100% completion on YouTube video downloads in `App.tsx` and `core/engine/src/packs/ytdlp.rs` so active `DownloadingVideo` / `DownloadingAudio` / `Merging` phases track real `yt-dlp` progress without jumping to 100% when estimated or missing sizes are encountered.
- **Core Engine Polish & Optimization**: Optimized `get_telemetry_snapshot` / `get_final_telemetry_snapshot` in `core/engine/src/adaptive/scheduler.rs` with `select_nth_unstable_by_key` and `checked_div`, and resolved `pipeline_writer.rs` clippy lints.
- **Independent App & Extension Versioning**: Decoupled desktop app (`v0.1.5`) and browser extension (`v0.1.5`) version parity checks in `scripts/verify-invariants.ps1` and `scripts/bump-version.mjs` (`--target app|extension|all`).
- **Path-Filtered CI & Modular Testing**: Split the monolithic CI into targeted workflows (`engine-ci.yml`, `perf-guard.yml`, `desktop-ui-ci.yml`, `extension-ci.yml`, `tauri-app-ci.yml`, `release-app.yml`, `release-extension.yml`) ignoring docs/README edits, and added modular unit tests for `ytdlp` and extension manifests.
- **Performance Regression Guard (CI)**: Added automated `perf_regression_guard` benchmark sweep (`N = 1..64`, unthrottled, server cap = 10, bandwidth limited, N = 64 peak memory) with `perf-report.md` artifact upload.
- **Reliability & Crash-Safe Resume**: Added preflight disk/path/permission checks, disk-type awareness (HDD vs SSD), network change pause/resume monitor, duplicate detection, and `refresh_url` support across Hugging Face, GitHub, and `yt-dlp` packs.
- **Observability & Diagnostic Bundle**: Adopted `tracing` with per-download IDs, secret-redacted ring buffer, and ZIP diagnostic bundle export.
- **Headless Daemon & Pack Routing**: Added token-authenticated loopback daemon (`daemon.rs`) with Origin guard and `PackCapabilities` routing model.
- **Security Hardening**: Added bidi/zero-width filename sanitizer, redirect SSRF/downgrade validation (`validate_redirect_target`), Windows DPAPI `SecretStore`, and `VerificationState`.
- **Metered / Cellular Mode & Pack Upgrades**: Added metered-network policy, data-usage cap tracking, connection clamping, GitHub asset selection + rate-limit helper, and Hugging Face repo filters/cache.
- **Distribution & Version Sync**: Added `DISTRIBUTION.md`, `aria2` GPL-2.0 third-party notice, and synchronized all 7 package/extension manifests to `0.1.5`.

## [v0.1.4] - 2026-11-28

### ⚡ 32-Parallel Engine Optimization, Crash-Safe I/O, Feature Pack Parity & Low-RAM Lifecycle
- **32-Parallel Multi-Socket Transport (`ClientRegistry` & `HostConcurrencyGate`)**: Added LRU-bounded `ClientRegistry` (`http1_only` 32-socket pool + 8-socket `h2_pool` with proxy/timeout propagation) and `HostConcurrencyGate` (RAII `HostPermit`, lost-wakeup-free `Notify`, dynamic ceiling raising, and shared `HostCircuitState`) in `core/engine/src/adaptive/`.
- **Fast-Start Controller & Bufferbloat Guard**: Updated `AdaptiveConfig::default()` and `download_manager/config.rs` (`initial_connections: 8`, `1200ms` cooldown, `CONNECTION_STEPS = [1, 4, 8, 16, 24, 32, 48, 64]`, H2 `16/32` caps), added window-mean throughput comparison + multiplicative warmup, non-blocking `spawn_delay` jitter, `TtfbMeasured` RTT bufferbloat guard, and `gate_contended` freeze.
- **Crash-Safe Write Barrier & Pre-Rename Verification**: Reduced per-task `PipelinedWriter` buffer to `32 MiB`, removed hot-loop `sync_data()`, added `cancel_and_close_budget()` + `fail_pending_flushes()` on all abort paths, `60s` disk-write stall watchdog, `Content-Encoding != identity` guard, RFC 9530 `Repr-Digest` SFV base64 parsing, `GET Range` fallback when `size_total.is_none()`, `LinkExpired` segment checkpointing, `403` WAF disambiguation, and `finish_verified()` pre-rename `MultiHasher` check with `.edmpart.corrupt` quarantine.
- **AdaptiveWrapper & 32-Way Feature Pack Upgrades**: Wired `expected_hash`/`mirror_urls` propagation, `DualParallelStream` `24+8` muxing via `FfmpegSupervisor`, streaming `MultiHasher` in GitHub/HuggingFace adapters (eliminating multi-GB RAM reads), `32`-way parallel `buffer_unordered(32)` HLS segment fetching in `PackExecutor::execute_m3u8`, `--concurrent-fragments` up to 32 in `YtDlpPack` (removing the `max_connections = 1` YouTube clamp), and `.mpd`/`sftp://` routing in `FeaturePackManager::classify_target`.
- **Tray Flyout Mutual Exclusion & Background RAM Reclamation**: Enforced strict `main` ↔ `tray-flyout` mutual exclusion (flyout will not open when `main` is open, and opening `main` destroys `tray-flyout`), destroyed `main` WebView2 immediately on close-to-tray (`ensure_window_open()` recreates on demand), capped WebView2 V8/cache memory via `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, and upgraded `trim_process_working_set()` to trim child `msedgewebview2.exe` processes.
- **v0.1.4 Automated Chaos & Speedup Verification**: Added `core/engine/tests/v014_32parallel_chaos.rs` verifying 32-connection server saturation, 32-way M3U8 speedup, pre-rename hash quarantine, `Content-Encoding` guard, and `LinkExpired` segment preservation.

---

## [v0.1.3] - 2026-11-27

### 🛠️ Queue Reliability, Standalone Capture Popup & Tray Polish Hotfix
- **Queued Concurrency=1 & False Completion Fix**: Rejected non-2xx HTTP status codes in `probe.rs` and `packs/http.rs`, blocked unexpected `text/html` error pages on binary targets, failed 0-byte unbounded responses, prevented `phase == "Failed"` from emitting `"completed"`, and fixed `try_start_next_queued` synchronous task/state reservation so queued HTTP, BitTorrent, and YouTube downloads dequeue cleanly.
- **Preserved Completion Speed Graph & Real Worker Telemetry**: Added `archived_workers` + `get_final_telemetry_snapshot` in `core/engine/src/adaptive/scheduler.rs` and updated `App.tsx` / `DetailsInspectorDrawer.tsx` so completed tasks keep their full speed graph curve and show all participating worker threads.
- **Standalone Add Download Popup (`#add-download`)**: Captured external downloads now open a compact `540×430` frameless standalone dialog window (`AddDownloadPopup.tsx`) without showing the main application window behind it.
- **Tray Flyout Corner Anchoring & Auto-Promotion**: Anchored `#tray-flyout` flush to the bottom-right corner (`12px` margin) and added `promote_windows_tray_icon()` in `os/assets.rs` to keep EDM's Windows 11 system tray icon visible.
- **Typography Alignment & About Copy**: Fixed 2-column dropdown alignment in `GeneralSettingsTab.tsx` when using fonts like `Poppins`, and updated the About modal description in `App.tsx`.
- **Low-RAM Background Lifecycle & Deep Sleep Fix**: Destroy hidden WebView2 windows (`main`, `tray-flyout`, `add-download`) on `Warm`/`ListenerSleep`, background/autostart boot, and non-main `app_close`; trim process working-set memory (`SetProcessWorkingSetSize`); treat minimized windows as non-blocking for idle sleep (`is_main_window_open()`); align default `idle_exit_minutes` to `15`; and skip idle WebSocket snapshot/tray tooltip work when no clients or changes exist.
- **Extension Live Progress, Video-Only Sniffer & Settings UI Parity**: Fixed `patchDownloadCard()` in `extension/src/popup.ts` so live progress bars update through completion without reopening the popup; restricted media detection to video streams/files only while keeping the extension icon badge strictly for active download tasks; and updated `extension/options.html` / `extension/src/options.ts` to match the desktop dark/light theme and 6-palette design system.

---

## [v0.1.2] - 2026-11-27

### ✨ UI/UX Polish, Capture Confirmation, Security Hardening & Modularity Release
- **Ask Before Download (Capture Confirmation Flow)**: Added `askBeforeDownload` toggle (enabled by default) in **Settings → Downloads & Storage**; captured browser downloads (over both HTTP bridge and WebSocket) now focus EDM and open the pre-filled **Add Download** dialog with **Add** (queue-only), **Download**, and **Cancel** actions.
- **Redesigned Quick Tray, Extension Popup, Scheduler & Add Download Modal**: Unified the dark/light aesthetic across `#tray-flyout` (EDM branding, upload/download footer stats, live appearance sync), `extension` popup (grouped pills, crisp controls), **Queue Scheduler** (start/stop time windows, weekday selectors, and on-complete power actions + navbar quick-add button), and **Add New Download Task** modal.
- **Typography & Font Propagation Fix**: Fixed root CSS variable and `applyFontFamily` propagation so selecting an interface font updates the entire app and tray flyout immediately.
- **Security Hardening (Pre-Release Audit)**: Eliminated DOM XSS in `extension/src/content.ts`, locked down `:8998/api` Origin & CORS allowlists in `extension_bridge.rs`, moved PowerShell toast XML to `EDM_TOAST_XML` env var in `notifications.rs`, blocked loopback/private/unspecified SSRF targets in `validate_url_security`, and added SSRF + path-traversal unit tests.
- **Modularization & Cleanup**: Split `SettingsPage.tsx` tabs into `apps/desktop/src/components/settings/`, broke the `settings.ts` ↔ `tauriBridge.ts` circular import, enforced `tsc --noEmit` in `extension` builds, removed unused root JS copies in `extension/`, and stripped all preview demo data.

---

## [v0.1.1] - 2026-11-26

### 🚀 Auto-Adaptive Engine & High-Density UI De-Box Release
- **Auto-Adaptive Concurrency Engine**: Replaced static stream configuration with an autonomous, self-tuning controller (`core/engine/src/adaptive`). Starts lean at 4 streams, monitors network latency, throughput derivatives, and error signals, and dynamically scales up to 64 streams without manual user configuration.
- **HTTP/2 ALPN & Adaptive Multiplexing**: Enabled `http2` transport negotiation in `reqwest`; throttles HTTP/2 connections to 6 streams per host to avoid server stream resets while scaling HTTP/1.1 connections up to 64.
- **Pipelined Disk Writer & 64 MiB Zero-Copy Buffer**: Implemented `PipelinedWriterHandle` with a 64 MiB global byte-budget semaphore, zero-copy `Bytes` chunks, Windows sparse file preallocation (`set_len` fallback), and synchronous coalesced write-behind I/O on background threads.
- **Linearizable Write Window & Speculative Tail Hedging**: Implemented lock-free write window reservation before chunk ingestion to eliminate disk stall aborts. Added speculative tail hedging to duplicate the slowest remaining worker when the file is >= 95% complete.
- **Crash-Safe Segment Resumption & ETag Invariants**: Upgraded SQLite segment storage (`edm-store`) to update byte boundaries on conflict and prune stale indices. Enforced RFC 9110 §13.1.5 strong ETag checks on `If-Range` to guarantee byte integrity on resume.
- **Monotonic Clocks & Resilient Worker Lifecycle**: Replaced wall-clock intervals with monotonic `Instant` tracking across workers; added request timeouts, randomized retry backoff, RFC 9110 `Retry-After` parsing on 429/503, and graceful `join_all().await` drain on cancel.
- **Frameless UI De-Box & Unified Surface**: Softened dark chassis from `#000000` to `#09090B`, unified header (`h-14`) and footer (`h-8`) outside route transitions, and removed harsh box-like borders across sidebar and action rails.
- **Complete Light Mode Re-engineering**: Eliminated all muddy gray `rgba(0,0,0,...)` gradients and hard black borders. Replaced with clean, crisp, theme-adaptive CSS tokens with WCAG AA compliance across all text labels and badges.
- **Discrete Settings Experience**: Overhauled `SettingsPage` from continuous scrollspy to a focused single-section view with compact `w-48` navigation rail, hairline dividers, and flush swatch pills.
- **Accessible Focus Rings & Typography**: Restored visible `:focus-visible` outline rings across all interactive controls and decoupled `.tabular-nums` from monospace fonts for proportional UI typography.

---

## [v0.1.0] - 2026-11-25

### 🚀 Architectural Improvements, Security Hardening & Core Parity Release
- **Modular Architecture & Release Pipeline**: Restructured core engine, native bridge, and desktop modules into isolated feature directories with unified `v0.1.0` release packaging.
- **Adaptive 64-Stream Acceleration**: Synced `max_connections_per_host` with `max_connections`, raised `adaptive_wrapper` and Settings UI slider caps to **64 concurrent streams** per file.
- **Crash-Safe Resume & Server Change Guard**: Added `pause_stale_downloading_tasks()` startup recovery, `store.checkpoint()` on quit, `If-Range` fallback, and `ETag` / `Last-Modified` / `size_total` validation before resuming saved segments.
- **System Tray Mini-Flyout (`#tray-flyout`)**: Added compact tray-anchored popover with queued-top / active-bottom stacking, inline Pause/Resume/Cancel, ETA, and **`Open EDM`** button.
- **Selective BitTorrent File-by-File & Power Controls**: Added `list_only` torrent inspection, `only_files` selective downloading, sequential mode, seeding ratio/time limits, subfolder/rename options, auto-tracker refresh, and IPv4/CIDR peer blocklists.
- **Queues, Scheduler, Batch Import & Media Picker**: Added named queues with overnight-capable `ScheduleWindow`, `.txt`/`.csv`/`.html` batch import + browser page link grabber (`collect_page_links`), native MPEG-DASH (`.mpd`) parser + bounded live recorder, and unified `MediaStreamPickerModal`.
- **Protocols, Routing, i18n & Automation**: Added `.meta4`/`.metalink` parser, injection-safe SFTP/FTPS transfer adapter, per-domain proxy routing, per-category concurrency/speed policies, mid-download `EditRequestModal`, `en`/`es`/`hi`/`ar`(RTL)/`zh` localization, `aria2` JSON-RPC 2.0, completion webhooks, and tray idle memory trim.
- **Security, IP & CI Hardening**: Locked down `/token`, `Hello` extension ID, and `:8998/api` (`x-edm-token`, exact loopback `Host`, allowlisted `Origin`); added SHA-256 + `WinVerifyTrust` update checks; added `PRIVACY.md`, `THIRD_PARTY_NOTICES.md`, `extension/tsconfig.json`, `SHA256SUMS.txt` CI generation, and `docs/01`–`06` audit reports.
- **Modular Refactoring & Cleanup**: Split `core/bridge/src/main.rs` into `{config,nmh,http_api,handlers,main}.rs`, split `services/download_manager.rs` into `{mod,config,telemetry}.rs`, extracted `AppToolbar` / `DownloadContextMenu` / `config/constants.ts`, and removed dead/uncompiled `core/handoff/` and generated `extension/*.js` root artifacts.

---

## [v0.0.1 – v0.0.28] - 2026-11-01 to 2026-11-24

Consolidated early-development (`v0.0.x`) milestones:
- **Core Adaptive Engine & Persistence**: Built the async Rust/Tokio adaptive HTTP engine (`probe`, `planner`, `controller`, `scheduler`, `range_set`, `pipeline_writer`, `TokenBucketLimiter`), SQLite WAL store (`edm-store`), and headless CLI (`edm-cli`).
- **Feature Packs & Extractors**: Integrated in-process `librqbit` BitTorrent/Magnet engine with Tier-1 tracker injection, `yt-dlp` + `ffmpeg` dual-stream pipelining, M3U8/HLS capture, and GitHub/HuggingFace mirror racing.
- **Desktop Shell & Lifecycle Suite**: Built the Tauri v2 + React 19 + Tailwind v4 UI (`SettingsPage`, `DetailsInspectorDrawer`, `SpeedChartInteractive`, `RefreshLinkModal`, `AddDownloadModal`) and frameless lifecycle wizards (`SetupWizard`, `InstallWizard`, `RepairWizard`, `UpdateWizard`, `UninstallWizard`) with Windows NSIS forward-only binary sync (`hooks.nsh`, `installer.nsi`).
- **Browser Companion & Native Messaging**: Implemented `edm-nmh` Native Messaging Host + WebSocket bridge and Manifest V3 extension (`background.ts`, `content.ts`, `popup.ts`, `options.ts`, `yt-main.ts`) with LIFO queue parity and Windows Recycle Bin dual-deletion support.
