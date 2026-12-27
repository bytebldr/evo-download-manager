# EDM Architectural Invariants & Agent Guide

> **MANDATORY FOR ALL CODING AGENTS**: Follow these invariants without exception to prevent recurring regressions. Incident history is cataloged in `docs/WORKFLOW_BUGS_LOG.md`.

## 1. The 4 Repeated Anti-Patterns (NEVER VIOLATE)

1. **`%LOCALAPPDATA%\EDM` IS THE INSTALL DIRECTORY**:
   - In Tauri v2 per-user installs, `$INSTDIR` is `%LOCALAPPDATA%\EDM`.
   - **NEVER** write `Delete` statements in NSIS hooks targeting `%LOCALAPPDATA%\EDM\*.exe`.
   - **NEVER** skip `%LOCALAPPDATA%\EDM` in NMH (`find_edm_exe()` or `repair_registration()`).

2. **WEBVIEW2LOADER.DLL ANTI-POISONING**:
   - **NEVER** trust file existence alone. Always check `file_size > 1000 bytes` (or `len() > 1000`).
   - A 0-byte placeholder (`b""`) will poison the release installer (`WebView2Loader.dll was not found` / `0xC000007B`).
   - `build-release.ps1` MUST verify genuine size > 1000 bytes before packaging.

3. **BIDIRECTIONAL BINARY CO-LOCATION**:
   - Both `edm-desktop-app.exe` AND `EDM.exe` MUST exist in `$INSTDIR`.
   - `hooks.nsh` in `POSTINSTALL` must maintain both copies via `CopyFiles`.

4. **POSTINSTALL HOOKS ARE STRICTLY ADDITIVE**:
   - `NSIS_HOOK_POSTINSTALL` executes *after* payloads are unpacked into `$INSTDIR`.
   - **NEVER** execute `Delete` on application binaries or core assets in `POSTINSTALL`.

## 2. Storage & Engine Invariants

- **`folderMode: "none" | "flat"`**: `resolve_category_dir()` must return `None` so explicit `save_dir` values (including test temp dirs) are never redirected into `%USERPROFILE%\Downloads\Programs\`.
- **Worker IDs**: `WorkScheduler` must allocate monotonic `next_idx` IDs (never recycle `idx`) to prevent ABA races from stale events queued on `event_rx`.
- **Redirect & Origin Hygiene**: Always enforce HTTPS→HTTP downgrade blocking and sticky `crossed_origin` header stripping (`Cookie`/`Referer`/`Authorization`) on every redirect hop.
- **Keep `graphify-out/` Local**: Never commit or push `graphify-out/`.

## 3. Current Project Map

- `core/engine/src/adaptive/` — HTTP adaptive engine (split into `controller/`, `engine/`, `pipeline_writer/`, `scheduler/`, `worker/`, plus `client_registry.rs`, `host_gate.rs`, `range_set.rs`, `types.rs`).
- `core/engine/src/adaptive_wrapper/` — Pre-flight scout & protocol coordinator wrapping all protocol packs (invoked via `PackExecutor::execute`).
- `core/engine/src/packs/` — Protocol packs (`aria2/`, `dash/`, `executor/`, `extractors/`, `metalink/`, `sftp_ftps/`, `torrent_power/`, `ytdlp/`, plus single-file packs).
- `core/database/src/` — SQLite WAL store (`lib.rs`, `meta.rs`, `downloads.rs`, `history_and_queues.rs`, `tests.rs`).
- `core/protocol/src/` — Shared IPC types & extension allowlists (`edm-ipc`).
- `core/bridge/src/` — Native Messaging Host (`nmh/`, `handlers.rs`, `http_api.rs`, `config.rs`).
- `apps/desktop/src/` — React 19 UI (`components/{downloads,layout,modals,settings,ui,wizards}/`, `features/languages/`, `services/backend/`, `hooks/`).
- `apps/desktop/src-tauri/src/` — Tauri 2 backend (`commands/`, `features/`, `lifecycle/update/`, `os/`, `services/download_manager/{config/,maintenance.rs,queue.rs,telemetry.rs}`, `services/extension_bridge/`, `websocket/`, `tray.rs`).
- `extension/src/` — MV3 browser extension (`background/`, `content/`, `popup/`, `styles/`, `utils/`).
- `site/` — Static landing pages (keep HTML filenames flat to preserve GitHub Pages URLs).

## 4. Verification Commands

Run the checks relevant to what you changed:
- **Rust workspace**: `cargo test --workspace -- --test-threads=4`
- **Desktop frontend**: `npm --prefix apps/desktop run build`
- **Extension**: `.\extension\node_modules\.bin\tsc.cmd -p extension/tsconfig.json --noEmit`, `node extension/build.js`, `npm --prefix extension test`
- **Invariants pre-flight**: `powershell -ExecutionPolicy Bypass -File .\scripts\verify-invariants.ps1`

## 5. Workflow Bug Logging Protocol

Whenever you identify or resolve a bug or regression, append a structured incident entry to `docs/WORKFLOW_BUGS_LOG.md` categorized as `Critical`, `Major`, or `Minor` (Incident ID & Title, Symptoms, What was missed, Root cause, Surgical fix).
