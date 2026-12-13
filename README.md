# DropLink

[Leggi in italiano](README.it.md)

> **Status: Pre-alpha / Design Phase** — No runnable build exists yet. The project is currently at Phase 0 (P2P connectivity spike).

DropLink is a lightweight, portable, open-source Windows desktop app (built in Rust) designed to transfer large files (20 GB test target) **directly peer-to-peer** between two people on different networks — without proprietary servers, cloud storage, or accounts.

## What DropLink Does (Planned v1.0)
- **Direct P2P file transfer** over WebRTC DataChannel (ICE + DTLS + SCTP) with streaming disk I/O and SHA-256 verification.
- **Manual 2-code signaling:** exchange a connection code and a response code through any messaging app you already use, plus a short verification code (SAS) to confirm you are talking to the intended peer.
- **Portable Windows x64 executable:** distributed as a `.zip` archive with no installer, no background services, no autostart, and no telemetry.

## What DropLink Does NOT Do (And Honest Limits)
- **No cloud storage, no accounts, no proprietary servers:** bytes move directly between sender and receiver.
- **No hidden TURN relay & no UPnP:** DropLink does not modify router settings and does not silently relay files through third-party servers. Because of this, **some network combinations (strict symmetric NAT, CGNAT, or restrictive firewalls) will fail to connect directly**, and the app will report that clearly.
- **Not an anonymity tool:** a direct P2P connection reveals your public IP address to your peer, and the configured public STUN server (when enabled) can also see your public IP. DropLink hides raw IPs from its normal UI and standard logs, and text codes are encoded (not encrypted) temporary invites.

## Documentation
- [Architecture](docs/ARCHITECTURE.md)
- [Decisions & Known Risks](docs/DECISIONS_AND_BUGS.md)
- [Windows Portable & AV Checklist](docs/RELEASE_AV_CHECKLIST.md)
- [Changelog](CHANGELOG.md)

## License
Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
