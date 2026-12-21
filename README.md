<p align="center">
  <img src="assets/pearlink-icon.png" width="128" height="128" alt="PearLink Icon">
</p>

# PearLink

![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64)-0078D6?logo=windows&logoColor=white)
![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon-0078D6?logo=apple&logoColor=white)
![Engine](https://img.shields.io/badge/Engine-Rust%20%2B%20QUIC%20(quinn)%20%2B%20SwiftUI%20%2F%20egui-7B61FF)
![RAM](https://img.shields.io/badge/Peak%20Transfer%20RAM-~16%20MB-brightgreen)
![CPU](https://img.shields.io/badge/CPU%20Idle-0.0%25-brightgreen)
[![Release](https://img.shields.io/badge/Release-v2.1.1-orange)](https://github.com/Ritolino/PearLink/releases/tag/v2.1.1)
[![License](https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-brightgreen.svg)](LICENSE-MIT)

An **ultra-lightweight, zero-server, privacy-first** peer-to-peer desktop file transfer app for Windows and macOS, built in pure Rust to send multi-gigabyte files directly between two computers across different networks. Designed as a minimalist, portable, zero-cloud alternative to browser-based transfer services, heavy Electron clients, and proprietary relay tools.

[**🇮🇹 Leggi il README in lingua italiana (README.it.md)**](README.it.md)

---

### ⬇️ Download Pre-built App (No Installation Required)

| Platform | Supported Hardware | Package Format | Download Link |
| :--- | :--- | :--- | :--- |
| **🪟 Windows** | 64-bit Windows 10 / 11 | Standalone Portable (.zip) | [**Download PearLink v2.1.1 (.zip)**](https://github.com/Ritolino/PearLink/releases/download/v2.1.1/PearLink-v2.1.1-win-x64.zip) |
| **🍏 macOS** | Apple Silicon (M1 / M2 / M3 / M4 / M5) | Standalone Bundle (.zip) | [**Download PearLink v2.1.1 (.zip)**](https://github.com/Ritolino/PearLink/releases/download/v2.1.1/PearLink-v2.1.1-macOS.zip) |

*Simply download the `.zip`, extract, and run. Zero installer, zero background services, zero configuration required.*

---

## ✨ Features

- **🔒 100% Private, Zero Proprietary Servers & Zero Telemetry**: Bytes travel directly peer-to-peer over encrypted **QUIC (TLS 1.3 with certificate pinning)** with zero cloud storage, zero accounts, zero analytics, zero automatic background updates, and zero administrator privileges.
- **⚡ Ultra-Lightweight (~11 MB Portable Binary) & Streaming Disk I/O**: Built in native Rust (`quinn`) with static linking, bounded memory queues (measured at **16.39 MB peak RAM** during a **2.72 GB** real-Internet transfer at **62.90 MB/s**), **0.0% idle CPU**, and proven on a real-world **~200 GB** single-file transfer across two different home fiber ISPs (Windows ↔ Windows) at **77.37 MB/s** sustained average over **~46 min** (**1.1 s** UDP hole-punch, **SHA-256** verified, zero relay). (`egui`/`eframe` `glow` on Windows, native SwiftUI Liquid Glass on macOS 26+).
- **🔑 Compact 2-Code Manual Signaling (`DLO1-` / `DLA1-`)**: Exchange short, time-limited (30 min) Base64URL connection and response codes via any messaging app you already use—no rendezvous servers and no raw SDP walls of text.
- **🛡️ MITM Protection via SAS (`XX-XX-XX`)**: Both peers verify a short 6-character Short Authentication String derived from their TLS certificate fingerprints before any file data is transferred.
- **⏸️ Verified Resume & Integrity (`DLT1` + `.part.manifest`)**: Progressive writing to `.part` files, strict filename sanitization (blocking path traversal), free-space checks, streaming **SHA-256** verification before final rename, and **Pause / Resume / Cancel** with prefix SHA-256 verification on reconnect.
- **🕵️ IP-Free UI & Redacted Diagnostics**: Never displays raw IP addresses in the normal UI or standard logs; exported diagnostic reports automatically redact IPs and signaling codes.
- **🎒 True Portable Mode**: On Windows, stores configuration in a local `Data\` folder next to the executable (automatically falling back to `%LOCALAPPDATA%\PearLink\` on read-only paths). On macOS, stores configuration in `~/Library/Application Support/PearLink/` and saves incoming files in `~/Downloads` (configurable in Settings).

---

## 🧭 How It Works (2-Code Flow)

1. **Sender** selects or drops a file and clicks **Generate Connection Code** (`DLO1-...`), then sends it to the receiver over any chat or email.
2. **Receiver** pastes the code, chooses a destination folder, and generates a **Response Code** (`DLA1-...`) to send back.
3. **Sender** pastes the response code; both peers perform direct UDP hole-punching and establish a pinned **QUIC** connection.
4. Both peers compare the **SAS verification code** (`XX-XX-XX`), confirm, and transfer the file directly with live progress, speed, and connection type (`LAN` or `Direct Internet`).

> **Honest Network Limits:** PearLink uses **no TURN relay servers** and **no UPnP/NAT-PMP**. If both peers are behind strict symmetric NAT, restrictive CGNAT, or blocking corporate firewalls, a direct P2P connection cannot be established and PearLink will report this clearly rather than silently relaying your files through third-party servers. Also note that any direct P2P connection exposes your public IP address to your peer (and to the optional user-configured public STUN server), even though the UI and logs never display it.

---

## 📊 PearLink vs. Other Alternatives

| Feature / Metric | 🪟🍏 **PearLink** | **LocalSend** | **Croc / Magic Wormhole** | **Browser / Cloud Services** |
| :--- | :--- | :--- | :--- | :--- |
| **Transfer RAM Footprint** | **~16 MB** *(streaming)* | ~80 – 150 MB *(Flutter)* | ~25 – 60 MB *(CLI/Go/Python)* | **~250 – 600+ MB** *(Browser tab)* |
| **Relative Memory Overhead** | **Baseline (0%)** | **+400% to +840%** *(5× to 9×)* | **+55% to +275%** *(1.5× to 3.7×)* | **+1,450% to +3,650%** *(15× to 37×)* |
| **Works Across Different Networks** | **Yes** *(Direct UDP + STUN)* | No *(LAN / same Wi-Fi only)* | Yes *(via public relay servers)* | Yes *(via cloud servers)* |
| **Proprietary / Relay Servers** | **0 (Direct P2P only)** | 0 (LAN) | Public relay server | Cloud storage + accounts |
| **Portable Single Binary** | **Yes (~11 MB)** | Installer / App bundle | CLI only | Web app |
| **Encryption & MITM Check** | **QUIC TLS 1.3 + SAS** | HTTPS (LAN) | PAKE | Server-mediated TLS |

---

## 💻 System Requirements

| Specification | Windows | macOS |
| :--- | :--- | :--- |
| **Operating System** | Windows 10 / 11 (64-bit) | macOS 26+ (Tahoe or newer) |
| **Architecture** | `x86_64` | Apple Silicon (`arm64`) |
| **Memory Footprint** | ~16 MB active transfer / <= 60 MB idle | Native Rust core + SwiftUI Liquid Glass |
| **Permissions** | Standard user account (Zero admin, portable) | Standard user account (Zero root, Local Network prompt for LAN) |

---

## ❓ Frequently Asked Questions

**What makes PearLink different from WeTransfer, Snapdrop, or Wormhole?**  
PearLink never uploads your files to cloud storage and never routes your bytes through third-party relay servers. Unlike browser tools that hit RAM limits on multi-gigabyte files, PearLink streams directly from disk to disk over QUIC with bounded memory, making **200 GB+** transfers practical without servers or accounts.

**How does PearLink achieve such low memory and CPU usage?**  
PearLink is written in pure Rust using `quinn` for QUIC transport (with BBR pacing and `socket2` UDP buffer tuning) and native platform UIs (`egui`/`eframe` `glow` on Windows, SwiftUI Liquid Glass on macOS 26+). Files are never loaded into RAM: they are read and written in configurable chunks (256 KiB default) with bounded backpressure queues and streaming SHA-256 hashing.

**Does PearLink require administrator privileges, port forwarding, or background services?**  
No. On Windows it runs as a single portable `.exe` with zero installers, zero background daemons, and zero UPnP router modifications; your only OS prompt may be Windows Firewall for UDP. On macOS, it runs as a standalone `.app` (zero root, zero background services) and may show the standard macOS Gatekeeper notice on first launch (because it is ad-hoc signed without a paid Apple Developer ID: open via **System Settings → Privacy & Security → Open Anyway**) plus a Local Network permission prompt for LAN transfers.

**Why did a connection fail on mobile hotspot or corporate Wi-Fi?**  
Because PearLink refuses to silently relay your files through third-party TURN servers, certain restrictive carrier-grade NATs (symmetric CGNAT) or strict firewalls block direct UDP hole-punching. Switching one peer to a standard home/fiber connection usually resolves it.

---

## 🐳 Self-Hosted Rendezvous Mode (v2.0.0)

Prefer to skip copying long `DLO1-` / `DLA1-` codes? You can host your own lightweight **`pearlink-server`** (~10 MB RAM, zero database, zero disk persistence) and pair with friends using a **6-digit code** (e.g. `482-915`).

- **Signaling only:** `pearlink-server` only matches the 6-digit room and relays the compressed handshake over WebSocket. **Zero file bytes** ever touch your server — transfers remain 100% direct P2P over QUIC.
- **Quickstart & updates (Docker Compose / GHCR):**
  ```bash
  docker compose pull && docker compose up -d
  ```
- **Environment variables:** `PEARLINK_PORT` (`8787`), `PEARLINK_TOKEN` (optional Pre-Shared Key, recommended in `.env`), `PEARLINK_TTL_SECS` (`300`), `PEARLINK_MAX_ROOMS` (`256`), `PEARLINK_MAX_CONNECTIONS` (`10`), `PEARLINK_TRUST_CLOUDFLARE` (`true`), `PEARLINK_MAX_FAILED_ATTEMPTS` (`3`, permanent IP/token ban), `PEARLINK_STUN_ENABLED` (`false`), `PEARLINK_STUN_PORT` (`3478`), plus optional internal-only stats/dashboard/user-management (`PEARLINK_LOG=false`, `PEARLINK_DASHBOARD=false`, `PEARLINK_USER_MANAGEMENT=false`, `PEARLINK_AUTO_SUSPEND_MULTI_IP=false`, `PEARLINK_ADMIN_PORT=8788`, `PEARLINK_LOG_RETENTION_DAYS=7`).
- Put it behind any TLS reverse proxy (Caddy, Nginx, Traefik, Cloudflare Tunnel) for `wss://`, or use `ws://` directly on LAN / Tailscale, then switch **Connection Mode → Self-Hosted Server** in **Settings**. See the [**Self-Hosting Guide**](docs/SELF_HOSTING.md) for `.env`, `read_only: true` + `./data:/data`, port isolation (`8787` vs `8788`), Cloudflare Tunnel setup, and `curl` verification.

---

## 📚 Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Self-Hosting Guide](docs/SELF_HOSTING.md)
- [Brand Guidelines](docs/BRAND_GUIDELINES.md)
- [Decisions & Known Risks](docs/DECISIONS_AND_BUGS.md)
- [Windows Portable & AV Checklist](docs/RELEASE_AV_CHECKLIST.md)
- [Changelog](CHANGELOG.md)

---

## 💡 About this Project & Disclaimer

This project was conceived, designed, and tested by [@Ritolino](https://github.com/Ritolino). Special thanks to **Natalowski** and **Robbo** for suggesting the name **PearLink**.

> **Full Disclosure:** I am not a professional software engineer or UI/UX designer — I'm a passionate tech enthusiast! This application was architected, written, and refined through human-AI pair programming using Google Antigravity powered by Gemini 4.
>
> My primary contribution has been the initial concept, iterative testing, UI/UX design, feature scoping, and real-world verification on Windows hardware (including multi-gigabyte P2P transfers across different home ISPs, QUIC UDP hole-punching, verified `.part` resume, and complete bilingual documentation).
>
> Because of this, suggestions, code reviews, and Pull Requests to improve the codebase, optimize dependencies, or enhance software architecture are warmly welcomed and appreciated!

---

## 📄 License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
