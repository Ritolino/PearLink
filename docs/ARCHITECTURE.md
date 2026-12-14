# Peralink — Architecture

## Overview
Peralink transfers large files (20 GB target) directly peer-to-peer between two desktop machines over **QUIC (`quinn`) with TLS 1.3 certificate pinning** and **native UDP hole-punching + STUN**, with zero proprietary servers, zero TURN relays, zero accounts, and zero cloud storage.

## 2-Code Connection Flow (`DLO1-` / `DLA1-`)
1. **Sender** selects a file, creates a local session, discovers public/private UDP endpoints (optionally via the configured public STUN server), and exports a compact **Connection Code** (`DLO1-...`, versioned, deflate-compressed, Base64URL, containing endpoints, TLS certificate fingerprint, and a 30-minute expiration timestamp).
2. The user sends the code to the receiver via any external messaging channel.
3. **Receiver** pastes the code (validated for format, version, and expiration), gathers its own UDP endpoints, and exports a **Response Code** (`DLA1-...`).
4. **Sender** imports the response code. Both peers perform coordinated UDP hole-punching (with passive listening on the receiver side to avoid NAT/SPI filtering) and hand over the bound `UdpSocket` to `quinn::Endpoint`.
5. Once the pinned QUIC connection is established, both peers display the **SAS verification code** (`XX-XX-XX`, derived from both TLS certificate fingerprints) and connection type (`LAN` or `Direct Internet`) before starting the transfer.

*(If direct UDP hole-punching fails due to symmetric NAT, restrictive CGNAT, or blocking firewalls, Peralink reports the failure clearly without silent third-party relaying.)*

## Module Separation
The UI layer does not contain network, protocol, or disk I/O logic.

```text
src/
├── main.rs               # Entrypoint and runtime/UI bootstrap (Windows / GUI feature)
├── lib.rs                # Shared library root for tests, FFI, and core modules
├── ffi.rs                # Minimal C-ABI bridge for macOS SwiftUI host (ffi feature)
├── app/                  # egui/eframe UI for Windows (gui feature)
├── network/              # QUIC (quinn), STUN binding, UDP hole-punching, SAS
├── signaling/            # Compact DLO1-/DLA1- encoding/decoding, validation, expiry
├── transfer/             # DLT1 binary protocol, chunking, flow control, resume, SHA-256
├── storage/              # Streaming .part I/O, path sanitization, .part.manifest, disk space
├── config/               # Windows Data\ / %LOCALAPPDATA%\Peralink\ ; macOS Application Support + ~/Downloads
└── diagnostics/          # Structured logging with IP/code redaction

macos/
├── CBridge/              # peralink_core.h + module.modulemap for Swift C interop
└── Sources/              # Native macOS 26+ SwiftUI Liquid Glass UI + AppModel + CoreBridge
```

## Transfer Engine Principles
- **Versioned Binary Protocol (`DLT1`):** strict separation between control frames and payload chunks, configurable chunk size (16–256 KiB, default 256 KiB), `2 MiB` buffered file I/O (`BufReader`/`BufWriter`), `32 MiB` / `16 MiB` QUIC flow-control windows with **BBR** congestion control, and `socket2` UDP socket buffers up to `8 MiB`.
- **Safe Streaming & Integrity:** progressive writing to `<filename>.<ext>.part`; strict filename sanitization (blocking absolute paths and `..` traversal); free disk space verification (`GetDiskFreeSpaceExW` on Windows, `libc::statvfs` on Unix/macOS); streaming SHA-256 verification before atomic rename to the final filename.
- **Verified Resume:** `.part.manifest` stores `quick_sig` (name + size + head/tail), chunk parameters, and `chunks_done` (synced asynchronously via `save_manifest_async` every 5 s); on reconnect, the sender verifies the `.part` length and `prefix_sha256` before resuming missing chunks.

## Privacy & UI Guidelines
- **Zero plain IPs** in the normal UI and standard logs; signaling codes and IPs are redacted in diagnostic exports.
- No internal protocol jargon (SDP/ICE/QUIC internals) exposed to end users.
