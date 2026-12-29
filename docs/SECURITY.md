# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :--- |
| `0.2.x` | Yes |
| `< 0.2.0` | No (upgrade to latest release) |

---

## Reporting a Vulnerability

If you discover a security vulnerability in **Evo Download Manager (EDM)** (`https://github.com/bytebldr/evo-download-manager`), please report it privately rather than opening a public issue:

1. Use **GitHub Security Advisories** ("Report a vulnerability" on the repository's **Security** tab).
2. Include a clear description, reproduction steps, affected component (desktop app, native messaging host, or browser extension), and potential impact.

We aim to acknowledge reports within 72 hours and provide a fix or mitigation plan promptly.

---

## Security Architecture Highlights

- **Local-Only IPC**: The desktop WebSocket (`127.0.0.1:14370`) and HTTP bridge (`127.0.0.1:8998`) bind to loopback only, enforce exact `Host:port` and allowed extension `Origin` checks, and use constant-time token verification (`subtle`).
- **Path & Execution Safety**: File paths are canonicalized and containment-checked; dangerous executable extensions are not auto-executed directly; Mark-of-the-Web (`ZoneId=3`) strips query tokens and CRLF/NUL.
- **Update Integrity**: OTA updates verify HTTPS-only pinned-DNS release URLs, version monotonicity, size limits (`1 MB..=250 MB`), `SHA256SUMS`/`.sha256` checksums, and PE/`WinVerifyTrust` (`WTD_REVOKE_WHOLECHAIN`). **Note:** `SHA256SUMS` is fetched from the same GitHub release without a pinned Ed25519/Minisign key yet, and unsigned builds currently emit a warning on `TRUST_E_NOSIGNATURE`.
