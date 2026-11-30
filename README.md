<p align="center">
  <img src="./assets/screenshots/hero-poster.jpg" alt="Evo Download Manager (EDM) Banner" width="100%" />
</p>

<p align="center">
  <strong>The modern, memory-efficient, open-source download accelerator and BitTorrent client for Windows.</strong>
  <br />
  <em>Engineered in Rust & Tauri v2 — Built as a fast, private, ad-free alternative to IDM and FDM.</em>
</p>

<p align="center">
  <a href="https://github.com/bytebldr/evo-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/bytebldr/evo-download-manager?color=00f2fe&style=flat-square&label=Release" alt="Latest Release" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/bytebldr/evo-download-manager/ci.yml?branch=main&style=flat-square&label=CI" alt="CI Status" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square" alt="License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4?style=flat-square" alt="Platform" />
  <img src="https://img.shields.io/badge/architecture-Rust%20%2B%20Tauri%20v2-f97316?style=flat-square" alt="Rust + Tauri v2" />
  <img src="https://img.shields.io/badge/streams-Up%20to%2064%20Adaptive-8b5cf6?style=flat-square" alt="64 Adaptive Streams" />
</p>

<p align="center">
  <a href="#-key-features">Features</a> •
  <a href="#-feature-showcase">Showcase</a> •
  <a href="#-comparison">Comparison</a> •
  <a href="#-downloads">Downloads</a> •
  <a href="#-building-from-source">Build</a> •
  <a href="#-security--license">Security</a>
</p>

---

## ⚡ Key Highlights

- **🚀 Auto-Adaptive Acceleration**: Dynamically scales between **1 and 64 parallel byte-range streams** with autonomous tail-sniping and token-bucket bandwidth limiting.
- **🛡️ Crash-Resilient Architecture**: Atomic `.part` file operations with SQLite WAL checkpointing, RFC 9110/9530 `ETag` and `Repr-Digest` verification, and instant resume without data loss.
- **🧲 Built-in Swarm & Media Engine**: Native in-process BitTorrent/Magnet engine via `librqbit`, dual-stream 4K/8K video extraction via `yt-dlp` & FFmpeg, and parallel HLS/DASH segment capture.
- **🪶 Ultra-Low Idle Footprint**: Suspends inactive WebView2 runtimes and trims working-set memory to near-zero RAM when minimized or in the system tray.
- **🔒 Privacy by Design**: 100% local operation with **zero telemetry**, local DPAPI secret storage, and Mark-of-the-Web (MotW) attachment for downloaded files.

---

## 📸 Feature Showcase

### 🖥️ Desktop Command Center
Unified download dashboard with categorised queues, real-time aggregate speed telemetry, schedule windows, and global bandwidth regulation.

<p align="center">
  <img src="./assets/screenshots/desktop-app.png" alt="EDM Desktop Command Center" width="92%" />
</p>

---

### 📊 Real-Time Telemetry & Inspector
Deep visibility into transfer health: 250ms interval speed graph, per-connection progress bars, active byte ranges, and connection states.

<p align="center">
  <img src="./assets/screenshots/download-status.png" alt="Real-Time Telemetry Inspector" width="88%" />
</p>

---

### ➕ Smart Preflight & Media Sniffer
Inspect targets before downloading. Automatically probe stream variants, audio tracks, subtitles, file collisions, and selective torrent contents.

<p align="center">
  <img src="./assets/screenshots/add-download.png" alt="Smart Preflight & Media Sniffer" width="65%" />
</p>

---

### 🧩 Seamless Integration Suite

<table>
  <thead>
    <tr>
      <th width="48%" align="center">🌐 Browser Extension Companion</th>
      <th width="52%" align="center">⚡ System Tray Quick Flyout</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center" valign="top">
        <br/>
        <img src="./assets/screenshots/browser-extension.png" alt="Browser Extension Companion" width="310" />
        <br/><br/>
        <b>Chrome • Edge • Brave • Opera • Firefox</b>
        <p align="left">
          • Automatic single-click & context-menu capture<br/>
          • Video & audio sniffer for streaming sites<br/>
          • Zero-config Native Messaging with wake-on-download<br/>
          • Hold <code>Shift</code> or <code>Alt</code> for instant browser bypass
        </p>
      </td>
      <td align="center" valign="top">
        <br/>
        <img src="./assets/screenshots/tray-flyout.png" alt="System Tray Quick Flyout" width="350" />
        <br/><br/>
        <b>Quick Controls from the Taskbar</b>
        <p align="left">
          • Instant popover showing active & queued tasks<br/>
          • Inline Pause / Resume / Cancel controls<br/>
          • Real-time progress bar, transfer rate, and ETA<br/>
          • One-click launcher to open the main window
        </p>
      </td>
    </tr>
  </tbody>
</table>

---

## ⚖️ Comparison

| Feature | EDM (Evo Download Manager) | Internet Download Manager (IDM) | Free Download Manager (FDM) | Standard Browsers |
| :--- | :---: | :---: | :---: | :---: |
| **Pricing & License** | **100% Free • Open Source (GPL-3.0)** | $24.95 / year (Proprietary) | Free (Closed Source) | Free |
| **Parallel Acceleration** | **Up to 64 Adaptive Streams** | Up to 32 Connections | Multi-segmented | Single Stream (1x) |
| **BitTorrent & Magnet** | **Built-in In-Process Swarm** | ❌ Not Supported | Supported | ❌ Not Supported |
| **4K/8K Video & Audio Extraction** | **Dual-Stream Parallel + FFmpeg** | Basic Video Sniffer | Basic Grabber | ❌ Not Supported |
| **System Tray Flyout** | **Interactive Mini-Dashboard** | Simple Context Menu | Notification Icon | Download Shelf |
| **Memory Footprint** | **Rust + Tauri v2 (Near-zero idle)** | Low (~30-50 MB) | High (~150-300 MB) | High (Browser RAM) |
| **Privacy & Telemetry** | **Zero Telemetry • 100% Local** | Closed Source | Closed Source | Browser Account Tracked |

---

## 📥 Downloads (`v0.1.5`)

Pre-built binaries for Windows 10/11 and companion browser extensions:

| Distribution | Format | Link |
| :--- | :--- | :--- |
| **EDM Windows Installer** | Standalone Setup (`.exe`) | [**`EDM_0.1.5_x64-setup.exe`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/EDM_0.1.5_x64-setup.exe) |
| **Chromium Extension** | Chrome, Edge, Brave, Opera (`.zip`) | [**`edm-extension-chromium.zip`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/edm-extension-chromium.zip) |
| **Firefox Add-on** | Mozilla Firefox (`.xpi`) | [**`edm-firefox.xpi`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/edm-firefox.xpi) |
| **Source Bundle** | Extension Source Package (`.tar.gz`) | [**`edm-extension.tar.gz`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/edm-extension.tar.gz) |
| **Integrity Checksums** | SHA-256 Manifest | [**`SHA256SUMS.txt`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/SHA256SUMS.txt) |

> **Browser Extension Installation**:
> 1. Download and extract `edm-extension-chromium.zip`.
> 2. Open `chrome://extensions` or `edge://extensions` in your browser.
> 3. Enable **Developer mode** (top-right toggle).
> 4. Click **Load unpacked** and select the extracted folder.

---

## 🛠️ Building from Source

### Prerequisites
- **Rust** (stable toolchain, 1.80+)
- **Node.js** (v20+ LTS) and `npm`
- **Visual Studio C++ Build Tools** (Windows 10/11 SDK)

```powershell
# 1. Clone repository
git clone https://github.com/bytebldr/evo-download-manager.git
cd evo-download-manager

# 2. Build browser companion extension
cd extension
npm install
npm run build
cd ..

# 3. Build desktop frontend
cd apps/desktop
npm install
npm run build
cd ../..

# 4. Compile & package unified Windows release
.\scripts\build-release.ps1
```

---

## 🔒 Security & License

- **Security Model**: Strict URL and redirect validation (SSRF guard), Windows DPAPI secret encryption, zero plaintext token storage, and isolated loopback Native Messaging IPC.
- **Reporting**: Read [SECURITY.md](docs/SECURITY.md) for vulnerability disclosure procedures.
- **Third-Party Notices**: Review [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for licenses of bundled external tools (FFmpeg, yt-dlp, aria2).
- **License**: Evo Download Manager is free software distributed under the [GNU General Public License v3.0 (GPL-3.0)](LICENSE).
