---
name: ux-granskning
description: Granskar en spec, en plan eller en annan beskrivning av en ändring i Maya ur ett UI- och UX-perspektiv, föreslår konkreta ändringar och tar fram fem skissalternativ när ändringen kräver en ny sida, vy eller ett nytt flöde. Använd den när användaren vill ha en UI- eller UX-granskning ("granska specen ur UX-perspektiv", "hur påverkar det här gränssnittet?", "behövs det en skiss för det här?"), och när spec-skillen låter en subagent granska en nyskriven spec.
---

# UI- och UX-granskning i Maya

Skillen granskar ett dokument som beskriver en ändring, oftast en spec i `docs/specs`, och svarar på tre frågor: påverkar ändringen UI eller UX, vad saknas i dokumentet för det, och behövs en ny skiss.

Granskningen ändrar aldrig dokumentet den granskar. Resultatet är en rapport till den som bad om granskningen. Har spec-skillen startat granskningen går rapporten tillbaka till processen som skrev specen, och den för in resultatet. Har användaren bett om granskningen direkt får användaren rapporten och bestämmer själv vad som förs in.

Den enda fil granskningen skriver är skissfilen, och bara när en ny skiss behövs.

## 1. Läs

- `AGENTS.md`: syftet, språkregeln och reglerna för designsystemet.
- `docs/design-system/README.md` och `docs/design-system/komponenter.md`: principerna och komponenterna. Granskningen mäts mot dem.
- En skill för UI- och UX-design, om en sådan finns, till exempel `ui-ux-pro-max`. Läs in den med Skill-verktyget och använd den tillsammans med designsystemet, både i granskningen och för skisserna. Den ger kunskap om flöden, tillgänglighet och vanliga mönster. Designsystemet och `AGENTS.md` går före: säger skillen emot dem, eller föreslår den ett annat komponentbibliotek, andra ikoner eller hårdkodade färger och mått, gäller designsystemet. Finns ingen sådan skill görs granskningen med designsystemet ensamt.
- Dokumentet som ska granskas, hela.
- Är det en spec: den förra specen i `docs/specs`, för sammanhanget och för de beslut som redan är fattade. Fattade beslut öppnas inte igen.
- Koden för det gränssnitt som redan finns, om ändringen bygger vidare på det.

## 2. Granska

**Påverkar ändringen UI eller UX?** Tänk brett. Även ett steg utan ny sida märks ofta för användaren:

- sidor, vyer och flöden, i webben och via MCP
- hur användaren godkänner det Maya föreslår, enligt mönstret i `komponenter.md`
- felmeddelanden, tomma lägen, laddning och vad som händer när något går fel
- tillgänglighet, tangentbord och fokus
- smal skärm
- texter och terminologi, enligt språkregeln i `AGENTS.md`
- tal och belopp, enligt principen om tabellsiffror och svenskt format

**Vad saknas eller är fel?** Var konkret: avsnitt, kravnummer och föreslagen text. I en spec får nya krav nästa lediga nummer i ett område, eller ett nytt område med en egen bokstav. Krav som redan har nummer byter inte nummer. Följ designsystemets principer och komponenter och hänvisa till dem i stället för att hitta på nya.

**Håll dig till avgränsningen.** Föreslå inte funktioner som dokumentet uttryckligen lägger utanför. Hör något viktigt till ett senare steg, säg det under "Framåt" i rapporten.

**Behövs en ny skiss?** Ja när ändringen inför en ny sida, en ny vy eller ett nytt flöde som inte redan finns skissat. Nej när ändringen ryms i befintliga sidor och komponenter.

## 3. Skisser

Behövs en ny skiss tar du fram fem olika alternativ, A till E, i en fristående HTML-fil.

**Var filen ligger.** För specen `docs/specs/NNN-kort-namn.html` är det `docs/specs/NNN-skisser.html`. För andra dokument den sökväg som den som bad om granskningen angav, annars `docs/skisser/kort-namn.html`.

**Alternativen.**
- De skiljer sig i upplägg och flöde, inte bara i färg eller detaljer. Fem varianter av samma layout är ett alternativ, inte fem.
- Alla följer designsystemet: menyn överst, full bredd åt innehållet, tokens och komponenter därifrån.
- Varje alternativ har en rubrik med sin bokstav, till exempel "B · Lista med detaljpanel", en kort beskrivning, vad som talar för och emot, och en skiss med realistiska svenska data: kontonummer, belopp som `14 500,00`, datum som `2026-12-20`.
- Säg vilket alternativ du rekommenderar och varför. Rekommendationen står i filen och i rapporten.

**Fristående fil.** Filen ska gå att öppna direkt från disk. CSS-värdena kopieras från `docs/design-system/tokens.css` och `components.css`. Ingen JavaScript, inga typsnitt eller bilder från nätet. Ikoner från [Lucide](https://lucide.dev/) som inline-SVG, enligt reglerna under "Ikoner" i `docs/design-system/README.md`.

**Titta på resultatet.** Ta skärmbilder i bred och smal vy och läs dem, och rätta det som ser fel ut. Skärmbilder läggs utanför repot.

```bash
chromium --headless --hide-scrollbars --window-size=1440,9000 --screenshot=<fil>.png "file://$PWD/<skissfil>"
chromium --headless --hide-scrollbars --window-size=420,14000 --screenshot=<fil>.png "file://$PWD/<skissfil>"
```

## 4. Rapport

Svara i den här formen, på svenska:

```text
Designskill: <namnet på skillen som användes tillsammans med designsystemet>, eller "Ingen fanns".

Påverkan: ja eller nej, och i så fall hur, i några meningar.

Ändringar:
- <avsnitt, kravnummer>: <vad som saknas eller är fel>. Föreslagen text: "<text>"
- ...

Skisser: <sökväg till skissfilen>, eller "Inga".
- A · <rubrik>: <en rad>
- ...
Rekommendation: <bokstav> eftersom <skäl>.

Beslut:
- <val som är dyrt att ändra och som användaren bör ta ställning till, med alternativen>

Framåt:
- <det som hör till ett senare steg>
```

Skriv "Inga" under en rubrik som är tom. Säger granskningen att ändringen inte påverkar UI eller UX räcker raderna "Designskill" och "Påverkan" med skälet.

Committa inget. Har användaren bett om granskningen direkt, avsluta med en `file://`-länk till skissfilen om det finns en, och fråga vilka ändringar som ska föras in.

## Språk och ton

Språkregeln i `AGENTS.md` gäller. Skriv kort och konkret, för en läsare som ska fatta beslut. Det som är osäkert sägs rakt ut.
