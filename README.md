<div align="center">

<img src="./assets/screenshots/hero-poster.jpg" alt="Evo Download Manager Banner" width="100%" />

# Evo Download Manager

<p align="center">
  <b>Reliability-first, ultra-lightweight download manager, BitTorrent client, and media grabber for Windows.</b>
  <br />
  Built with <b>Rust</b> and <b>Tauri v2</b> &bull; Modern, private, and ad-free alternative to IDM &amp; FDM.
</p>

<p align="center">
  <a href="https://github.com/bytebldr/evo-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/bytebldr/evo-download-manager?color=00f2fe&style=for-the-badge&logo=github&logoColor=white" alt="Release" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/actions/workflows/application.yml"><img src="https://img.shields.io/github/actions/workflow/status/bytebldr/evo-download-manager/application.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white" alt="CI" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/blob/main/LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue?style=for-the-badge" alt="License" /></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4?style=for-the-badge&logo=windows&logoColor=white" alt="Windows 10 | 11" />
  <img src="https://img.shields.io/badge/Status-Beta-f59e0b?style=for-the-badge" alt="Beta" />
  <img src="https://img.shields.io/badge/Idle%20RAM-~0--3%20MB-10b981?style=for-the-badge" alt="Idle RAM ~0-3 MB" />
</p>

<p align="center">
  <a href="#core-philosophy">Philosophy</a> &bull;
  <a href="#built-around-4-pillars">Core Pillars</a> &bull;
  <a href="#visual-showcase">Showcase</a> &bull;
  <a href="#comparison">Comparison</a> &bull;
  <a href="#downloads-v023">Downloads</a> &bull;
  <a href="#building-from-source">Build</a> &bull;
  <a href="#security--license">Security</a> &bull;
  <a href="https://bytebldr.github.io/evo-download-manager/">Website</a>
</p>

</div>

> [!NOTE]
> **Active Development (Beta):** EDM is still under active development and is currently in **beta**. Features are continuously tested and hardened—if you run into any bug or edge case, please open a [GitHub Issue](https://github.com/bytebldr/evo-download-manager/issues).

> [!IMPORTANT]
> **Windows SmartScreen ("Unknown publisher"):** When running the installer for the first time, Windows may show a blue *"Windows protected your PC — Unknown publisher"* prompt. This happens because EDM is a free, open-source project without a paid code-signing certificate yet—**it is completely safe to use**. Every release is built openly on GitHub Actions with verifiable [`SHA256SUMS.txt`](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/SHA256SUMS.txt) checksums and build provenance attestations. To install, click **More info → Run anyway**.

---

## Core Philosophy

> **"Don't measure EDM's success only by download speed. Measure it by download reliability, resource consumption, recovery capability, and compatibility."**

Speed is only part of the story. Most download managers brag about peak MB/s while sitting on hundreds of megabytes of RAM, breaking mid-download on expired links, or silently corrupting partial files after a crash or restart.

EDM is engineered first and foremost around **low memory consumption and dependable completion**:

| State | Background Memory Usage |
| :--- | :--- |
| **Idle (no active task)** | **Nearly 0 MB (~0–3 MB)** — inactive `WebView2` is suspended and working-set memory is trimmed |
| **Downloading in background** | **Max ~15 MB** while actively transferring, checkpointing, and serving extension updates |

---

## Built Around 4 Pillars

### 1. Download Reliability
- **Auto-Adaptive Acceleration** &mdash; Linearly ramps **`1` to `64` parallel byte-range streams** using throughput slope & knee detection, multi-mirror lanes, stall watchdogs, outlier replacement, and *tail-sniping*.
- **Integrity-First Transfers** &mdash; Enforces `Content-Range` on `206` responses, rejects full `200 OK` overwrites on ranged requests, verifies `ETag` / `If-Range` / `Repr-Digest`, and keeps persisted speed-graph & elapsed-time snapshots accurate across restarts.
- **Smart Delete & Reconciliation** &mdash; Automatically removes entries when a completed file is deleted from an accessible folder, while protecting entries on disconnected drives, active/paused tasks, and Defender-scanning or quarantined files.

### 2. Minimal Resource Consumption
- **~0–3 MB Idle / ~15 MB Active** &mdash; Written in native **Rust** with a decoupled **Tauri v2** UI that sleeps when minimized to the system tray.
- **Zero Idle Polling Waste** &mdash; Optional post-download security scans (`MpCmdRun.exe`) and archive auto-extraction (`tar.exe`) run only as short-lived subprocesses after a download finishes and exit immediately.
- **Bounded Memory Buffers** &mdash; Writer channels and active telemetry ring buffers are strictly bounded and freed the moment a download completes.

### 3. Recovery Capability
- **Crash-Resilient Persistence** &mdash; Atomic `.edmpart` writes backed by **SQLite WAL** checkpointing, DPAPI-encrypted cookie persistence, and automatic queue resume after restarts, sleep/wake, or crashes.
- **Expired-Link Renewal** &mdash; Detects HTTP `401`/`403`/`404`/`410` mid-download and lets you refresh the link to resume right from where you stopped without losing downloaded bytes.
- **Safe Partial Cleanup** &mdash; Removing an incomplete download cleans up temporary `.part`/`.edmpart` chunks automatically, while deleting a completed file moves it safely to the Recycle Bin.

### 4. Compatibility & Safety
- **Unified Multi-Protocol Engine** &mdash; Native HTTP/HTTPS, **BitTorrent/Magnet** via `librqbit 9.1.0` (with DHT/PEX, sequential, and seeding controls), **`FTP` / `FTPS` / `SFTP`**, dual-stream **4K/8K** extraction via `yt-dlp` and `FFmpeg`, and parallel **HLS / MPEG-DASH** capture.
- **Cross-Browser Sync** &mdash; Companion extension for **Firefox, Chrome, Edge, Brave, and Opera** with `chrome.alarms` keepalive, automatic reconnect, and synchronized live state + numbering across open browsers.
- **Privacy & Safety by Design** &mdash; **100% local execution** with zero telemetry, Windows **DPAPI** secret storage, automatic **Mark-of-the-Web (MotW)** attachment, optional post-download security scanning (respecting 3rd-party AVs via Windows Security Center), and opt-in Zip-Slip-safe archive auto-extraction (**Settings → Downloads**).

---

## Visual Showcase

### Interactive Application Demo

*Experience high-throughput multi-stream acceleration, native BitTorrent handling, and seamless desktop workflow in action.*

https://github.com/user-attachments/assets/5f68468a-3778-4b46-a628-d0e0107f06c6

---

### Application Walkthrough & Stream Acceleration

*Adaptive stream allocation, multi-connection worker scaling, and integrated media extraction.*

https://github.com/user-attachments/assets/10a790b0-bcd6-4c37-a260-20939b9356fe

---

### Desktop Command Center

*Unified download dashboard with categorized queues, real-time aggregate throughput, schedule windows, and global bandwidth limits.*

<p align="center">
  <img src="./assets/screenshots/desktop-app.png" alt="EDM Desktop Command Center" width="92%" />
</p>

---

### Real-Time Telemetry & Inspector

*Live and restart-persistent speed graph, per-connection progress bars, active byte ranges, and worker thread states.*

<p align="center">
  <img src="./assets/screenshots/download-status.png" alt="Real-Time Telemetry Inspector" width="88%" />
</p>

---

### Smart Preflight & Media Sniffer

*Inspect targets before starting &mdash; probe stream variants, audio tracks, subtitles, file collisions, and selective `.torrent` contents.*

<p align="center">
  <img src="./assets/screenshots/add-download.png" alt="Smart Preflight & Media Sniffer" width="65%" />
</p>

---

### Companion Integration Suite

<table>
  <thead>
    <tr>
      <th width="48%" align="center">Browser Extension Companion</th>
      <th width="52%" align="center">System Tray Quick Flyout</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center" valign="top">
        <br />
        <img src="./assets/screenshots/browser-extension.png" alt="Browser Extension Companion" width="310" />
        <br /><br />
        <strong>Chrome &bull; Edge &bull; Brave &bull; Opera &bull; Firefox</strong>
        <p align="left">
          &bull; Automatic single-click and context-menu capture<br />
          &bull; Video and audio sniffer for streaming sites<br />
          &bull; Zero-config <b>Native Messaging</b> with wake-on-download<br />
          &bull; Hold <kbd>Shift</kbd> or <kbd>Alt</kbd> for instant browser bypass
        </p>
      </td>
      <td align="center" valign="top">
        <br />
        <img src="./assets/screenshots/tray-flyout.png" alt="System Tray Quick Flyout" width="350" />
        <br /><br />
        <strong>Instant Taskbar Controls</strong>
        <p align="left">
          &bull; Compact popover for active and queued tasks<br />
          &bull; Inline <b>Pause</b>, <b>Resume</b>, and <b>Cancel</b> actions<br />
          &bull; Live progress bar, transfer rate, and ETA<br />
          &bull; One-click launcher to open the main window
        </p>
      </td>
    </tr>
  </tbody>
</table>

---

## Comparison

| Capability | EDM (Evo Download Manager) | Internet Download Manager (IDM) | Free Download Manager (FDM) | Standard Browsers |
| :--- | :---: | :---: | :---: | :---: |
| **Pricing & License** | **Free &bull; GPL-3.0** | $24.95 / year *(Proprietary)* | Free *(Closed Source)* | Free |
| **Background Memory** | **~0–3 MB idle / ~15 MB active** | Low | High | High *(Browser RAM)* |
| **Parallel Acceleration** | **Up to `64` Adaptive Streams** | Up to `32` Connections | Multi-segmented | Single Stream (`1x`) |
| **Crash Recovery** | **SQLite WAL + `.edmpart`** | Good | Good | Weak |
| **BitTorrent & Magnet** | **Built-in In-Process Swarm** | Not Supported | Supported | Not Supported |
| **FTP / FTPS / SFTP** | **Supported** | FTP + FTPS | FTP + FTPS | Not Supported |
| **4K/8K Video & Audio** | **Dual-Stream + FFmpeg** | Basic Video Sniffer | Basic Grabber | Not Supported |
| **Archive Auto-Extract** | **Opt-in (Zip-Slip safe)** | Not Supported | Not Supported | Not Supported |
| **Security & AV Scan** | **MOTW + optional Defender / 3rd-party aware** | Basic | Basic | Basic |
| **Privacy & Telemetry** | **Zero Telemetry &bull; 100% Local** | Closed Source | Closed Source | Account-Linked |

---

## Downloads (`v0.2.3`)

Pre-built binaries for **Windows 10 / 11 (x64)** and companion browser extensions:

| Distribution | Format | Download |
| :--- | :--- | :--- |
| **EDM Windows Installer** | Standalone Setup (`.exe`) | [**`EDM_0.2.3_x64-setup.exe`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/EDM_0.2.3_x64-setup.exe) |
| **Chromium Extension** | Chrome, Edge, Brave, Opera (`.zip`) | [**`edm-extension-chromium.zip`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/edm-extension-chromium.zip) |
| **Firefox Add-on** | Mozilla Firefox (AMO / `.xpi`) | [**Install from Firefox Add-ons**](https://addons.mozilla.org/en-GB/firefox/addon/edm/) · [**`edm-firefox.xpi`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/edm-firefox.xpi) |
| **Extension Source** | Source Archive (`.tar.gz`) | [**`edm-extension.tar.gz`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/edm-extension.tar.gz) |
| **Release Checksums** | SHA-256 Manifest | [**`SHA256SUMS.txt`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.3/SHA256SUMS.txt) |

> [!NOTE]
> **Browser Extension Installation:**
> - **Firefox:** Install directly from [Mozilla Add-ons (EDM)](https://addons.mozilla.org/en-GB/firefox/addon/edm/) (or click **Add to Firefox** in the app's Setup Wizard).
> - **Chrome / Edge / Brave / Opera:** Store listings are currently under review. Download and extract `edm-extension-chromium.zip` from the [EDM v0.2.3 Release](https://github.com/bytebldr/evo-download-manager/releases/tag/v0.2.3), open `chrome://extensions` or `edge://extensions`, enable **Developer mode**, and click **Load unpacked** on the extracted folder.

---

## Building from Source

**Prerequisites:** **Rust** (`1.80+` stable), **Node.js** (`20+` LTS), and **Visual Studio C++ Build Tools** (Windows 10/11 SDK).

```powershell
git clone https://github.com/bytebldr/evo-download-manager.git
cd evo-download-manager

cd extension && npm install && npm run build && cd ..
cd apps/desktop && npm install && npm run build && cd ../..

.\scripts\build-release.ps1
```

---

## Contributing

Contributions are open to everyone! You are welcome to fork the repository, report bugs, improve performance, or propose new features.

- **Have a new feature idea?** Please open a [GitHub Issue](https://github.com/bytebldr/evo-download-manager/issues) or [Discussion](https://github.com/bytebldr/evo-download-manager/discussions) first so we can discuss the design and scope before implementation.
- **Ready to contribute?** Fork `main`, create a branch, run the relevant checks, and open a Pull Request. See [CONTRIBUTING.md](CONTRIBUTING.md) for the full setup and testing guide.

---

## Security & License

| Section | Details |
| :--- | :--- |
| **Security Architecture** | Loopback-only WebSocket (`127.0.0.1:14370`) with origin, extension-ID, and constant-time token checks, SSRF & redirect guards, Windows DPAPI secret encryption, Mark-of-the-Web attachment, optional fail-closed Defender scanning, and Zip-Slip-safe archive extraction. |
| **Privacy Policy** | Zero telemetry, 100% local execution; see [PRIVACY.md](PRIVACY.md). |
| **Vulnerability Policy** | Security concerns and responsible disclosure guidelines are documented in [SECURITY.md](docs/SECURITY.md). |
| **Third-Party Notices** | Bundled external helpers (`FFmpeg`, `yt-dlp`, `aria2`) and open-source dependencies are credited in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). |
| **Open Source License** | Evo Download Manager is free software distributed under the [GNU General Public License v3.0 (GPL-3.0)](LICENSE). |
