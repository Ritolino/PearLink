# DropLink — Release & Anti-AV Checklist (Windows Portable)

Obiettivo: ridurre al minimo i falsi positivi antivirus su Windows per un eseguibile standalone gratuito e open source, mantenendo zero PII.

## Igiene di Build & Compilazione (Giorno 1)
- [ ] **Stack nativo puro:** compilazione nativa Rust (`cargo build --release` x86_64-pc-windows-msvc). Mai wrapper/bundle interpretati tipo PyInstaller.
- [ ] **Nessun hook Win32 superfluo:** evitare API sospette (`SetWindowsHookExW`, iniezioni, auto-elevazione admin, scrittura in chiavi Run/Startup).
- [ ] **Metadati PE `VersionInfo` completi (Zero-PII):** incorporare in `DropLink.exe` (via crate Windows resource dedicata scelta in Fase 4, es. `winresource` / `embed-resource`) CompanyName/Author `Ritolino`, ProductName `DropLink`, FileDescription, FileVersion, Copyright `Copyright (c) 2026 Ritolino` — **nessun nome reale o path locale**.
- [ ] **Build riproducibile su CI:** compilare gli artefatti di release su **GitHub Actions** (runner pulito, niente path locali della macchina di sviluppo nel binario; verificare `remap-path-prefix` / strip simboli appropriati).
- [ ] **Verifica dipendenze native:** confermare che il `.exe` giri su Windows 10/11 pulito senza toolchain Rust o runtime esterni extra (o documentare chiaramente eventuali prerequisiti).

## Packaging Portable
- [ ] Distribuire tramite GitHub Releases come archivio `.zip` portable (`DropLink-vX.Y.Z-win-x64.zip`).
- [ ] Generare e pubblicare il file `SHA256SUMS.txt` nella release.
- [ ] Verificare che le impostazioni/temporanei usino `Data\` accanto all'exe con fallback su `%LOCALAPPDATA%\DropLink\` senza toccare Registro o servizi Windows.

## Verifica Post-Build & Sottomissione Gratuita
Prima/subito dopo la pubblicazione della release su GitHub:
- [ ] **VirusTotal:** caricare lo `.zip` / `DropLink.exe` e verificare eventuali rilevazioni euristiche.
- [ ] **Kaspersky OpenTIP:** analizzare l'eseguibile e segnalare eventuali falsi positivi.
- [ ] **Microsoft Security Intelligence (WDSI):** inviare `DropLink.exe` per l'analisi Windows Defender come software legittimo open source.
- [ ] **Test su VM / Windows pulito:** scaricare il `.zip` da browser (con Mark-of-the-Web attivo) e documentare chiaramente nel README l'eventuale avviso **Microsoft Defender SmartScreen** dovuto all'assenza di un certificato Code Signing commerciale.
