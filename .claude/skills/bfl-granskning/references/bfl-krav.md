# Bokföringslagen (1999:1078) som checklista för Maya

Sammanfattning av lagen kapitel för kapitel, med vad varje regel betyder för ett bokföringssystem. Den bygger på lagtexten hos riksdagen, ändrad till och med SFS 2024:342, läst 2026-12-20:

https://www.riksdagen.se/sv/dokument-och-lagar/dokument/svensk-forfattningssamling/bokforingslag-19991078_sfs-1999-1078/

Sammanfattningen är ett hjälpmedel, inte lagen. Citat är ordagranna, resten är omskrivet. Är du osäker på en regel, eller visar sidan en senare ändring än SFS 2024:342, läs lagtexten.

Maya är inte själv bokföringsskyldigt. Det är företagen och organisationerna som bokför i Maya. Frågan är därför alltid: **kan en bokföringsskyldig som använder Maya uppfylla lagen, och hindrar Maya det på något sätt?** "Maya" i kolumnen nedan betyder det systemet behöver göra eller låta bli.

## 1 kap. Inledande bestämmelser

| § | Regel | För Maya |
|---|---|---|
| 2 § p. 6 | Bokföringspost: varje enskild notering i grundbokföringen eller huvudbokföringen. | Begreppet i datamodellen. En post är en rad i ett verifikat. |
| 2 § p. 7 | Affärshändelse: förändring i storlek och sammansättning av förmögenheten genom ekonomiska relationer med omvärlden, inklusive egna tillskott och uttag. | Allt som ändrar förmögenheten ska kunna bokföras, även tillskott och uttag. |
| 2 § p. 8 | Verifikation: "de uppgifter som dokumenterar en affärshändelse eller en vidtagen justering i bokföringen". | Verifikat behövs också för justeringar och bokslutsposter, inte bara för affärshändelser. |
| 2 § p. 9 | Räkenskapsinformation: grundbokföring, huvudbokföring, sidoordnad bokföring, verifikationer och de handlingar de hänvisar till, systemdokumentation och behandlingshistorik, årsbokslut och årsredovisning, specifikationer av balansposter, avtal och andra handlingar av särskild betydelse, och övriga uppgifter som behövs för att förstå hur poster behandlats. | Allt detta omfattas av arkiveringsreglerna i 7 kap. Underlag, bilagor och avtal är räkenskapsinformation precis som posterna. |
| 4 § | Räkenskapsinformation som företaget upprättar ska vara på svenska, danska, norska eller engelska. Årsredovisning ska vara på svenska. | Text som Maya genererar i räkenskapsinformation, till exempel kontonamn och rapporter, ska vara på svenska eller något av de andra språken. |

## 2 kap. Vem som är bokföringsskyldig

| § | Regel | För Maya |
|---|---|---|
| 1 § | Alla juridiska personer är bokföringsskyldiga, med undantag i 2–5 §§. | Maya ska klara aktiebolag, handelsbolag, ekonomiska föreningar med flera. |
| 2–3 §§ | Ideella föreningar, samfällighetsföreningar, stiftelser med flera blir bokföringsskyldiga när tillgångarna överstiger 1,5 miljoner kronor eller när de bedriver näringsverksamhet. | Organisationer kan använda Maya utan att vara bokföringsskyldiga. Systemet bör inte anta att varje organisation är det. |
| 6 § | Fysisk person som bedriver näringsverksamhet är bokföringsskyldig för den. | Enskild firma ska kunna hanteras. |

## 3 kap. Räkenskapsår

| § | Regel | För Maya |
|---|---|---|
| 1 § | "Ett räkenskapsår ska omfatta tolv kalendermånader." Fysiska personer och handelsbolag där en fysisk person beskattas för inkomsten ska ha kalenderår. Andra får ha brutet räkenskapsår. | Räkenskapsår med valfri startmånad. Kalenderår måste kunna krävas för enskild firma. |
| 2 § | Skatteverket kan medge annan tolvmånadersperiod. | Startdatum behöver inte vara den första i månaden i undantagsfall. Bör inte vara omöjligt. |
| 3 § | Första räkenskapsåret, eller vid omläggning, får vara kortare än tolv månader eller förlängas till högst arton månader. Får också kortas när bokföringsskyldigheten upphör. | Räkenskapsår måste kunna vara kortare än tolv eller upp till arton månader. Längre än arton får inte tillåtas. |
| 4–5 §§ | Samma räkenskapsår för alla verksamheter i ett företag. Koncernföretag ska ha gemensamt räkenskapsår. | Ett företag har en serie räkenskapsår, inte flera parallella. |
| 6 § | Omläggning kräver Skatteverkets tillstånd, utom till kalenderår eller till koncernens räkenskapsår. | Omläggning ska kunna göras. Maya behöver inte kontrollera tillståndet. |

## 4 kap. Vad bokföringsskyldigheten innebär

| § | Regel | För Maya |
|---|---|---|
| 1 § | Företaget ska (1) löpande bokföra alla affärshändelser, (2) se till att verifikationer finns för alla poster och upprätta systemdokumentation och behandlingshistorik, (3) bevara räkenskapsinformationen och den utrustning och de system som behövs för att visa upp den, (4) upprätta balansräkning och (5) avsluta den löpande bokföringen. | Översikten. Varje punkt har en egen rad nedan. Punkt 3 betyder att Maya ska kunna visa gammal räkenskapsinformation så länge den ska bevaras, även efter uppgraderingar. |
| 2 § | Bokföringsskyldigheten ska fullgöras enligt god redovisningssed. | God redovisningssed utvecklas av Bokföringsnämnden, se 8 kap. Allmänt råd BFNAR 2013:2 om bokföring tolkar lagen. |
| 3 § | Vid start av bokföringsskyldigheten ska en öppningsbalansräkning upprättas "utan dröjsmål". | Öppningsbalans för första räkenskapsåret. Ingående balanser för senare år ska stämma med föregående års utgående. |
| 4 § | En samlad bokföring för alla verksamheter, separata bara vid särskilda skäl. | En bokföring per företag. |
| 6 § | Bokföringen ska kunna presenteras i en valuta, svenska kronor eller för vissa företagsformer euro. Byte av valuta bara vid räkenskapsårets början. | Redovisningsvaluta per företag, normalt SEK. Transaktioner i annan valuta räknas om. Byte mitt i ett räkenskapsår får inte tillåtas. |

## 5 kap. Löpande bokföring och verifikationer

| § | Regel | För Maya |
|---|---|---|
| 1 § | Affärshändelserna ska bokföras så att de kan presenteras i registreringsordning (grundbokföring) och i systematisk ordning (huvudbokföring). Det ska gå att kontrollera att alla poster är med och att överblicka verksamheten. | Maya ska kunna visa grundbok (verifikationslista i registreringsordning) och huvudbok (per konto). Att inget saknas ska gå att kontrollera, därför löpande nummer utan luckor. |
| 2 § | "Kontanta in- och utbetalningar ska bokföras senast påföljande arbetsdag." Andra affärshändelser "så snart det kan ske". Företag med nettoomsättning på högst tre miljoner kronor får bokföra vid betalning (kontantmetoden), men obetalda fordringar och skulder bokförs vid räkenskapsårets slut. | Bokföringsdatum och registreringsdatum är olika saker och båda behövs. Ett godkännandeflöde får inte göra det svårt att hålla tidsgränserna. Kontantmetoden är tillåten och kräver bokslutsposter för obetalda fakturor. |
| 3 § | Vid avslutningen bokförs de poster som behövs för intäkter, kostnader och ställning på balansdagen. | Bokslutsposter bokförs med verifikat i det räkenskapsår de gäller. |
| 4 § | Konton för tillgångar, avsättningar, skulder och eget kapital specificeras i sidoordnad bokföring i den utsträckning som behövs. | Kund- och leverantörsreskontra och liknande ska gå att stämma av mot huvudboken. |
| 5 § | Vid rättelse av en bokföringspost ska det framgå när rättelsen gjordes och vem som gjorde den. Görs rättelsen med en särskild rättelsepost ska den vara lätt att se när den rättade posten granskas. | En bokförd post ändras eller raderas aldrig. Rättelse görs med ett nytt verifikat som hänvisar till det rättade, och det rättade visar att det har rättats. Tid och användare sparas. |
| 6 § | För varje affärshändelse ska det finnas en verifikation. En mottagen handling kan användas som verifikation. Likartade händelser får ha gemensam verifikation, till exempel en dags kontantförsäljning. | Varje verifikat har underlag eller en förklaring till varför underlag saknas. Mottagna underlag (kvitton, fakturor) ska kunna bifogas. Sammandragsverifikat ska vara möjligt. |
| 7 § första stycket | Verifikationen ska innehålla uppgift om när den sammanställts, när affärshändelsen inträffat, vad den avser, vilket belopp den gäller och vilken motpart den berör. I förekommande fall också underlag och var det finns. | Fältkrav på verifikat: sammanställningsdatum, transaktionsdatum, beskrivning, belopp, motpart och hänvisning till underlag. |
| 7 § andra stycket | Verifikationsnummer eller annat identifieringstecken, och de uppgifter som behövs för att koppla verifikationen till den bokförda händelsen. | Unikt verifikationsnummer, i löpande serie per räkenskapsår. Kopplingen verifikat–poster ska gå att följa åt båda håll. |
| 8 § | Uppgifter enligt 7 § första stycket får utelämnas om det är svårt att ta med dem och förenligt med god redovisningssed. | Fält som motpart får vara frivilliga, men utgångsläget är att de fylls i. |
| 9 § | Vid rättelse av en verifikation ska det framgå när rättelsen gjordes och vem som gjorde den. | Samma som 5 §, för verifikatets uppgifter och underlag. |
| 10 § | 1–9 §§ gäller även andra bokföringsposter än affärshändelser. | Justeringar, periodiseringar och bokslutsposter har samma krav. |
| 11 § | Företaget ska ha systemdokumentation om bokföringssystemets organisation och uppbyggnad, och behandlingshistorik som gör det möjligt "utan svårighet" att följa och förstå hur enskilda poster behandlats. | Maya ska ha en beskrivning av hur systemet är byggt och fungerar, som går att bevara. Behandlingshistorik: vad som hänt med en post, vem som gjorde det och när, inklusive automatiska bearbetningar, importer och AI-förslag som godkänts. |
| 12 § | Kassaregister regleras i skatteförfarandelagen. | Utanför BFL. |

## 6 kap. Hur den löpande bokföringen avslutas

| § | Regel | För Maya |
|---|---|---|
| 1 § | Årsredovisning krävs för bland annat aktiebolag, ekonomiska föreningar, handelsbolag med juridisk person som delägare, och större företag. | Företagsformen avgör vad som ska tas fram. Årsredovisningen styrs av årsredovisningslagen. |
| 3 § | Övriga avslutar med årsbokslut. Företag med nettoomsättning på högst tre miljoner kronor får göra förenklat årsbokslut. | Årsbokslut och förenklat årsbokslut ska kunna tas fram. |
| 4 § och 6 § | Årsbokslut består av resultaträkning och balansräkning, upprättas i "vanlig läsbar form eller i elektronisk form", med belopp i svenska kronor, och undertecknas. | Rapporterna ska kunna tas fram i ett format som går att bevara och läsa. |
| 7 § | Årsbokslutet ska vara klart "så snart det kan ske", senast sex månader efter räkenskapsårets slut. | Bokslut ska gå att göra utan att nästa räkenskapsår blockeras. Bokföring i nästa år och bokslutsposter i det gamla måste kunna pågå samtidigt. |
| 8 § | Sammanslagna poster i balansräkningen specificeras om sammansättningen inte framgår av bokföringen. | Specifikation av balansposter ska gå att ta fram. |

Ett avslutat räkenskapsår låses. Lagen säger det inte i ett ord, men det följer av 5 kap. 1 och 5 §§ och av att årsbokslutet ska bygga på bokföringen: det som ligger till grund för ett bokslut får inte ändras i efterhand.

## 7 kap. Arkivering

| § | Regel | För Maya |
|---|---|---|
| 1 § | Räkenskapsinformation bevaras som pappershandling eller som elektronisk handling som kan skrivas ut genom omedelbar utskrift. Elektroniska handlingar bevaras "i det format och med det innehåll" de hade när de togs emot eller sammanställdes. | Ett mottaget underlag sparas som den fil som togs emot. Konverterar Maya en fil, till exempel en bild till PDF, sparas originalet också, om inte 6 § är uppfylld. All räkenskapsinformation ska kunna tas ut i en form som går att skriva ut. |
| 2 § | Handlingarna ska vara "varaktiga och lätt åtkomliga" och bevaras till och med det sjunde året efter utgången av det kalenderår då räkenskapsåret avslutades. De förvaras i Sverige, i ordnat skick, betryggande och överskådligt. Utrustning och system för att visa dem ska finnas i Sverige under hela tiden. | Inget räkenskapsmaterial får raderas under bevarandetiden, inte heller när ett företag eller en användare tas bort. Säkerhetskopior och export behövs för varaktigheten. Var databasen och säkerhetskopiorna ligger spelar roll. |
| 3 a § | Elektroniska handlingar får förvaras i ett annat EU-land om platsen anmäls till Skatteverket, Skatteverket och Tullverket får omedelbar elektronisk åtkomst, och informationen kan skrivas ut i Sverige. | Lagras data utanför Sverige behöver användaren veta det. Maya bör säga var data ligger. |
| 6 § | Handlingar får förstöras om informationen förs över till en annan handling, men bara om överföringen inte innebär risk för att informationen förändras eller försvinner. | Konvertering eller migrering av lagrade underlag och poster får inte förlora eller ändra information. Databasmigrationer omfattas. |
| 7 § | Skatteverket kan i enskilda fall tillåta att handlingar förstörs före bevarandetidens slut. | Maya behöver inte stödja förtida radering. |

## 8 kap. God redovisningssed

| § | Regel | För Maya |
|---|---|---|
| 1 § | Bokföringsnämnden ansvarar för utvecklingen av god redovisningssed. | BFN:s allmänna råd, främst BFNAR 2013:2 om bokföring, preciserar lagen. Hänvisa till dem när de förtydligar en regel i BFL. |

## Vanliga fel i bokföringssystem

- Bokförda poster går att ändra eller radera direkt, i webben, via MCP eller genom en migration (5 kap. 5 och 9 §§).
- Luckor eller dubbletter i verifikationsnumren, till exempel när ett utkast tas bort efter att ha fått nummer (5 kap. 1 § och 7 §).
- Ett utkast eller AI-förslag räknas som bokfört innan det är godkänt, eller godkännandet sparas utan vem och när (5 kap. 11 §).
- Underlag sparas bara i konverterad eller komprimerad form (7 kap. 1 och 6 §§).
- Ett företag eller en användare kan raderas med räkenskapsinformationen (7 kap. 2 §).
- Data går bara att läsa i Maya och inte att ta ut i ett läsbart, varaktigt format (7 kap. 1–2 §§, 4 kap. 1 § p. 3).
- Räkenskapsår som överlappar, har luckor eller är längre än arton månader (3 kap.).
- Ett stängt räkenskapsår kan få nya poster (6 kap.).
- Systemdokumentation saknas eller hålls inte uppdaterad med systemet (5 kap. 11 §).
