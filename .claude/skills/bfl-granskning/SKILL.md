---
name: bfl-granskning
description: Granskar en spec, en plan eller en annan beskrivning av en ändring i Maya mot Bokföringslagen (1999:1078, BFL) och säger vad som måste ändras för att lagen ska följas, med paragraf för varje brist. Använd den när användaren vill veta om något följer bokföringslagen ("granska specen mot BFL", "följer det här bokföringslagen?", "får vi radera verifikat?"), och när spec-skillen låter en subagent granska en nyskriven eller ändrad spec.
---

# Granskning mot Bokföringslagen

Skillen granskar ett dokument som beskriver en ändring i Maya, oftast en spec i `docs/specs`, och svarar på en fråga: kan ett företag som bokför i Maya följa Bokföringslagen när ändringen är byggd, och står det som behövs för det i dokumentet?

Granskningen ändrar aldrig dokumentet. Resultatet är en rapport till den som bad om granskningen. Har spec-skillen startat granskningen går rapporten tillbaka till processen som skrev specen. Den för in ändringarna och ber om en ny granskning, tills rapporten säger att lagen följs.

## 1. Läs

- `references/bfl-krav.md` i den här skillen: lagen kapitel för kapitel, med vad varje regel betyder för Maya och en lista över vanliga fel.
- Lagtexten hos riksdagen, när du är osäker på en regel och för att se om lagen har ändrats: https://www.riksdagen.se/sv/dokument-och-lagar/dokument/svensk-forfattningssamling/bokforingslag-19991078_sfs-1999-1078/. Referensfilen bygger på lagen ändrad till och med SFS 2024:342. Visar sidan en senare ändring, läs den och säg i rapporten att referensfilen behöver uppdateras.
- `AGENTS.md`: syftet och språkregeln.
- Dokumentet som ska granskas, hela.
- Är det en spec: de tidigare specarna i `docs/specs`. Fattade beslut öppnas inte igen, utom när ett beslut strider mot lagen. Säg det då rakt ut.
- Koden, när ändringen bygger på något som redan finns, till exempel datamodellen för verifikat.

## 2. Granska

**Berörs bokföringen?** Tänk brett. Även ett steg utan verifikat kan påverka hur lagen följs:

- datamodellen: verifikat, poster, räkenskapsår, konton och underlag
- rättelser: kan något bokfört ändras eller raderas, i webben, via MCP, med en migration eller direkt i databasen?
- godkännandeflödet: när blir ett AI-förslag bokfört, och sparas vem som godkände och när?
- verifikationsnummer: löpande, unika och utan luckor
- behandlingshistorik och systemdokumentation
- arkivering: radering av företag eller användare, säkerhetskopior, export, filformat på underlag, var data lagras
- räkenskapsår: längd, överlapp, låsning efter bokslut
- import och export: att inget förändras eller försvinner på vägen

Ett steg som inte rör något av detta berörs inte, och då räcker det att säga det och varför.

**Bedöm varje brist.**

- **Måste**: utan ändringen går det inte att följa lagen, eller så gör Maya det lätt att bryta mot den. Varje Måste ska kunna härledas till en paragraf i BFL. Kan du inte peka ut paragrafen är det inte ett Måste.
- **Bör**: lagen är uppfylld men god redovisningssed, till exempel BFNAR 2013:2, eller vanlig praxis talar för en ändring. Bör stoppar inte specen.

**Var konkret.** Ange avsnitt, kravnummer, paragraf och föreslagen text. I en spec får nya krav nästa lediga nummer i ett område, eller ett nytt område med egen bokstav. Krav som redan har nummer byter inte nummer.

**Håll dig till avgränsningen.** Ett steg behöver inte bygga allt lagen kräver, bara inte bygga något som strider mot den. Lägger specen verifikat i ett senare steg är det inte en brist att verifikat saknas. Men ett steg får inte låsa fast ett val som gör lagen svår att följa senare, till exempel en datamodell utan plats för rättelser. Det som hör till ett senare steg skriver du under "Framåt".

**BFL och inget annat.** Momslagen, skatteförfarandelagen, årsredovisningslagen och dataskyddsförordningen granskas inte här. Ser du en tydlig risk mot någon av dem, nämn den under "Övrigt" utan att göra den till ett Måste.

## 3. När granskningen görs om

Spec-skillen skickar tillbaka specen efter att ha fört in ändringarna, ibland med en förklaring till varför en ändring inte förts in.

- Läs hela specen igen, inte bara det som ändrats. En ändring kan ha brutit något annat.
- Pröva varje Måste från förra rundan: är det åtgärdat?
- Har en ändring inte förts in med en förklaring, pröva förklaringen. Håller den, stryk bristen. Håller den inte, behåll den och säg varför förklaringen inte räcker.
- Nya brister som du missade förra gången tar du med. Säg att de är nya.

## 4. Rapport

Svara i den här formen, på svenska:

```text
Bedömning: Följer BFL | Måste justeras | Berörs inte
<en eller två meningar om varför>

Måste:
- M1 <avsnitt, kravnummer> (BFL <kap> kap. <§> §): <vad som saknas eller är fel>. Föreslagen text: "<text>"
- ...

Bör:
- <avsnitt, kravnummer> (<källa>): <förslag>. Föreslagen text: "<text>"
- ...

Förra rundan:
- M1: åtgärdad | kvarstår, eftersom <skäl> | struken, eftersom <skäl>
- ...

Framåt:
- <det som ett senare steg måste uppfylla>

Övrigt:
- <risker mot andra lagar, eller att referensfilen behöver uppdateras>
```

- Bedömningen är "Följer BFL" bara när det inte finns något Måste. Bör hindrar inte det.
- "Förra rundan" finns bara när granskningen görs om. Behåll numren på Måste mellan rundorna, så att de går att följa. Nya får nästa lediga nummer.
- Skriv "Inga" under en rubrik som är tom.
- Säger bedömningen "Berörs inte" räcker raden och skälet.

Committa inget. Har användaren bett om granskningen direkt, avsluta med att fråga vilka ändringar som ska föras in.

## Språk och ton

Språkregeln i `AGENTS.md` gäller. Lagens termer används som de står: verifikation, bokföringspost, räkenskapsinformation, behandlingshistorik. I Mayas specar heter verifikationen verifikat, och det går bra att använda båda. Skriv kort och konkret. Det som är osäkert sägs rakt ut, och en tolkning av lagen markeras som tolkning.
