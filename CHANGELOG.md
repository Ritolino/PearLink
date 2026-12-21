# Changelog

All notable changes to PearLink will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.1.1] — 2026-12-21 (Zero-PII Hardening, Diagnostic Logs & Dashboard Polish)

### Security & Hardening (Zero-PII)
- **Build & Packaging Hardening (`.github/workflows/release.yml`, `scripts/package-macos.sh`):** added Windows `RUSTFLAGS` `--remap-path-prefix`, macOS Swift `-debug-prefix-map` / `-file-prefix-map` + `strip -x` + post-build `/Users/` check, and unified `SHA256SUMS.txt` covering macOS & Windows archives.
- **Documentation & History Cleanup (`docs/DECISIONS_AND_BUGS.md`, `spike/ISTRUZIONI.txt`, Git history):** neutralized third-party tool mentions and cleaned Git history (`main`, `v1.0.0`, `v2.0.0`) to remove legacy local path references.
- **Legacy Release Cleanup:** older release binary assets (`v1.0.0`, `v2.0.0`) replaced with Zero-PII hardened `v2.1.1` builds.

### Added
- **Opt-in per-transfer diagnostic log switch in Settings (Windows & macOS parity):** optional toggle (`transfer_logs_enabled`, off by default) to automatically save redacted per-transfer session logs (`pearlink-YYYYMMDD-HHMMSS-<role>-<outcome>.log`) in `Logs/` next to the executable (or `data_dir/Logs` fallback), with editable `log_dir` path, `Browse...`, and `Open folder` controls.

### Changed
- **Internal Dashboard Visual Polish (`server/src/dashboard.html`):** refined the LAN admin dashboard with a neutral graphite dark ramp, hairline borders, unified KPI strip, sentence-case headings/labels, right-aligned `tabular-nums` numeric columns, inline SVG icons replacing emojis (`trash`, `alert`), nested radii, and removed radial background glow and colored box shadows while preserving the `#2979ff` accent and all functionality.

### Planned (To Implement)
- **Multi-file & folder sharing:** send entire folders or multiple selected files in a single session while preserving directory structure, bounded-RAM streaming, and SHA-256 verification.
- **Future backlog:** optional `.drop` code file import/export, Multipath QUIC evaluation, strictly opt-in user-configured TURN support, mobile companion (iOS / Android), and optional Microsoft Store (MSIX) packaging.

## [2.1.0] — 2026-12-16 (Fast Resume Verification, Server Diagnostics & GHCR Docker)

### Added
- **Prebuilt Multi-Arch Docker Image (`ghcr.io/ritolino/pearlink-server`):** added `image: ghcr.io/ritolino/pearlink-server:latest` in `docker-compose.yml` and `.github/workflows/docker-server.yml` (multi-arch `linux/amd64` + `linux/arm64` published automatically on `v*` tags) so existing deployments can update via `docker compose pull && docker compose up -d`.
- **Dashboard Transfer Details, Deletion & Failure Diagnostics (`pearlink-server` + client `SelfHosted` telemetry):**
  - Added partial byte/speed/duration reporting even when a transfer is cancelled or fails (`src/app/mod.rs`, `src/ffi.rs`, `src/network/rendezvous.rs`).
  - Added distinct transfer outcome statuses in `StatsStore` and `server/src/dashboard.html`: **`OK`**, **`OK*`** (completed after resume, `resumed_from > 0`), **`CANCELLED`** (stopped by user/peer), and **`FAILED`**.
  - Attached redacted diagnostic logs (`DiagnosticLog::export_text()`, free of IPs/ports/tokens/codes) from sender and/or receiver **only on failed transfers** (`!ok && !cancelled`), with inline preview and `.txt` download (`GET /api/logs/{id}/diag/{side}`) inside an expandable detail sub-row when clicking any transfer.
  - Added per-entry log deletion (`DELETE /api/logs/{id}` + trash button) and `dd/mm/yy HH:mm:ss` local timestamp formatting in `server/src/dashboard.html`.

### Changed
- **Fast Parallel Resume Verification & Live Progress (Windows & macOS parity):** replaced per-chunk async prefix hashing with a `4 MiB` synchronous `spawn_blocking` reader (`hash_prefix_blocking`), added `ControlMsg::ResumeVerifying` so sender and receiver hash existing `.part` data in parallel instead of sequentially, and added a live `"Verifying existing data before resume..."` progress bar + byte counter on both peers.
- **Partial Transfer Stats, Distinct Statuses & Error-Only Diagnostics (`pearlink-server` & Client):** updated `ClientMsg::ReportTransfer` (`TransferReportPayload` in `src/network/rendezvous.rs`, `src/app/mod.rs`, `src/ffi.rs`) and `pearlink-server` to report partial bytes/speed/duration on stop or failure, distinguish `OK` / `OK*` (resumed) / `CANCELLED` / `FAILED`, and attach redacted `DiagnosticLog::export_text()` only on real failures (`!ok && !cancelled`).

### Fixed
- **Single-Entry Transfer Accounting (`pearlink-server`):** linked sender and receiver `ReportTransfer` receipts with a shared `transfer_id` (`ConsumedReceipt`), merged paired reports into one `Sender → Receiver` row in `StatsStore` and `server/src/dashboard.html` so `Transfers` and `Total Volume` are no longer double-counted, and automatically coalesced legacy unpaired `transfers.jsonl` duplicates on startup (while keeping per-user `Sent` / `Received` stats accurate).
- **Byte-Weighted Average Speed (`pearlink-server`):** switched global and per-user `avg_speed_mb_s` in `StatsStore` and `SecurityStore` to byte-weighted averages ignoring `< 1 MiB` transfers when larger transfers exist, so tiny files (e.g., a few KB) no longer skew sustained throughput stats.

## [2.0.0] — 2026-12-15 (Self-Hosted Rendezvous, Hardening & Icon V3)

### Added
- **Self-Hosted Rendezvous Server (`pearlink-server`):** lightweight RAM-only signaling crate (`server/`) + multi-stage `Dockerfile` and `docker-compose.yml` with 6-digit numeric pairing codes (`XXX-XXX`), configurable TTL (`PEARLINK_TTL_SECS`), per-IP rate limiting, 3-attempt lockout, optional `PEARLINK_TOKEN` Pre-Shared Key, and optional built-in RFC 5389 UDP STUN responder (`PEARLINK_STUN_ENABLED`).
- **6-Digit Rendezvous Mode (Windows & macOS parity):** `ConnectionMode::SelfHosted`, `server_url`, `server_token`, and opt-in `auto_accept` in `AppConfig`, WebSocket rendezvous client (`src/network/rendezvous.rs`) with automatic QUIC handover, C-ABI FFI bindings (`src/ffi.rs`, `pearlink_core.h`), Settings Server configuration + connection test, and simplified 6-digit Home flow.
- **Opt-In Server Logging & Internal Admin Dashboard (`pearlink-server`):** added `PEARLINK_LOG=false`, `PEARLINK_DASHBOARD=false`, `PEARLINK_LOG_RETENTION_DAYS=7`, and internal-only admin listener (`PEARLINK_ADMIN_PORT=8788` serving `/api/stats`, `/api/logs`, `/api/settings`, `/dashboard`) paired with a zero-disk, fire-and-forget client transfer summary in `SelfHosted` mode.
- **Enriched Redacted Diagnostics (`Export diagnostics`):** added `[HH:MM:SS]` UTC timestamps and redacted STUN, UDP hole-punch (`pings_sent`/`pings_rx`/`pongs_rx`), QUIC handshake, and rendezvous telemetry across both 2-Code and Server modes (never logging IPs, ports, or signaling codes).
- **Server Security Hardening & Opt-In User Management (`pearlink-server`):** added concurrent WebSocket connection cap (`PEARLINK_MAX_CONNECTIONS=10`), strict Cloudflare `CF-Connecting-IP` trust (`PEARLINK_TRUST_CLOUDFLARE=true`), permanent IP + friend-token ban after `3` failed pairing attempts with 1-click dashboard unblock, one-time transfer report receipts + 5,000-line disk log cap, and opt-in **Users & Multi-Token** dashboard (`PEARLINK_USER_MANAGEMENT=false` default) with multi-IP anomaly alerts and optional auto-suspend.
- **Self-Hosting Guide & Dashboard LAN Polish:** added [`docs/SELF_HOSTING.md`](docs/SELF_HOSTING.md) (`.env` secrets, `read_only: true` with `./data:/data`, `8787`/`8788` port isolation, Cloudflare Tunnel setup, Master vs. Friend tokens, `curl` checks), updated `docker-compose.yml` + `.gitignore`, and refined `server/src/dashboard.html` (pill switches, segmented tabs, translucent cards, and `document.execCommand("copy")` fallback for HTTP LAN).
- **Interrupted Transfers History & Partial Cleanup (macOS & Windows parity):** added a compact `Interrupted transfers` card on `Home` (shown only when non-empty, capped at the last 3 entries) with `Resume` + `Remove` for failed/cancelled outgoing sends (`interrupted_sends.json` in `data_dir`, keeping the original file untouched) and `Delete` for partial incoming downloads (`.part` + `.part.manifest` in `download_dir`), plus a `Delete partial file` button on the `Transfer failed` screen.

### Changed
- **Icon & Brand Mark Redesign:** replaced the uniform-width orbital ring with a dynamic, tapered crescent swoosh on a true rotated ellipse that fuses seamlessly with the upper pear body (single clean curved slit underneath, smooth rounded bottom); regenerated all vector assets (`assets/brand/*.svg`, `assets/brand/pearlink-brand-sheet.html`) and raster/binary icons (`assets/pearlink-icon.png`, `assets/pearlink-icon-128.rgba`, `resources/pearlink.ico`, `resources/pearlink.icns`).
- **Transfer Card & Header UI Polish (Windows & macOS parity):** balanced Transfer card layout with right-aligned `Pause/Resume` & `Cancel` buttons, prominent top-right percentage / SAS badge, `Sending → <peer>` / `Receiving ← <peer>` status header with `Anonymous` fallback, and vertically centered header icon on Windows.
- **Settings & Pairing UX Parity (Windows & macOS):** unified `Connection Mode` selector (`Direct 2-Code` ↔ `Self-Hosted Server`) to use the animated sliding pill control, and automatically cleared used receive/connection codes (`shortCodeInput` / `remoteCodeInput`) on transfer start, completion, and reset.
- **Real-World ~200 GB Direct Internet Benchmark:** validated sustained streaming on a **~200 GB** single-file transfer across two different home fiber ISPs (Windows ↔ Windows) at **77.37 MB/s** average over **~46 min** (**1.1 s** UDP hole-punch, **SHA-256** verified, zero relay).

### Fixed
- **Windows UI & Cancellation Propagation:** vertically centered single-line `TextEdit` inputs (including the 6-digit Home pairing field), enforced a `5 s` QUIC idle timeout (`2 s` keep-alive) + immediate `conn.close()`, made `send_file_with_control`/`receive_file_with_control` waits cancel-aware via `tokio::select!`, and unblocked `WaitingAccept` on receiver when the sender cancels (`"Transfer cancelled by sender."`).
- **Bidirectional Pause Notification & Server-Mode Error Navigation (macOS & Windows parity):** added `spawn_pause_sync` over QUIC uni-streams so pausing on either peer immediately displays `"Paused by <peer> (only they can resume)"` on the remote side with its `Pause` button disabled (leaving `Cancel` active), and made `Go back` from `Transfer failed` in `SelfHosted` server mode return directly to `Home`.

## [1.0.0] — 2026-12-14 (Initial Cross-Platform Release)

### Added
- Initial Day-1 project scaffolding and directory layout (`src/`, `resources/`, `scripts/`, `assets/`, `docs/`).
- Project documentation: `README.md`, `README.it.md`, `docs/ARCHITECTURE.md`, `docs/DECISIONS_AND_BUGS.md`, `docs/RELEASE_AV_CHECKLIST.md`.
- `.gitignore` and dual licensing (`LICENSE-MIT`, `LICENSE-APACHE`).
- Phase 0 `webrtc-rs` (`0.21.3`) P2P transfer spike in `spike/` and packaging helper `scripts/package-spike.ps1`.
- Phase 0 M2 `str0m` (`0.26.0`, `rust-crypto`) engine in `spike/` with native STUN binding, NAT keepalive, and non-IP UDP tx/rx diagnostics.
- Phase 0 Plan B `quinn` (`0.11.12`, QUIC + TLS 1.3 cert pinning) over native UDP hole-punching in `spike/src/engine_quinn.rs`.
- Phase 1 core engine in `src/` (`config`, `diagnostics`, `signaling`, `storage`, `transfer` binary protocol `DLT1`, `network` QUIC/`quinn`), CRT static build, and 10 unit/integration tests.
- Phase 2 transfer resume support in `src/storage/manifest.rs` and `src/transfer/mod.rs` (`.part.manifest`, `quick_sig`, prefix SHA-256 verification, and 2 automated resume tests).
- Phase 3 desktop GUI in `src/app/` (`egui`/`eframe 0.38.0` `glow` backend, `rfd`, `arboard`) with Send/Receive flows, drag & drop, SAS verification, Pause/Resume/Cancel controls, Light/Dark/System theme, and redacted diagnostics export.
- Phase 4 Windows portable packaging & hardening: multi-res `resources/pearlink.ico`, PE `VersionInfo` (`Ritolino`, zero PII) via `build.rs` (`winresource`), `scripts/package-release.ps1`, and `.github/workflows/release.yml` CI release workflow.
- Friendly Tech visual identity (`pearlink.exe`, `assets/brand/`, `docs/BRAND_GUIDELINES.md`, multi-res `resources/pearlink.ico`, palette `#0057FF` / `#2979FF` / `#0A1628` / `#F5F8FF`).
- macOS 26+ (Apple Silicon `arm64`) hybrid port: shared Rust static core (`src/ffi.rs`, `macos/CBridge/pearlink_core.h`, `libc::statvfs` disk-space check, `~/Library/Application Support/PearLink/`, default `~/Downloads`) + native SwiftUI Liquid Glass UI (`macos/Sources/`), `resources/pearlink.icns`, `resources/Info.plist`, and `scripts/package-macos.sh` producing ad-hoc signed `PearLink.app` `.zip`.
- Prefer active wired Ethernet over Wi-Fi on macOS (`find_preferred_ethernet_ipv4` via `getifaddrs` + `networksetup`) and reset initial speed sampling baseline on auto-resume (macOS + Windows parity).
- Enabled QUIC **BBR** congestion control (`BbrConfig`), `socket2` UDP socket buffers up to 8 MiB, 32/16 MiB QUIC windows, LAN endpoint priority over NAT hairpinning, 256 KiB default chunks, 2 MiB `BufReader`/`BufWriter` disk buffers, and non-blocking `save_manifest_async` (5 s interval) to stabilize Gigabit LAN and fiber throughput.
- Added `"Waiting for receiver confirmation"` state with visible SAS verification code on the sender side while awaiting receiver acceptance (macOS SwiftUI + Windows `egui` parity).
- Windows UI text clarity tuning for 2K OLED and IPS displays (`Segoe UI` / `Consolas` native font loading, pixel-snapped hinting with `subpixel_binning = false`, integer text scale, softer `#E8EEF8` / `#F5F8FF` dark-mode text contrast).
