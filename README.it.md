<p align="center">
  <img src="assets/pearlink-icon.png" width="128" height="128" alt="Icona PearLink">
</p>

# PearLink

![Platform](https://img.shields.io/badge/Windows-10%20%2F%2011%20(x64)-0078D6?logo=windows&logoColor=white)
![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon-0078D6?logo=apple&logoColor=white)
![Engine](https://img.shields.io/badge/Engine-Rust%20%2B%20QUIC%20(quinn)%20%2B%20SwiftUI%20%2F%20egui-7B61FF)
![RAM](https://img.shields.io/badge/RAM%20Picco%20Trasferimento-~16%20MB-brightgreen)
![CPU](https://img.shields.io/badge/CPU%20a%20Riposo-0.0%25-brightgreen)
[![Release](https://img.shields.io/badge/Release-v2.1.1-orange)](https://github.com/Ritolino/PearLink/releases/tag/v2.1.1)
[![License](https://img.shields.io/badge/Licenza-MIT%20%2F%20Apache--2.0-brightgreen.svg)](LICENSE-MIT)

Un'applicazione desktop peer-to-peer **ultra-leggera, senza server e privacy-first** per Windows e macOS, scritta in Rust puro per trasferire file multi-gigabyte direttamente tra due computer su reti diverse. Progettata come alternativa minimalista, portabile e senza cloud ai servizi web di trasferimento, ai client Electron pesanti e ai tool con relay proprietari.

[**🇬🇧 Read the README in English (README.md)**](README.md)

---

### ⬇️ Download App Precompilata (Nessuna Installazione Richiesta)

| Piattaforma | Hardware Supportato | Formato Pacchetto | Link Download |
| :--- | :--- | :--- | :--- |
| **🪟 Windows** | Windows 10 / 11 (64-bit) | Portable Standalone (.zip) | [**Scarica PearLink v2.1.1 (.zip)**](https://github.com/Ritolino/PearLink/releases/download/v2.1.1/PearLink-v2.1.1-win-x64.zip) |
| **🍏 macOS** | Apple Silicon (M1 / M2 / M3 / M4 / M5) | Bundle Standalone (.zip) | [**Scarica PearLink v2.1.1 (.zip)**](https://github.com/Ritolino/PearLink/releases/download/v2.1.1/PearLink-v2.1.1-macOS.zip) |

*Scarica semplicemente il file `.zip`, estrai e avvia. Zero installer, zero servizi in background, zero configurazione richiesta.*

---

## ✨ Caratteristiche Principali

- **🔒 100% Privato, Zero Server Proprietari & Zero Telemetria**: I byte viaggiano direttamente peer-to-peer su **QUIC cifrato (TLS 1.3 con certificate pinning)** senza cloud storage, account, analytics, aggiornamenti automatici in background o privilegi di amministratore.
- **⚡ Ultra-Leggero (Eseguibile Portable ~11 MB) & Streaming su Disco**: Scritto in Rust nativo (`quinn`) con linking statico, code di memoria limitate (misurati **16.39 MB di RAM di picco** durante un trasferimento reale su Internet da **2.72 GB** a **62.90 MB/s**), **0.0% CPU a riposo**, e validato su un trasferimento reale su Internet di un singolo file da **~200 GB** tra due diversi operatori in fibra domestica (Windows ↔ Windows) a **77.37 MB/s** medi sostenuti in **~46 min** (**1.1 s** UDP hole-punch, verifica **SHA-256** OK, zero relay). (`egui`/`eframe` `glow` su Windows, SwiftUI Liquid Glass nativo su macOS 26+).
- **🔑 Signaling Manuale Compatto a 2 Codici (`DLO1-` / `DLA1-`)**: Scambia codici Base64URL brevi e a scadenza temporale (30 min) tramite qualsiasi app di messaggistica già in uso—nessun server di rendezvous e nessun blocco SDP grezzo.
- **🛡️ Protezione MITM tramite SAS (`XX-XX-XX`)**: Entrambi i peer confrontano un breve codice di verifica a 6 caratteri esadecimali derivato dalle impronte dei certificati TLS prima che qualsiasi dato del file venga trasferito.
- **⏸️ Ripresa Verificata & Integrità (`DLT1` + `.part.manifest`)**: Scrittura progressiva su file `.part`, sanificazione rigorosa dei nomi file (blocco path traversal), controllo spazio libero su disco, verifica **SHA-256** in streaming prima del rename finale e **Pausa / Riprendi / Annulla** con verifica SHA-256 del prefisso alla riconnessione.
- **🕵️ Interfaccia Senza IP & Diagnostica Redatta**: Non mostra mai gli indirizzi IP in chiaro nella UI normale o nei log standard; l'export della diagnostica oscura automaticamente IP e codici di signaling.
- **🎒 Vera Modalità Portable**: Su Windows salva la configurazione nella cartella locale `Data\` accanto all'eseguibile (con fallback automatico su `%LOCALAPPDATA%\PearLink\` se il percorso è in sola lettura). Su macOS salva la configurazione in `~/Library/Application Support/PearLink/` e i file ricevuti in `~/Downloads` (modificabile nelle impostazioni).

---

## 🧭 Come Funziona (Flusso a 2 Codici)

1. Il **Mittente** seleziona o trascina un file e genera un **Codice di connessione** (`DLO1-...`), inviandolo al destinatario tramite chat o email.
2. Il **Destinatario** incolla il codice, sceglie la cartella di destinazione e genera un **Codice di risposta** (`DLA1-...`) da restituire al mittente.
3. Il **Mittente** incolla il codice di risposta; entrambi i peer eseguono l'UDP hole-punching diretto e stabiliscono una connessione **QUIC** con pinning del certificato.
4. Entrambi confrontano il **codice di verifica SAS** (`XX-XX-XX`), confermano e avviano il trasferimento con progresso, velocità e tipo di connessione (`LAN` o `Internet diretta`).

> **Limiti di Rete Onesti:** PearLink **non usa server relay TURN** e **non usa UPnP/NAT-PMP**. Se entrambi i peer si trovano dietro NAT simmetrico restrittivo, CGNAT rigido o firewall aziendali bloccanti, la connessione diretta non potrà essere stabilita e PearLink lo segnalerà chiaramente invece di instradare silenziosamente i file su server terzi. Inoltre, una connessione P2P diretta espone il tuo IP pubblico al peer (e al server STUN pubblico configurato, se attivo), anche se UI e log non lo mostrano mai.

---

## 📊 PearLink vs. Altre Alternative

| Caratteristica / Metrica | 🪟🍏 **PearLink** | **LocalSend** | **Croc / Magic Wormhole** | **Servizi Web / Cloud** |
| :--- | :--- | :--- | :--- | :--- |
| **Impronta RAM in Trasferimento** | **~16 MB** *(streaming)* | ~80 – 150 MB *(Flutter)* | ~25 – 60 MB *(CLI/Go/Python)* | **~250 – 600+ MB** *(Tab browser)* |
| **Overhead Memoria Relativo** | **Baseline (0%)** | **+400% a +840%** *(5× – 9×)* | **+55% a +275%** *(1.5× – 3.7×)* | **+1,450% a +3,650%** *(15× – 37×)* |
| **Funziona tra Reti Diverse** | **Sì** *(UDP diretto + STUN)* | No *(solo LAN / stesso Wi-Fi)* | Sì *(tramite server relay pubblici)* | Sì *(tramite server cloud)* |
| **Server Proprietari / Relay** | **0 (Solo P2P diretto)** | 0 (LAN) | Server relay pubblico | Cloud storage + account |
| **Binario Singolo Portable** | **Sì (~11 MB)** | Installer / App bundle | Solo CLI | Web app |
| **Cifratura & Verifica MITM** | **QUIC TLS 1.3 + SAS** | HTTPS (LAN) | PAKE | TLS mediato da server |

---

## 💻 Requisiti di Sistema

| Specifica | Windows | macOS |
| :--- | :--- | :--- |
| **Sistema Operativo** | Windows 10 / 11 (64-bit) | macOS 26+ (Tahoe o successivo) |
| **Architettura** | `x86_64` | Apple Silicon (`arm64`) |
| **Impronta Memoria** | ~16 MB in trasferimento / <= 60 MB a riposo | Core Rust nativo + SwiftUI Liquid Glass |
| **Permessi** | Account utente standard (Zero admin, portable) | Account utente standard (Zero root, richiesta Rete Locale per LAN) |

---

## ❓ Domande Frequenti (FAQ)

**Cosa rende PearLink diverso da WeTransfer, Snapdrop o Wormhole?**  
PearLink non carica mai i tuoi file su cloud storage e non fa passare i dati attraverso server relay di terze parti. A differenza degli strumenti browser che saturano la RAM con file da molti gigabyte, PearLink legge e scrive in streaming direttamente su disco su protocollo QUIC con memoria limitata, rendendo pratici trasferimenti da **200 GB+** senza server né account.

**Come ottiene un consumo di RAM e CPU così basso?**  
PearLink è scritto in Rust puro usando `quinn` per il trasporto QUIC (con pacing BBR e tuning buffer UDP `socket2`) e interfacce native per piattaforma (`egui`/`eframe` `glow` su Windows, SwiftUI Liquid Glass su macOS 26+). I file non vengono mai caricati in RAM: vengono letti e scritti a blocchi configurabili (default 256 KiB) con code a backpressure controllata e calcolo SHA-256 in streaming.

**PearLink richiede privilegi di amministratore, port forwarding o servizi in background?**  
No. Su Windows viene eseguito come singolo `.exe` portable senza installer, senza demoni in background e senza modifiche UPnP al router; l'unica richiesta può essere il normale prompt del Firewall di Windows per il traffico UDP. Su macOS viene eseguito come `.app` standalone (zero root, zero servizi in background): al primo avvio può mostrare il normale avviso Gatekeeper (firma ad-hoc senza Apple Developer ID a pagamento: autorizzabile da **Impostazioni di Sistema → Privacy e sicurezza → Apri comunque**) e il permesso di Rete Locale per i trasferimenti in LAN.

**Perché una connessione può fallire su hotspot mobile o Wi-Fi aziendale?**  
Poiché PearLink rifiuta di instradare silenziosamente i file attraverso server relay TURN terzi, alcuni CGNAT simmetrici o firewall restrittivi bloccano l'UDP hole-punching diretto. Passare almeno uno dei due peer su una normale connessione domestica/fibra di solito risolve il problema.

---

## 🐳 Modalità Rendezvous Self-Hosted (v2.0.0)

Vuoi evitare di copiare e incollare i due codici lunghi `DLO1-` / `DLA1-`? Puoi avviare un tuo server leggero **`pearlink-server`** (~10 MB di RAM, zero database, zero persistenza su disco) e collegarti con gli amici usando un **codice a 6 cifre** (es. `482-915`).

- **Solo signaling:** `pearlink-server` abbina la stanza a 6 cifre e inoltra l'handshake compresso via WebSocket. **Nessun byte dei file** passa mai dal server — il trasferimento resta al 100% P2P diretto su QUIC.
- **Avvio rapido e aggiornamenti (Docker Compose / GHCR):**
  ```bash
  docker compose pull && docker compose up -d
  ```
- **Variabili d'ambiente:** `PEARLINK_PORT` (`8787`), `PEARLINK_TOKEN` (Pre-Shared Key opzionale, consigliata in `.env`), `PEARLINK_TTL_SECS` (`300`), `PEARLINK_MAX_ROOMS` (`256`), `PEARLINK_MAX_CONNECTIONS` (`10`), `PEARLINK_TRUST_CLOUDFLARE` (`true`), `PEARLINK_MAX_FAILED_ATTEMPTS` (`3`, ban permanente IP/token), `PEARLINK_STUN_ENABLED` (`false`), `PEARLINK_STUN_PORT` (`3478`), più statistiche/dashboard/gestione utenti opzionali solo su rete interna (`PEARLINK_LOG=false`, `PEARLINK_DASHBOARD=false`, `PEARLINK_USER_MANAGEMENT=false`, `PEARLINK_AUTO_SUSPEND_MULTI_IP=false`, `PEARLINK_ADMIN_PORT=8788`, `PEARLINK_LOG_RETENTION_DAYS=7`).
- Esponilo dietro un reverse proxy TLS (Caddy, Nginx, Traefik, Cloudflare Tunnel) per usare `wss://`, oppure usa `ws://` direttamente in LAN / Tailscale, poi attiva **Connection Mode → Self-Hosted Server** nelle **Settings**. Consulta la [**Guida Self-Hosting**](docs/SELF_HOSTING.md) per `.env`, `read_only: true` + `./data:/data`, isolamento porte (`8787` vs `8788`), configurazione Cloudflare Tunnel e verifiche `curl`.

---

## 📚 Documentazione

- [Architettura](docs/ARCHITECTURE.md)
- [Guida Self-Hosting](docs/SELF_HOSTING.md)
- [Linee Guida Brand](docs/BRAND_GUIDELINES.md)
- [Decisioni e Rischi Noti](docs/DECISIONS_AND_BUGS.md)
- [Checklist Portable Windows & Anti-AV](docs/RELEASE_AV_CHECKLIST.md)
- [Changelog](CHANGELOG.md)

---

## 💡 Informazioni sul Progetto & Disclaimer

Questo progetto è stato ideato, progettato e collaudato da [@Ritolino](https://github.com/Ritolino). Un ringraziamento speciale a **Natalowski** e **Robbo** per l'idea del nome **PearLink**.

> **Trasparenza:** Non sono un ingegnere del software o un designer UI/UX professionista — sono un appassionato di tecnologia! Questa applicazione è stata architettata, scritta e rifinita attraverso pair programming uomo-AI utilizzando Google Antigravity potenziato da Gemini 4.
>
> Il mio contributo principale è stato l'ideazione del concetto iniziale, il testing iterativo, il design UI/UX, la definizione delle funzionalità e la validazione sul campo su hardware Windows (inclusi trasferimenti P2P multi-gigabyte tra diversi ISP domestici, hole-punching UDP su QUIC, ripresa verificata su `.part` e documentazione bilingue completa).
>
> Per questo motivo, suggerimenti, code review e Pull Request per migliorare il codice, ottimizzare la memoria o perfezionare l'architettura software sono calorosamente benvenuti e apprezzati!

---

## 📄 Licenza

Doppia licenza a scelta: [MIT](LICENSE-MIT) oppure [Apache-2.0](LICENSE-APACHE).
