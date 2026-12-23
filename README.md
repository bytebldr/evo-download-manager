<div align="center">

<img src="./assets/screenshots/hero-poster.jpg" alt="Evo Download Manager Banner" width="100%" />

# Evo Download Manager

<p align="center">
  <b>High-speed, open-source download accelerator, BitTorrent client, and media grabber for Windows.</b>
  <br />
  Built with <b>Rust</b> and <b>Tauri v2</b> &bull; Modern, private, and ad-free alternative to IDM & FDM.
</p>

<p align="center">
  <a href="https://github.com/bytebldr/evo-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/bytebldr/evo-download-manager?color=00f2fe&style=for-the-badge&logo=github&logoColor=white" alt="Release" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/actions/workflows/engine-ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/bytebldr/evo-download-manager/engine-ci.yml?branch=main&style=for-the-badge&logo=githubactions&logoColor=white" alt="CI" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/blob/main/LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-blue?style=for-the-badge" alt="License" /></a>
  <img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4?style=for-the-badge&logo=windows&logoColor=white" alt="Windows 10 | 11" />
  <img src="https://img.shields.io/badge/Adaptive%20Streams-Up%20to%2064-7c3aed?style=for-the-badge" alt="64 Streams" />
</p>

<p align="center">
  <a href="#core-architecture">Architecture</a> &bull;
  <a href="#visual-showcase">Showcase</a> &bull;
  <a href="#comparison">Comparison</a> &bull;
  <a href="#downloads-v021">Downloads</a> &bull;
  <a href="#building-from-source">Build</a> &bull;
  <a href="#security--license">Security</a> &bull;
  <a href="https://bytebldr.github.io/evo-download-manager/">Website</a>
</p>

</div>

---

## Core Architecture

- **Auto-Adaptive Acceleration** &mdash; Linearly ramps **`1` to `64` parallel byte-range streams** using 4-step throughput slope & knee detection, multi-mirror lanes, outlier replacement, and *tail-sniping*.
- **Crash-Resilient Persistence** &mdash; Atomic `.part` writes backed by **SQLite WAL** checkpointing, `ETag` / `If-Range` / `Repr-Digest` verification, and zero-loss resume.
- **Unified Swarm & Media Engine** &mdash; Native in-process BitTorrent/Magnet via `librqbit`, dual-stream **4K/8K** extraction via `yt-dlp` and `FFmpeg`, plus parallel **HLS / MPEG-DASH** capture.
- **Near-Zero Idle Footprint** &mdash; Suspends inactive `WebView2` processes and trims working-set memory when minimized to the system tray.
- **Privacy by Design** &mdash; **100% local execution** with zero telemetry, Windows **DPAPI** secret storage, and automatic **Mark-of-the-Web (MotW)** attachment.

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

*Live speed graph, per-connection progress bars, active byte ranges, and worker thread states.*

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
| **Parallel Acceleration** | **Up to `64` Adaptive Streams** | Up to `32` Connections | Multi-segmented | Single Stream (`1x`) |
| **BitTorrent & Magnet** | **Built-in In-Process Swarm** | Not Supported | Supported | Not Supported |
| **4K/8K Video & Audio** | **Dual-Stream + FFmpeg** | Basic Video Sniffer | Basic Grabber | Not Supported |
| **System Tray Flyout** | **Interactive Mini-Dashboard** | Context Menu Only | Notification Icon | Download Shelf |
| **Memory Footprint** | **Rust + Tauri v2** *(Near-zero idle)* | Low | High | High *(Browser RAM)* |
| **Privacy & Telemetry** | **Zero Telemetry &bull; 100% Local** | Closed Source | Closed Source | Account-Linked |

---

## Downloads (`v0.2.2`)

Pre-built binaries for **Windows 10 / 11 (x64)** and companion browser extensions:

| Distribution | Format | Download |
| :--- | :--- | :--- |
| **EDM Windows Installer** | Standalone Setup (`.exe`) | [**`EDM_0.2.2_x64-setup.exe`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.2/EDM_0.2.2_x64-setup.exe) |
| **Chromium Extension** | Chrome, Edge, Brave, Opera (`.zip`) | [**`edm-extension-chromium.zip`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.2/edm-extension-chromium.zip) |
| **Firefox Add-on** | Mozilla Firefox (AMO / `.xpi`) | [**Install from Firefox Add-ons**](https://addons.mozilla.org/en-GB/firefox/addon/edm/) · [**`edm-firefox.xpi`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.2/edm-firefox.xpi) |
| **Extension Source** | Source Archive (`.tar.gz`) | [**`edm-extension.tar.gz`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.2/edm-extension.tar.gz) |
| **Release Checksums** | SHA-256 Manifest | [**`SHA256SUMS.txt`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.2.2/SHA256SUMS.txt) |

> [!NOTE]
> **Browser Extension Installation:**
> - **Firefox:** Install directly from [Mozilla Add-ons (EDM)](https://addons.mozilla.org/en-GB/firefox/addon/edm/) (or click **Add to Firefox** in the app's Setup Wizard).
> - **Chrome / Edge / Brave / Opera:** Store listings are currently under review. Download and extract `edm-extension-chromium.zip` from the [EDM v0.2.2 Release](https://github.com/bytebldr/evo-download-manager/releases/tag/v0.2.2), open `chrome://extensions` or `edge://extensions`, enable **Developer mode**, and click **Load unpacked** on the extracted folder.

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
| **Security Architecture** | Strict URL and redirect validation with loopback/private IP blocking (SSRF guard), Windows DPAPI secret encryption, zero plaintext token storage, and isolated Native Messaging host communication. |
| **Privacy Policy** | Zero telemetry, 100% local execution; see [PRIVACY.md](PRIVACY.md). |
| **Vulnerability Policy** | Security concerns and responsible disclosure guidelines are documented in [SECURITY.md](docs/SECURITY.md). |
| **Third-Party Notices** | Bundled external helpers (`FFmpeg`, `yt-dlp`, `aria2`) and open-source dependencies are credited in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). |
| **Open Source License** | Evo Download Manager is free software distributed under the [GNU General Public License v3.0 (GPL-3.0)](LICENSE). |
