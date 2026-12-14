# Changelog

All notable changes to DropLink will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased] (WIP)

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
- Phase 4 Windows portable packaging & hardening: multi-res `resources/droplink.ico`, PE `VersionInfo` (`Ritolino`, zero PII) via `build.rs` (`winresource`), `scripts/package-release.ps1`, and `.github/workflows/release.yml` CI release workflow.
- Rebranded project to **Peralink** (`peralink.exe`, `assets/brand/`, `docs/BRAND_GUIDELINES.md`, multi-res `resources/peralink.ico`, Friendly Tech palette `#0057FF` / `#2979FF` / `#0A1628` / `#F5F8FF`).
