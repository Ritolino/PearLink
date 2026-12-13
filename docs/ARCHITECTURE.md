# DropLink — Architecture

> **Stato:** Bozza iniziale pre-codice. La struttura dei moduli e i dettagli del livello di trasporto sono **provvisori fino al superamento del gate della Fase 0** (spike WebRTC `str0m` vs `webrtc-rs`).

## Visione
DropLink trasferisce file di grandi dimensioni (target 20 GB) direttamente peer-to-peer tra due desktop tramite WebRTC DataChannel (ICE + STUN pubblico + DTLS + SCTP), senza server proprietari, relay TURN, account o cloud storage.

## Flusso di Connessione a 2 Codici (Non-Trickle ICE)
1. **Mittente** sceglie il file -> crea la sessione locale, raccoglie i candidati ICE completi (opzionalmente via STUN configurato) ed esporta un **Codice di connessione** compatto (versionato, Base64URL, campi ICE/DTLS essenziali, timestamp di scadenza).
2. L'utente invia il codice al destinatario su un canale esterno scelto da lui.
3. **Destinatario** incolla il codice -> valida formato/versione/scadenza, genera la risposta locale raccogliendo i propri candidati ICE ed esporta un **Codice di risposta**.
4. **Mittente** importa il codice di risposta -> entrambi i peer tentano la connessione diretta via ICE/STUN.
5. A DataChannel aperto, entrambi mostrano il breve **codice di verifica SAS** (`XX-XX-XX`, derivato dalle impronte DTLS dei due peer) per controllo manuale contro intercettazioni sul canale esterno; il destinatario sceglie la cartella e accetta il trasferimento.

*(Se la connessione diretta fallisce per NAT simmetrico, CGNAT o firewall, nessun fallback TURN silenzioso: errore chiaro all'utente.)*

## Separazione dei Moduli (Mappa Provvisoria)
La UI non deve contenere logica di rete, protocollo o I/O su disco.

```text
src/
├── main.rs            # Entrypoint e bootstrap runtime/UI
├── app/               # UI egui/eframe (home, sender, receiver, transfer_view, settings)
├── network/           # Sessione WebRTC, ICE/STUN, DataChannel, SAS
├── signaling/         # Codifica/decodifica compatta, validazione, scadenza
├── transfer/          # Protocollo binario, chunking, backpressure, resume, SHA-256
├── storage/           # Lettura/scrittura streaming (.part), sanificazione path, manifest
├── config/            # Impostazioni portable (Data\ -> fallback %LOCALAPPDATA%\DropLink\)
└── diagnostics/       # Logging strutturato con redazione IP/SDP/codici
```

## Principi del Motore di Trasferimento
- **Protocollo binario versionato:** separazione netta tra frame di controllo e payload dati (`transfer_id`, `chunk_index`, `offset`, `payload_len`, flag di controllo).
- **Chunking e Backpressure:** lettura progressiva dal disco con chunk dimensionati entro `max-message-size` SCTP negoziato (partenza prudente 16–64 KiB, poi tuning); monitoraggio costante del buffer in uscita del DataChannel con coda limitata per mantenere RAM attiva <= 150 MB.
- **Integrità e Scrittura Sicura:** scrittura su `<nomefile>.<ext>.part`; sanificazione rigorosa del nome file (rifiuto path assoluti e path traversal `..`); nessuna sovrascrittura senza consenso esplicito; verifica spazio libero; calcolo SHA-256 in streaming e verifica positiva prima del rename al nome definitivo.
- **Ripresa:** conservazione di `.part` + manifest locale, ma verifica reale dei blocchi su disco alla ripresa; nuovo handshake manuale se la vecchia sessione non è recuperabile.

## Linee Guida UI & Privacy
- Schermata iniziale essenziale: **Invia un file**, **Ricevi un file**, nickname locale facoltativo.
- Schermata trasferimento: nickname peer, nome/dimensione file, barra progresso %, velocità misurata, ETA solo se affidabile, tipo connessione (LAN o Internet diretta), controlli Pausa/Riprendi/Annulla.
- **Nessun indirizzo IP in chiaro** nella UI né nei log ordinari; SDP, candidate ICE e codici completi mai salvati nei log standard.
- Nessun linguaggio tecnico WebRTC (Offer/Answer/SDP/ICE) esposto all'utente finale.
