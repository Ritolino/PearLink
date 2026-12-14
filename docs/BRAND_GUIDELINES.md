# Peralink — Brand Direction & Vector Guidelines

> **Posizionamento:** *Friendly Tech / Playful Precision* — un'identità digitale memorabile, accessibile e tecnicamente affidabile, capace di unire il calore di un simbolo organico alla precisione di un'infrastruttura di connessione.

---

## 1. Valutazione del nome e del logo

### Cosa funziona molto bene
- **Nome (`Peralink`):** breve, scorrevole, facilissimo da ricordare e pronunciare sia in italiano che in inglese. L'unione tra un elemento concreto/giocoso (**Pera**) e un concetto tecnico (**link**) evita l'effetto freddo o generico tipico dei nomi SaaS/tech.
- **Silhouette del pittogramma:** la pera con picciolo e foglia è riconoscibile al primo sguardo anche senza testo (ottima per app icon e avatar).
- **Metafora visiva riuscita:** l'orbita diagonale e il collegamento a due nodi interni raccontano subito "connessione / network / flusso" senza appesantire la forma.
- **Palette bicolore pulita:** il contrasto tra Deep Navy (`#0A1628`) e Electric Blue (`#0057FF`) su sfondo chiaro comunica modernità, chiarezza e fiducia.

### Punti affinati nella suite vettoriale
1. **Contrasto in Dark Mode:** nel mockup su sfondo scuro `#0A1628`, il blu `#0057FF` tende a impastarsi leggermente sui dettagli interni (nodi del link e parola `link`). Nei vettoriali dark (`*-darkmode.svg`, `*-lockup-dark.svg`) è stato introdotto **Pera Bright Blue (`#2979FF`)**, che mantiene il carattere del blu elettrico aumentando nettamente la leggibilità WCAG.
2. **Leggibilità a micro-dimensioni (16–32 px):** l'anello orbitale sottile e il nodo interno si chiudono facilmente alle dimensioni delle favicon del browser. È stata quindi creata una variante dedicata e semplificata ([peralink-favicon.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-favicon.svg)) con tratti più spessi e senza orbita esterna.
3. **Ritagli trasparenti reali:** tutti i vettoriali usano `<mask>` reali anziché tracciati bianchi opachi, così il simbolo funziona perfettamente sopra qualsiasi sfondo, gradiente o foto.

---

## 2. Direzione stilistica

### Personalità del brand & Tone of Voice
- **Diretto e umano:** frasi brevi, zero gergo superfluo, tono sicuro ma amichevole.
- **Visual Language:** geometrie morbide (`14px`–`20px` di raggio sui contenitori, squircle `22%` per le app icon), ampi spazi bianchi in light mode, superfici profonde e pulite in dark mode, micro-accenti blu elettrico solo su azioni primarie e collegamenti chiave.

---

## 3. Palette cromatica

| Nome | Hex | RGB | Utilizzo principale |
| :--- | :--- | :--- | :--- |
| **Pera Electric Blue** | `#0057FF` | `0, 87, 255` | Colore primario Light Mode, CTA, suffisso `link`, app icon |
| **Pera Bright Blue** | `#2979FF` | `41, 121, 255` | Accento primario in Dark Mode (contrasto WCAG migliorato) |
| **Deep Navy** | `#0A1628` | `10, 22, 40` | Testi principali, prefisso `Pera`, sfondi Dark Mode |
| **Soft Ice** | `#F5F8FF` | `245, 248, 255` | Superfici secondarie, card, sfondo app icon chiara |
| **Ice Border** | `#E2EAF8` | `226, 234, 248` | Bordi sottili, divisori e contorni card |
| **Pure White** | `#FFFFFF` | `255, 255, 255` | Sfondo primario Light Mode e versioni monocromatiche inverse |

I CSS Custom Properties completi (Light + Dark) sono pronti in [peralink-tokens.css](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-tokens.css).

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
  - Sotto i `28px` (`16px`–`24px`, es. tab browser): usare esclusivamente [peralink-favicon.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-favicon.svg).
- **Da evitare:** non deformare le proporzioni, non cambiare il colore separato tra `Pera` e `link` invertendoli su sfondo bianco, non applicare ombre portate pesanti direttamente sul pittogramma.

---

## 6. Pacchetto file generati

Tutti i file sono raccolti nella cartella [peralink-brand](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand):

- **Scheda interattiva di anteprima:** [peralink-brand-sheet.html](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-brand-sheet.html)
- **Design Tokens CSS:** [peralink-tokens.css](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-tokens.css)
- **Lockup orizzontali:**
  - [peralink-lockup-light.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-lockup-light.svg)
  - [peralink-lockup-dark.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-lockup-dark.svg)
- **Pittogrammi standalone:**
  - [peralink-mark-blue.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-mark-blue.svg)
  - [peralink-mark-white.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-mark-white.svg)
  - [peralink-mark-darkmode.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-mark-darkmode.svg)
- **App Icon & Favicon:**
  - [peralink-icon-blue.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-icon-blue.svg)
  - [peralink-icon-light.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-icon-light.svg)
  - [peralink-favicon.svg](file:///C:/Users/gabry/.gemini/antigravity/brain/56baa457-42b1-47cf-8928-3b18e39bbb44/peralink-brand/peralink-favicon.svg)
