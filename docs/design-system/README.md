# Mayas designsystem – Nordisk ljus

Designsystemet för bokföringsapplikationen Maya. Det är hämtat ur skisserna i alternativ A, "Nordisk ljus": inloggning med passkey, översikten och översikten med AI-förslag.

## Filer

| Fil | Innehåll |
|---|---|
| `tokens.json` | Källan. Alla värden i tre lager: primitiva, semantiska och komponentvisa. |
| `tokens.css` | CSS-variabler, genererade från `tokens.json`. Redigera inte för hand. |
| `components.css` | Referens-CSS för komponenterna. Använder bara variabler ur `tokens.css`. |
| `komponenter.md` | Specifikation per komponent: mått, lägen och regler. |
| `preview.html` | Förhandsvisning av färger, typografi och komponenter. Öppnas direkt i webbläsaren. |

Efter en ändring i `tokens.json`, kör från projektroten:

```bash
node .claude/skills/design-system/scripts/generate-tokens.cjs \
  --config docs/design-system/tokens.json -o docs/design-system/tokens.css
```

## Principer

1. **Bredden går till siffrorna.** Menyn ligger överst, aldrig vid sidan. Tabeller och diagram får hela sidans bredd.
2. **Maya föreslår, du godkänner.** Inget bokförs, betalas eller skickas förrän användaren har godkänt. Varje förslag visar kontering, underlag och hur säker Maya är.
3. **Lugn yta, tydliga tal.** Vitt och ljusgrått, en enda accentfärg. Färg används för handling och status, inte som dekoration.
4. **Tal ska gå att jämföra.** Alla siffror sätts med tabellsiffror, belopp högerställs och skrivs på svenskt vis: `14 500,00`.

## Tokens i tre lager

```
Primitiva   --primitive-color-green-600: #1F6F5F     råa värden
Semantiska  --color-primary                          betydelse
Komponent   --button-primary-bg                      en viss komponent
```

Använd komponent-tokens i komponenter och semantiska tokens i övrig layout. Primitiva tokens används bara där det saknas en semantisk motsvarighet, till exempel enskilda avstånd.

## Färg

### Ytor och text

| Token | Värde | Används till |
|---|---|---|
| `--color-background` | `#F4F6F7` | Sidans bakgrund |
| `--color-surface` | `#FFFFFF` | Kort, toppmeny, fält |
| `--color-surface-subtle` | `#F7F9FA` | Tabellhuvud, radmarkering vid hover, sökfält |
| `--color-foreground` | `#12222E` | Rubriker, belopp, brödtext |
| `--color-foreground-secondary` | `#33454F` | Menylänkar, kontering, förklarande text |
| `--color-foreground-muted` | `#51616B` | Etiketter, tabellhuvud, axeltext |
| `--color-placeholder` | `#5F6E77` | Platshållartext i fält |

### Kanter

| Token | Värde | Används till |
|---|---|---|
| `--color-border` | `#D5DDE1` | Toppmenyns underkant, flikar, segmentväljare |
| `--color-border-subtle` | `#E4E9EC` | Kort, tabellinjer, avdelare, stödlinjer i diagram |
| `--color-border-strong` | `#B9C4CA` | Sekundära knappar, diagrammets baslinje |
| `--color-border-field` | `#7C8B94` | Fält |
| `--color-border-emphasis` | `#12222E` | Den framhävda konturknappen |

Kanten på ett inmatningsfält är det enda som visar var fältet är. Den har därför en egen, mörkare färg som klarar 3:1 mot ytan runt om. En sekundär knapp känns igen på sin text och behåller den ljusare kanten.

### Handling och status

| Token | Värde | Används till |
|---|---|---|
| `--color-primary` | `#1F6F5F` | Primärknapp, länkar, fokusring, aktiv meny |
| `--color-primary-hover` | `#134A3F` | Hover på primärknapp och länkar |
| `--color-selected` | `#12222E` | Valt läge i segmentväljare och filterflikar |
| `--color-success-bg` / `-fg` | `#E3F1EC` / `#134A3F` | Bokförd, Godkänd |
| `--color-warning-bg` / `-fg` | `#FBEBD9` / `#7A3F0C` | Utkast, underlag saknas |
| `--color-danger-bg` / `-fg` | `#F9DDE0` / `#86132B` | Förfallen, felmeddelanden |
| `--color-danger` | `#B91C3C` | Kant på ogiltigt fält och felmeddelande |
| `--color-neutral-bg` / `-fg` | `#EDF0F2` / `#33454F` | Områdeschips, neutrala meddelanden |
| `--color-overlay` | `rgba(18, 34, 46, 0.55)` | Toning bakom dialogrutor |

### Felfärgen

Rött betyder att något är fel eller försenat och behöver rättas: ett ogiltigt fält, en fil som inte gick att läsa, en förfallen faktura.

- **Alltid med ord.** Felfärgen står aldrig ensam. Ett felmeddelande har ikon och text, ett chip har ordet "Förfallen".
- **Inte för avbrutet.** Att användaren själv avbryter något är inget fel och visas neutralt.
- **Inte för negativa tal.** Ett minusresultat eller en kostnad är inget fel. Negativa belopp skrivs med minustecken i vanlig textfärg.
- **Inte för varningar.** Det som saknas eller väntar men inte är fel använder varningsfärgen: utkast, underlag saknas.

Fel och varning ligger nära varandra för den som har nedsatt färgseende, och ljusa toner av rött och grönt likaså. Därför bär ordet alltid betydelsen.

### Diagram

| Token | Värde | Används till |
|---|---|---|
| `--color-chart-income` | `#0B8F78` | Intäkter, minigrafer i nyckeltalen |
| `--color-chart-cost` | `#C96A1B` | Kostnader |
| `--color-chart-grid` | `#E4E9EC` | Stödlinjer |
| `--color-chart-axis` | `#B9C4CA` | Baslinje |

Färgparet för intäkter och kostnader är kontrollerat för färgblindhet. Serier ska ändå alltid ha en teckenförklaring, så att färgen aldrig är den enda bäraren.

### Kontrast

Uträknade värden mot WCAG 2.

| Kombination                                         | Kontrast              |
| --------------------------------------------------- | --------------------- |
| Text `#12222E` på vitt                              | 16,2:1                |
| Sekundär text `#33454F` på vitt                     | 10,0:1                |
| Dämpad text `#51616B` på vitt / på bakgrund         | 6,4:1 / 5,9:1         |
| Platshållare `#5F6E77` på dämpad yta                | 5,0:1                 |
| Primär `#1F6F5F` mot vitt, åt båda håll             | 6,0:1                 |
| Klart `#134A3F` på `#E3F1EC`                        | 8,7:1                 |
| Åtgärd `#7A3F0C` på `#FBEBD9`                       | 7,1:1                 |
| Fel `#86132B` på `#F9DDE0` / på vitt                | 7,7:1 / 9,8:1         |
| Felkant `#B91C3C` mot vitt                          | 6,4:1                 |
| Diagramfärger mot vitt                              | 4,0:1 och 3,8:1       |
| Fältkant `#7C8B94` mot vitt / dämpad yta / bakgrund | 3,5:1 / 3,3:1 / 3,2:1 |
| Text i inaktivt fält `#51616B` på `#EDF0F2`         | 5,6:1                 |

All text klarar 4,5:1. Diagramfärgerna och fältkanten klarar 3:1. Inaktiva knappar, segmentval och filterflikar tonas ned till 35 % opacitet och är undantagna från kraven. Text i ett inaktivt fält hålls ändå läsbar.

## Typografi

Två typsnitt, båda från Google Fonts.

- **Space Grotesk** (600, 700) för rubriker, ordmärket och stora tal. Teckenavstånd `-0.02em` från 24 px och uppåt.
- **Inter** (400, 500, 600) för all övrig text.

| Roll | Token eller klass | Storlek | Vikt | Typsnitt |
|---|---|---|---|---|
| Sidrubrik | `.m-heading-page` | 32 | 600 | Space Grotesk |
| Sektionsrubrik | `.m-heading-section` | 26 | 600 | Space Grotesk |
| Kortrubrik | `.m-heading-card` | 18 | 600 | Space Grotesk |
| Nyckeltal | `.m-figure` | 28 | 600 | Space Grotesk |
| Ordmärke | `.m-wordmark` | 24 | 700 | Space Grotesk |
| Formulärtext | `--text-form` | 15 | 400 | Inter |
| Brödtext, tabell, meny | `--text-body` | 14 | 400–600 | Inter |
| Metatext, små knappar | `--text-meta` | 13 | 400–600 | Inter |
| Etikett, chip, tabellhuvud | `--text-label` | 12 | 600 | Inter |
| Bildtext i minigraf | `--text-caption` | 11 | 400 | Inter |

Radavstånd: 1,1 för sidrubrik, 1,2 för sektionsrubrik, 1,45–1,5 för löpande text.

Siffror sätts alltid med `font-variant-numeric: tabular-nums` (klassen `.m-num`, inbyggt i tabell och nyckeltal).

## Avstånd och mått

Skalan bygger på 4 px, med halvsteg för täta ytor: 2, 4, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32, 40.

| Token | Värde | Används till |
|---|---|---|
| `--space-page-x` | 32 | Sidans och toppmenyns sidmarginal |
| `--space-page-top` / `-bottom` | 28 / 40 | Luft över och under sidinnehållet |
| `--space-section-gap` | 16 | Mellan kort |
| `--card-padding` | 24 | Kort med diagram, text eller formulär |
| `--card-padding-compact` | 20 | Nyckeltal |
| `--card-padding-form` | 40 | Inloggningskortet |

Höjder på klickbara element:

| Höjd | Används till |
|---|---|
| 30 | Val inuti segmentväljaren |
| 36 | Små knappar, filterflikar, stegpilar |
| 38 | Fält och knappar i toppmenyn |
| 46 | Formulärfält, mellanstor knapp |
| 52 | Sidans huvudknapp, till exempel "Logga in med passkey" |

## Hörn, kanter och skugga

| Token | Värde | Används till |
|---|---|---|
| `--radius-control` | 8 | Knappar, fält, meddelanden |
| `--radius-card` | 12 | Kort |
| `--radius-pill` | 999 | Chips, filterflikar, räknare i menyn |
| `--radius-bar` | 4 | Staplarnas överkant |

Aktiv menypunkt markeras med ett 2 px streck i primärfärgen längs underkanten.

### Skuggor

Skuggorna är svaga och ska knappt märkas var för sig. De lyfter vita ytor från den ljusgrå bakgrunden. Färgen är textens mörkblå, inte svart.

| Token | Värde | Används till |
|---|---|---|
| `--shadow-card` | `0 1px 2px` vid 5 % och `0 4px 12px` vid 4 % | Kort |
| `--shadow-control` | `0 1px 2px` vid 6 % | Vita knappar, segmentväljare, filterflikar |
| `--shadow-primary` | `0 1px 2px` vid 16 % och en grön `0 2px 6px` vid 18 % | Primärknappar |
| `--shadow-nav` | `0 1px 3px` vid 5 % | Toppmenyn |
| `--shadow-raised` | `0 12px 32px` vid 6 % | Inloggningskortet |

- Kort har både skugga och en kant på 1 px i `--color-border-subtle`. Den ljusa kanten håller formen skarp utan att konturen blir dubbel.
- Fält, chips, meddelanden och tabellrader har ingen skugga.
- Skuggan ändras inte vid hover. Hover visas med bakgrundsfärg.

## Ikoner

Ikonerna kommer från [Lucide](https://lucide.dev/). Rita inga egna ikoner och blanda inte in andra bibliotek. Saknas en ikon i Lucide, välj den närmaste eller använd text.

- **Form.** Lucides standard, oförändrad: ruta på 24 px, linjebredd 2, runda ändar och hörn, ingen fyllning.
- **Färg.** `stroke="currentColor"`. Ikonen ärver textens färg och får aldrig en egen.
- **Storlek.** Sätts med `width` och `height`. Linjen blir tunnare i små storlekar, det är avsett.
- **Namn.** Använd Lucides namn i kod och dokumentation, till exempel `circle-alert`.
- **Tillgänglighet.** En ikon bredvid text är dekoration och får `aria-hidden="true"`. En knapp med bara en ikon kräver `aria-label`.

| Storlek | Används till |
|---|---|
| 14 | Ikonknappar, till exempel stegpilar |
| 16 | Felmeddelande under ett fält |
| 18 | Meddelanden |
| 18–20 | Ikon före texten i en knapp |

Ikoner i bruk:

| Lucide-namn | Används till |
|---|---|
| `chevron-left`, `chevron-right` | Periodstegarens pilar |
| `arrow-left` | Länken tillbaka till sidan ovanför, "Alla företag", företagets namn eller "Leverantörer", 16 px |
| `circle-alert` | Felmeddelande under fält, felmeddelande i meddelanderuta |
| `fingerprint-pattern` | Knapparna för passkeys: "Logga in med passkey", "Skapa konto med passkey", "Lägg till passkey" och "Ge tillgång med passkey" |
| `plus` | Knappen som skapar något nytt: "Registrera företag", "Lägg till räkenskapsår" och "Registrera leverantör", 18 px, och "Lägg till nästa år" och "Lägg till betalkonto", 16 px |
| `lock` | Chipet "Stängt" för ett stängt räkenskapsår, 12 px |
| `check` | Chipet "Godkänt" för ett godkänt förslag under "Beslutade förslag", 12 px |
| `external-link` | Länken "BAS-kontoplanen på bas.se (öppnas i ny flik)" på "Skapa kontoplan", 16 px |

I `preview.html` ligger ikonerna som inbäddad SVG, kopierad från Lucide. I applikationskod hämtas de ur Lucides paket och importeras en och en, inte som ikontypsnitt. Lucide har licensen ISC.

## Kännetecken

- **Dubbellinjen** under sidrubriken (`.m-rule-double`): två tunna linjer, som summeringsstrecket i en huvudbok.
- **Bokföringslinjerna** bakom inloggningskortet (`.m-ledger-lines`): vågräta linjer var 40:e pixel. Används bara på tomma ytor, aldrig bakom text.
- **Ordmärket** `maya` med gemener i Space Grotesk 700.

## Layout

- Toppmenyn radbryts när bredden tar slut. Den har ingen fast höjd.
- Nyckeltalen ligger i ett rutnät som själv väljer antal kolumner: `repeat(auto-fit, minmax(min(240px, 100%), 1fr))`.
- Kort i rad använder `flex-wrap` med en minsta bredd, så att de staplas på smala skärmar.
- Breda tabeller ligger i en ruta med `overflow-x: auto`.

## Språk och format

- Gränssnittet är på svenska. Knappar säger vad som händer: "Godkänn", "Granska", "Ångra".
- Belopp: mellanslag som tusentalsavgränsare och decimalkomma, `60 979,00`. Enheten står i kolumnrubriken ("Belopp, kr") eller efter talet i nyckeltal ("469 200 kr").
- Datum i tabeller: `2026-12-18`. I löptext: "18 december".
- Konton skrivs med mittpunkt emellan: `1510 · 3001 · 2610`.

## Avvikelser från skisserna

Skisserna var inte helt enhetliga. Systemet har valt ett värde där de skilde sig åt:

- Nyckeltal är 28 px. Den första översikten (A) har 30 px, översikten med AI-förslag (A2) har 28 px.
- Meddelanderutans bakgrund är `#EDF0F2`. Inloggningsskissen har `#EEF2F4`.
- Skuggorna och den ljusare kortkanten kommer från skissen A3. Skisserna A och A2 har platta kort med kanten `#D5DDE1`.
- Inloggningskortet har samma ljusa kant som övriga kort. Inloggningsskissen har `#D5DDE1`.
- Fältkanten är `#7C8B94`. Skisserna har `#B9C4CA`, som bara ger 1,8:1 mot vitt. WCAG kräver 3:1 för kanten på ett inmatningsfält.

Följande finns inte i skisserna utan är tillägg i `components.css`:

- Hover på knappar, segmentväljare, filterflikar och menylänkar. Skisserna hade bara hover på länkar.
- Felfärgen. Ingen skiss visar ett fel eller en förfallen post.
- Inaktiva lägen för fält, kryssrutor, segmentval och filterflikar, och hjälptexten under ett fält. Reglerna står under "Gemensamt" och "Fält" i `komponenter.md`.

Ikonerna i skisserna var handritade, med linjebredd 1,8–2,4. Systemet använder Lucide med linjebredd 2 i stället.

## Öppna frågor

- **Mörkt läge** är inte ritat.
- **Mobilmeny.** Toppmenyn radbryts men har ingen egen mobilvariant.
