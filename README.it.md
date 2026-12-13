# DropLink

[Read in English](README.md)

> **Stato: Pre-alpha / In progettazione** — Non esiste ancora una build eseguibile. Il progetto è attualmente alla Fase 0 (spike tecnico di connessione P2P).

DropLink è un'applicazione desktop Windows leggera, portabile e open source (scritta in Rust), pensata per trasferire file di grandi dimensioni (20 GB come obiettivo di test) **direttamente peer-to-peer** tra due persone su reti diverse, senza server proprietari, cloud storage o account.

## Cosa fa DropLink (previsto per v1.0)
- **Trasferimento diretto P2P** su WebRTC DataChannel (ICE + DTLS + SCTP) con lettura/scrittura in streaming su disco e verifica integrità SHA-256.
- **Scambio manuale di 2 codici:** il mittente invia un codice di connessione tramite qualsiasi app già in uso (WhatsApp, Discord, email) e riceve un codice di risposta, con un breve codice di verifica (SAS) per confermare il peer.
- **Eseguibile portable per Windows x64:** distribuito in `.zip` senza installer, servizi in background, avvio automatico o telemetria.

## Cosa NON fa DropLink (e limiti onesti)
- **Nessun cloud, nessun account, nessun server proprietario:** i dati del file viaggiano direttamente tra mittente e destinatario.
- **Nessun relay TURN nascosto e nessun UPnP:** DropLink non modifica le impostazioni del router e non instrada i file tramite server terzi. Per questo motivo **alcune combinazioni di reti (NAT simmetrici restrittivi, CGNAT o firewall rigidi) non riusciranno a connettersi direttamente** e l'app lo segnalerà in modo chiaro.
- **Non è uno strumento di anonimato:** una connessione P2P diretta espone il tuo IP pubblico al peer, e il server STUN pubblico configurato (quando attivo) può vedere il tuo IP pubblico. DropLink non mostra gli IP nella normale interfaccia e nei log standard; i codici testuali sono inviti temporanei codificati, non cifrati.

## Documentazione
- [Architettura](docs/ARCHITECTURE.md)
- [Decisioni e Rischi](docs/DECISIONS_AND_BUGS.md)
- [Checklist Release Portable & Anti-AV](docs/RELEASE_AV_CHECKLIST.md)
- [Changelog](CHANGELOG.md)

## Licenza
Doppia licenza a scelta: [MIT](LICENSE-MIT) oppure [Apache-2.0](LICENSE-APACHE).
