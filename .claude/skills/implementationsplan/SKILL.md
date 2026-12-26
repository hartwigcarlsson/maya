---
name: implementationsplan
description: Skapar en interaktiv implementationsplan i docs/plans från en angiven spec i docs/specs, som en fristående HTML-fil med etapper, filändringar och bevis med för- och eftervillkor, och håller den uppdaterad medan steget byggs så att användaren kan följa arbetet i webbläsaren. Använd den när användaren vill ha en plan för en spec ("gör en plan för spec 002", "planera implementationen", "hur ska vi bygga det här?"), när användaren klistrar in en text som börjar med "Svar på planen docs/plans/", och när en plan i docs/plans ska implementeras eller ändras ("börja implementera", "kör igång plan 002", "fortsätt med etapp 3"). För att skriva själva specen används skillen spec.
---

# Implementationsplan för en spec

Specen säger vad som ska finnas. Planen säger i vilken ordning det byggs, vilka filer som ändras och hur varje krav bevisas. Användaren granskar planen i webbläsaren och har den sedan öppen medan steget byggs.

| Läge | När | Resultat |
|---|---|---|
| **Skapa** | Användaren anger en spec | `docs/plans/NNN-kort-namn.html` |
| **Lägg in svar** | Användaren klistrar in "Svar på planen ..." | Uppdaterad plan |
| **Bygg** | Användaren ber uttryckligen om implementation | Byggt steg, och en plan med faktiska resultat |

Att skapa eller ändra planen är aldrig ett klartecken att bygga. Användaren startar bygget med en egen prompt, så lägg inte till någon knapp eller ruta för det på sidan.

Filer i skillen, nedan `<skill>`:

- `assets/plan-template.html` är mallen. Sidans kod är provad och lämnas orörd.
- `scripts/check_plan.mjs` jämför planen med specen och provkör sidan, även direktuppdateringen.
- `scripts/capture.mjs` tar skärmdumpar och spelar in filmer av en webbsida.
- `scripts/update_plan.py` skriver in status och resultat under bygget.

`docs/plans/001-fungerande-server.html` är förebilden för detaljnivå och ton. Läs dess `FINDINGS` och `STAGES`. Den skrevs före mallen, så kopiera inte filen. `update_plan.py` fungerar på den, men inte `check_plan.mjs`.

## Skapa

### 1. Förbered

- **Läs specen från början till slut**, och `AGENTS.md`. Anger användaren ingen spec, ta den senaste i `docs/specs` som saknar plan och säg vilken du valde. Är specen inte godkänd eller har öppna beslut, skriv planen ändå men säg det i slutmeddelandet.
- **Titta i koden.** Planen utgår från det som finns, inte från det en tidigare spec lovade. Kontrollera också vilka verktyg och versioner som är installerade.
- **Pröva specens osäkra punkter mot källorna.** Det här är planens viktigaste förarbete. Gå igenom varje risk och varje krav som vilar på hur ett bibliotek beter sig. Läs källkoden i rätt version (crates.io har den som `https://static.crates.io/crates/NAMN/NAMN-VERSION.crate`) i en tillfällig katalog utanför repot. Minnet räcker inte: i plan 001 visade källkoden både att en fruktad risk hade en färdig lösning och att tre krav inte höll ordagrant.
- **Leta efter krav som inte går att bevisa som de står.** Fråga för varje acceptanstest: kommer den som tittar verkligen att se skillnaden?

Bygg ingenting. Förarbetet läser och slår upp, men ändrar varken repot eller datorn.

### 2. Skriv planen

Kopiera mallen till `docs/plans/` med **samma filnamn som specen**. Fyll i `<title>`, datumen i `state` och blocket `plan-data`. Allt inom `[[ ]]` är platshållare. Stryk exempel som inte behövs; tomma listor döljer sitt avsnitt.

**Fynd (`FINDINGS`).** Vad förarbetet visade och vad planen gör av det. Avviker planen från specen ska det stå här, öppet. Det som inte är provkört får inte låta som om det vore det.

**Frågor (`QUESTIONS`).** Bara sådant som är användarens att avgöra: avvikelser från specen, ändringar utanför repot, vem som gör ett manuellt prov. Första valet är ditt förslag, och planen skrivs som om det gäller. Det som specen eller en tidigare plan redan har avgjort frågar du inte om igen. Det gäller även commits: en per etapp direkt på main, utan push, beslutades i plan 001 och står i mallens `DECISIONS`.

**Etapper (`STAGES`).** Ungefär tre till åtta.

- Den största osäkerheten kommer först, eftersom svaret kan ändra resten. Därefter inifrån och ut: kärnan före ingångarna.
- Varje etapp lämnar något som fungerar och går att committa för sig.
- Sista etappen är slutprovet: kvalitetskontroller, en ren checkout och specens acceptanstest punkt för punkt.
- Slutproven sparas som regressionstester, så att de inte går sönder i framtiden. Varje acceptanstest som går att automatisera blir ett test i repot som körs av `cargo test` och i CI: ett test över HTTP i `crates/maya-server/tests` för det som syns i svar och loggar, och ett webbläsartest för det som bara syns i webbläsaren. Planen säger för varje acceptanstest vilket test som blir dess regressionstest, och vilka punkter som förblir manuella och varför.
- Befintliga regressionstester som ändras ska stå i specens lista över inaktuella regressionstester (avsnitt 7). Ett test som måste ändras men inte står där är en avvikelse från specen, och den skrivs i `FINDINGS` och blir en fråga.
- Ett steg går att bocka av. Undvik villkorade steg ("om det inte går ..."), de kan aldrig bli klara. Skriv "Avgör om ..." i stället.
- Lista varje fil som skapas, ändras eller tas bort. Säg vad ändringen gör, inte hur koden ser ut.

**Bevis (`proofs`).** Varje krav, acceptanspunkt och risk i specen behöver minst ett. Samma kontroll körs före och efter:

- `before` är utfallet innan koden finns, `after` är utfallet när kravet är uppfyllt. Skillnaden är själva beviset. En kontroll som ger samma svar båda gångerna bevisar inget.
- Ett automatiskt test skrivs först och ses falla. Använd då konstanten `RED` som förvillkor.
- Skriv ett väntat utfall som går att jämföra: en felkod, ett tal, en text. "Fungerar" går inte att jämföra.
- Beviset ska gå fort. Hela testsviten är ett bevis i varje etapp, inte ett per krav: peka på det enskilda testet med `cargo test --lib <namn>` eller `cargo test --test <fil> <namn>`. Ett prov med många värden blir ett test i Rust, inte hundratals sidladdningar i en webbläsare.
- Kommandot ska gå att köra som det står. Börjar `cmd` med `#` är kontrollen manuell eller görs i webbläsare, och då beskriver texten handgreppet.
- Ska något *inte* finnas (ett beroende, ett extra tool, ett hårdkodat värde) behövs också ett bevis.
- Pröva felvägarna, inte bara den lyckliga vägen: upptagen port, trasig databas, nekad behörighet.
- Slutprovet bevisas **i första hand med skärmdump eller film**, se nedan.
- Bevis heter `P<etapp>.<nr>`. Acceptanstesten heter `A1`, `A2` och så vidare. Har specen redan ett kravområde med bokstaven A heter de `AT1`, `AT2`.
- Förvillkoren för slutprovet körs före etapp 1. Skriv det i `before`.

**Bild i slutprovet.** Användaren ska kunna se att steget fungerar utan att tolka en logg. Sätt därför `media` på varje bevis i sista etappen där resultatet går att se i en webbläsare, och gärna på bevisen i etappen som bygger gränssnittet:

| `media` | När |
|---|---|
| `'Film'` | Beviset är ett förlopp: ett klick, en uppdatering utan omladdning, ett fel som dyker upp, en inloggning, en omstart |
| `'Skärmdump'` | Beviset är ett läge: en sida, en smal vy, en sida utan JavaScript, ett JSON-svar som går att öppna som sida |
| utelämnas | Det finns inget att se: ett kommandos felkod, ett nekat `POST`, ett test, ett MCP-anrop. Då är den faktiska utdatan beviset |

Välj film före skärmdump när det är själva ändringen som ska bevisas. Rita inte om utdata från en terminal till en bild, texten är både ärligare och går att söka i. Formulera `after` så att det går att avgöra med blotta ögat.

### 3. Kontrollera

```bash
node <skill>/scripts/check_plan.mjs docs/plans/NNN-kort-namn.html --screenshots <tillfällig katalog>
```

Rätta tills den går igenom. Den hittar krav utan bevis och bevis utan krav, men inte om ett bevis är svagt. Läs därför igenom bevisen en gång till och fråga: kan det här gå igenom fast kravet är brutet? Titta sedan på skärmbilderna. Felkod 2 betyder att webbläsare saknas, och då säger du att sidan inte är provkörd.

### 4. Låt en subagent granska planen mot specen

När planen är färdig och `check_plan.mjs` går igenom startar du en subagent som granskar att planen uppfyller det som står i specen:

- Starta den med Agent-verktyget, `model: "fable"` (Fable 5.2) och `effort: "high"`.
- Ge den sökvägarna till specen, planen och repot. Be den läsa specen från början till slut och sedan planens fynd, frågor, beslut, etapper och bevis, och pröva för varje krav, acceptanstest och risk i specen om planen bygger och bevisar det så som det står.
- Ge den inte dina egna slutsatser om vad som stämmer, så att granskningen inte bara bekräftar dem.
- Den ändrar ingenting. Den rapporterar tillbaka vad som måste uppdateras i specen: krav som planen avviker från, fynd som gör att ett krav inte håller som det står, och krav som inte går att bevisa. Varje punkt har kravets nummer, vad specen säger, vad planen gör och ett förslag till ny text. Brister i planen, där specen är rätt men planen inte uppfyller den, rapporteras för sig.

Brister i planen rättar du och kör `check_plan.mjs` igen. Ändringarna i specen gör du inte själv: de blir frågor i `QUESTIONS` eller avvikelser i `FINDINGS`, så att användaren tar ställning till dem.

### 5. Lämna över

Committa inte och publicera inte. Slutmeddelandet är kort: en `file://`-länk till planen, avvikelserna från specen, det som granskningen säger måste uppdateras i specen, frågorna och det som är osäkert.

## Lägg in svar

Flytta besvarade frågor från `QUESTIONS` till `DECISIONS` med beslut och innebörd. Läs sedan hela planen och ändra etapper, filer, bevis och fynd som berörs. Töm `QUESTIONS` när allt är besvarat och skriv en rad i loggen. Kör `check_plan.mjs` igen. En öppen sida laddar om sig själv. Börja inte bygga.

## Bygg

Varje etapp byggs av en egen subagent. Den börjar med ett tomt kontext och har bara planen, specen, repot och överlämningen att gå på. Du är huvudagenten: du startar en subagent i taget, kontrollerar det den lämnar och för frågorna till användaren. Själv bygger du ingenting.

### Huvudagenten

1. **Förbered.** Läs planen och specen, men bara så mycket att du kan skriva uppdragen. Välj en arbetskatalog `$T` utanför repot som ligger kvar under hela bygget, till exempel `~/.cache/maya-planNNN`, eftersom senare etapper använder data som tidigare etapper har lagt där. Skapa överlämningen `$T/overlamning.md` (se nedan) och sätt `phase building`.
2. **Starta etappens subagent** med Agent-verktyget, utan `subagent_type: "fork"`: en fork ärver ditt kontext, och det är just det som ska undvikas. Uppdraget är den enda kontext subagenten får. Det innehåller:
   - etappens nummer och titel, och vägen till planen, specen och `$T/overlamning.md`
   - en uppmaning att läsa `AGENTS.md`, den här skillen från "Bygga en etapp" och framåt, planens `DECISIONS` och `FINDINGS` i sin helhet, och därefter sin egen etapp med steg, filer och bevis
   - att bara den här etappen ska byggas och committas, och sedan inget mer
   - för etapp 1 dessutom att förvillkoren för slutprovet körs först, före koden, eftersom de ska visa utgångsläget
   - att avsnittet "Håll bygget snabbt" gäller
   - för sista etappen dessutom att den rena checkouten, hela testsviten och `phase done` ingår
   - att den inte frågar användaren själv, se punkt 4
   - vad rapporten ska innehålla: commit-id, bevis som inte är `ok`, avvikelser och hur var och en löstes, frågor till användaren och vad den har lagt till i överlämningen
   
   Skriv inte in dina egna slutsatser om koden i uppdraget. Planen och överlämningen är underlaget.
3. **Kontrollera etappen** när subagenten är klar. Lita inte bara på rapporten:
   - Läs planens `state`. Alla etappens steg ska vara `done` och alla dess bevis `ok`, och media ska finnas där planen kräver det.
   - `git log` ska ha etappens commit på rätt gren, och `git status` ska vara ren.
   - Inga servrar eller andra program som subagenten startade får vara kvar.
   - Överlämningen ska ha det som nästa etapp behöver.
   - Varje avvikelse i etappen ska vara löst enligt "Avvikelser löses under bygget", och lösningen ska gå att se i koden, planen eller specen.
   
   Kör inte om testsviten själv. Subagenten har kört `scripts/kontroll.sh`, och utdatan ligger i `target/kontroll/`.

   Saknas något skickar du tillbaka det till samma subagent med SendMessage, så att den har sitt kontext kvar. Du rättar det inte själv.
4. **Frågor.** En subagent som behöver ett beslut från användaren stannar och skriver frågan i sin rapport. Det gäller en ändring i specen, något utanför repot som planen inte nämner, ett befintligt test som inte står i specens avsnitt 7, eller ett förvillkor som inte stämmer. Du ställer frågan till användaren och skickar svaret till samma subagent med SendMessage, som sedan bygger vidare.
5. **Nästa etapp** startas först när den förra är kontrollerad. Etapperna körs en i taget och aldrig parallellt, eftersom varje etapp bygger på den förra.
6. **När alla etapper är klara** går du igenom hela loggen. Ingen avvikelse får vara öppen. Finns en, skickar du den till subagenten för den etapp där avvikelsen uppstod, eller till en ny subagent om den inte finns kvar. Sammanfatta sedan för användaren: resultatet, vilka avvikelser som uppstod och hur var och en löstes, och det som är osäkert. Committa inget eget utöver det etapperna har committat.

Säg kort till användaren vilken etapp som pågår när du startar den och när den är kontrollerad.

### Överlämningen

`$T/overlamning.md` är det enda som förs över mellan etapperna utöver repot och planen. Den ligger utanför repot och committas aldrig. Varje subagent läser den först och lägger till det nästa etapp behöver veta:

- kataloger och filer i `$T`, och vad de innehåller (datakataloger, kopior, testdata)
- id, sessioner och påhittade konton som senare bevis använder
- hur servern startas och provas, och fallgropar som har kostat tid, till exempel ett kommando som hänger eller en selektor som träffar fel knapp
- program som fortfarande körs, med pid, och varför

Avvikelser och beslut hör inte hemma i överlämningen. De loggas i planen.

### Bygga en etapp

Det här avsnittet gäller subagenten som bygger en etapp.

Användaren tittar på planen medan du arbetar. Det är deras enda bild av läget, så den ska stämma hela tiden och inte fyllas i efteråt. Planen står i mitten, och spalterna på var sida står kvar när sidan skrollas. Till vänster visar ett träd hela planen, varje etapps och bevis status och var användaren läser. Till höger står den övergripande progressen, fasen och `now`, med en knapp till etappen som pågår. På smal skärm blir trädet en rad överst. Håll `now` till en kort mening, så att den ryms där. Det som ändras när sidan läser om filen blinkar till: steg, bevis, mätare, kravtäckning och nya rader i loggen. Skriv därför in varje resultat när det finns, inte flera i klump efteråt. `--now` är frivilligt: utan den visar sidan texten för steget som pågår, och när en etapp är klar går sidan själv vidare till nästa.

```bash
U="python3 <skill>/scripts/update_plan.py docs/plans/NNN-kort-namn.html"
$U phase building --now "Etapp 1: dokumenterar utgångsläget."
$U step 1.1 doing --now "Kör förvillkoren för acceptanstesten."
<kommandot> 2>&1 | $U proof P1.1 before ok --out -
$U step 1.1 done
$U log Avvikelse "Vad som ändrades och varför." --stage 1
```

Skriptet byter filen i ett svep, så att sidan aldrig läser en halv fil. Se `--help` för att ta bort ett resultat.

Skärmdump och film tas med `capture.mjs`. Stegen `click:`, `wait:`, `js:`, `sh:` och `reload` beskrivs överst i skriptet. Det skriver också ut nätverksanrop, konsolfel och svar från `js:`, som läggs in bredvid bilden:

```bash
node <skill>/scripts/capture.mjs http://127.0.0.1:3000/ --out $T/a3.webm 'js:window.marker = 1' 'click:button' wait:1000 'js:window.marker' > $T/a3.txt
$U proof A3 after ok --video $T/a3.webm --out $T/a3.txt
```

`$T` är en tillfällig katalog utanför repot. Bild och film bäddas in i planen, så håll dem små: gränsen är 2 MB styck, och en film på 5–15 sekunder räcker. Titta på varje skärmdump innan du skriver `ok`. För en film tar du ut några bilder med ffmpeg och tittar på dem. Har planen `media` på ett bevis nekar `update_plan.py` ett `ok` utan bild. Går den inte att ta, till exempel för att ffmpeg saknas, ändra `media` i planen och logga det som avvikelse.

Så här byggs etappen:

1. Läs `$T/overlamning.md`. Skriv sedan testerna och kör **alla förvillkor innan koden skrivs**. Stämmer ett förvillkor inte, stanna och red ut det: antingen finns funktionen redan eller så mäter kontrollen fel sak.
2. Gör stegen i ordning. Sätt `doing` när ett steg börjar, innan du gör något annat i det, och `done` när det är klart.
3. Kör `scripts/kontroll.sh` när etappens kod är klar, före film och bilder, så att de slipper tas om. Kör sedan eftervillkoren och skriv in den **faktiska** utdatan, även när den avviker. Bedöm först, skriv sedan `ok` eller `fail`. Låt aldrig `ok` stå på något du inte har sett.
4. Avviker något, åtgärda orsaken och kör om beviset. Mjuka inte upp ett villkor för att få det att gå igenom. Är villkoret fel formulerat rättas det i planen och ändringen loggas som avvikelse.
5. Ändras kod som ett tidigare bevis vilar på, kör om det beviset.
6. Ändra bara de befintliga tester som specen säger blir inaktuella. Måste ett annat test ändras, logga det som avvikelse och fråga först om det är specen som är fel.
7. Lös varje avvikelse innan etappen committas, enligt "Avvikelser löses under bygget" nedan.
8. När allt stämmer markeras commit-steget som klart och etappen committas tillsammans med planen, så som `DECISIONS` säger.
9. Stoppa de program du har startat, med deras pid. Skriv in det nästa etapp behöver i överlämningen och lämna din rapport till huvudagenten. Börja inte på nästa etapp.

Kräver arbetet en ändring i specen, eller något utanför repot som planen inte nämner, stannar du och skriver frågan i rapporten. Huvudagenten frågar användaren och skickar svaret tillbaka till dig. Utdata hamnar i en fil som committas: ta bort lösenord, nycklar och personuppgifter innan den skrivs in. Detsamma gäller bilder och filmer, så använd påhittade uppgifter när de tas.

### Håll bygget snabbt

I plan 007 gick ungefär 100 minuter av 5,5 timmar åt till att felsöka webbläsartester som föll på en tidsgräns, och mycket av resten till att vänta på byggen. Därför:

- **Medan du skriver kod** kör du bara det som berörs: `cargo test --lib <filter>` för `maya-core` och `maya-app`, `cargo test --test <fil> <filter>` för servern, och en fil i taget av webbläsartesterna. Använd inte `-p`: då byggs beroendena en gång till med andra features.
- **Hela sviten körs med `scripts/kontroll.sh`**, en gång när etappens kod är klar och igen bara om kod har ändrats efter det. Rör etappen varken `maya-app`, `maya-frontend`, `maya-server` eller `style`, räcker `--utan-webb`. Sista etappen kör alltid allt.
- **Samla ändringarna.** Gör alla rättningar du känner till före nästa bygge, i stället för ett bygge per rättning.
- **Kör aldrig ett bygge samtidigt som webbläsartesterna**, och inte två byggen samtidigt i samma `target`. Mätningen blir fel, och testerna faller på tidsgränser.
- **Vänta en gång.** Kör ett kommando i förgrunden med tillräcklig `timeout`, eller i bakgrunden och vänta på att det blir klart. Titta inte till utdatan var annan minut.
- **Ett test som faller utan att etappen rör det:** kör om filen ensam en gång. Går det igenom då är det last eller en tidsgräns, och faller det igen är det ett fel. Mät det som är långsamt (filstorlek, svarstid, CPU) före du ändrar kod eller bygger en äldre version. Har du inte hittat orsaken på 15 minuter stannar du och rapporterar det du vet till huvudagenten. Höj aldrig en tidsgräns för att komma vidare.
- **Den rena checkouten** görs med `git clone` till `~/.cache/maya-ren/repo`, efter att en gammal klon där har tagits bort, och byggs med `CARGO_TARGET_DIR=~/.cache/maya-ren/target`. Beroendena finns då kvar från förra planen. Lägg den inte i `$T`: där har varje plan lämnat 12–32 GB efter sig.

### Avvikelser löses under bygget

När bygget är klart ska inga avvikelser finnas kvar. Det som byggts ska stämma med planen, och planen med specen. En avvikelse loggas när den upptäcks och löses sedan i samma etapp, på ett av tre sätt:

- **Koden är fel.** Rätta koden så att den gör det planen och specen säger, och kör om bevisen.
- **Planen är fel.** Det kan vara ett villkor, ett steg, en fil eller ett kommando som inte håller. Rätta planen så att den beskriver det som är rätt, och kör om bevisen mot den rättade planen. Det får aldrig bli ett svagare villkor bara för att få beviset att gå igenom.
- **Specen är fel**, eller lösningen kräver något utanför repot som planen inte nämner. Det avgör användaren. Stanna och skriv frågan i rapporten. När svaret kommer rättar du specen, planen eller koden efter beslutet och kör om bevisen.

Skriv hur avvikelsen löstes i samma loggrad, efter "Löst:". Exempel: "Löst: villkoret i planen är rättat, och beviset är omkört." En avvikelse utan "Löst:" är öppen, och en etapp med öppna avvikelser committas inte. Visar en avvikelse att en tidigare etapp är fel, rättas det också, och det etappens bevis vilar på körs om.

Slutprovets regressionstester committas tillsammans med sista etappen, och hela testsviten ska gå igenom på den rena checkouten. Subagenten för sista etappen sätter `phase done` när allt stämmer. Huvudagenten sammanfattar sedan resultatet och avvikelserna för användaren.

## Språk och ton

Språkregeln i `AGENTS.md` gäller: verksamhetstermer på svenska, tekniska termer på engelska. Korta meningar och konkreta påståenden. Det osäkra sägs rakt ut där det gäller. Datum skrivs `2026-12-20`.
