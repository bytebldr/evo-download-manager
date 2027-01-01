# Third-Party Notices

Evo Download Manager (EDM) is licensed under the **GNU General Public License v3.0 (`GPL-3.0-only`)** (see [LICENSE](LICENSE)).  
This file provides attribution, license notices, and GPLv3 compliance clarifications for third-party components and templates used by EDM.

---

## External Companion Tools (Not Bundled — Invoked as Child Processes)

- **`aria2` (`aria2c`)** — GNU General Public License v2.0 or later (`GPL-2.0-or-later`). Optional external child process invoked over localhost JSON-RPC for `.meta4`/`.metalink` and aria2-backed transfers; never linked in-process and not bundled in the installer. EDM does not run an embedded `aria2` JSON-RPC 2.0 server.
- **`FFmpeg` (`ffmpeg`)** — GNU Lesser General Public License v2.1+ / GNU General Public License v2.0+ (`LGPL-2.1-or-later` / `GPL-2.0-or-later`). Optional external child process for media transmuxing/muxing; never linked in-process and not bundled in the installer.
- **`yt-dlp`** — The Unlicense (`Unlicense`, public domain). Optional external child process for stream metadata and extraction (downloaded on demand on Windows or resolved from `PATH`); never linked in-process and not bundled in the installer.

---

## 1. Microsoft Edge WebView2 Redistributable (`WebView2Loader.dll`)

Evo Download Manager uses the Microsoft Edge WebView2 Runtime (and `WebView2Loader.dll`) on Windows to render the desktop user interface via Tauri.

- **Component**: Microsoft Edge WebView2 Redistributable / `WebView2Loader.dll`
- **Copyright**: © Microsoft Corporation
- **License**: Proprietary — Microsoft Edge WebView2 Redistributable License

### GPLv3 System Library & Additional Permission Clarification

1. **System Library (GPLv3 Section 1)**: The Microsoft Edge WebView2 Runtime is a standard operating-system platform component on Windows 10/11 and qualifies as a "System Library" under Section 1 of the GNU General Public License v3.0.
2. **Additional Permission (GPLv3 Section 7)**: To the extent `WebView2Loader.dll` is distributed alongside or linked with Evo Download Manager, the copyright holders of Evo Download Manager grant an **Additional Permission** under GPLv3 Section 7 permitting the combination, linking, and distribution of Evo Download Manager with the Microsoft Edge WebView2 Runtime and `WebView2Loader.dll`. You may remove this Additional Permission when distributing modified versions if you also remove the dependency on WebView2.

---

## 2. Tauri Windows NSIS Installer Template

The Windows installer script at `apps/desktop/src-tauri/windows/installer.nsi` is derived from Tauri's upstream NSIS installer template:

- **Copyright**: Copyright 2019–2024 Tauri Programme within The Commons Conservancy
- **License**: Dual-licensed under `Apache-2.0` OR `MIT`

---

## 3. Open-Source Rust & npm Dependencies

Evo Download Manager incorporates open-source packages from the Rust (`crates.io`) and JavaScript (`npm`) ecosystems, including:

### Direct Rust Crates (Workspace Manifests)
- **Apache-2.0:** `librqbit`
- **Apache-2.0 OR MIT:** `tauri`, `tauri-build`, `tauri-plugin-single-instance`, `tauri-plugin-autostart`, `uuid`
- **MIT OR Apache-2.0:** `aes`, `anyhow`, `async-trait`, `cbc`, `chrono`, `clap`, `futures-util`, `hex`, `md-5`, `reqwest`, `serde`, `serde_json`, `sha1`, `sha2`, `thiserror`, `url`, `windows-registry`, `windows-sys`
- **MIT:** `axum`, `bytes`, `open`, `rusqlite` *(bundled SQLite is in the public domain)*, `tokio`, `tokio-tungstenite`, `tower-http`, `tracing`, `tracing-appender`, `tracing-subscriber`, `urlencoding`
- **BSD-3-Clause:** `subtle`
- **Dev/test only (not shipped in release binaries):** `proptest`, `tempfile` — `MIT OR Apache-2.0`

### Direct npm Packages (`apps/desktop/package.json` & `extension/package.json`)
- **MIT:** `react`, `react-dom`, `motion`, `tailwindcss`, `@tailwindcss/vite`, `vite`, `@vitejs/plugin-react`, `esbuild`
- **ISC:** `lucide-react`
- **Apache-2.0:** `typescript`
- **Apache-2.0 OR MIT:** `@tauri-apps/api`, `@tauri-apps/cli`
- *(Type-definition dev dependencies: `@types/node`, `@types/react`, `@types/react-dom` — `MIT`.)*

Exact resolved versions and transitive dependencies are locked in `Cargo.lock`, `apps/desktop/package-lock.json`, and `extension/package-lock.json` (with crate license policy documented in `deny.toml`). Full license texts are available in each upstream package repository.
