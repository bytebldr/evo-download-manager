<p align="center">
  <img src="./assets/screenshots/hero-poster.jpg" alt="Evo Download Manager — Open-Source Download Accelerator for Windows" width="100%" />
</p>

<h1 align="center">Evo Download Manager (EDM)</h1>

<p align="center">
  <strong>Ultra-fast, open-source download accelerator, torrent client & media grabber for Windows — built with Rust & Tauri v2.</strong>
</p>

<p align="center">
  <a href="https://github.com/bytebldr/evo-download-manager/releases/latest"><img src="https://img.shields.io/github/v/release/bytebldr/evo-download-manager?color=00f2fe&style=flat-square" alt="Latest Release" /></a>
  <a href="https://github.com/bytebldr/evo-download-manager/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue?style=flat-square" alt="License" /></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4?style=flat-square" alt="Platform" />
  <img src="https://img.shields.io/badge/engine-Rust%20%2B%20Tauri%20v2-f97316?style=flat-square" alt="Rust + Tauri v2" />
  <img src="https://img.shields.io/badge/streams-Up%20to%2064%20Adaptive-8b5cf6?style=flat-square" alt="64 Adaptive Streams" />
</p>

---

## ✨ Visual Tour

### 🖥️ Desktop Command Center
<p align="center">
  <img src="./assets/screenshots/desktop-app.png" alt="EDM Desktop Application" width="90%" />
</p>

- **Up to 64 Adaptive Streams** — Self-tuning HTTP/HTTPS engine with work-stealing tail sniper and token-bucket bandwidth limiter.
- **All-in-One Protocols** — HTTP/HTTPS, BitTorrent/Magnet (`librqbit`), HLS (`.m3u8`), MPEG-DASH (`.mpd`), Metalink, FTP/SFTP, and `yt-dlp`.
- **Near-Zero Idle RAM** — Suspends WebView2 and trims working set in the background; wakes instantly on browser capture.

---

### 📊 Real-Time Telemetry & Crash-Safe Resume
<p align="center">
  <img src="./assets/screenshots/download-status.png" alt="EDM Download Status & Worker Telemetry" width="85%" />
</p>

- **Live 250ms Speed Graph & Worker Map** — Inspect per-thread byte ranges, throughput, and segment completion in real time.
- **Crash-Safe Checkpointing** — Batched SQLite WAL progress + `ETag` / `If-Range` / `Repr-Digest` verification + atomic `.part` rename.
- **Windows Security Native** — NTFS sparse preallocation and automatic **Mark-of-the-Web (MotW)** attachment.

---

### ➕ Smart Capture & Media Probing
<p align="center">
  <img src="./assets/screenshots/add-download.png" alt="EDM Add Download Dialog" width="60%" />
</p>

- **One-Click Probe** — Resolve filenames, sizes, `.torrent` contents, or 4K/8K `yt-dlp` / DASH / HLS streams before starting.
- **Queues & Scheduler** — Auto-categorize files, assign custom concurrency caps, and schedule overnight `HH:MM` windows.

---

### 🧩 Browser Companion & ⚡ Quick Tray Flyout

<table>
  <tr>
    <td width="50%" align="center">
      <strong>Browser Extension</strong><br/>
      <sub>Chrome • Edge • Brave • Opera • Firefox</sub>
    </td>
    <td width="50%" align="center">
      <strong>System Tray Mini-Flyout</strong><br/>
      <sub>Instant controls without opening main UI</sub>
    </td>
  </tr>
  <tr>
    <td align="center">
      <img src="./assets/screenshots/browser-extension.png" alt="EDM Browser Extension" width="320" />
    </td>
    <td align="center">
      <img src="./assets/screenshots/tray-flyout.png" alt="EDM Tray Flyout" width="360" />
    </td>
  </tr>
  <tr>
    <td>
      • Automatic link & video sniffer capture<br/>
      • Native Messaging auto-connect & wake-on-download<br/>
      • Hold <code>Shift</code> or <code>Alt</code> to bypass to browser
    </td>
    <td>
      • Live progress, ETA, and speed footer<br/>
      • Inline Pause / Resume / Cancel controls<br/>
      • One-click <b>Open EDM</b> launcher
    </td>
  </tr>
</table>

---

## ⚖️ Why EDM?

| Feature | EDM | IDM | FDM | Browser |
| :--- | :---: | :---: | :---: | :---: |
| **Price & License** | **Free • GPL-3.0** | $24.95/yr | Free (Closed) | Free |
| **Parallel Streams** | **Up to 64 Adaptive** | Up to 32 | Multi-segment | 1 |
| **BitTorrent & Magnet** | **Built-in Swarm** | ❌ | ✅ | ❌ |
| **4K Video / HLS / DASH** | **Dual-Stream + FFmpeg** | Basic | Basic | ❌ |
| **Telemetry & Privacy** | **Zero Tracking • 100% Local** | Closed | Closed | Account-linked |

---

## 📥 Download & Install (`v0.1.5`)

Download from [**GitHub Releases**](https://github.com/bytebldr/evo-download-manager/releases/latest):

| Package | Target | Download |
| :--- | :--- | :--- |
| **Windows Installer** | Windows 10 / 11 (x64) | [**`EDM_0.1.5_x64-setup.exe`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/EDM_0.1.5_x64-setup.exe) |
| **Chromium Extension** | Chrome, Edge, Brave, Opera | [**`edm-extension-chromium.zip`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/edm-extension-chromium.zip) |
| **Firefox Add-on** | Mozilla Firefox | [**`edm-firefox.xpi`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/edm-firefox.xpi) |
| **Release Checksums** | SHA-256 Manifest | [**`SHA256SUMS.txt`**](https://github.com/bytebldr/evo-download-manager/releases/download/v0.1.5/SHA256SUMS.txt) |

**Browser Extension Setup:** Extract `edm-extension-chromium.zip` → open `chrome://extensions` (or `edge://extensions`) → enable **Developer mode** → click **Load unpacked**.

---

## 🛠️ Build from Source

Requires **Rust** (stable), **Node.js** (20+ LTS), and **Visual Studio C++ Build Tools**.

```powershell
git clone https://github.com/bytebldr/evo-download-manager.git
cd evo-download-manager
cd extension && npm install && npm run build && cd ..
cd apps/desktop && npm install && npm run build && cd ../..
.\scripts\build-release.ps1
```

---

## 🔒 Security, Privacy & License

[Architecture](docs/02-new-architecture.md) • [Privacy Policy](PRIVACY.md) • [Security Policy](docs/SECURITY.md) • [Contributing](docs/CONTRIBUTING.md) • [Third-Party Notices](THIRD_PARTY_NOTICES.md) • [GPL-3.0 License](LICENSE)
