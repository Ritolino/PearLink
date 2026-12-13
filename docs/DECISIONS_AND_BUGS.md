# DropLink — Decisions & Bugs

## Architecture & Product Decisions

- **DEC-001 (2026-12-13) — Linguaggio unico Rust e layout single-platform Windows:** Si parte con struttura single-platform Windows 10/11 x64 in Rust. Il core P2P/transfer/integrity in Rust è riutilizzabile direttamente per un futuro build macOS (con `egui` o UI SwiftUI via UniFFI), evitando riscritture. `IMPLEMENTAZIONI.md` verrà introdotto solo all'avvio del supporto macOS.
- **DEC-002 (2026-12-13) — Distribuzione portable `.zip` senza installer:** GitHub Releases con eseguibile portable `DropLink.exe` in `.zip`, nessun installer, nessun servizio/driver/avvio automatico. Dati e config in `Data\` accanto all'exe, con fallback automatico su `%LOCALAPPDATA%\DropLink\` se la directory non è scrivibile.
- **DEC-003 (2026-12-13) — Motore WebRTC DataChannel e candidati Fase 0:** Usare WebRTC DataChannel (ICE/STUN/DTLS/SCTP) per il trasferimento diretto. In Fase 0 confrontare **`str0m`** vs **`webrtc-rs`** (entrambi Rust puro); `libdatachannel` solo come ripiego se entrambi falliscono. `quinn` (QUIC + hole punching manuale) resta piano B nel backlog.
- **DEC-004 (2026-12-13) — Codici manuali compatti con scadenza:** Scambio manuale a 2 codici testuali versionati in Base64URL contenenti solo i campi essenziali (credenziali ICE, impronta DTLS, candidati, timestamp di scadenza) al posto dell'SDP grezzo (~200 char vs ~800). Base64URL non è cifratura: i codici vanno trattati come inviti temporanei privati e legati alla singola sessione aperta.
- **DEC-005 (2026-12-13) — Codice di verifica SAS nell'MVP:** Mostrare a entrambi i peer un codice breve di conferma (es. `4F-92-AC`) derivato dalle due impronte DTLS, da confrontare a voce/chat per rilevare eventuali manomissioni sui codici scambiati.
- **DEC-006 (2026-12-13) — Zero TURN, zero relay nascosti, zero UPnP:** In v1.0 nessun server proprietario, nessun relay TURN e nessuna apertura automatica porte router (UPnP/NAT-PMP). Se la connessione diretta fallisce, informare chiaramente l'utente del limite di rete senza fallback silenziosi.
- **DEC-007 (2026-12-13) — Licenza doppia `MIT OR Apache-2.0`:** Adottata la doppia licenza standard dell'ecosistema Rust.
- **DEC-008 (2026-12-13) — UI `egui`/`eframe` con preferenza `glow`:** Preferire inizialmente il backend `glow` rispetto a `wgpu` per contenere RAM a riposo (<= 60 MB) e dimensione binario (<= 15 MB); scelta da confermare su prototipo reale.
- **DEC-009 (2026-12-13) — Zero telemetria, zero auto-update, zero background:** Nessun traffico di rete fuori dalle sessioni attive dell'utente (salvo richieste STUN verso l'endpoint configurato durante la connessione).

---

## Rischi Noti (da validare)
- **NAT/CGNAT e firewall:** STUN non garantisce la connessione diretta su tutte le reti (es. doppio NAT simmetrico o CGNAT restrittivo).
- **Matrice WebRTC su Windows:** maturità, gestione ICE non-trickle, limiti SCTP `max-message-size` e backpressure reale tra `str0m` e `webrtc-rs`.
- **Dimensione codici reali:** numero di interfacce virtuali/VPN sul PC che può gonfiare i candidati ICE nel codice testuale.
- **Ripresa dopo interruzione:** la connessione WebRTC non si riprende da sola dopo chiusura app; richiede verifica reale dei blocchi `.part` e nuovo scambio codici.
- **STUN pubblico:** disponibilità, rate limit e policy degli endpoint pubblici di terze parti.
- **Falsi positivi AV / SmartScreen:** eseguibili Rust nuovi non firmati con code-signing certificate su Windows possono attivare avvisi SmartScreen (mitigazione in `RELEASE_AV_CHECKLIST.md`).

---

## Bug
*(Nessun bug aperto — fase pre-codice.)*
