---
name: spec
description: Skriver specen för ett steg i Maya som en fristående HTML-fil i docs/specs, med fast struktur i tio avsnitt, och bygger en interaktiv beslutssida där användaren tar besluten och får en prompt att klistra in. Använd den varje gång användaren vill ha ett steg, en funktion eller en ändring beskriven före implementation ("skriv en spec för steg 2", "speca inloggningen", "vad blir nästa steg?", "planera kontoplanen"), även när ordet spec inte nämns. Använd den också när en spec i docs/specs ska ändras eller kontrolleras, och när användaren klistrar in en prompt som börjar med "Uppdatera specen docs/specs/".
---

# Spec för ett steg i Maya

Maya byggs i steg. Före varje steg skrivs en spec som användaren granskar. De val som är dyra att ändra i efterhand tar användaren på en interaktiv beslutssida, som ger en prompt att klistra in. Prompten för in besluten i specen.

Skillen används i två lägen:

| Läge | När | Resultat |
|---|---|---|
| **Skriv** | Användaren ber om en spec | `docs/specs/NNN-kort-namn.html`, `docs/specs/NNN-beslut.html` och, när steget behöver en ny skiss, `docs/specs/NNN-skisser.html` |
| **Lägg in besluten** | Användaren klistrar in prompten från beslutssidan | Uppdaterad spec |

Filer i skillen:

- `assets/spec-template.html` är mallen för specen, med all CSS och ett exempel på varje byggdel.
- `assets/decisions-template.html` är beslutssidan. Bara dess DATA-block ändras.
- `scripts/check_spec.py` kontrollerar specen och beslutssidans data.
- `scripts/check_decisions.mjs` provkör beslutssidan i en headless webbläsare.

`docs/specs/001-fungerande-server.html` är förebilden. Läs den en gång för att se detaljnivå och ton.

## Skriv

### 1. Förbered

- **Utgå från det senaste i `origin/main`.** Kör `git fetch origin` och `git switch --detach origin/main` innan du läser något annat, så att specerna och koden du läser är de senaste och inte det som råkar vara utcheckat. Har arbetskatalogen ändringar som inte är committade, stanna och fråga användaren vad som ska göras med dem. Flytta, stasha eller kasta dem inte på eget bevåg.
- **Läs `AGENTS.md`.** Där står syftet, språkregeln och reglerna för designsystemet.
- **Läs den senaste specen i `docs/specs`.** Avsnittet "Framåt" säger vad nästa steg var tänkt att bli. Avsnittet "Beslut" är redan fattat och öppnas inte igen. Kraven visar vad som ska finnas.
- **Titta i koden.** Det som faktiskt är byggt kan skilja sig från förra specen. Specen ska bygga på koden som den är.
- **Välj nummer och namn.** Nästa lediga nummer med tre siffror. Filnamnet är `NNN-kort-namn.html` med gemener och bindestreck, utan å, ä och ö.
- **Skapa en ny gren för specen.** När numret och namnet är valda skapar du grenen med `git switch -c spec-NNN-kort-namn`, med samma `NNN-kort-namn` som filen. Grenen utgår då från `origin/main`. Finns grenen redan, lokalt eller i `origin`, fråga användaren innan du gör något med den. Alla filer för specen skrivs på den här grenen.
- **Avgränsa steget.** Ett steg ska gå att bygga och visa upp som en helhet. Rymmer begäran flera steg, skriv specen för det första och lägg resten under "Framåt". Är avgränsningen oklar, välj den minsta som ger något körbart och säg det i slutmeddelandet.
- **Slå upp fakta, minns dem inte.** Hämta versioner från crates.io samma dag och skriv datumet i avsnitt 3. Kontrollera vad som är installerat på datorn. Spara länken till varje källa du läser, eftersom påståendet ska ha en källhänvisning, se "Källor" nedan. Det som inte gick att verifiera blir en risk i avsnitt 9 och får inte stå som ett påstående. En spec som bygger på en gissad version leder till fel som upptäcks först när steget byggs.

### 2. Skriv specen

Kopiera `assets/spec-template.html` till `docs/specs/NNN-kort-namn.html` och fyll i den. Allt inom `[[ ]]` är platshållare, och HTML-kommentarerna i mallen förklarar varje byggdel. Ta bort kommentarerna när du är klar.

Specen har alltid dessa tio avsnitt, i den här ordningen:

| Nr | Avsnitt | Innehåll |
|---|---|---|
| | Ingress | Vad steget ger, vad som inte ingår och varför steget finns. Tre till fem meningar. |
| 1 | Omfattning | "Klart när": tre till sex saker som går att visa upp. "Ingår inte": det läsaren kunde tro ingick. |
| 2 | Arkitektur | Vad steget lägger till eller ändrar, en skiss, regeln eller mönstret som steget inför och en tabell över berörda delar. |
| 3 | Teknikval | Tabell med del, val, version och kommentar. Bara det som är nytt eller ändrat. |
| 4 | Krav | Numrerade krav, en tabell per område. Sist området Kvalitet. |
| 5 | Projektstruktur | Träd över nya och ändrade filer. |
| 6 | Konfiguration och körning | Flaggor och miljövariabler i en tabell, och kommandona för att köra. |
| 7 | Acceptanstest | Manuell genomgång: nummer, gör så här, förväntat resultat. |
| 8 | Beslut att granska | Valen som är dyra att ändra. Förslag, alternativ, varför och kostnad. |
| 9 | Risker och sådant som ska verifieras | Det som är osäkert, hur det prövas och vad som händer om det inte går. |
| 10 | Framåt | Preliminär ordning för stegen efter det här. Inte en del av specen. |

Behåll alla tio även när ett avsnitt har lite att säga. Skriv då en mening, till exempel "Steget lägger inte till någon konfiguration." Numreringen ska vara densamma i varje spec, eftersom beslutssidan, hänvisningarna och `check_spec.py` räknar med den.

**Ingen implementation.** Specen säger vad som ska finnas och varför, inte hur koden ser ut. Kod visas bara där formatet är själva kravet, till exempel ett JSON-svar eller ett kommando.

**Krav.**
- Ett krav säger en sak och går att kontrollera. "Servern är robust" går inte att kontrollera. "Går det inte att starta avslutas programmet med en felkod" går.
- Varje område har en bokstav: `S1`, `S2`, `D1`. Numren används i tester och vid granskning, så de ändras inte i efterhand. Ett struket krav lämnar en lucka.
- Har ett krav ett skäl som inte är uppenbart, skriv skälet i samma rad.
- Området Kvalitet (`Q`) kommer sist och säger vilka tester som ska finnas.

**Acceptanstest.** Varje punkt är en handling som går att utföra ordagrant och ett resultat som går att se. Säg i inledningen vilka punkter som också täcks av automatiska tester.

**Regressionstester.** Slutproven från tidigare steg finns kvar som automatiska tester, så att det som redan fungerar inte går sönder. Läs dem i förberedelsen, i testerna i `crates/*/tests` och i slutprovet i de tidigare planerna under `docs/plans`. Avsluta sedan avsnitt 7 med en lista över de regressionstester som steget gör inaktuella, med testets namn, vad som ändras och varför, till exempel "`front_page` i `tests/http.rs`: startsidan kräver nu inloggning, så testet behöver en session". Ändrar steget inga befintliga tester skriver du "Steget ändrar inga befintliga regressionstester." Ett test som inte står i listan ska gå igenom oförändrat när steget är byggt.

**Beslut.** Det här avsnittet är skälet till att specen granskas, så lägg omsorg på urvalet.
- Ta med ett val när det är dyrt att ändra senare och det finns ett rimligt alternativ. Smakfrågor och sådant som redan är bestämt i `AGENTS.md` eller en tidigare spec hör inte hit. Tre till sju beslut brukar vara lagom.
- Ta ställning. Rubriken är förslaget, och resten av specen skrivs som om förslagen gäller. Där valet märks i ett krav eller i teknikvalen, hänvisa dit: `Se beslut <a href="#b2">B2</a>`.
- Var ärlig om kostnaden för förslaget. Användaren ska kunna välja alternativet på goda grunder.
- Ett val som går utöver det användaren bad om ska alltid vara ett beslut, så att det inte smygs in.
- Finns det inga beslut, skriv "Inga beslut att ta i det här steget." och hoppa över beslutssidan.

**Risker.** En risk har tre delar: vad som är osäkert, hur det prövas och reservvägen om det inte går. Hit hör också det du inte kunde verifiera under förberedelsen.

**Källor.** Ett påstående om något utanför projektet ska ha en källhänvisning på samma rad som påståendet. Det gäller till exempel regler från myndigheter, lagar, standarder, format och hur ett bibliotek eller en webbläsare beter sig.
- Hänvisningen är en länk till källan med dess titel. För en lag räcker paragrafen, till exempel "BFL 5 kap. 7 §". Skriv datumet då källan lästes, om den kan ändras.
- Hänvisa bara till en källa du själv har läst, och bara till det den faktiskt säger. Ett sökresultat eller en sammanfattning från en subagent är inte en läst källa. Säger källan mindre än påståendet, skriv om påståendet efter källan eller gör resten till en risk.
- Ett påstående utan källa blir en risk i avsnitt 9 och står inte som ett faktum. Det gäller även sådant du är säker på men inte har kunnat slå upp.
- Det som är bestämt i projektet behöver ingen källa utöver hänvisningen till kravet, beslutet eller filen, till exempel "krav A4 i spec 002" eller `docs/design-system/komponenter.md`.
- En länk är tillåten i en fristående fil. Det som inte får finnas är resurser som hämtas när sidan öppnas.

**Fristående fil.** Specen ska gå att öppna direkt från disk och se likadan ut om fem år. Därför: ingen länkad CSS, inga typsnitt eller bilder från nätet och ingen JavaScript. CSS-variablerna i mallen är kopior av värden i `docs/design-system/tokens.css`. `check_spec.py` jämför dem, och har designsystemet ändrats kopierar du in de nya värdena.

### 3. Låt specen granskas för UI och UX

När specen är skriven granskar en subagent den ur ett UI- och UX-perspektiv. Granskningen görs varje gång, även när steget ser ut att sakna gränssnitt. En ny felkod, ett nytt MCP-tool eller ett nytt godkännandeflöde märks ofta för användaren ändå.

Granskningen beskrivs i skillen `ux-granskning`, som också går att använda fristående. Starta en subagent med Agent-verktyget, `subagent_type: "general-purpose"`, `model: "fable"` (Fable 5.2) och `effort: "high"`, och vänta på svaret innan du går vidare. Ge den prompten nedan med `NNN-kort-namn` ifyllt:

```text
Använd skillen ux-granskning (.claude/skills/ux-granskning/SKILL.md) och granska specen
docs/specs/NNN-kort-namn.html. Specen är nyskriven och har inte granskats av användaren.
Ändra inte specen. Ditt svar går tillbaka till processen som skrev specen, som för in det.
Svara med rapporten i den form skillen anger.
```

Svaret är återkoppling till dig: specen behöver uppdateras med resultatet. För in det innan du går vidare.

- **Ändringar.** Lägg in dem i specen, i alla avsnitt som berörs: krav, acceptanstest, arkitektur, projektstruktur och risker. Läs ändringarna kritiskt. En ändring som säger emot `AGENTS.md`, ett fattat beslut i en tidigare spec eller avgränsningen av steget förs inte in, och du säger det i slutmeddelandet.
- **Skisser.** Finns en skissfil blir valet mellan alternativen ett beslut i avsnitt 8, med en länk till skissfilen. Rekommendationen blir förslaget och de fyra andra blir alternativ. Det här är det enda beslutet som får ha fler än två alternativ. Specen skrivs som om förslaget gäller.
- **Beslut.** Övriga beslut som granskaren föreslår prövas mot reglerna under "Beslut" ovan.
- **Framåt.** Det som granskaren lägger på senare steg förs in i avsnitt 10 där det passar.
- **Ingen påverkan.** Säger granskaren att steget inte påverkar UI eller UX ändras inget, och du nämner det i slutmeddelandet.

Kör inte granskningen en gång till efter att du fört in den.

### 4. Låt specen granskas mot Bokföringslagen

När UI- och UX-granskningen är införd granskar en subagent specen mot Bokföringslagen (BFL). Granskningen görs varje gång och kommer sist, så att den ser specen med alla andra ändringar. Specen justeras och granskas om tills subagenten bedömer att lagen följs. En spec som inte följer BFL lämnas inte över.

Granskningen beskrivs i skillen `bfl-granskning`, som också går att använda fristående. Starta en subagent med Agent-verktyget, `subagent_type: "general-purpose"`, `model: "fable"` (Fable 5.2) och `effort: "high"`, och vänta på svaret innan du går vidare. Ge den prompten nedan med `NNN-kort-namn` ifyllt:

```text
Använd skillen bfl-granskning (.claude/skills/bfl-granskning/SKILL.md) och granska specen
docs/specs/NNN-kort-namn.html mot Bokföringslagen. Specen är nyskriven och har inte granskats
av användaren. Ändra inte specen. Ditt svar går tillbaka till processen som skrev specen, som
för in det och ber dig granska igen tills du bedömer att BFL följs. Svara med rapporten i den
form skillen anger.
```

Svaret är återkoppling till dig. Gör så här med det:

- **Följer BFL eller Berörs inte.** Granskningen är klar. För in de Bör du håller med om och gå vidare.
- **Måste justeras.** För in varje Måste i specen, i alla avsnitt som berörs: krav, acceptanstest, arkitektur, projektstruktur och risker. Ett Måste som kräver ett val med ett rimligt alternativ blir ett beslut i avsnitt 8, men förslaget ska vara ett som följer lagen.
- **Du håller inte med.** Säger ett Måste emot `AGENTS.md`, ett fattat beslut eller avgränsningen av steget, eller tror du att granskaren läst lagen fel, för inte in det. Skriv i stället en kort förklaring som följer med nästa runda.
- **Bör och Framåt.** Bör förs in när du håller med, och det som inte förs in nämns i slutmeddelandet. Framåt förs in i avsnitt 10 där det passar.

**Granska om.** När ändringarna är införda skickar du specen tillbaka till samma subagent med SendMessage, med dess id från Agent-svaret, så att den minns sina brister:

```text
Specen docs/specs/NNN-kort-namn.html är uppdaterad efter din granskning. Infört: <M-nummer>.
Inte infört, med skäl: <M-nummer och förklaring, eller "Inget">.
Granska hela specen igen enligt avsnitt 3 i skillen och svara med en ny rapport.
```

Går det inte att nå subagenten, starta en ny med första prompten och lägg till förra rapporten och listan ovan.

Upprepa tills rapporten säger "Följer BFL". Två lägen avbryter slingan, och då frågar du användaren innan du går vidare:

- Granskaren behåller ett Måste som du har förklarat varför du inte för in. Lägg fram bristen, granskarens skäl och ditt.
- Fem rundor har gått utan att bedömningen blivit "Följer BFL".

### 5. Bygg beslutssidan

Kopiera `assets/decisions-template.html` till `docs/specs/NNN-beslut.html`. Ändra bara DATA-blocket i skriptet: objektet `SPEC` och listan `DECISIONS`. Blocket innehåller två beslut från spec 001 som exempel. Byt ut dem helt. Resten av filen är provad och ska lämnas orörd.

Ett objekt per beslut i avsnitt 8, med samma id och i samma ordning:

- `title` är frågans namn, inte förslaget: "Databasbibliotek", inte "sqlx som databasbibliotek". Användaren ska inte ledas av rubriken.
- `question` är frågan användaren svarar på.
- `proposal` är specens förslag, och `alternatives` ett eller två andra val. Beslutet om skisser har fyra alternativ, och varje vals `label` börjar med dess bokstav i skissfilen, till exempel "B · Lista med detaljpanel". Varje val har `label`, `desc`, `pro` och `con`. Skriv dem så att användaren kan välja utan att öppna specen, och lika ärligt för båda.
- `effect` finns på varje alternativ och säger vilka delar av specen som ändras om det väljs. Texten hamnar i prompten efter ordet "Berör:". Gå igenom specen avsnitt för avsnitt och ange avsnitt och kravnummer. Det här är det viktigaste fältet: prompten kan klistras in i en ny session där ingen minns hur specen hänger ihop, och då är `effect` det enda som pekar ut var ändringarna ska göras.

Text mellan `backticks` visas som kod på sidan.

### 6. Kontrollera

Kör från projektroten. Skriv `<skill>` som sökvägen till den här skillens katalog.

```bash
python3 <skill>/scripts/check_spec.py docs/specs/NNN-kort-namn.html --decisions docs/specs/NNN-beslut.html
node <skill>/scripts/check_decisions.mjs docs/specs/NNN-beslut.html --screenshots <tillfällig katalog>
```

Rätta tills båda går igenom. Varningar från `check_spec.py` läser du och bedömer. Finns ingen webbläsare avslutas det andra skriptet med felkod 2. Säg då i slutmeddelandet att beslutssidan inte är provkörd.

Titta också på specen. Ta en skärmbild i bred och smal vy och läs bilderna, eftersom skripten inte ser en trasig layout:

```bash
chromium --headless --hide-scrollbars --window-size=1200,9000 --screenshot=<fil>.png "file://$PWD/docs/specs/NNN-kort-namn.html"
chromium --headless --hide-scrollbars --window-size=420,14000 --screenshot=<fil>.png "file://$PWD/docs/specs/NNN-kort-namn.html"
```

Skärmbilder och andra tillfälliga filer läggs utanför repot.

### 7. Lämna över

Filerna ska ligga i repot, på grenen `spec-NNN-kort-namn`. Publicera dem inte någon annanstans, och committa eller pusha inte förrän användaren ber om det.

Slutmeddelandet innehåller:

- grenen som specen ligger på
- sökvägen till specen och en `file://`-länk till beslutssidan
- en `file://`-länk till skissfilen, om granskningen gav en
- vad UI- och UX-granskningen ändrade, och det du valde att inte föra in
- vad BFL-granskningen ändrade, med paragraf, hur många rundor det tog och de Bör du inte förde in
- vad steget omfattar, i några punkter
- de beslut som går utöver vad användaren bad om
- det som är osäkert eller inte verifierat
- hur beslutssidan används: välj, kopiera prompten, klistra in den här

## Lägg in besluten

Användaren klistrar in en prompt som börjar med "Uppdatera specen docs/specs/...". Den listar besluten, användarens kommentarer och vad som ska göras. Följ den, med de här tilläggen.

**Grenen.** Ändringarna görs på specens gren, `spec-NNN-kort-namn`. Är en annan gren utcheckad, byt till den, och finns den bara i `origin`, hämta den. Finns grenen inte alls, fråga användaren var ändringarna ska göras.

**Där förslaget valdes** ändras inget i kraven.

**Där ett alternativ valdes** ska hela specen stämma med valet. Börja med raden "Berör", men läs sedan hela specen från ingress till "Framåt". Ett val syns ofta på fler ställen än den som skrev `effect` tänkte på: i skissen, i projektstrukturen, i ett acceptanstest. Stryk också risker som inte längre gäller, och lägg till dem som valet för med sig. Ett alternativ kan ändra hur lagen följs, så låt specen granskas mot BFL igen enligt steg 4 under "Skriv" när alla beslut är inlagda, och säg vad granskningen gav i sammanfattningen. Valdes bara förslag behövs ingen ny granskning.

**Där användaren valde något annat** står valet i kommentaren. Är det tydligt, för in det som ett alternativ. Är det otydligt, fråga.

**Beslutet om skisser.** Beskriv det valda alternativet i specen där sidan eller flödet beskrivs, och rätta krav och acceptanstest efter det. Skissfilen ligger kvar så att det valda alternativet går att titta på när steget byggs.

**Vid en krock**, när ett val eller en kommentar säger emot något annat i specen, ändrar du inte på eget bevåg. Fråga användaren. De andra besluten kan läggas in under tiden.

**Avsnitt 8** görs om så att varje fattat beslut ser ut så här:

```html
<div class="decision" id="b2">
  <span class="id">B2</span><div class="decision__head"><h3>sqlx som databasbibliotek</h3><span class="chip chip--success">Beslutat 2026-12-20</span></div>
  <dl>
    <dt>Valt</dt><dd>Det som gäller nu.</dd>
    <dt>Bortvalt</dt><dd>Det andra valet, på en rad.</dd>
    <dt>Varför</dt><dd>Skälet för det som valdes.</dd>
    <dt>Kostnad</dt><dd>Vad det valda kostar.</dd>
    <dt>Kommentar</dt><dd>Användarens kommentar, om det finns en.</dd>
  </dl>
</div>
```

- Rubriken är det som valdes. Valdes alternativet skrivs rubriken, "Varför" och "Kostnad" om efter det.
- Datumet är det som står i prompten.
- Är alla beslut fattade byter avsnittet namn till "Beslut", även i innehållsförteckningen, och meningen om att förslaget annars gäller stryks.
- Är några öppna står de kvar oförändrade under en egen underrubrik, och avsnittet behåller sitt namn.

**Hänvisningar** till besluten i resten av specen rättas. "Gäller om beslut B6 står kvar" blir fel när B6 är fattat.

**Statusen överst**, "Utkast för granskning", ändras inte. Att besluten är fattade betyder inte att specen är godkänd. Säg det i sammanfattningen, så att användaren kan godkänna den uttryckligen.

Kommer ett redan fattat beslut tillbaka med samma val finns inget att göra. Kommer det med ett annat val är det en ändring: genomför den och sätt det nya datumet.

Kör `check_spec.py` på specen igen och titta på avsnitt 8 i en skärmbild. Sammanfatta sedan vad som ändrades. Är alla beslut fattade frågar du om beslutssidan ska raderas. Radera den inte utan ett ja.

## När specen godkänns

Användaren godkänner specen uttryckligen, till exempel med "specen är godkänd". Byt då statusen överst mot ett chip med datumet för godkännandet, och ta bort det lösa datumet bredvid:

```html
<span class="chip chip--success">Godkänd 2026-12-20</span>
<span>Steg 1</span>
```

Finns det öppna beslut kvar i avsnitt 8, säg det och fråga om de ska avgöras först. En godkänd spec ändras inte i tysthet: en senare ändring görs på användarens begäran och nämns i sammanfattningen. Godkännandet är inte en begäran om att börja bygga eller att committa.

## Språk och ton

- Språkregeln i `AGENTS.md` gäller. Verksamhetstermer skrivs på svenska: verifikat, kontoplan, räkenskapsår. Tekniska termer skrivs på engelska även i löptext: query, endpoint, tool, migration, server function, hydration, connection pool, workspace. Vanliga svenska ord som inte är fackuttryck behåller du: server, databas, katalog, miljövariabel, flagga.
- Skriv för en läsare som granskar. Korta meningar, konkreta påståenden och inga utfyllnadsord. Det som är osäkert sägs rakt ut, på det ställe där det gäller.
- Följ designsystemets format: datum som `2026-12-20`, kod och sökvägar i `<code>`.
