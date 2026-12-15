# PearLink — Brand Direction & Vector Guidelines

> **Posizionamento:** *Friendly Tech / Playful Precision* — un'identità digitale memorabile, accessibile e tecnicamente affidabile, capace di unire il calore di un simbolo organico alla precisione di un'infrastruttura di connessione.

---

## 1. Valutazione del nome e del logo

### Cosa funziona molto bene
- **Nome (`PearLink`):** breve, scorrevole, facilissimo da ricordare e pronunciare sia in italiano che in inglese. L'unione tra un elemento concreto/giocoso (**Pear**) e un concetto tecnico (**Link**) evita l'effetto freddo o generico tipico dei nomi SaaS/tech.
- **Silhouette del pittogramma:** la pera con picciolo e foglia è riconoscibile al primo sguardo anche senza testo (ottima per app icon e avatar).
- **Metafora visiva riuscita:** lo swoosh orbitale affusolato su ellisse ruotata (fuso direttamente con la parte superiore della pera e separato solo da un unico taglio curvo inferiore) e il collegamento a due nodi interni raccontano subito "connessione / network / flusso" senza spezzare la silhouette della pera.
- **Palette bicolore pulita:** il contrasto tra Deep Navy (`#0A1628`) e Electric Blue (`#0057FF`) su sfondo chiaro comunica modernità, chiarezza e fiducia.

### Punti affinati nella suite vettoriale
1. **Contrasto in Dark Mode:** nel mockup su sfondo scuro `#0A1628`, il blu `#0057FF` tende a impastarsi leggermente sui dettagli interni (nodi del link e parola `link`). Nei vettoriali dark (`*-darkmode.svg`, `*-lockup-dark.svg`) è stato introdotto **Pear Bright Blue (`#2979FF`)**, che mantiene il carattere del blu elettrico aumentando nettamente la leggibilità WCAG.
2. **Swoosh organico affusolato (v2.0):** al posto dell'anello ellittico a spessore uniforme che tagliava in due la pera, il nuovo tracciato su ellisse ruotata si assottiglia fino a punte fini alle estremità superiori, fondendosi senza spazi vuoti con la parte alta della pera e lasciando un unico taglio curvo pulito sotto la fascia frontale (con base inferiore rotonda).
3. **Leggibilità a micro-dimensioni (16–32 px):** lo swoosh sottile e il nodo interno si chiudono facilmente alle dimensioni delle favicon del browser. È stata quindi mantenuta una variante dedicata e semplificata ([pearlink-favicon.svg](../assets/brand/pearlink-favicon.svg)) con tratti più spessi e senza orbita esterna.
4. **Ritagli trasparenti reali:** tutti i vettoriali usano `<mask>` reali anziché tracciati bianchi opachi, così il simbolo funziona perfettamente sopra qualsiasi sfondo, gradiente o foto.

---

## 2. Direzione stilistica

### Personalità del brand & Tone of Voice
- **Diretto e umano:** frasi brevi, zero gergo superfluo, tono sicuro ma amichevole.
- **Visual Language:** geometrie morbide (`14px`–`20px` di raggio sui contenitori, squircle `22%` per le app icon), ampi spazi bianchi in light mode, superfici profonde e pulite in dark mode, micro-accenti blu elettrico solo su azioni primarie e collegamenti chiave.

---

## 3. Palette cromatica

| Nome | Hex | RGB | Utilizzo principale |
| :--- | :--- | :--- | :--- |
| **Pear Electric Blue** | `#0057FF` | `0, 87, 255` | Colore primario Light Mode, CTA, suffisso `link`, app icon |
| **Pear Bright Blue** | `#2979FF` | `41, 121, 255` | Accento primario in Dark Mode (contrasto WCAG migliorato) |
| **Deep Navy** | `#0A1628` | `10, 22, 40` | Testi principali, prefisso `Pear`, sfondi Dark Mode |
| **Soft Ice** | `#F5F8FF` | `245, 248, 255` | Superfici secondarie, card, sfondo app icon chiara |
| **Ice Border** | `#E2EAF8` | `226, 234, 248` | Bordi sottili, divisori e contorni card |
| **Pure White** | `#FFFFFF` | `255, 255, 255` | Sfondo primario Light Mode e versioni monocromatiche inverse |

I CSS Custom Properties completi (Light + Dark) sono pronti in [pearlink-tokens.css](../assets/brand/pearlink-tokens.css).

---

## 4. Tipografia

- **Display & Wordmark:** `Plus Jakarta Sans` (peso `700`/`800`, tracking stretto `-0.025em` / `-4` nel lockup SVG; alternativa compatibile: `Outfit`).
- **Body & UI:** `Inter` (pesi `400`, `500`, `600`) per massima leggibilità su dashboard, modali e testi lunghi.
- **Dati tecnici, codici, link e badge:** `JetBrains Mono` (pesi `500`, `600`).

---

## 5. Regole d'uso del logo

- **Area di rispetto (Clear Space):** lasciare attorno al lockup e al pittogramma uno spazio libero pari almeno all'altezza della foglia del simbolo su tutti e quattro i lati.
- **Dimensioni minime:**
  - Lockup orizzontale completo: minimo `140px` di larghezza.
  - Pittogramma standard: minimo `28px` di larghezza.
  - Sotto i `28px` (`16px`–`24px`, es. tab browser): usare esclusivamente [pearlink-favicon.svg](../assets/brand/pearlink-favicon.svg).
- **Da evitare:** non deformare le proporzioni, non cambiare il colore separato tra `Pear` e `Link` invertendoli su sfondo bianco, non applicare ombre portate pesanti direttamente sul pittogramma.

---

## 6. Pacchetto file generati

Tutti i file sono raccolti nella cartella [pearlink-brand](../assets/brand):

- **Scheda interattiva di anteprima:** [pearlink-brand-sheet.html](../assets/brand/pearlink-brand-sheet.html)
- **Design Tokens CSS:** [pearlink-tokens.css](../assets/brand/pearlink-tokens.css)
- **Lockup orizzontali:**
  - [pearlink-lockup-light.svg](../assets/brand/pearlink-lockup-light.svg)
  - [pearlink-lockup-dark.svg](../assets/brand/pearlink-lockup-dark.svg)
- **Pittogrammi standalone:**
  - [pearlink-mark-blue.svg](../assets/brand/pearlink-mark-blue.svg)
  - [pearlink-mark-white.svg](../assets/brand/pearlink-mark-white.svg)
  - [pearlink-mark-darkmode.svg](../assets/brand/pearlink-mark-darkmode.svg)
- **App Icon & Favicon:**
  - [pearlink-icon-blue.svg](../assets/brand/pearlink-icon-blue.svg)
  - [pearlink-icon-light.svg](../assets/brand/pearlink-icon-light.svg)
  - [pearlink-favicon.svg](../assets/brand/pearlink-favicon.svg)
