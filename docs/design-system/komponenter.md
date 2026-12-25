# Komponenter

Specifikation för komponenterna i Nordisk ljus. Klassnamnen finns i `components.css`, värdena i `tokens.css`. Alla mått är i pixlar.

Lägen märkta med *tillägg* finns inte i skisserna utan är härledda ur systemets färger.

## Gemensamt

- **Fokus:** alla klickbara element får en ring på 2 px i `--color-ring` med 2 px avstånd, bara vid tangentbordsfokus (`:focus-visible`).
- **Klickyta:** minst 36 px hög. Sidans huvudhandling är 46–52 px.
- **Inaktivt läge** (*tillägg*): elementet har attributet `disabled`, går inte att klicka på och har ingen hover.
  - Knappar, segmentval och filterflikar tonas ned till 35 % opacitet (`--opacity-disabled`).
  - Fält tonas inte ned utan får egna färger, så att värdet går att läsa. Se "Fält".
  - Säg varför. Det ska framgå av sammanhanget eller av en hjälptext vad som krävs för att elementet ska bli aktivt.
  - Dölj inte ett fel bakom ett inaktivt läge. En primärknapp som inte går att använda för att ett fält är fel fyllt ska vara aktiv och visa felet vid klick.

## Toppmeny `.m-nav`

Sidans enda meny. Ligger överst i full bredd.

| Del | Utseende |
|---|---|
| Rad | Vit yta, underkant 1 px `--color-border`, skugga `--shadow-nav`, sidmarginal 32 |
| Ordmärke | `.m-wordmark`, 24 px |
| Bolagsväljare | Sekundär knapp, 36 px hög, 13 px text, pil nedåt |
| Länk | 14 px, vikt 500, `--color-foreground-secondary`, luft 20 × 10 |
| Aktiv länk | Vikt 600, `--color-foreground`, 2 px streck i primärfärg längs underkanten, `aria-current="page"` |
| Räknare | `.m-nav__badge`: piller i primärfärg med vit text, 12 px. Visar antal förslag som väntar |
| Sök | `.m-input--compact`, 38 px hög, platshållare "Sök eller fråga Maya" |
| Ladda upp underlag | Framhävd konturknapp, 38 px hög |
| Konto | `.m-avatar`: rund, 38 px, mörk med vita initialer |

Menyn radbryts när bredden tar slut. Länk-hover (*tillägg*): texten blir `--color-foreground`.

## Knapp `.m-button`

| Variant | Klass | Används till |
|---|---|---|
| Primär | `--primary` | Det som för arbetet framåt: Godkänn, Logga in. Högst en per rad eller kort |
| Sekundär | `--secondary` | Jämbördiga alternativ: Granska |
| Framhävd kontur | `--emphasis` | En viktig handling som inte får konkurrera med primärknappen: Ladda upp underlag |
| Text | `--ghost` | Lågmälda handlingar: Ångra |
| Ikon | `--icon` | Stegpilar. Ikon från Lucide, 14 px. Kräver `aria-label` |

| Egenskap | Primär | Sekundär | Framhävd kontur | Text |
|---|---|---|---|---|
| Bakgrund | `#1F6F5F` | vit | vit | genomskinlig |
| Text | vit | `#12222E` | `#12222E` | `#1F6F5F` |
| Kant | samma som bakgrund | `#B9C4CA` | `#12222E` | ingen |
| Skugga | `--shadow-primary` | `--shadow-control` | `--shadow-control` | ingen |
| Hover (*tillägg*) | bakgrund `#134A3F` | bakgrund `#F7F9FA` | bakgrund `#F7F9FA` | bakgrund `#E3F1EC` |

| Storlek | Klass | Höjd | Text | Sidluft |
|---|---|---|---|---|
| Liten | (standard) | 36 | 13 / 600 | 12 |
| Mellan | `--md` | minst 46 | 14 / 600 | 18 |
| Stor | `--lg` | 52 | 16 / 600 | 18 |

Hörn 8. En ikon före texten är 18–20 px med 8–10 px mellanrum, och den krymper inte när knappen är smal (*tillägg*). Ikoner kommer från Lucide, se "Ikoner" i `README.md`. `--block` ger full bredd.

En knapp som leder till en annan sida är en länk, `<a class="m-button ...">`, och en knapp som gör något på sidan är en `<button>`. Länken har knappens färger, höjd och hover i varje variant, inte länkfärgen: "Registrera företag" vid rubriken på `/foretag` och "Avbryt" på `/foretag/nytt` är länkar.

## Fält `.m-input`

| Egenskap | Formulär | Kompakt (`--compact`) |
|---|---|---|
| Höjd | 46 | 38 |
| Text | 15 | 13 |
| Sidluft | 14 | 12 |
| Bakgrund | vit | `#F7F9FA` |
| Kant | 1 px `#7C8B94` | 1 px `#7C8B94` |
| Platshållare | `#5F6E77` | `#5F6E77` |

Kanten är `--color-border-field`. Den klarar 3:1 mot vitt, mot den dämpade ytan och mot sidans bakgrund, så fältet syns även utan platshållare. Använd inte en ljusare kant på fält.

Etiketten (`.m-label`, 14 / 500) står ovanför fältet med 8 px mellanrum och är kopplad med `for`. Platshållaren ersätter aldrig etiketten.

**Hjälptext** (`.m-field__hint`, *tillägg*): 13 px i `--color-foreground-muted` under fältet, kopplad med `aria-describedby`.

**Inaktivt fält** (*tillägg*). Fältet får `disabled`.

| Egenskap | Värde |
|---|---|
| Bakgrund | `#EDF0F2` (`--input-bg-disabled`) |
| Kant | 1 px `#D5DDE1` (`--input-border-disabled`) |
| Text | `#51616B` (`--input-fg-disabled`), 5,6:1 mot bakgrunden |
| Etikett | `--color-foreground-muted` |
| Platshållare | Visas inte |

- En hjälptext under fältet säger vad som krävs: "Villkoren kan ändras när du har valt en kund."
- Ett inaktivt fält valideras inte och visar inget fel.
- Ett låst värde är inte ett inaktivt fält. Det som inte går att ändra alls, till exempel uppgifterna i en bokförd verifikation, visas som text.

**Ogiltigt fält.** Fältet får `aria-invalid="true"`, vilket ger kanten `--color-danger`. Under fältet står ett felmeddelande (`.m-field__error`): 13 px i `--color-danger-fg` med ikonen `circle-alert` på 16 px, kopplat till fältet med `aria-describedby`. Meddelandet säger vad som ska stå i fältet, inte bara att det är fel: "Organisationsnumret ska ha tio siffror."

Kryssruta (`.m-check`): 18 px, `accent-color` i primärfärgen, texten 14 px i `--color-foreground-secondary`. Inaktiv (*tillägg*): rutan får webbläsarens gråa utseende och texten `--color-foreground-muted`.

**Lista** (*tillägg*): `<select>` med klassen `.m-input` och webbläsarens egen pil. Det första valet är tomt och säger vad som ska väljas, till exempel "Välj företagsform". Används i formuläret för det första räkenskapsåret.

Lista med förvalt värde: när ett svar nästan alltid är rätt är det valt från början, och det tomma valet saknas. Land är Sverige för en ny leverantör. Är det sparade eller skickade värdet inte ett av valen står "Välj land" först och är valt, så att listan inte visar ett värde som ingen har valt.

**Flerradigt fält** (*tillägg*): `<textarea>` med klassen `.m-input` (`textarea.m-input`) och `rows="3"`. Samma kant, text och fel som andra fält, och användaren kan dra det högre. Används för adressen på `/foretag/<id>/leverantorer/ny`. Leptos skriver innehållet i en `<textarea>` utan escaping, så sätt det alltid med `inner_html=textarea_html(…)`, aldrig som barn eller med `prop:value`. Annars kan en text som någon annan har skrivit bli HTML på sidan.

**Valfria fält** (*tillägg*): i ett formulär där de flesta fält är valfria har de "(valfritt)" i etiketten, som `.m-label__optional` i vikt 400 och `--color-foreground-muted`. De som krävs har ingen märkning i etiketten, bara `aria-required="true"`.

**Fält i par** (*tillägg*): `.m-field-pair` ställer två korta fält som hör ihop på en rad med halva bredden var: Postnummer och Ort. Fälten står i linje också när en etikett bryts eller bara det ena har ett fel. Under 340 px står de under varandra.

**Fält som bara gäller ibland** (*tillägg*): Clearingnummer gäller bara bankkonto och BIC bara IBAN. Utan JavaScript syns båda alltid, med hjälptexterna "Bara för bankkonto." och "Bara för IBAN.". Med JavaScript visas de bara för sin sort. Ett dolt fält har `hidden` på `.m-field` och `disabled` på fältet, så att det inte skickas. Ett fält med fel döljs inte förrän användaren byter sort.

**Fält som någon annan har ändrat** (*tillägg*): när uppgifterna har ändrats medan sidan var öppen sparas inget, och formuläret visas igen. Används på `/foretag/<id>/leverantorer/<nummer>/andra`.

| Vem har ändrat fältet | Fältet har | Texten under fältet |
|---|---|---|
| Bara den andra | Det sparade värdet | "Ändrat av <namn> från <före> till <efter> medan du hade sidan öppen. Fältet har det sparade värdet." |
| Båda, till olika värden | Användarens värde | "Du skrev <värde>. <Namn> ändrade samtidigt från <före> till <efter>, som är det sparade värdet." |
| Båda, till samma värde | Värdet | Ingen |
| Bara användaren | Användarens värde | Ingen |

- Texten är `.m-field__changed`, 13 / 600 i `--color-foreground`, över hjälptexten och kopplad med `aria-describedby`. Den är inte ett fel, så fältet har varken felkant eller `aria-invalid`.
- Ett tomt värde skrivs "tomt", och ett fält som användaren har tömt "Du tömde fältet."
- Över formuläret står `.m-notice--danger`: "<Namn> ändrade leverantören medan du hade sidan öppen, så inget sparades. Två fält är märkta nedan. Kontrollera dem och spara igen." Var det samma användare börjar den "Du ändrade leverantören i ett annat fönster".
- Fokus går till det första märkta fältet.

**Radiogrupp** (*tillägg*): `<fieldset>` utan ram och luft, med frågan som `<legend>` i `.m-label`, radioknapparna som `.m-check` på en rad med 24 px mellan, och hjälptexten under dem. Ett fel kopplas till gruppen med `aria-describedby` på `<fieldset>`, och fokus går till den första radioknappen. Exempel: frågan om kalenderår för handelsbolag på `/foretag/<id>/rakenskapsar/nytt`.

## Kort `.m-card`

Vit yta, kant 1 px `--color-border-subtle`, hörn 12, skugga `--shadow-card`.

| Variant | Luft | Används till |
|---|---|---|
| Standard | 24 | Diagram, text, sammanfattningar |
| `--compact` | 20 | Nyckeltal |
| `--form` | 40, med den större skuggan `--shadow-raised` | Inloggningskortet, välkomstläget, kortet "Ge tillgång" och felsidan på `/oauth/authorize`, och dialoger. Högst 420 px brett (`--card-width-form`). Under 480 px luft 24 |
| `--flush` | 0 | Kort som innehåller en tabell |

Kortrubriken är `.m-heading-card`. Rubrik och verktyg (periodval, filter) ligger på samma rad och radbryts vid behov.

## Nyckeltal `.m-kpi`

Ett kort per nyckeltal, överst på översikten.

| Del | Utseende |
|---|---|
| Etikett | 13 / 500, `--color-foreground-muted` |
| Tal | `.m-figure`, 28 px, radbryts aldrig |
| Minigraf | 100 × 40, till höger om talet. Linje 2 px i `--color-chart-income` med en punkt på sista värdet, eller staplar för kvartal |
| Bildtext | 11 px under grafen: perioden grafen visar, till exempel "jan–dec" |
| Kommentar | 13 px, `--color-foreground-secondary`: vad talet bygger på |

Minigrafen har `role="img"` och en `aria-label` som beskriver förloppet i ord. Samma text ligger som `title`.

## Segmentväljare `.m-segmented`

Väljer ett av få lägen, till exempel Månad, Kvartal, År.

| Egenskap | Värde |
|---|---|
| Ram | Vit, kant 1 px `--color-border`, hörn 8, luft 3, skugga `--shadow-control` |
| Val | 30 px högt, 13 / 600, hörn 6, text `--color-foreground-secondary` |
| Valt | Bakgrund `--color-selected`, vit text, `aria-pressed="true"` |
| Hover (*tillägg*) | Bakgrund `--color-surface-subtle` |
| Inaktivt (*tillägg*) | 35 % opacitet, `disabled` |

Gruppen har `role="group"` och en `aria-label`.

## Filterflik `.m-tab`

Filtrerar en lista. Varje flik visar sitt antal.

| Egenskap | Värde |
|---|---|
| Form | Piller, 36 px högt, kant 1 px `--color-border`, skugga `--shadow-control`, 13 / 600 |
| Antal | Samma storlek, vikt 500 |
| Vald | Bakgrund och kant `--color-selected`, vit text, `aria-pressed="true"` |
| Inaktiv (*tillägg*) | 35 % opacitet, `disabled`. Används när filtret inte har några träffar |

Variant som länk (*tillägg*), när filtret står i adressen och ska fungera utan JavaScript och gå att länka till:

- Flikarna är `<a class="m-tab">` i en `<nav>` med `aria-label`, till exempel `<nav aria-label="Kontoklass">`. Varje länk går till samma sida med fliken i queryn och behåller sökningen.
- Den valda fliken har `aria-current="true"` i stället för `aria-pressed`, och samma utseende som vald. Bara en flik är vald.
- Antalet står som `.m-tab__count` efter texten och följer sökningen.
- Används på `/foretag/<id>/kontoplan` för kontoklasserna. Där rullar flikraden i sidled inom sig själv under 480 px i stället för att radbrytas.

## Periodstegare `.m-stepper`

Två ikonknappar med periodens namn emellan: ‹ december 2026 ›. Pilarna är `chevron-left` och `chevron-right`.

- Etiketten är 14 / 600, minst 132 px bred så att pilarna inte flyttar sig, och har `aria-live="polite"`.
- Pilen blir inaktiv när det inte finns fler perioder åt det hållet.
- Används tillsammans med segmentväljaren: År visar tolv månader, Kvartal tre månader, Månad veckor.

## Chip `.m-chip`

Kort etikett för område eller status. 12 / 600, luft 3 × 10, piller.

| Variant | Färger | Exempel |
|---|---|---|
| Neutral | `#EDF0F2` / `#33454F` | Bokföring, Lön, Moms |
| `--success` | `#E3F1EC` / `#134A3F` | Bokförd, Godkänd |
| `--warning` | `#FBEBD9` / `#7A3F0C` | Utkast |
| `--danger` | `#F9DDE0` / `#86132B` | Förfallen |

Status visas alltid med ord, aldrig bara med färg. "Godkänd" har dessutom en bock.

Räknaren `.m-count` är en ruta på 36 px med hörn 8 och en siffra, för listan "Att hantera". Samma färger som chipen.

## Säkerhet `.m-confidence`

Visar hur säker Maya är på ett förslag.

| Nivå | Visas som |
|---|---|
| Hög | ●●● Hög |
| Medel | ●●○ Medel |
| Låg | ●○○ Låg |

Punkterna är 9 px i primärfärgen och dolda för skärmläsare. Ordet bär betydelsen. Ett förslag med låg säkerhet ska också säga varför i sin kommentar, till exempel "Fakturan saknas, ladda upp den."

## Meddelande `.m-notice`

Kort besked i direkt anslutning till det som hände. Bakgrund `--color-neutral-bg`, kant 1 px, hörn 8, luft 12 × 14, text 14 px, eventuell ikon 18 px till vänster. `role="status"`.

Texten säger vad som hände och vad man kan göra: "Inloggningen avbröts. Inget har ändrats – försök igen när du vill."

| Variant | Utseende | Används till |
|---|---|---|
| Standard | Bakgrund `--color-neutral-bg`, kant `--color-border`, `role="status"` | Besked som inte är fel: avbrutet, sparat |
| `--danger` | Bakgrund `--color-danger-bg`, kant `--color-danger`, text `--color-danger-fg`, alltid med ikonen `circle-alert`, `role="alert"` | Något gick fel och användaren behöver göra om det: "Underlaget gick inte att läsa. Ladda upp filen igen som PDF eller bild." |

## Tabell `.m-table`

| Del | Utseende |
|---|---|
| Cell | Luft 12 × 16, 14 px, ingen radbrytning, underkant 1 px `--color-border-subtle` |
| Huvud | 12 / 600, `--color-foreground-muted`, bakgrund `--color-surface-subtle` |
| Rad vid hover | Bakgrund `--color-surface-subtle` |
| Sista raden | Ingen underkant |
| Belopp | Högerställt (`.m-table__amount`), tabellsiffror, enheten i kolumnrubriken |
| Rubrikcell i rad | `<th scope="row">` med titel i vikt 600 och en kommentar i 13 px under |

Regler:

- Riktig `<table>` med en rad i `<thead>` och `<th scope="col">`.
- Kolumnbredder i procent på första raden.
- `border-collapse: separate` med linjerna på cellerna.
- Tabellen ligger i `.m-table-scroll` och har en minsta bredd, så att den rullar i sidled i stället för att tryckas ihop.
- Underlag är en länk till filen. Saknas det står "Saknas" i varningsfärgen.

Variant `.m-table--stack` (*tillägg*), för listor som ska gå att läsa på smal skärm utan att rulla i sidled, som passkeys och AI-klienter på `/konto`:

- Under 560 px blir varje rad ett block. Rubrikcellen (`<th scope="row">`) står överst och de andra cellerna under den. En sista cell utan `data-label`, till exempel "Ta bort", står till höger (`td:last-child:not([data-label])`). Har alla celler `data-label` står de under varandra.
- Varje cell under rubrikcellen har sin kolumnrubrik i `data-label`, som visas framför värdet i `--color-foreground-muted`.
- Kolumnrubrikerna i `<thead>` finns kvar för skärmläsare men syns inte.
- Används på `/konto` för passkeys och AI-klienter, och på `/foretag` för företagen.
- Är rubrikcellen en länk fyller länken cellens höjd, så att klickytan är minst 36 px.

Variant `.m-table--actions-below` (*tillägg*), tillsammans med `.m-table--stack`, för rader med flera knappar som inte ryms bredvid rubrikcellen:

- Under 560 px står den sista cellen utan `data-label` under radens övriga celler, vänsterställd, med 8 px luft ovanför. Knapparna står i den ordning de har på raden.
- En sista cell utan knapp eller länk tar ingen plats.

Variant `.m-table--card` (*tillägg*), tillsammans med `.m-table--stack`, för en kort tabell inuti ett kort som är smalt också på en bred skärm:

- Varje rad är alltid ett block med en linje över och under. Rubrikcellen står till vänster, den andra cellen (ett chip) till höger och den sista (knapparna) under dem. En tom cell tar ingen plats.
- Tabellen har ingen sidluft, eftersom kortet har den, och raderna ingen hover.
- Kolumnrubrikerna finns kvar för skärmläsare men syns inte.

Variant `.m-table--top` (*tillägg*), för rader där ett värde kan ha flera rader: cellerna börjar överst i stället för att centreras. Ett värde med egna radbrytningar, som en adress, står i `.m-table__lines`.

Grupprader (*tillägg*), för en lista som är indelad i grupper:

- Varje grupp är en egen `<tbody>`, som börjar med en rad med `<th scope="rowgroup" colspan="…">` över hela bredden, till exempel "19 Kassa och bank".
- Gruppraden har 13 / 600 i `--color-foreground-secondary` på `--table-head-bg`. Mellan grupperna står en linje i `--table-row-border`.
- Under 560 px, med `.m-table--stack`, står gruppraden som ett eget block över gruppens rader.

**Exempel: kontotabellen** på `/foretag/<id>/kontoplan` (*tillägg*). `.m-card--flush` med rubriken "Konton", flikarna som länkar och sökningen, och en tabell med `.m-table--stack`, grupprader per kontogrupp och `aria-labelledby` mot rubriken.

| Kolumn | Innehåll |
|---|---|
| Konto, 12 % | `<th scope="row">` med numret som `.m-num` |
| Namn, 58 % | Namnet, som bryts (`.m-table__wrap`), och under det "Eget konto" eller "Hette <namn> i BAS 2026" som `.m-table__note` |
| Status, 14 % | Tom för ett aktivt konto, det neutrala `.m-chip` "Inaktivt" för ett inaktivt |
| Åtgärd, 16 % | "Ändra", liten sekundär länk med `aria-label="Ändra konto <nummer> <namn>"` |

Varje rad har `id="konto-<nummer>"`, så att en adress med `#konto-<nummer>` visar raden. Under 560 px står numret och namnet på samma rad, statusen under namnet utan etikett, och en tom statuscell tar ingen plats.

**Exempel: leverantörslistan** på `/foretag/<id>/leverantorer` (*tillägg*). `.m-card--flush` med sökningen och raden "Visar 3 av 12 leverantörer" (`role="status"`), och en tabell med `.m-table--stack` och `aria-label="Leverantörer"`, sorterad på namn i svensk ordning.

| Kolumn | Innehåll |
|---|---|
| Leverantör, 40 % | `<th scope="row">` med namnet som länk, som fyller cellens höjd, och under det "Leverantör <nummer>" som `.m-table__note`, med " · <land>" utanför Sverige. Vill ett förslag som väntar ändra leverantören står "I ett förslag som väntar" på en egen rad |
| Organisationsnummer, 20 % | Numret som `.m-num`, eller "–" |
| Betalas till, 28 % | Det förvalda betalkontot, "Bankgiro 991-2346", och under det "1 konto till" när det finns fler. "–" utan betalkonto |
| Status, 12 % | Det neutrala `.m-chip` "Inaktiv", tom för en aktiv leverantör |

Under 560 px står chipet till höger om namnet utan etikett, och en tom statuscell tar ingen plats.

**Exempel: betalkontona** i kortet "Betalning" på `/foretag/<id>/leverantorer/<nummer>` (*tillägg*). En tabell med `.m-table--stack .m-table--card` och `aria-label="Betalkonton"`, det förvalda först och sedan i den ordning de lades till.

| Kolumn | Innehåll |
|---|---|
| Betalkonto | `<th scope="row">` med sort och nummer, "Bankgiro 991-2346", och BIC som `.m-table__note`. Ett IBAN bryts mellan sina grupper |
| Förvalt | Det neutrala `.m-chip` "Förvalt", annars tom |
| Åtgärd | "Gör till förvalt" och "Ta bort", små sekundära knappar med sort och nummer i `aria-label`: "Gör till förvalt: bankgiro 991-2346" och "Ta bort bankgiro 991-2346" |

Det förvalda har "Ta bort" bara när det är det enda. Annars står "Gör ett annat konto till förvalt för att kunna ta bort det här." som `.m-field__hint` under tabellen. "Lägg till betalkonto" är en liten sekundär länk med `plus` på 16 px. Knapparna är vanliga POST utan bekräftelse, och beskedet överst på sidan är ändringen som den står i historiken. Utan betalkonton står "Inga betalkonton."

**Exempel: kortet "Räkenskapsår"** på `/foretag/<id>` (*tillägg*). `.m-card--flush` med rubriken i kortets huvud (`tabindex="-1"`, får fokus efter en ändring) och en tabell med `.m-table--stack .m-table--actions-below` och `aria-labelledby` mot rubriken.

| Kolumn | Innehåll |
|---|---|
| Räkenskapsår | `<th scope="row">` med perioden som `.m-num`, `2026-07-01 – 2027-06-30`, och kommentarerna som `.m-table__note`: "Pågår", "Har tagit slut", "Har inte börjat", "Företagets första räkenskapsår" |
| Status | "Öppet" som `.m-chip--success`, eller "Stängt" som neutralt `.m-chip` med ikonen `lock` på 12 px och "<dag> av <namn>" som `.m-table__note` under |
| Åtgärd | "Stäng året" och "Ta bort", små sekundära knappar, "Stäng året" först. En inaktiv "Stäng året" kopplas med `aria-describedby` till texten "Räkenskapsår stängs i tur och ordning, det äldsta först." under tabellen |

Kortets fot har "Lägg till nästa år" som liten sekundär knapp med ikonen `plus` och hjälptexten "Nästa år blir <period>." bredvid. Utan år har kortet ingen tabell, bara en text och knappen "Lägg till räkenskapsår" (`.m-button--md .m-button--primary`, `plus` 18 px). Stängning och borttagning bekräftas i en dialog enligt "Dialog", där perioden i rubriken bara bryts vid tankstrecket.

## Diagram

### Staplar, intäkter och kostnader

| Del | Utseende |
|---|---|
| Rityta | 240 px hög, baslinje 1 px `--color-chart-axis`, tre stödlinjer i `--color-chart-grid` |
| Stapel | Rundad överkant 4 px, rak mot baslinjen. 14 px bred per månad, bredare när perioden har färre staplar |
| Par | Intäkter till vänster, kostnader till höger, 2 px emellan |
| Axel | 12 px i `--color-foreground-muted`. Enheten står bara på översta värdet: "300 tkr" |
| Teckenförklaring | Ovanför diagrammet, med periodens summa för intäkter, kostnader och resultat |

- Axeln börjar alltid på noll och väljer ett jämnt maxvärde efter periodens högsta stapel.
- Varje stapelpar har en `title` med exakta värden. Hela diagrammet har `role="img"` och en `aria-label`.
- Text i diagram har textfärg, aldrig seriens färg.
- Färgen följer serien: intäkter är alltid `--color-chart-income`, kostnader alltid `--color-chart-cost`.

### Minigraf

Se Nyckeltal. Linje 2 px, punkt med radie 4 och vit ring på sista värdet, ingen axel.

## Godkännande

Mönstret som bär hela produkten: Maya föreslår, användaren godkänner.

**En rad i kön** visar område, förslaget med kommentar, kontering, underlag, säkerhet, belopp och beslut.

| Läge | Beslutskolumnen |
|---|---|
| Väntar | Sekundär knapp "Granska" och primär knapp "Godkänn" |
| Godkänd | Chip "Godkänd" med bock och textknappen "Ångra" |

**Sammanfattningen** ovanför kön har:

- Sektionsrubrik med antalet: "9 förslag väntar på ditt godkännande".
- En mening om vad Maya har gjort, och löftet: "Inget bokförs, betalas eller skickas förrän du har godkänt."
- Antal förslag per område.
- Knappen "Godkänn alla med hög säkerhet (6)". Den tar aldrig med förslag med medel eller låg säkerhet.

Regler:

- Ett godkännande går alltid att ångra direkt. Undantagen är förslag till kontoplanen och leverantörsregistret, se nedan.
- "Ångra" tar bara tillbaka det som inte är bokfört. Ett godkänt verifikat är bokfört och rättas med ett nytt verifikat, inte genom att det gamla ändras eller tas bort (BFL 5 kap. 5 §).
- Räknaren i toppmenyn och antalen i filterflikarna följer med när något godkänns.
- Förslag som saknar underlag eller har låg säkerhet säger det i klartext.

**Exempel: förslag till kontoplanen** på `/foretag/<id>/kontoplan` (*tillägg*). Förslagen kommer från AI-klienter genom MCP och står mellan sidans rubrik och kortet "Konton".

| Del | Utseende |
|---|---|
| Sektion | `id="forslag"`, rubriken "<n> förslag väntar på ditt godkännande" (`<h2>`, `.m-heading-section`) och meningen "Förslagen kommer från AI-klienter. Inget i kontoplanen ändras förrän du har godkänt." Utan förslag som väntar finns ingen sektion |
| Kort | Ett `.m-card` per förslag med `id="forslag-<id>"` och rubriken "Förslag från <programmets namn>" (`<h3>`, `.m-heading-card`). Ett program utan namn heter "ett namnlöst program". Långa namn bryts |
| Meta | "<tidpunkt> · <n> ändringar · genom din tillgång" i 13 px, `--color-foreground-muted`, eller "genom <namn>s tillgång" när en annan användare gav tillgången |
| Motivering | Etiketten "Programmets motivering" i 12 / 600 och texten i en `<blockquote>` med en vänsterkant på 4 px i `--color-border-strong`, med radbrytningarna kvar. Den står aldrig i ett `.m-notice`, så att programmets text inte kan tas för Mayas egen. Programmets text visas alltid som text, aldrig som HTML |
| Ändringar | Tabell med `.m-table--stack` och kolumnerna Ändring ("Lägg till", "Byt namn", "Inaktivera", "Aktivera", "Ta bort"), Konto och Namn. Under namnet står "Kontogrupp 69 Övriga externa kostnader" eller "Heter i dag <namn>" som `.m-table__note`. De tio första står i kortet och resten i ett `<details>` med texten "Visa alla <n> ändringar" |
| Hinder | Går förslaget inte att godkänna står det neutrala `.m-notice` "Förslaget går inte att godkänna: <orsak>. Avvisa det och be programmet föreslå på nytt." i kortet, och raden har "Går inte: <orsak>." under namnet. "Godkänn" är inaktiv och kopplad till beskedet med `aria-describedby` |
| Knappar | "Avvisa" (sekundär) och "Godkänn" (primär), `.m-button--md`, till höger. Inaktiva tills sidan är hydrerad. Medan servern svarar säger de "Avvisar …" och "Godkänner …" |

Efter ett beslut står ett `.m-notice` där kortet stod och får fokus: "Förslaget från <program> är godkänt. <n> ändringar är gjorda." med textknappen "Ångra" (`.m-button--ghost`), eller "… är avvisat. Inget har ändrats." Ett fel står som `.m-notice--danger` i kortet, och fokus går tillbaka till knappen.

"Beslutade förslag" står sist, efter kontona, i ett `.m-card--flush` med de tio senaste: programmets namn, tidpunkten och vem som beslutade, och statusen som `.m-chip--success` "Godkänt" med ikonen `check` på 12 px, eller det neutrala "Avvisat" eller "Ångrat". Ändringarna står i ett `<details>` med texten "Visa ändringarna".

Villkoret för "Ångra" på ett förslag till kontoplanen: det går så länge inget av förslagets konton har ändrats efter godkännandet, i webben eller av ett annat förslag. Annars är "Ångra" inaktiv, med texten "Går inte att ångra, eftersom kontona har ändrats efter godkännandet." kopplad med `aria-describedby`. Det är en avvikelse från regeln att ett godkännande alltid går att ångra, eftersom ångrandet annars skulle skriva över en senare ändring.

**Exempel: förslag till leverantörsregistret** på `/foretag/<id>/leverantorer` (*tillägg*). Sektionen, kortets rubrik, motiveringen och knapparna är desamma som för kontoplanen. Sektionen står först på sidan, före listan, och meningen är "Förslagen kommer från AI-klienter. Inget i leverantörsregistret ändras förrän du har godkänt." Det här skiljer sig:

| Del | Utseende |
|---|---|
| Meta | "<tidpunkt> · genom din tillgång", utan antal |
| Vad det gäller | Under motiveringen, i vikt 600: "Registrera ny leverantör" eller "Ändra leverantör <nummer> <namn>" med leverantören som länk |
| Uppgifter | Tabell med `.m-table--stack .m-table--top` och kolumnerna Uppgift, I dag och Förslag. En ny leverantör har ingen kolumn "I dag". Bara det som är ifyllt eller ändras visas. Ett tomt värde är "–", och det som töms eller tas bort "Tas bort" |
| Betalkonton | Raderna "Nytt betalkonto", "Förvalt betalkonto" och "Betalkonto", med sort och nummer. BIC och "Blir förvalt" står under numret som `.m-table__note` |
| Betalning | Lägger förslaget till ett betalkonto eller byter det förvalda står det neutrala `.m-notice` "Förslaget ändrar vart pengar kan betalas. Jämför numret med fakturan, och kontakta leverantören på ett sätt du redan känner till om det är nytt." över knapparna, också för en ny leverantör |
| Hinder | `.m-notice` som för kontoplanen, men utan texter på raderna |
| Knappar | Ett vanligt POST med bara förslagets id. De fungerar utan JavaScript och är aktiva från början |

Efter ett beslut laddas sidan om, och beskedet står överst och får fokus med `autofocus`: "Förslaget från <program> är godkänt. <Namn> är registrerad som leverantör <nummer>." eller "… Leverantör <nummer> <namn> är ändrad.", båda med "Ångra", "… är avvisat. Inget har ändrats." eller "… är ångrat."

Under "Beslutade förslag" står uppgifterna i ett `<details>` med texten "Visa uppgifterna", med kolumnen "Före" i stället för "I dag". Är innehållet raderat står "Uppgifterna är raderade." i stället. Bredvid "Ångra" står en text, kopplad med `aria-describedby`, i två fall: "Ångra tar bort leverantören." för en registrering, eller "Går inte att ångra, eftersom <orsak>." när knappen är inaktiv. Det går så länge leverantören inte har ändrats efter godkännandet.

På leverantörens sida står `.m-notice` "Ett förslag från <program> vill ändra leverantören." med länken "Visa förslaget" över korten så länge förslaget väntar. "Ta bort leverantör" är då ersatt av texten "Leverantören kan tas bort när förslaget är godkänt eller avvisat."

**Text från andra i sidans titel.** Leptos skriver `<title>` utan escaping på servern. En titel med ett namn i sätts därför alltid med `title_text(…)`.

## Välkomstläge

Det första användaren skapar, när en lista är tom. Används på `/foretag` när användaren inte har några företag.

| Del | Utseende |
|---|---|
| Sida | Bokföringslinjer (`.m-ledger-lines`) bakom, som `/logga-in`, men med hela toppmenyn |
| Kort | `.m-card--form`, högst 420 px brett (`--card-width-form`), centrerat |
| Rubrik | `.m-heading-page`, till exempel "Ditt första företag", dubbellinje och en mening i 15 px om vad som skapas |
| Formulär | Direkt i kortet, med fält, hjälptexter och fel enligt "Fält" |
| Huvudknapp | Stor primärknapp i full bredd (`--lg --primary --block`). Ingen "Avbryt", eftersom det inte finns något att gå tillbaka till |

Fokus står i första fältet när sidan öppnas.

## Formulär på egen sida

Ett formulär som skapar något, när det redan finns annat i listan. Används på `/foretag/nytt`.

| Del | Utseende |
|---|---|
| Rubrik | `.m-heading-page` med dubbellinje, som andra sidor |
| Kort | `.m-card`, högst `--card-width-form` brett, vänsterställt under rubriken |
| Fält | Etikett, fält och hjälptext enligt "Fält". Fel står under fältet, och hjälptexten står kvar |
| Knappar | Under fälten: mellanstor primärknapp (`--md --primary`) först och textknappen "Avbryt" (`--md --ghost`) som en länk tillbaka. Kortet har ingen annan primärknapp |

- Formuläret har `novalidate`, och fälten `aria-required="true"` i stället för `required`.
- Knapparna är aktiva även när fälten är tomma. Medan servern svarar är primärknappen inaktiv och säger vad som pågår, till exempel "Registrerar …".
- Fel som inte hör till ett fält visas som `.m-notice--danger` ovanför knapparna.
- Utan JavaScript skickas formuläret som ett vanligt POST, och felen visas på en ny rendering med värdena kvar.

## Formulär med grupper

Ett formulär med många fält (*tillägg*). Används på `/foretag/<id>/leverantorer/ny` och `/foretag/<id>/leverantorer/<nummer>/andra`. Det skiljer sig från "Formulär på egen sida" genom att det har hela sidans bredd.

| Del | Utseende |
|---|---|
| Rubrik | `.m-heading-page` med dubbellinje och en mening under som säger vad som krävs: "Bara namn och land krävs. Resten kan du lägga till senare." |
| Grupper | `.m-form-groups`, ett rutnät med `repeat(auto-fit, minmax(min(300px, 100%), 1fr))`. Tre grupper står bredvid varandra vid 1 280 px och under varandra på en smal skärm |
| Grupp | `<fieldset class="m-card m-fieldset">` med rubriken som `<legend class="m-heading-card">` och 16 px mellan fälten. En hjälptext som gäller hela gruppen står överst som `.m-field__hint` |
| Knappar | Under grupperna: mellanstor primärknapp först och textknappen "Avbryt" som en länk tillbaka |

I övrigt gäller reglerna för "Formulär på egen sida".

**Sammanfattning av fel.** Har fler än ett fält fel står `.m-notice--danger` över den första gruppen: "Två uppgifter behöver rättas: Organisationsnummer och Betalkontots nummer."

- Antalet skrivs med bokstäver till tolv och sedan med siffror. Varje namn är en länk till fältet, `href="#<id>"`, som flyttar fokus dit. Länkarna har textens färg och är understrukna.
- Felen står i samma ordning som fälten, och varje fel står dessutom under sitt fält.
- Fokus går till det första fältet med fel, inte till sammanfattningen.
- Med ett enda fel finns ingen sammanfattning.

**Uppgifterna som text.** Leverantörens sida visar samma grupper i samma rutnät, `.m-form-groups`, med ett `<section class="m-card">` per grupp och uppgifterna i en `<dl>`. Bara det som är ifyllt visas. "Ändra uppgifter" till höger om rubriken är sidans enda primärknapp.

## Bekräfta på egen sida

En borttagning som ska fungera utan JavaScript bekräftas på en egen sida i stället för i en dialog (*tillägg*). Används på `/foretag/<id>/leverantorer/<nummer>/ta-bort`.

| Del | Utseende |
|---|---|
| Rubrik | `.m-heading-page` med dubbellinje och vad som tas bort: "Ta bort Kontorsgrossisten AB?" Över den en länk tillbaka med `arrow-left` |
| Kort | `.m-card`, högst `--card-width-form` brett, med vad som raderas, vad som blir kvar och ett alternativ som går att ångra |
| Knappar | "Avbryt" först, sekundär och en länk tillbaka, och sedan "Ta bort leverantör", primär, som skickar ett POST |

Knappen som leder till sidan heter också "Ta bort leverantör" och är sekundär. Beskedet "<Namn> är borttagen." står på listan efteråt.

## Inloggning med passkey

Sidan `/logga-in`.

| Del           | Utseende                                                                                     |
| ------------- | -------------------------------------------------------------------------------------------- |
| Sida          | Toppmenyn med bara ordmärket, bokföringslinjer (`.m-ledger-lines`) bakom                      |
| Kort          | `.m-card--form`, högst 420 px brett (`--card-width-form`), centrerat                          |
| Rubrik        | `.m-heading-page` "Logga in", dubbellinje, meningen "Maya använder passkeys i stället för lösenord." i 15 px |
| Kryssruta     | "Håll mig inloggad på den här enheten" med hjälptexten "Annars loggas du ut när webbläsaren stängs, senast efter 12 timmar." |
| Huvudknapp    | Stor primärknapp i full bredd, "Logga in med passkey" med ikonen `fingerprint-pattern`, 20 px |
| Under kortet  | "Har du fått en engångskod? Använd den här", länk till `/skapa-konto`                         |

Flödet:

1. Huvudknappen renderas inaktiv från servern och blir aktiv när sidan är klar. Utan JavaScript står "Passkeys kräver JavaScript. Slå på JavaScript för den här sidan och ladda om." i kortet.
2. Huvudknappen öppnar enhetens egen dialogruta. Den ritas av webbläsaren eller systemet, inte av Maya. Medan den är öppen är knappen inaktiv och visar "Väntar på passkey …".
3. Bekräftad passkey leder till sidan i `next`, annars till startsidan.
4. Avbruten inloggning visar ett neutralt meddelande i kortet. Inget fel, ingen röd färg. Fel som användaren behöver göra något åt visas som `.m-notice--danger` ovanför huvudknappen.

## Skapa konto med engångskod

Sidan `/skapa-konto` har samma layout som inloggningen. Kortet visar ett steg i taget, och varje steg är ett formulär där Enter gör samma sak som huvudknappen. När steget byts flyttas fokus till det första fältet.

| Steg | Innehåll |
|---|---|
| Kod | Fältet Engångskod med hjälptext och `autocomplete="off"`, `autocapitalize="characters"`, `spellcheck="false"`. Knappen "Fortsätt", som visar "Kontrollerar koden …" medan koden kontrolleras |
| Nytt konto | Rubriken "Skapa konto", koden och när den slutar gälla med länken "Byt kod", fälten Namn och E-postadress, knappen "Skapa konto med passkey" |
| Ny passkey | Rubriken "Ny passkey", användarens namn och e-postadress som text, knappen "Lägg till passkey" |

Under kortet står "Har du redan en passkey? Logga in". Fel i fälten visas under fältet enligt "Fält", och knapparna är aktiva även när fälten är tomma.

## Ge tillgång

Sidan `/oauth/authorize`, där användaren ger en AI-klient tillgång till Maya. Samma layout som inloggningen: toppmenyn med bara ordmärket, även när användaren är inloggad, bokföringslinjer bakom och ett `.m-card--form`.

| Del | Utseende |
|---|---|
| Rubrik | `.m-heading-page` "Ge <namn> tillgång till Maya?" med dubbellinjen. Har namnet fler än 40 tecken, eller saknas det, är rubriken "Ge ett program tillgång till Maya?", och hela namnet står bara under Program |
| Ingress | Vad programmet får läsa, att det inte kan ändra något och att det som läses kan skickas till programmets AI-tjänst, i 15 px. Ber programmet om scope `propose` säger ingressen också att det kan föreslå ändringar, som användaren godkänner eller avvisar i Maya, och att det inte själv kan ändra något. Den säger också vad förslagen kan gälla: "I den här versionen gäller det kontoplanen och leverantörerna." Har användaren redan gett samma program tillgång att bara läsa börjar ingressen med "Programmet har redan tillgång att läsa. Nu ber det om att också få föreslå ändringar." |
| Uppgifter | `<dl>` som i steget "Ny passkey" på `/skapa-konto`: Inloggad som (namn och e-postadress, med textknappen "Byt konto", `.m-button--ghost`), Program (namnet med hjälptexten "Namnet anges av programmet självt.", eller "Programmet har inte uppgett något namn.") och Svaret skickas till |
| Besked om adressen | `.m-notice` ovanför knapparna. Loopback-adress: "Programmet körs på den här datorn. Ge bara tillgång om du själv just bad det ansluta till Maya." Annars: "Programmet tar emot svaret på <värd>. Ge bara tillgång om du känner igen adressen och själv just bad programmet ansluta till Maya." Värden skrivs i ASCII-form (punycode) |
| Huvudknapp | Stor primärknapp i full bredd, "Ge tillgång med passkey" med ikonen `fingerprint-pattern`, 20 px |
| Avbryt | `.m-button--md .m-button--ghost .m-button--block` under huvudknappen, i ett vanligt formulär som fungerar utan JavaScript |
| Hjälptext | `.m-field__hint` under knapparna: "Tillgången gäller tills du kopplar från programmet på sidan Konto, eller efter 30 dagar utan användning." |

Flödet:

1. Huvudknappen renderas inaktiv från servern och blir aktiv när sidan är klar. Ingen knapp har autofocus. Utan JavaScript står samma text som på `/logga-in`.
2. Huvudknappen öppnar enhetens dialogruta för passkey. Medan den är öppen är båda knapparna inaktiva och huvudknappen visar "Väntar på passkey …".
3. Fel visas ovanför knapparna, och knapparna blir aktiva igen:
   - Avbruten dialog: neutralt `.m-notice`, "Ingen tillgång gavs. Inget har ändrats – försök igen när du vill."
   - Tillståndet har gått ut: neutralt, "Det tog för lång tid. Försök igen."
   - En passkey som hör till ett annat konto, en räknare som inte har ökat och en server som inte svarar: `.m-notice--danger`.
4. Långa namn och adresser bryts (`overflow-wrap: anywhere`), så att sidan inte rullar i sidled ner till 320 px.

Felsidan för en okänd klient eller adress har samma kort med rubriken "Anslutningen kan inte fortsätta", texten och länken "Till Maya" som `a.m-button--md .m-button--secondary .m-button--block`.

## Dialog `.m-overlay`

Toning i `--color-overlay` över hela sidan med innehållet centrerat. Är dialogen högre än fönstret, till exempel med ett långt namn i rubriken på en smal skärm, börjar den överst och rullar inom toningen. Dialogen har `role="dialog"`, `aria-modal="true"` och en rubrik kopplad med `aria-labelledby`. Fokus flyttas in när den öppnas och tillbaka till knappen som öppnade den när den stängs. Esc stänger.
