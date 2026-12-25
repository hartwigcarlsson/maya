//! Leverantörerna (krav Q3 i spec 007). Triggers och CHECK prövas med SQL direkt mot företagets
//! fil, utan resten av `maya-core`. Sist prövas samma krav genom `maya-core`.

use crate::kontoplan::tests::File;

const BESLUT: &str =
    "beslut_at = '2026-12-25T13:00:00Z', beslut_user_id = 1, beslut_user_name = 'Anna'";
const ANGRAT: &str =
    "angrat_at = '2026-12-25T14:00:00Z', angrat_user_id = 1, angrat_user_name = 'Anna'";

/// Ett företag med leverantör 1, som har alla uppgifter, två betalkonton och händelsen för
/// registreringen, och leverantör 2 med bara namn och land.
async fn file() -> File {
    let mut file = File::new().await;
    file.ok(
        "INSERT INTO leverantor (nummer, namn, land, organisationsnummer, momsregistreringsnummer,
                                 adress, postnummer, ort, epost, betalningsvillkor, aktiv)
         VALUES (1, 'Kontorsgrossisten AB', 'SE', '5566778899', 'SE556677889901',
                 'Exempelgatan 1' || char(10) || 'Port B', '111 22', 'Stockholm',
                 'info@example.se', 30, 1);
         INSERT INTO leverantor (nummer, namn, land, aktiv) VALUES (2, 'Molnbolaget GmbH', 'DE', 1);
         INSERT INTO leverantor_betalkonto (id, leverantor, sort, nummer, forvalt)
         VALUES (1, 1, 'bankgiro', '9912346', 1);
         INSERT INTO leverantor_betalkonto (id, leverantor, sort, nummer, clearingnummer, forvalt)
         VALUES (2, 1, 'bankkonto', '1234567', '6789', 0);
         INSERT INTO leverantorhandelse (id, typ, nummer, at, user_id, user_name)
         VALUES (1, 'registrerad', 1, '2026-12-25T12:00:00Z', 1, 'Anna'),
                (2, 'registrerad', 2, '2026-12-25T12:01:00Z', 1, 'Anna');
         INSERT INTO leverantorhandelse_falt (handelse_id, ordning, falt, efter)
         VALUES (1, 1, 'namn', 'Kontorsgrossisten AB'), (2, 1, 'namn', 'Molnbolaget GmbH');
         INSERT INTO leverantorhandelse_falt (handelse_id, ordning, falt, efter, efter_id,
                                              efter_sort, forvalt)
         VALUES (1, 2, 'betalkonto_tillagt', '9912346', 1, 'bankgiro', 1);",
    )
    .await;
    file
}

/// `INSERT` av en leverantör med nummer 3, namnet Test och landet Sverige, där `kolumn` har
/// uttrycket `varde`.
fn with(kolumn: &str, varde: &str) -> String {
    let mut kolumner = vec![("nummer", "3"), ("namn", "'Test'"), ("land", "'SE'")];
    kolumner.retain(|(namn, _)| *namn != kolumn);
    kolumner.push((kolumn, varde));
    let (namn, varden): (Vec<_>, Vec<_>) = kolumner.into_iter().unzip();
    format!(
        "INSERT INTO leverantor ({}, aktiv) VALUES ({}, 1)",
        namn.join(", "),
        varden.join(", ")
    )
}

/// `INSERT` av ett betalkonto som inte är förvalt.
fn betalkonto(leverantor: i64, sort: &str, nummer: &str, clearing: &str, bic: &str) -> String {
    format!(
        "INSERT INTO leverantor_betalkonto (leverantor, sort, nummer, clearingnummer, bic, forvalt)
         VALUES ({leverantor}, '{sort}', {nummer}, {clearing}, {bic}, 0)"
    )
}

/// Uttrycket för en text med `antal` tecken.
fn text(antal: usize) -> String {
    format!("'{}'", "å".repeat(antal))
}

async fn assert_check(file: &mut File, statement: &str) {
    let error = file.err(statement).await;
    assert!(
        error.contains("CHECK constraint failed"),
        "{statement}: {error}"
    );
}

async fn assert_error(file: &mut File, statement: &str, expected: &str) {
    let error = file.err(statement).await;
    assert!(error.contains(expected), "{statement}: {error}");
}

/// Leverantörens rad (krav D31, V3–V7, V9, V14 och V15).
#[tokio::test]
async fn sql_checks_leverantor() {
    let mut file = file().await;
    for (kolumn, varde) in [
        ("nummer", "0"),
        ("nummer", "-1"),
        ("namn", "''"),
        ("namn", &text(201)),
        ("namn", "'A' || char(10) || 'B'"),
        ("namn", "' Test'"),
        ("namn", "'Test '"),
        ("land", "'se'"),
        ("land", "'SWE'"),
        ("organisationsnummer", "'556677-8899'"),
        ("organisationsnummer", "'556677889'"),
        ("organisationsnummer", "''"),
        ("momsregistreringsnummer", "'se556677889901'"),
        ("momsregistreringsnummer", "'SE1'"),
        ("momsregistreringsnummer", "'SE12345678901234'"),
        ("adress", "''"),
        ("adress", &text(201)),
        ("adress", "'A' || char(13, 10) || 'B'"),
        ("adress", "'A' || char(9) || 'B'"),
        ("adress", "char(10) || 'A'"),
        ("postnummer", &text(21)),
        ("postnummer", "'1' || char(10)"),
        ("ort", &text(101)),
        ("ort", "''"),
        ("epost", "'info'"),
        ("epost", "'info @example.se'"),
        ("betalningsvillkor", "-1"),
        ("betalningsvillkor", "366"),
    ] {
        assert_check(&mut file, &with(kolumn, varde)).await;
    }
    // Ett organisationsnummer i ett annat land är 1–30 tecken utan styrtecken (krav V7).
    for varde in [text(31), "'A' || char(7)".to_owned()] {
        assert_check(
            &mut file,
            &format!("UPDATE leverantor SET organisationsnummer = {varde} WHERE nummer = 2"),
        )
        .await;
    }

    for (kolumn, varde) in [
        ("namn", text(200)),
        ("adress", text(200)),
        ("adress", "'A' || char(10) || char(10) || 'B'".to_owned()),
        ("postnummer", text(20)),
        ("ort", text(100)),
        ("betalningsvillkor", "0".to_owned()),
        ("betalningsvillkor", "365".to_owned()),
        // Utan organisationsnummer, som leverantör 2.
        ("nummer", "3".to_owned()),
    ] {
        file.ok(&with(kolumn, &varde)).await;
        file.ok("DELETE FROM leverantor WHERE nummer = 3").await;
    }
    file.ok(&format!(
        "UPDATE leverantor SET organisationsnummer = {} WHERE nummer = 2",
        text(30)
    ))
    .await;

    assert_error(
        &mut file,
        "UPDATE leverantor SET nummer = 7 WHERE nummer = 2",
        "leverantor.nummer never changes",
    )
    .await;
    // Samma land och organisationsnummer, även när den ena är inaktiv (krav V8).
    file.ok("UPDATE leverantor SET aktiv = 0 WHERE nummer = 1")
        .await;
    assert_error(
        &mut file,
        &with("organisationsnummer", "'5566778899'"),
        "UNIQUE constraint failed",
    )
    .await;
    file.ok("UPDATE leverantor SET organisationsnummer = '5566778899' WHERE nummer = 2")
        .await;
}

/// Betalkontona (krav D31, V10–V13 och V22–V24).
#[tokio::test]
async fn sql_checks_betalkonto() {
    let mut file = file().await;
    for (sort, nummer, clearing, bic) in [
        ("swish", "'1234567'", "NULL", "NULL"),
        ("bankgiro", "'991234'", "NULL", "NULL"),
        ("bankgiro", "'123456789'", "NULL", "NULL"),
        ("bankgiro", "'555-5551'", "NULL", "NULL"),
        ("bankgiro", "'55555551'", "'6789'", "NULL"),
        ("bankgiro", "'55555551'", "NULL", "'DEUTDEFF'"),
        ("plusgiro", "'1'", "NULL", "NULL"),
        ("plusgiro", "'123456789'", "NULL", "NULL"),
        ("bankkonto", "'7654321'", "NULL", "NULL"),
        ("bankkonto", "'7654321'", "'678'", "NULL"),
        ("bankkonto", "'7654321'", "'67891'", "NULL"),
        ("bankkonto", "'1'", "'6789'", "NULL"),
        ("bankkonto", "'12345678901'", "'6789'", "NULL"),
        ("bankkonto", "'7654321'", "'6789'", "'DEUTDEFF'"),
        ("iban", "'DE89 3704 0044 0532 0130 00'", "NULL", "NULL"),
        ("iban", "'DE89'", "NULL", "NULL"),
        ("iban", "'8989370400440532013000'", "NULL", "NULL"),
        (
            "iban",
            "'DE8937040044053201300012345678901234'",
            "NULL",
            "NULL",
        ),
        ("iban", "'DE89370400440532013000'", "NULL", "'DEUTDEFF5'"),
        ("iban", "'DE89370400440532013000'", "NULL", "'deutdeff'"),
        ("iban", "'DE89370400440532013000'", "'6789'", "NULL"),
    ] {
        assert_check(&mut file, &betalkonto(1, sort, nummer, clearing, bic)).await;
    }
    for (sort, nummer, clearing, bic) in [
        ("bankgiro", "'55555551'", "NULL", "NULL"),
        ("plusgiro", "'18'", "NULL", "NULL"),
        ("bankkonto", "'1234567'", "'8123'", "NULL"),
        ("bankkonto", "'1234567'", "'81234'", "NULL"),
        ("iban", "'DE89370400440532013000'", "NULL", "'DEUTDEFF500'"),
    ] {
        file.ok(&betalkonto(1, sort, nummer, clearing, bic)).await;
        // Samma betalkonto två gånger på en leverantör (krav V22). BIC skiljer inte två konton åt.
        assert_error(
            &mut file,
            &betalkonto(1, sort, nummer, clearing, "NULL"),
            "UNIQUE constraint failed",
        )
        .await;
    }
    // Samma bankgiro på två leverantörer (krav V22).
    file.ok(&betalkonto(2, "bankgiro", "'9912346'", "NULL", "NULL"))
        .await;
    assert_error(
        &mut file,
        &betalkonto(9, "bankgiro", "'9912346'", "NULL", "NULL"),
        "FOREIGN KEY constraint failed",
    )
    .await;

    // Högst ett förvalt per leverantör (krav V23), och bara det går att ändra (krav V24).
    assert_error(
        &mut file,
        "UPDATE leverantor_betalkonto SET forvalt = 1 WHERE id = 2",
        "UNIQUE constraint failed",
    )
    .await;
    file.ok("UPDATE leverantor_betalkonto SET forvalt = 0 WHERE id = 1;
         UPDATE leverantor_betalkonto SET forvalt = 1 WHERE id = 2;")
        .await;
    for andring in [
        "id = 99",
        "leverantor = 2",
        "sort = 'plusgiro'",
        "nummer = '55555551'",
        "clearingnummer = '1234'",
        "bic = 'DEUTDEFF'",
    ] {
        assert_error(
            &mut file,
            &format!("UPDATE leverantor_betalkonto SET {andring} WHERE id = 1"),
            "leverantor_betalkonto never changes except forvalt",
        )
        .await;
    }

    // Ett borttaget id används inte igen, men kan sättas tillbaka (krav V24 och G15).
    file.ok("DELETE FROM leverantor_betalkonto WHERE leverantor = 1")
        .await;
    let last = file
        .scalar(
            "SELECT CAST(seq AS TEXT) FROM sqlite_sequence WHERE name = 'leverantor_betalkonto'",
        )
        .await
        .parse::<i64>()
        .unwrap();
    file.ok(&betalkonto(1, "bankgiro", "'9912346'", "NULL", "NULL"))
        .await;
    let id = file
        .scalar("SELECT CAST(max(id) AS TEXT) FROM leverantor_betalkonto WHERE leverantor = 1")
        .await;
    assert_eq!(id, (last + 1).to_string());
    file.ok(
        "INSERT INTO leverantor_betalkonto (id, leverantor, sort, nummer, forvalt)
         VALUES (1, 1, 'bankgiro', '55555551', 0)",
    )
    .await;
    assert_error(
        &mut file,
        "DELETE FROM leverantor WHERE nummer = 1",
        "FOREIGN KEY constraint failed",
    )
    .await;
}

/// Händelserna och deras fält ändras aldrig, och raderas bara tillsammans med leverantören
/// (krav D32).
#[tokio::test]
async fn sql_history_is_permanent() {
    const ROWS: &str = "SELECT group_concat(id || typ || nummer || user_name) || ' '
                               || (SELECT count(*) FROM leverantorhandelse_falt)
                        FROM leverantorhandelse";
    let mut file = file().await;
    let before = file.scalar(ROWS).await;
    let changes = [
        (
            "UPDATE leverantorhandelse SET user_name = 'X'",
            "leverantorhandelse rows never change",
        ),
        (
            "UPDATE leverantorhandelse SET id = 9 WHERE id = 1",
            "leverantorhandelse rows never change",
        ),
        (
            "UPDATE leverantorhandelse_falt SET efter = 'X' WHERE falt = 'namn'",
            "leverantorhandelse_falt rows never change",
        ),
    ];
    for (statement, message) in changes {
        assert_error(&mut file, statement, message).await;
    }
    for (statement, message) in [
        (
            "DELETE FROM leverantorhandelse",
            "leverantorhandelse rows are deleted only with the leverantor",
        ),
        (
            "DELETE FROM leverantorhandelse_falt",
            "leverantorhandelse_falt rows are deleted only with the leverantor",
        ),
    ] {
        assert_error(&mut file, statement, message).await;
    }
    assert_eq!(file.scalar(ROWS).await, before);

    // Ordningen när en leverantör tas bort (krav V17).
    file.ok("BEGIN IMMEDIATE;
         DELETE FROM leverantor_betalkonto WHERE leverantor = 1;
         DELETE FROM leverantor WHERE nummer = 1;
         DELETE FROM leverantorhandelse_falt
         WHERE handelse_id IN (SELECT id FROM leverantorhandelse WHERE nummer = 1);
         DELETE FROM leverantorhandelse WHERE nummer = 1;
         INSERT INTO leverantorhandelse (typ, nummer, at, user_id, user_name)
         VALUES ('borttagen', 1, '2026-12-25T15:00:00Z', 1, 'Anna');
         COMMIT;")
        .await;
    // Id 1 används inte igen, och leverantör 2 har sin historik kvar.
    assert_eq!(
        file.scalar(ROWS).await,
        "2registrerad2Anna,3borttagen1Anna 1"
    );

    // "borttagen" är kvar för alltid och har inga uppgifter.
    assert_error(
        &mut file,
        "DELETE FROM leverantorhandelse WHERE typ = 'borttagen'",
        "leverantorhandelse rows are deleted only with the leverantor",
    )
    .await;
    assert_error(
        &mut file,
        "UPDATE leverantorhandelse SET typ = 'registrerad' WHERE id = 3",
        "leverantorhandelse rows never change",
    )
    .await;
    assert_error(
        &mut file,
        "INSERT INTO leverantorhandelse_falt (handelse_id, ordning, falt, fore)
         VALUES (3, 1, 'namn', 'Kontorsgrossisten AB')",
        "only registrerad and andrad have leverantorhandelse_falt",
    )
    .await;
}

/// Kolumnerna i ett fält, för händelser och förslag (krav H7 och G12).
#[tokio::test]
async fn sql_checks_falt() {
    let mut file = file().await;
    file.ok(FORSLAG).await;
    for (table, key) in [
        ("leverantorhandelse_falt", "handelse_id"),
        ("leverantorforslag_falt", "forslag_id"),
    ] {
        let insert = |kolumner: &str, varden: &str| {
            format!("INSERT INTO {table} ({key}, ordning, {kolumner}) VALUES (1, 9, {varden})")
        };
        for (kolumner, varden) in [
            ("falt, efter", "'telefon', '08'"),
            ("falt", "'ort'"),
            ("falt, efter, efter_sort", "'ort', 'Lund', 'bankgiro'"),
            ("falt, efter, forvalt", "'ort', 'Lund', 1"),
            (
                "falt, efter, forvalt",
                "'betalkonto_tillagt', '55555551', 0",
            ),
            (
                "falt, efter, efter_sort",
                "'betalkonto_tillagt', '55555551', 'bankgiro'",
            ),
            (
                "falt, fore, fore_id, fore_sort, efter, efter_id, efter_sort, forvalt",
                "'betalkonto_borttaget', '9912346', 1, 'bankgiro', '55555551', 2, 'bankgiro', 0",
            ),
            (
                "falt, fore, fore_sort, forvalt",
                "'betalkonto_borttaget', '9912346', 'bankgiro', 0",
            ),
            (
                "falt, fore, fore_id, fore_sort",
                "'betalkonto_forvalt', '9912346', 1, 'bankgiro'",
            ),
        ] {
            assert_check(&mut file, &insert(kolumner, varden)).await;
        }
        // En uppgift står en gång, men flera betalkonton kan läggas till.
        assert_error(
            &mut file,
            &insert("falt, efter", "'namn', 'Annat'"),
            "UNIQUE constraint failed",
        )
        .await;
        file.ok(&insert(
            "falt, fore, fore_id, fore_sort, efter, efter_id, efter_sort, efter_bic",
            "'betalkonto_forvalt', '9912346', 1, 'bankgiro', 'DE89370400440532013000', 3, 'iban',
             'DEUTDEFF'",
        ))
        .await;
        file.ok(&format!(
            "INSERT INTO {table} ({key}, ordning, falt, efter, efter_id, efter_sort,
                                  efter_clearingnummer, forvalt)
             VALUES (1, 10, 'betalkonto_tillagt', '1234567', 2, 'bankkonto', '6789', 0),
                    (1, 11, 'betalkonto_tillagt', '7654321', 4, 'bankkonto', '6789', 0)"
        ))
        .await;
    }
    // Ett nytt betalkonto i ett förslag har inget id förrän det är godkänt. I en händelse har
    // det alltid ett.
    file.ok(
        "INSERT INTO leverantorforslag_falt (forslag_id, ordning, falt, efter, efter_sort, forvalt)
         VALUES (1, 12, 'betalkonto_tillagt', '55555551', 'bankgiro', 1)",
    )
    .await;
    assert_check(
        &mut file,
        "INSERT INTO leverantorhandelse_falt (handelse_id, ordning, falt, efter, efter_sort, forvalt)
         VALUES (1, 12, 'betalkonto_tillagt', '55555551', 'bankgiro', 1)",
    )
    .await;
}

/// Förslag 1 om att ändra leverantör 1, och förslag 2 om att registrera en ny.
const FORSLAG: &str = "
    INSERT INTO leverantorforslag (id, typ, nummer, motivering, status, at, user_id, user_name,
                                   grant_id, client_id, client_name)
    VALUES (1, 'andra', 1, 'Står på fakturan.', 'vantar', '2026-12-25T12:00:00Z', 1, 'Anna', 7,
            'cHYwIVcBPm_MGL00w8hgr', 'Claude Code (maya)'),
           (2, 'registrera', NULL, 'Ny leverantör.', 'vantar', '2026-12-25T12:00:00Z', 1, 'Anna',
            7, 'cHYwIVcBPm_MGL00w8hgr', NULL);
    INSERT INTO leverantorforslag_falt (forslag_id, ordning, falt, fore, efter)
    VALUES (1, 1, 'namn', 'Kontorsgrossisten AB', 'Kontorsgrossen AB'),
           (2, 1, 'namn', NULL, 'Snabbfrakt AB');";

const STATUS: &str = "leverantorforslag.status goes from vantar to godkant or avvisat, \
                      and from godkant to angrat";
const NUMMER: &str = "leverantorforslag.nummer is set once";
const MOTIVERING: &str = "leverantorforslag.motivering is only emptied";
const FALT: &str = "leverantorforslag_falt rows are deleted only without a leverantor";

/// Felet är ett av meddelandena. SQLite lovar ingen ordning mellan två triggers som båda nekar.
async fn assert_one_of(file: &mut File, statement: &str, expected: &[&str]) {
    let error = file.err(statement).await;
    assert!(
        expected.iter().any(|message| error.contains(message)),
        "{statement}: {error}"
    );
}

/// Vad som får ändras i ett förslag, och när (krav D34).
#[tokio::test]
async fn sql_forslag_is_permanent() {
    let mut file = file().await;
    file.ok(FORSLAG).await;
    let once = "leverantorforslag decision is set once";
    let check = "CHECK constraint failed";

    // Rader raderas aldrig, och avsändaren och fälten ändras aldrig.
    assert_error(
        &mut file,
        "DELETE FROM leverantorforslag",
        "leverantorforslag rows are never deleted",
    )
    .await;
    for andring in [
        "id = 9",
        "typ = 'registrera'",
        "at = '2026-12-25T12:30:00Z'",
        "user_id = 2",
        "user_name = 'X'",
        "grant_id = 8",
        "client_id = 'annan'",
        "client_name = 'Annat'",
    ] {
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET {andring} WHERE id = 1"),
            "leverantorforslag never changes except status",
        )
        .await;
    }
    assert_error(
        &mut file,
        "UPDATE leverantorforslag_falt SET efter = 'X' WHERE forslag_id = 1",
        "leverantorforslag_falt rows never change",
    )
    .await;

    // Medan förslaget väntar finns innehållet kvar, även när det inte finns någon leverantör.
    for id in [1, 2] {
        assert_error(
            &mut file,
            &format!("DELETE FROM leverantorforslag_falt WHERE forslag_id = {id}"),
            FALT,
        )
        .await;
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET motivering = NULL WHERE id = {id}"),
            MOTIVERING,
        )
        .await;
    }

    // Ett nytt förslag väntar och har en motivering. Ett om att ändra har ett nummer, och ett om
    // att registrera har inget.
    let new = |typ: &str, nummer: &str, motivering: &str, status: &str, beslut: &str| {
        format!(
            "INSERT INTO leverantorforslag (typ, nummer, motivering, status, at, user_id,
                 user_name, grant_id, client_id, beslut_at, beslut_user_id, beslut_user_name)
             VALUES ('{typ}', {nummer}, {motivering}, '{status}', '2026-12-25T12:00:00Z', 1,
                     'Anna', 7, 'klient', {beslut})"
        )
    };
    let none = "NULL, NULL, NULL";
    let long = text(2001);
    let starts = "a new leverantorforslag is waiting";
    for (statement, expected) in [
        (
            new(
                "andra",
                "1",
                "'M'",
                "godkant",
                "'2026-12-25T13:00:00Z', 1, 'Anna'",
            ),
            starts,
        ),
        (new("andra", "1", "NULL", "vantar", none), starts),
        (new("andra", "1", "''", "vantar", none), check),
        (new("andra", "1", &long, "vantar", none), check),
        (new("andra", "NULL", "'M'", "vantar", none), check),
        (new("registrera", "3", "'M'", "vantar", none), check),
        (new("ta_bort", "1", "'M'", "vantar", none), check),
    ] {
        assert_error(&mut file, &statement, expected).await;
    }

    // Övergångarna från väntar.
    for andring in [
        format!("status = 'angrat', {BESLUT}, {ANGRAT}"),
        BESLUT.to_owned(),
        "status = 'vantar'".to_owned(),
    ] {
        assert_one_of(
            &mut file,
            &format!("UPDATE leverantorforslag SET {andring} WHERE id = 1"),
            &[STATUS],
        )
        .await;
    }
    for andring in [
        "status = 'godkant'".to_owned(),
        "status = 'godkant', beslut_at = '2026-12-25T13:00:00Z'".to_owned(),
        format!("status = 'godkant', {BESLUT}, {ANGRAT}"),
    ] {
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET {andring} WHERE id = 1"),
            check,
        )
        .await;
    }

    // En registrering får sitt nummer när den godkänns, och bara då.
    for (andring, expected) in [
        ("nummer = 3".to_owned(), NUMMER),
        (format!("status = 'godkant', {BESLUT}"), check),
        (format!("status = 'avvisat', nummer = 3, {BESLUT}"), NUMMER),
    ] {
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET {andring} WHERE id = 2"),
            expected,
        )
        .await;
    }
    assert_error(
        &mut file,
        "UPDATE leverantorforslag SET nummer = 2 WHERE id = 1",
        NUMMER,
    )
    .await;
    file.ok(&format!(
        "INSERT INTO leverantor (nummer, namn, land, aktiv) VALUES (3, 'Snabbfrakt AB', 'SE', 1);
         UPDATE leverantorforslag SET status = 'godkant', nummer = 3, {BESLUT} WHERE id = 2;
         UPDATE leverantorforslag SET status = 'godkant', {BESLUT} WHERE id = 1;"
    ))
    .await;
    for nummer in ["4", "NULL"] {
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET nummer = {nummer} WHERE id = 2"),
            NUMMER,
        )
        .await;
    }

    // Övergångarna från godkänt. Beslutet ligger fast.
    for andring in [
        format!("status = 'vantar', {BESLUT}"),
        "status = 'avvisat'".to_owned(),
        "status = 'godkant'".to_owned(),
        "beslut_user_name = 'X'".to_owned(),
        format!("status = 'angrat', beslut_user_name = 'X', {ANGRAT}"),
    ] {
        assert_one_of(
            &mut file,
            &format!("UPDATE leverantorforslag SET {andring} WHERE id = 1"),
            &[STATUS, once],
        )
        .await;
    }
    assert_error(
        &mut file,
        "INSERT INTO leverantorforslag_falt (forslag_id, ordning, falt, efter)
         VALUES (1, 9, 'ort', 'Lund')",
        "leverantorforslag_falt is added while the leverantorforslag is waiting",
    )
    .await;

    // Medan leverantören finns är innehållet kvar, också efter beslutet (krav G17).
    for id in [1, 2] {
        assert_error(
            &mut file,
            &format!("DELETE FROM leverantorforslag_falt WHERE forslag_id = {id}"),
            FALT,
        )
        .await;
        assert_error(
            &mut file,
            &format!("UPDATE leverantorforslag SET motivering = NULL WHERE id = {id}"),
            MOTIVERING,
        )
        .await;
    }

    // Ångra registreringen: leverantören tas bort, och sedan innehållet i förslaget.
    file.ok(&format!(
        "BEGIN IMMEDIATE;
         UPDATE leverantorforslag SET status = 'angrat', {ANGRAT} WHERE id = 2;
         DELETE FROM leverantor WHERE nummer = 3;
         DELETE FROM leverantorforslag_falt WHERE forslag_id = 2;
         COMMIT;"
    ))
    .await;
    assert_error(
        &mut file,
        "UPDATE leverantorforslag SET motivering = 'En annan text.' WHERE id = 2",
        MOTIVERING,
    )
    .await;
    file.ok("UPDATE leverantorforslag SET motivering = NULL WHERE id = 2")
        .await;
    assert_error(
        &mut file,
        "UPDATE leverantorforslag SET motivering = 'Ny leverantör.' WHERE id = 2",
        MOTIVERING,
    )
    .await;

    // Från ångrat och avvisat går det inte vidare.
    file.ok(&format!(
        "UPDATE leverantorforslag SET status = 'angrat', {ANGRAT} WHERE id = 1"
    ))
    .await;
    file.ok(&new("registrera", "NULL", "'Avvisas.'", "vantar", none))
        .await;
    file.ok(
        "INSERT INTO leverantorforslag_falt (forslag_id, ordning, falt, efter)
         VALUES (3, 1, 'namn', 'Avvisad AB')",
    )
    .await;
    file.ok(&format!(
        "UPDATE leverantorforslag SET status = 'avvisat', {BESLUT} WHERE id = 3"
    ))
    .await;
    for id in [1, 3] {
        for status in ["vantar", "godkant", "avvisat", "angrat"] {
            assert_one_of(
                &mut file,
                &format!(
                    "UPDATE leverantorforslag SET status = '{status}', {ANGRAT} WHERE id = {id}"
                ),
                &[STATUS],
            )
            .await;
        }
    }
    // En avvisad registrering har ingen leverantör, så innehållet går att radera.
    file.ok("DELETE FROM leverantorforslag_falt WHERE forslag_id = 3;
         UPDATE leverantorforslag SET motivering = NULL WHERE id = 3;")
        .await;
    assert_eq!(
        file.scalar(
            "SELECT group_concat(id || typ || coalesce(nummer, '-') || status
                                 || coalesce(motivering, '-'))
             FROM leverantorforslag"
        )
        .await,
        "1andra1angratStår på fakturan.,2registrera3angrat-,3registrera-avvisat-"
    );
}

// Genom `maya-core` (krav Q3).

use std::collections::BTreeMap;

use sqlx::Connection;
use tokio::task::JoinSet;

use super::{
    Andrat, Andring, BetalkontoErrors, BetalkontoHinder, BetalkontoInput, BetalningsvillkorError,
    Error, FieldErrors, Filter, HandelseTyp, Konflikt, LandError, Leverantor, Leverantorer,
    OrganisationsnummerProblem, Samtidigt, Sort, TextError, Uppgift, Uppgifter,
    betalkonto::{BicError, ClearingnummerError, NummerError},
    nummer::{
        GiroError, IbanError, MomsregistreringsnummerError, OrganisationsnummerError as Orgfel,
    },
};
use crate::{
    auth::{Clock, UserId},
    kontoplan::{
        NamnError,
        tests::{ANNA, BERTIL, Setup},
    },
    organisation::{self, OrganisationId, Organisations},
};

const AT: &str = "2026-12-25T12:00:00Z";

fn leverantorer(setup: &Setup) -> Leverantorer {
    Leverantorer::new(&setup.db, Clock::frozen_at(AT.parse().unwrap()))
}

/// Bara namn och land.
fn bara(namn: &str, land: &str) -> Uppgifter {
    Uppgifter {
        namn: namn.to_owned(),
        land: land.to_owned(),
        ..Uppgifter::default()
    }
}

fn med_nummer(namn: &str, land: &str, organisationsnummer: &str) -> Uppgifter {
    Uppgifter {
        organisationsnummer: organisationsnummer.to_owned(),
        ..bara(namn, land)
    }
}

/// Alla uppgifter, så som en användare kan skriva dem.
fn alla_uppgifter() -> Uppgifter {
    Uppgifter {
        namn: " Kontorsgrossisten AB ".to_owned(),
        land: "SE".to_owned(),
        organisationsnummer: "556677-8899".to_owned(),
        momsregistreringsnummer: "se 556677-8899 01".to_owned(),
        adress: "Exempelgatan 1\r\nPort B\r\n".to_owned(),
        postnummer: "111 22".to_owned(),
        ort: "Stockholm".to_owned(),
        epost: "Info@Example.se".to_owned(),
        betalningsvillkor: "30".to_owned(),
    }
}

fn konto(sort: Sort, nummer: &str) -> BetalkontoInput {
    BetalkontoInput {
        sort: Some(sort),
        nummer: nummer.to_owned(),
        ..BetalkontoInput::default()
    }
}

fn inget() -> BetalkontoInput {
    BetalkontoInput::default()
}

/// Registrerar och svarar med leverantörsnumret.
async fn registrera(setup: &Setup, uppgifter: &Uppgifter, konto: &BetalkontoInput) -> i64 {
    leverantorer(setup)
        .register(ANNA, &setup.id, uppgifter, konto)
        .await
        .unwrap()
        .leverantor
        .nummer
}

/// Leverantör 1 med alla uppgifter och ett bankgiro.
async fn grossisten() -> Setup {
    let setup = Setup::new().await;
    let nummer = registrera(
        &setup,
        &alla_uppgifter(),
        &konto(Sort::Bankgiro, "991-2346"),
    )
    .await;
    assert_eq!(nummer, 1);
    setup
}

async fn las(setup: &Setup, nummer: i64) -> Leverantor {
    leverantorer(setup)
        .leverantor(ANNA, &setup.id, nummer)
        .await
        .unwrap()
        .leverantor
}

/// Id:t för leverantörens senaste händelse, som formuläret bär (krav V19).
async fn senaste(setup: &Setup, nummer: i64) -> i64 {
    leverantorer(setup)
        .leverantor(ANNA, &setup.id, nummer)
        .await
        .unwrap()
        .historik[0]
        .id
}

fn fields<T: std::fmt::Debug>(result: Result<T, Error>) -> FieldErrors {
    match result {
        Err(Error::Fields(errors)) => *errors,
        other => panic!("väntade fel i fälten: {other:?}"),
    }
}

fn konflikt(result: Result<Andrat, Error>) -> Konflikt {
    match result {
        Err(Error::Konflikt(konflikt)) => *konflikt,
        other => panic!("väntade en konflikt: {other:?}"),
    }
}

fn changed(result: Result<Andrat, Error>) -> (Leverantor, super::Handelse) {
    match result {
        Ok(Andrat::Changed {
            leverantor,
            handelse,
        }) => (leverantor, handelse),
        other => panic!("väntade en ändring: {other:?}"),
    }
}

/// Händelserna som text: typ, leverantör, tid, användare och de fält som ändrades.
async fn handelser(setup: &Setup) -> Vec<String> {
    setup
        .rows(
            "SELECT h.typ || ' ' || h.nummer || ' ' || h.at || ' ' || h.user_id || ' '
                    || h.user_name || ' ' || coalesce(h.forslag_id, '-')
             FROM leverantorhandelse AS h ORDER BY h.id",
        )
        .await
}

/// Fälten i en händelse, i ordning: fält, värdet före och efter.
async fn falt(setup: &Setup, handelse: i64) -> Vec<String> {
    setup
        .rows(&format!(
            "SELECT falt || ': ' || coalesce(fore, '-') || ' > ' || coalesce(efter, '-')
             FROM leverantorhandelse_falt WHERE handelse_id = {handelse} ORDER BY ordning"
        ))
        .await
}

/// Allt i alla tabeller i företagets fil, som text.
async fn dump(setup: &Setup) -> String {
    let mut text = String::new();
    for table in setup
        .rows("SELECT name FROM sqlite_master WHERE type = 'table'")
        .await
    {
        let columns = setup
            .rows(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .await
            .iter()
            .map(|column| format!("quote(\"{column}\")"))
            .collect::<Vec<_>>()
            .join(" || ' ' || ");
        for row in setup
            .rows(&format!("SELECT {columns} FROM \"{table}\""))
            .await
        {
            text.push_str(&format!("{table} {row}\n"));
        }
    }
    text
}

fn contains(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

/// Krav V1–V4, V14 och V20: bara namn och land krävs, och alla uppgifter går att fylla i.
#[tokio::test]
async fn register() {
    let setup = Setup::new().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    // Företaget har varken företagsform, räkenskapsår eller kontoplan (krav V1).
    for table in ["foretagsform", "rakenskapsar", "kontoplan"] {
        assert_eq!(setup.count(table).await, 0, "{table}");
    }
    let forsta = l
        .register(ANNA, id, &bara("Molnbolaget GmbH", "DE"), &inget())
        .await
        .unwrap();
    assert_eq!(forsta.samma_namn, None);
    assert_eq!(
        forsta.leverantor,
        Leverantor {
            nummer: 1,
            namn: "Molnbolaget GmbH".to_owned(),
            land: "DE".to_owned(),
            organisationsnummer: None,
            momsregistreringsnummer: None,
            adress: None,
            postnummer: None,
            ort: None,
            epost: None,
            betalningsvillkor: None,
            aktiv: true,
            betalkonton: Vec::new(),
        }
    );
    assert_eq!(las(&setup, 1).await, forsta.leverantor);

    let andra = l
        .register(
            ANNA,
            id,
            &alla_uppgifter(),
            &konto(Sort::Bankgiro, "991-2346"),
        )
        .await
        .unwrap()
        .leverantor;
    assert_eq!(andra.nummer, 2);
    assert_eq!(andra.namn, "Kontorsgrossisten AB");
    assert_eq!(andra.organisationsnummer.as_deref(), Some("5566778899"));
    assert_eq!(
        andra.momsregistreringsnummer.as_deref(),
        Some("SE556677889901")
    );
    // CR LF från webbläsaren sparas som LF.
    assert_eq!(andra.adress.as_deref(), Some("Exempelgatan 1\nPort B"));
    assert_eq!(andra.postnummer.as_deref(), Some("111 22"));
    assert_eq!(andra.ort.as_deref(), Some("Stockholm"));
    assert_eq!(andra.epost.as_deref(), Some("info@example.se"));
    assert_eq!(andra.betalningsvillkor, Some(30));
    assert_eq!(andra.betalkonton.len(), 1);
    assert_eq!(andra.betalkonton[0].nummer, "9912346");
    assert!(andra.betalkonton[0].forvalt);
    assert_eq!(las(&setup, 2).await, andra);

    // Varje registrering är en händelse med de ifyllda fälten (krav H7).
    assert_eq!(
        handelser(&setup).await,
        [
            format!("registrerad 1 {AT} 1 Anna Andersson -"),
            format!("registrerad 2 {AT} 1 Anna Andersson -"),
        ]
    );
    assert_eq!(
        falt(&setup, 1).await,
        ["namn: - > Molnbolaget GmbH", "land: - > DE"]
    );
    assert_eq!(
        falt(&setup, 2).await,
        [
            "namn: - > Kontorsgrossisten AB",
            "land: - > SE",
            "organisationsnummer: - > 5566778899",
            "momsregistreringsnummer: - > SE556677889901",
            "adress: - > Exempelgatan 1\nPort B",
            "postnummer: - > 111 22",
            "ort: - > Stockholm",
            "epost: - > info@example.se",
            "betalningsvillkor: - > 30",
            "betalkonto_tillagt: - > 9912346",
        ]
    );

    // Samma namn godtas, och svaret säger vilken leverantör som har det (krav V20).
    let samma = l
        .register(ANNA, id, &bara("MOLNBOLAGET gmbh", "AT"), &inget())
        .await
        .unwrap();
    assert_eq!((samma.leverantor.nummer, samma.samma_namn), (3, Some(1)));

    // Gränserna 0 och 365 dagar (krav V15).
    for (dagar, vantat) in [("0", 0), (" 365 ", 365)] {
        let uppgifter = Uppgifter {
            betalningsvillkor: dagar.to_owned(),
            ..bara("Gränsfall", "SE")
        };
        let nummer = registrera(&setup, &uppgifter, &inget()).await;
        assert_eq!(las(&setup, nummer).await.betalningsvillkor, Some(vantat));
    }
}

/// Krav V1 och V3: numren räknas per företag, och samma leverantör i två företag är två.
#[tokio::test]
async fn register_in_two_organisations() {
    let setup = grossisten().await;
    let annat = Organisations::new(&setup.db)
        .register(ANNA, "556000-1009", "Andra Exempel AB")
        .await
        .unwrap()
        .id;
    let registrerad = leverantorer(&setup)
        .register(ANNA, &annat, &alla_uppgifter(), &inget())
        .await
        .unwrap();
    assert_eq!(registrerad.leverantor.nummer, 1);
    assert_eq!(registrerad.samma_namn, None);
    assert_eq!(las(&setup, 1).await.betalkonton.len(), 1);
}

/// Krav V4–V15 och W91: alla fel på en gång, och då sparas inget.
#[tokio::test]
async fn register_errors() {
    let setup = Setup::new().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    let uppgifter = Uppgifter {
        namn: "  ".to_owned(),
        land: "SE".to_owned(),
        organisationsnummer: "556677-8898".to_owned(),
        momsregistreringsnummer: "DE123456789".to_owned(),
        adress: "å".repeat(201),
        postnummer: "1".repeat(21),
        ort: "ö".repeat(101),
        epost: "info.example.se".to_owned(),
        betalningsvillkor: "366".to_owned(),
    };
    let errors = fields(
        l.register(ANNA, id, &uppgifter, &konto(Sort::Bankgiro, "991-2345"))
            .await,
    );
    assert_eq!(
        errors,
        FieldErrors {
            namn: Some(NamnError::Missing),
            land: None,
            organisationsnummer: Some(OrganisationsnummerProblem::Invalid(Orgfel::CheckDigit)),
            momsregistreringsnummer: Some(MomsregistreringsnummerError::Prefix),
            adress: Some(TextError::TooLong),
            postnummer: Some(TextError::TooLong),
            ort: Some(TextError::TooLong),
            epost: Some(super::EpostError),
            betalningsvillkor: Some(BetalningsvillkorError),
            betalkonto: BetalkontoErrors {
                nummer: Some(NummerError::Bankgiro(GiroError::CheckDigit)),
                ..BetalkontoErrors::default()
            },
        }
    );

    let namn = |namn: &str| bara(namn, "SE");
    let med = |change: fn(&mut Uppgifter)| {
        let mut uppgifter = bara("Test", "SE");
        change(&mut uppgifter);
        uppgifter
    };
    for (uppgifter, vantat) in [
        (
            namn(&"å".repeat(201)),
            FieldErrors {
                namn: Some(NamnError::TooLong),
                ..FieldErrors::default()
            },
        ),
        (
            namn("Två\nrader"),
            FieldErrors {
                namn: Some(NamnError::Styrtecken),
                ..FieldErrors::default()
            },
        ),
        (
            bara("Test", "ZZ"),
            FieldErrors {
                land: Some(LandError),
                ..FieldErrors::default()
            },
        ),
        (
            bara("Test", ""),
            FieldErrors {
                land: Some(LandError),
                ..FieldErrors::default()
            },
        ),
        (
            med(|u| u.betalningsvillkor = "abc".to_owned()),
            FieldErrors {
                betalningsvillkor: Some(BetalningsvillkorError),
                ..FieldErrors::default()
            },
        ),
        (
            med(|u| u.betalningsvillkor = "-1".to_owned()),
            FieldErrors {
                betalningsvillkor: Some(BetalningsvillkorError),
                ..FieldErrors::default()
            },
        ),
        (
            med(|u| u.adress = "A\tB".to_owned()),
            FieldErrors {
                adress: Some(TextError::Styrtecken),
                ..FieldErrors::default()
            },
        ),
        (
            med(|u| u.ort = "A\nB".to_owned()),
            FieldErrors {
                ort: Some(TextError::Styrtecken),
                ..FieldErrors::default()
            },
        ),
        (
            med(|u| u.epost = "a\u{1}b@example.se".to_owned()),
            FieldErrors {
                epost: Some(super::EpostError),
                ..FieldErrors::default()
            },
        ),
    ] {
        assert_eq!(
            fields(l.register(ANNA, id, &uppgifter, &inget()).await),
            vantat,
            "{uppgifter:?}"
        );
    }
    for table in [
        "leverantor",
        "leverantor_betalkonto",
        "leverantorhandelse",
        "leverantorhandelse_falt",
    ] {
        assert_eq!(setup.count(table).await, 0, "{table}");
    }
    // En adress på 200 tecken räknas efter att CR LF har blivit LF (krav V14).
    let uppgifter = Uppgifter {
        adress: format!("{}\r\n{}", "å".repeat(99), "ö".repeat(100)),
        ..bara("Lång adress", "SE")
    };
    assert_eq!(registrera(&setup, &uppgifter, &inget()).await, 1);
}

/// Krav V6 och V8: samma land och organisationsnummer finns en gång.
#[tokio::test]
async fn unique_number() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    for (skrivet, aktiv) in [
        ("5566778899", true),
        ("556677-8899", true),
        ("16 556677-8899", false),
    ] {
        l.set_aktiv(ANNA, id, 1, aktiv).await.unwrap();
        let errors = fields(
            l.register(ANNA, id, &med_nummer("Annan AB", "SE", skrivet), &inget())
                .await,
        );
        assert_eq!(
            errors,
            FieldErrors {
                organisationsnummer: Some(OrganisationsnummerProblem::Exists {
                    nummer: 1,
                    namn: "Kontorsgrossisten AB".to_owned(),
                    aktiv,
                }),
                ..FieldErrors::default()
            },
            "{skrivet}"
        );
    }
    // Numret kommer tillsammans med de andra felen.
    let errors = fields(
        l.register(ANNA, id, &med_nummer("", "SE", "5566778899"), &inget())
            .await,
    );
    assert!(errors.namn.is_some() && errors.organisationsnummer.is_some());

    // Samma nummer i ett annat land.
    let nummer = registrera(&setup, &med_nummer("Tysk", "DE", "5566778899"), &inget()).await;
    assert_eq!(nummer, 2);
    // En ändring till ett nummer som finns nekas också, men inte det egna.
    let handelse = senaste(&setup, 2).await;
    let errors = fields(
        l.change(
            ANNA,
            id,
            2,
            handelse,
            &med_nummer("Tysk", "SE", "5566778899"),
        )
        .await,
    );
    assert!(matches!(
        errors.organisationsnummer,
        Some(OrganisationsnummerProblem::Exists { nummer: 1, .. })
    ));
    assert_eq!(setup.count("leverantor").await, 2);
}

/// Krav V8 och V21: tio samtidiga registreringar med samma nummer ger en leverantör.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unique_number_concurrently() {
    let setup = Setup::new().await;
    let mut tasks = JoinSet::new();
    for _ in 0..10 {
        let (l, id) = (leverantorer(&setup), setup.id.clone());
        tasks.spawn(async move { l.register(ANNA, &id, &alla_uppgifter(), &inget()).await });
    }
    let (mut registered, mut exists) = (0, 0);
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(_) => registered += 1,
            Err(Error::Fields(errors))
                if matches!(
                    errors.organisationsnummer,
                    Some(OrganisationsnummerProblem::Exists { nummer: 1, .. })
                ) =>
            {
                exists += 1;
            }
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!((registered, exists), (1, 9));
    assert_eq!(setup.count("leverantor").await, 1);
    assert_eq!(setup.count("leverantorhandelse").await, 1);
}

/// Krav V18 och H7: en ändring är en händelse med en rad per fält.
#[tokio::test]
async fn change() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    let oandrat = Uppgifter {
        organisationsnummer: "16 5566778899".to_owned(),
        ..alla_uppgifter()
    };
    assert!(matches!(
        l.change(ANNA, id, 1, 1, &oandrat).await,
        Ok(Andrat::Unchanged(leverantor)) if leverantor == las(&setup, 1).await
    ));
    assert_eq!(setup.count("leverantorhandelse").await, 1);

    let nya = Uppgifter {
        namn: "Grossisten AB".to_owned(),
        epost: String::new(),
        betalningsvillkor: "45".to_owned(),
        ..alla_uppgifter()
    };
    let (leverantor, handelse) = changed(l.change(ANNA, id, 1, 1, &nya).await);
    assert_eq!(leverantor, las(&setup, 1).await);
    assert_eq!(leverantor.namn, "Grossisten AB");
    assert_eq!(leverantor.epost, None);
    assert_eq!(leverantor.betalningsvillkor, Some(45));
    assert_eq!(
        handelser(&setup).await[1..],
        [format!("andrad 1 {AT} 1 Anna Andersson -")]
    );
    assert_eq!(
        falt(&setup, handelse.id).await,
        [
            "namn: Kontorsgrossisten AB > Grossisten AB",
            "epost: info@example.se > -",
            "betalningsvillkor: 30 > 45",
        ]
    );
    // Händelsen i svaret är den som historiken visar.
    let vy = l.leverantor(ANNA, id, 1).await.unwrap();
    assert_eq!(vy.historik[0], handelse);
    assert_eq!(vy.historik[1].typ, HandelseTyp::Registrerad);

    assert!(matches!(
        l.change(ANNA, id, 9, 1, &nya).await,
        Err(Error::Gone)
    ));
}

/// Krav V18: ett nytt land prövar organisationsnumret och momsregistreringsnumret på nytt.
#[tokio::test]
async fn change_land() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    let tyskt = |organisationsnummer: &str, moms: &str| Uppgifter {
        land: "DE".to_owned(),
        organisationsnummer: organisationsnummer.to_owned(),
        momsregistreringsnummer: moms.to_owned(),
        ..alla_uppgifter()
    };
    let errors = fields(
        l.change(ANNA, id, 1, 1, &tyskt(&"1".repeat(31), "se 556677-8899 01"))
            .await,
    );
    assert_eq!(
        errors,
        FieldErrors {
            organisationsnummer: Some(OrganisationsnummerProblem::Invalid(Orgfel::TooLong)),
            momsregistreringsnummer: Some(MomsregistreringsnummerError::Prefix),
            ..FieldErrors::default()
        }
    );
    assert_eq!(setup.count("leverantorhandelse").await, 1);

    let (leverantor, handelse) = changed(
        l.change(ANNA, id, 1, 1, &tyskt("HRB 12345", "de 123456789"))
            .await,
    );
    assert_eq!(leverantor.land, "DE");
    assert_eq!(leverantor.organisationsnummer.as_deref(), Some("HRB 12345"));
    // Historiken visar varje värde som det visades då, med landet före och efter.
    let visat: Vec<_> = handelse
        .andringar
        .iter()
        .map(|andring| match andring {
            Andring::Uppgift {
                uppgift,
                fore: Some(fore),
                efter: Some(efter),
            } => (*uppgift, fore.visat.as_str(), efter.visat.as_str()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        visat,
        [
            (Uppgift::Land, "Sverige", "Tyskland"),
            (Uppgift::Organisationsnummer, "556677-8899", "HRB 12345"),
            (
                Uppgift::Momsregistreringsnummer,
                "SE556677889901",
                "DE123456789"
            ),
        ]
    );
    let vy = l.leverantor(ANNA, id, 1).await.unwrap();
    assert_eq!(vy.historik[0], handelse);

    // Tillbaka till Sverige gäller de svenska reglerna.
    let errors = fields(
        l.change(
            ANNA,
            id,
            1,
            handelse.id,
            &med_nummer("Kontorsgrossisten AB", "SE", "HRB 12345"),
        )
        .await,
    );
    assert_eq!(
        errors.organisationsnummer,
        Some(OrganisationsnummerProblem::Invalid(Orgfel::Length))
    );
}

/// Krav V19 och W93: med ett gammalt händelse-id sparas inget, och svaret säger vad som har ändrats.
#[tokio::test]
async fn change_from_an_old_tab() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    // Bertil får också företaget, och ändrar tre fält i två steg.
    let mut tx = setup.db.begin_write().await.unwrap();
    sqlx::query(
        "INSERT INTO organisation_user (organisation_id, user_id, created_at)
         VALUES (?, 2, '2026-12-20T12:00:00Z')",
    )
    .bind(id.as_str())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let forst = Uppgifter {
        betalningsvillkor: "45".to_owned(),
        ort: "Uppsala".to_owned(),
        ..alla_uppgifter()
    };
    let (_, handelse) = changed(l.change(ANNA, id, 1, 1, &forst).await);
    let sedan = Uppgifter {
        betalningsvillkor: "60".to_owned(),
        epost: "faktura@example.se".to_owned(),
        ..forst
    };
    let (sparad, sista) = changed(l.change(BERTIL, id, 1, handelse.id, &sedan).await);

    // Den gamla fliken har ändrat namnet, e-postadressen till ett eget värde, och orten till samma.
    let gammal = Uppgifter {
        namn: "Grossisten AB".to_owned(),
        epost: "order@example.se".to_owned(),
        ort: "Uppsala".to_owned(),
        ..alla_uppgifter()
    };
    let svar = konflikt(l.change(ANNA, id, 1, 1, &gammal).await);
    assert_eq!(svar.leverantor, sparad);
    assert_eq!(svar.handelse, sista.id);
    let av = svar.av.as_ref().unwrap();
    assert_eq!((av.id, av.namn.as_str()), (BERTIL, "Bertil Berg"));
    let falt: Vec<_> = svar
        .falt
        .iter()
        .map(|f| {
            (
                f.uppgift,
                f.av.namn.as_str(),
                f.fore.as_ref().map(|v| v.visat.as_str()),
                f.efter.as_ref().map(|v| v.visat.as_str()),
                f.samtidigt,
            )
        })
        .collect();
    assert_eq!(
        falt,
        [
            (
                Uppgift::Ort,
                "Anna Andersson",
                Some("Stockholm"),
                Some("Uppsala"),
                Samtidigt::Samma
            ),
            (
                Uppgift::Epost,
                "Bertil Berg",
                Some("info@example.se"),
                Some("faktura@example.se"),
                Samtidigt::Olika
            ),
            // Från värdet när sidan öppnades till värdet i dag, av den som ändrade sist.
            (
                Uppgift::Betalningsvillkor,
                "Bertil Berg",
                Some("30"),
                Some("60"),
                Samtidigt::BaraAndra
            ),
        ]
    );
    assert_eq!(las(&setup, 1).await, sparad);
    assert_eq!(senaste(&setup, 1).await, sista.id);

    // Ett fält som användaren har skrivit fel i räknas som ändrat, och konflikten kommer först.
    let fel = Uppgifter {
        betalningsvillkor: "abc".to_owned(),
        ..alla_uppgifter()
    };
    let svar = konflikt(l.change(ANNA, id, 1, 1, &fel).await);
    assert_eq!(
        svar.falt.last().unwrap().samtidigt,
        Samtidigt::Olika,
        "{svar:?}"
    );

    // Med det nya händelse-id:t sparas ändringen.
    let nya = Uppgifter {
        namn: "Grossisten AB".to_owned(),
        ..sedan
    };
    let (leverantor, namnbytet) = changed(l.change(ANNA, id, 1, sista.id, &nya).await);
    assert_eq!(leverantor.betalningsvillkor, Some(60));
    assert_eq!(leverantor.namn, "Grossisten AB");

    // En uppgift som har ändrats fram och tillbaka sedan sidan öppnades hindrar också.
    let mut handelse = namnbytet.id;
    for ort in ["Lund", "Uppsala"] {
        let bytt = Uppgifter {
            ort: ort.to_owned(),
            ..nya.clone()
        };
        handelse = changed(l.change(BERTIL, id, 1, handelse, &bytt).await).1.id;
    }
    let svar = konflikt(l.change(ANNA, id, 1, namnbytet.id, &nya).await);
    assert_eq!(svar.falt.len(), 1);
    assert_eq!(svar.falt[0].fore, svar.falt[0].efter);
    assert_eq!(svar.falt[0].samtidigt, Samtidigt::BaraAndra);
}

/// Krav V19 och W93: bara ändrade uppgifter hindrar, och id:t ska höra till leverantören.
#[tokio::test]
async fn change_with_other_events() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    l.set_aktiv(ANNA, id, 1, false).await.unwrap();
    l.add_betalkonto(ANNA, id, 1, &konto(Sort::Bankgiro, "5555-5551"), true)
        .await
        .unwrap();
    let nya = Uppgifter {
        namn: "Grossisten AB".to_owned(),
        ..alla_uppgifter()
    };
    let (leverantor, handelse) = changed(l.change(ANNA, id, 1, 1, &nya).await);
    assert!(!leverantor.aktiv);
    assert_eq!(leverantor.betalkonton.len(), 2);

    // Ett id från en annan leverantör, och ett som inte finns.
    registrera(&setup, &bara("Annan AB", "SE"), &inget()).await;
    let annans = senaste(&setup, 2).await;
    assert!(annans > handelse.id);
    for fel_id in [annans, annans + 1, 0, -1] {
        let svar = konflikt(l.change(ANNA, id, 1, fel_id, &alla_uppgifter()).await);
        assert_eq!(svar.leverantor, leverantor);
        assert_eq!(svar.handelse, handelse.id);
        assert!(svar.av.is_none() && svar.falt.is_empty());
    }
    assert_eq!(las(&setup, 1).await, leverantor);
}

/// Krav V19 och V21: av tio samtidiga ändringar med samma händelse-id sparas en.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn change_concurrently() {
    let setup = grossisten().await;
    let mut tasks = JoinSet::new();
    for i in 0..10 {
        let (l, id) = (leverantorer(&setup), setup.id.clone());
        let nya = Uppgifter {
            namn: format!("Grossisten {i} AB"),
            ..alla_uppgifter()
        };
        tasks.spawn(async move { l.change(ANNA, &id, 1, 1, &nya).await });
    }
    let (mut saved, mut conflicts) = (0, 0);
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(Andrat::Changed { .. }) => saved += 1,
            Err(Error::Konflikt(konflikt)) => {
                assert_eq!(konflikt.falt.len(), 1);
                conflicts += 1;
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!((saved, conflicts), (1, 9));
    assert_eq!(setup.count("leverantorhandelse").await, 2);
}

/// Krav V16: inaktivera och aktivera ger en händelse var, och ingen när läget redan är det.
#[tokio::test]
async fn remove_or_inactivate() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    for aktiv in [false, true] {
        let (leverantor, handelse) = changed(l.set_aktiv(ANNA, id, 1, aktiv).await);
        assert_eq!(leverantor.aktiv, aktiv);
        assert!(handelse.andringar.is_empty());
        assert!(matches!(
            l.set_aktiv(ANNA, id, 1, aktiv).await,
            Ok(Andrat::Unchanged(_))
        ));
        assert_eq!(las(&setup, 1).await.aktiv, aktiv);
    }
    assert_eq!(
        handelser(&setup).await[1..],
        [
            format!("inaktiverad 1 {AT} 1 Anna Andersson -"),
            format!("aktiverad 1 {AT} 1 Anna Andersson -"),
        ]
    );
    assert!(matches!(
        l.set_aktiv(ANNA, id, 7, false).await,
        Err(Error::Gone)
    ));
}

/// Krav V17 och V3: uppgifterna och historiken raderas, och numret används inte igen.
#[tokio::test]
async fn remove() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    // Många leverantörer, så att raderna ligger på flera sidor i filen.
    for i in 0..150 {
        let uppgifter = Uppgifter {
            namn: format!("Utfyllnad {i:03} {}", "x".repeat(i % 60)),
            adress: "Utfyllnadsgatan 1".to_owned(),
            ..bara("", "SE")
        };
        registrera(&setup, &uppgifter, &inget()).await;
    }
    let hemligt = Uppgifter {
        namn: "Hemlighuset Unikum".to_owned(),
        land: "SE".to_owned(),
        organisationsnummer: "811218-9876".to_owned(),
        momsregistreringsnummer: "SE811218987601".to_owned(),
        adress: "Gömstället 7".to_owned(),
        postnummer: "987 65".to_owned(),
        ort: "Dolda byn".to_owned(),
        epost: "unik@hemlig.example".to_owned(),
        betalningsvillkor: "17".to_owned(),
    };
    let nummer = registrera(
        &setup,
        &hemligt,
        &BetalkontoInput {
            clearingnummer: "6789".to_owned(),
            ..konto(Sort::Bankkonto, "7418529")
        },
    )
    .await;
    assert_eq!(nummer, 152);
    let mut handelse = senaste(&setup, nummer).await;
    // Historik med värden som har bytts, om vartannat med en annan leverantör.
    let mut andra = senaste(&setup, 1).await;
    for i in 0..40 {
        let nya = Uppgifter {
            namn: format!("Hemlighuset Variant {i} {}", "y".repeat(i * 4)),
            ..hemligt.clone()
        };
        handelse = changed(l.change(ANNA, id, nummer, handelse, &nya).await)
            .1
            .id;
        let nya = Uppgifter {
            namn: format!("Kvar {i}"),
            ..alla_uppgifter()
        };
        andra = changed(l.change(ANNA, id, 1, andra, &nya).await).1.id;
    }
    l.add_betalkonto(
        ANNA,
        id,
        nummer,
        &BetalkontoInput {
            bic: "UNIKDEFF".to_owned(),
            ..konto(Sort::Iban, "DE89 3704 0044 0532 0130 00")
        },
        true,
    )
    .await
    .unwrap();
    let varden = [
        "Hemlighuset",
        "8112189876",
        "SE811218987601",
        "Gömstället 7",
        "987 65",
        "Dolda byn",
        "unik@hemlig.example",
        "7418529",
        "DE89370400440532013000",
        "UNIKDEFF",
    ];
    let bytes = std::fs::read(setup.path()).unwrap();
    let text = dump(&setup).await;
    for varde in varden {
        assert!(contains(&bytes, varde) && text.contains(varde), "{varde}");
    }

    let borttagen = l.remove(ANNA, id, nummer).await.unwrap();
    assert!(borttagen.namn.starts_with("Hemlighuset Variant 39"));
    for query in [
        "SELECT CAST(count(*) AS TEXT) FROM leverantor WHERE nummer = 152",
        "SELECT CAST(count(*) AS TEXT) FROM leverantor_betalkonto WHERE leverantor = 152",
        "SELECT CAST(count(*) AS TEXT) FROM leverantorhandelse_falt AS f
         LEFT JOIN leverantorhandelse AS h ON h.id = f.handelse_id
         WHERE h.id IS NULL OR h.nummer = 152",
    ] {
        assert_eq!(setup.rows(query).await, ["0"], "{query}");
    }
    assert_eq!(
        setup
            .rows(
                "SELECT typ || ' ' || nummer || ' ' || at || ' ' || user_id || ' ' || user_name
                 FROM leverantorhandelse WHERE nummer = 152"
            )
            .await,
        [format!("borttagen 152 {AT} 1 Anna Andersson")]
    );
    let bytes = std::fs::read(setup.path()).unwrap();
    let text = dump(&setup).await;
    for varde in varden {
        assert!(!text.contains(varde), "{varde} finns i en tabell");
        assert!(!contains(&bytes, varde), "{varde} finns i filens bytes");
    }
    assert!(contains(&bytes, "Kvar 39"));

    // Leverantören finns inte längre.
    assert!(matches!(
        l.leverantor(ANNA, id, nummer).await,
        Err(Error::Gone)
    ));
    assert!(matches!(l.remove(ANNA, id, nummer).await, Err(Error::Gone)));
    // Den borttagna hade det högsta numret, och organisationsnumret är ledigt igen.
    assert_eq!(registrera(&setup, &hemligt, &inget()).await, 153);
}

/// Krav V22–V24 och H7: betalkonton läggs till, blir förvalda och tas bort.
#[tokio::test]
async fn betalkonton() {
    let setup = Setup::new().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    registrera(&setup, &bara("Molnbolaget GmbH", "DE"), &inget()).await;
    registrera(
        &setup,
        &bara("Annan AB", "SE"),
        &konto(Sort::Bankgiro, "991-2346"),
    )
    .await;
    let annans = las(&setup, 2).await.betalkonton[0].id;

    // Det första blir förvalt av sig självt, också när det inte väljs.
    let (leverantor, handelse) = changed(
        l.add_betalkonto(ANNA, id, 1, &konto(Sort::Bankgiro, "991-2346"), false)
            .await,
    );
    let forsta = leverantor.betalkonton[0].clone();
    assert!(forsta.forvalt);
    assert_eq!(forsta.visat(), "991-2346");
    assert_eq!(handelse.typ, HandelseTyp::Andrad);
    assert_eq!(
        handelse.andringar,
        [Andring::BetalkontoTillagt(forsta.clone())]
    );

    // Ett andra blir det bara när det väljs.
    let bankkonto = BetalkontoInput {
        clearingnummer: "6789".to_owned(),
        ..konto(Sort::Bankkonto, "123 456-7")
    };
    let (leverantor, _) = changed(l.add_betalkonto(ANNA, id, 1, &bankkonto, false).await);
    let andra = leverantor.betalkonton[1].clone();
    assert!(!andra.forvalt);
    assert_eq!(andra.visat(), "6789 1234567");
    let iban = BetalkontoInput {
        bic: "deutdeff".to_owned(),
        ..konto(Sort::Iban, "de89 3704 0044 0532 0130 00")
    };
    let (leverantor, handelse) = changed(l.add_betalkonto(ANNA, id, 1, &iban, true).await);
    let tredje = leverantor.betalkonton[0].clone();
    assert_eq!(tredje.nummer, "DE89370400440532013000");
    assert_eq!(tredje.bic.as_deref(), Some("DEUTDEFF"));
    // Det förvalda först och sedan i den ordning de lades till (krav W106).
    assert_eq!(
        leverantor
            .betalkonton
            .iter()
            .map(|konto| (konto.id, konto.forvalt))
            .collect::<Vec<_>>(),
        [(tredje.id, true), (forsta.id, false), (andra.id, false)]
    );
    assert_eq!(leverantor, las(&setup, 1).await);
    assert_eq!(handelse.andringar.len(), 2);
    assert_eq!(
        falt(&setup, handelse.id).await,
        [
            "betalkonto_tillagt: - > DE89370400440532013000",
            "betalkonto_forvalt: 9912346 > DE89370400440532013000",
        ]
    );
    assert_eq!(
        l.leverantor(ANNA, id, 1).await.unwrap().historik[0],
        handelse
    );

    // Samma konto igen, skrivet på ett annat sätt.
    for igen in [
        konto(Sort::Bankgiro, "9912346"),
        BetalkontoInput {
            clearingnummer: "67 89".to_owned(),
            ..konto(Sort::Bankkonto, "1234567")
        },
        konto(Sort::Iban, "DE89370400440532013000"),
    ] {
        assert_eq!(
            fields(l.add_betalkonto(ANNA, id, 1, &igen, true).await),
            FieldErrors {
                betalkonto: BetalkontoErrors {
                    nummer: Some(NummerError::Exists),
                    ..BetalkontoErrors::default()
                },
                ..FieldErrors::default()
            }
        );
    }
    // Samma bankkontonummer i en annan bank är ett annat konto.
    let annan_bank = BetalkontoInput {
        clearingnummer: "1234".to_owned(),
        ..konto(Sort::Bankkonto, "1234567")
    };
    let (leverantor, _) = changed(l.add_betalkonto(ANNA, id, 1, &annan_bank, false).await);
    let fjarde = leverantor.betalkonton[3].id;

    // Det förvalda går inte att ta bort när det finns fler (krav V24).
    assert!(matches!(
        l.remove_betalkonto(ANNA, id, 1, tredje.id).await,
        Err(Error::Betalkonto(BetalkontoHinder::Forvalt))
    ));
    let (leverantor, handelse) = changed(l.set_forvalt(ANNA, id, 1, andra.id).await);
    assert_eq!(leverantor.betalkonton[0].id, andra.id);
    assert_eq!(
        falt(&setup, handelse.id).await,
        ["betalkonto_forvalt: DE89370400440532013000 > 1234567"]
    );
    assert!(matches!(
        l.set_forvalt(ANNA, id, 1, andra.id).await,
        Ok(Andrat::Unchanged(_))
    ));
    let (_, handelse) = changed(l.remove_betalkonto(ANNA, id, 1, tredje.id).await);
    assert_eq!(
        setup
            .rows(&format!(
                "SELECT fore_sort || ' ' || fore || ' ' || fore_bic || ' ' || forvalt
                 FROM leverantorhandelse_falt WHERE handelse_id = {}",
                handelse.id
            ))
            .await,
        ["iban DE89370400440532013000 DEUTDEFF 0"]
    );
    for konto in [forsta.id, fjarde] {
        changed(l.remove_betalkonto(ANNA, id, 1, konto).await);
    }
    // Det förvalda går att ta bort när det är det enda.
    let (leverantor, handelse) = changed(l.remove_betalkonto(ANNA, id, 1, andra.id).await);
    assert!(leverantor.betalkonton.is_empty());
    assert_eq!(
        setup
            .rows(&format!(
                "SELECT fore_sort || ' ' || fore || ' ' || fore_clearingnummer || ' ' || forvalt
                 FROM leverantorhandelse_falt WHERE handelse_id = {}",
                handelse.id
            ))
            .await,
        ["bankkonto 1234567 6789 1"]
    );

    // Ett nytt konto får inte ett borttaget kontos id, så en gammal flik träffar inget (krav V24).
    let (leverantor, _) = changed(
        l.add_betalkonto(ANNA, id, 1, &konto(Sort::Plusgiro, "28 65 43-4"), false)
            .await,
    );
    let fore = handelser(&setup).await.len();
    for gammalt in [andra.id, fjarde, annans, 0] {
        assert!(matches!(
            l.remove_betalkonto(ANNA, id, 1, gammalt).await,
            Err(Error::Betalkonto(BetalkontoHinder::Gone))
        ));
        assert!(matches!(
            l.set_forvalt(ANNA, id, 1, gammalt).await,
            Err(Error::Betalkonto(BetalkontoHinder::Gone))
        ));
    }
    assert_eq!(las(&setup, 1).await, leverantor);
    assert_eq!(leverantor.betalkonton.len(), 1);
    assert_eq!(handelser(&setup).await.len(), fore);
    assert_eq!(las(&setup, 2).await.betalkonton[0].id, annans);

    assert!(matches!(
        l.add_betalkonto(ANNA, id, 9, &konto(Sort::Bankgiro, "991-2346"), false)
            .await,
        Err(Error::Gone)
    ));
}

/// Krav V10–V13 och W91: felen i betalkontots fält.
#[tokio::test]
async fn betalkonton_errors() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    let input = |sort, nummer: &str, clearingnummer: &str, bic: &str| BetalkontoInput {
        sort,
        nummer: nummer.to_owned(),
        clearingnummer: clearingnummer.to_owned(),
        bic: bic.to_owned(),
    };
    let nummer = |error| BetalkontoErrors {
        nummer: Some(error),
        ..BetalkontoErrors::default()
    };
    let clearing = |error| BetalkontoErrors {
        clearingnummer: Some(error),
        ..BetalkontoErrors::default()
    };
    let bic = |error| BetalkontoErrors {
        bic: Some(error),
        ..BetalkontoErrors::default()
    };
    let utan_sort = BetalkontoErrors {
        sort_missing: true,
        ..BetalkontoErrors::default()
    };
    for (falt, vantat) in [
        (input(None, "", "", ""), utan_sort.clone()),
        (input(None, "991-2346", "", ""), utan_sort.clone()),
        (input(None, "", "6789", ""), utan_sort),
        (
            input(Some(Sort::Bankgiro), " ", "", ""),
            nummer(NummerError::Missing),
        ),
        (
            input(Some(Sort::Bankgiro), "991", "", ""),
            nummer(NummerError::Bankgiro(GiroError::Length)),
        ),
        (
            input(Some(Sort::Plusgiro), "28 65 43-5", "", ""),
            nummer(NummerError::Plusgiro(GiroError::CheckDigit)),
        ),
        (
            input(Some(Sort::Bankkonto), "1", "6789", ""),
            nummer(NummerError::Bankkonto),
        ),
        (
            input(Some(Sort::Iban), "DE88 3704 0044 0532 0130 00", "", ""),
            nummer(NummerError::Iban(IbanError::CheckDigit)),
        ),
        (
            input(Some(Sort::Bankkonto), "1234567", "", ""),
            clearing(ClearingnummerError::Missing),
        ),
        (
            input(Some(Sort::Bankkonto), "1234567", "678", ""),
            clearing(ClearingnummerError::Length),
        ),
        (
            input(Some(Sort::Bankgiro), "5555-5551", "6789", ""),
            clearing(ClearingnummerError::OnlyBankkonto),
        ),
        (
            input(Some(Sort::Iban), "DE89370400440532013000", "", "DEUT"),
            bic(BicError::Length),
        ),
        (
            input(Some(Sort::Bankgiro), "5555-5551", "", "DEUTDEFF"),
            bic(BicError::OnlyIban),
        ),
        // Alla fel på en gång.
        (
            input(Some(Sort::Bankkonto), "", "1", "DEUTDEFF"),
            BetalkontoErrors {
                sort_missing: false,
                nummer: Some(NummerError::Missing),
                clearingnummer: Some(ClearingnummerError::Length),
                bic: Some(BicError::OnlyIban),
            },
        ),
    ] {
        let errors = fields(l.add_betalkonto(ANNA, id, 1, &falt, false).await);
        assert_eq!(
            errors,
            FieldErrors {
                betalkonto: vantat,
                ..FieldErrors::default()
            },
            "{falt:?}"
        );
    }
    assert_eq!(las(&setup, 1).await.betalkonton.len(), 1);
    assert_eq!(setup.count("leverantorhandelse").await, 1);
}

/// Krav S37 och W87: sökningen och ordningen.
#[tokio::test]
async fn search() {
    let setup = Setup::new().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    registrera(
        &setup,
        &Uppgifter {
            momsregistreringsnummer: "SE556677889901".to_owned(),
            ..med_nummer("Zeta", "SE", "556677-8899")
        },
        &konto(Sort::Bankgiro, "991-2346"),
    )
    .await;
    l.add_betalkonto(ANNA, id, 1, &konto(Sort::Plusgiro, "28 65 43-4"), false)
        .await
        .unwrap();
    registrera(
        &setup,
        &med_nummer("Öst", "DE", "HRB 12-345"),
        &konto(Sort::Iban, "DE89 3704 0044 0532 0130 00"),
    )
    .await;
    registrera(
        &setup,
        &bara("Älgen", "SE"),
        &BetalkontoInput {
            clearingnummer: "6789".to_owned(),
            ..konto(Sort::Bankkonto, "1234567")
        },
    )
    .await;
    registrera(&setup, &bara("Åkeri", "SE"), &inget()).await;
    registrera(&setup, &bara("Norrlands åkeri", "SE"), &inget()).await;
    l.set_aktiv(ANNA, id, 5, false).await.unwrap();

    let sok = async |sok: &str, inaktiva: bool| -> Vec<i64> {
        let filter = Filter {
            sok: sok.to_owned(),
            inaktiva,
        };
        let lista = l.list(ANNA, id, &filter).await.unwrap();
        assert_eq!((lista.totalt, lista.inaktiva), (5, 1));
        lista.leverantorer.iter().map(|l| l.nummer).collect()
    };
    // Zeta, Åkeri, Älgen, Öst. Inaktiva kommer bara med filtret.
    assert_eq!(sok("", false).await, [1, 4, 3, 2]);
    assert_eq!(sok("  ", true).await, [5, 1, 4, 3, 2]);
    for (text, vantat) in [
        ("ÅKERI", vec![5, 4]),
        ("norrlands å", vec![5]),
        // Leverantörsnumret, och plusgirot på leverantör 1.
        ("2", vec![1, 2]),
        ("4", vec![4]),
        ("5566", vec![1]),
        ("556677-88", vec![1]),
        ("SE5566", vec![1]),
        ("se 556677-88", vec![1]),
        ("991-23", vec![1]),
        ("9912", vec![1]),
        // Ett konto som inte är förvalt.
        ("28 65", vec![1]),
        ("DE89 37", vec![2]),
        ("de8937", vec![2]),
        // Ett utländskt organisationsnummer är sparat med sina skiljetecken.
        ("hrb12", vec![2]),
        ("HRB 12-3", vec![2]),
        ("6789 12", vec![3]),
        ("7788", vec![]),
        ("-", vec![]),
        ("%", vec![]),
    ] {
        assert_eq!(sok(text, true).await, vantat, "{text}");
    }
    assert_eq!(sok("ÅKERI", false).await, [4]);
}

/// Krav V21 och V1: bara genom användarens koppling, och filen stängs efter varje anrop.
#[tokio::test]
async fn access() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let okant = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    let konto_id = las(&setup, 1).await.betalkonton[0].id;
    let nytt = konto(Sort::Bankgiro, "5555-5551");
    let fore = std::fs::read(setup.path()).unwrap();
    for (user, id) in [(BERTIL, &setup.id), (BERTIL, &okant), (ANNA, &okant)] {
        let mut svar = vec![
            l.register(user, id, &alla_uppgifter(), &nytt).await.err(),
            l.list(user, id, &Filter::default()).await.err(),
            l.leverantor(user, id, 1).await.err(),
            l.remove(user, id, 1).await.err(),
        ];
        for andrat in [
            l.change(user, id, 1, 1, &bara("X", "SE")).await,
            l.set_aktiv(user, id, 1, false).await,
            l.add_betalkonto(user, id, 1, &nytt, true).await,
            l.set_forvalt(user, id, 1, konto_id).await,
            l.remove_betalkonto(user, id, 1, konto_id).await,
            // Fel i fälten ger samma svar.
            l.change(user, id, 1, 1, &bara("", "")).await,
            l.add_betalkonto(user, id, 1, &inget(), true).await,
        ] {
            svar.push(andrat.err());
        }
        svar.push(l.register(user, id, &bara("", ""), &inget()).await.err());
        for error in svar {
            assert!(matches!(error, Some(Error::NotFound)), "{error:?}");
        }
    }
    assert!(matches!(
        l.list(UserId(9), &setup.id, &Filter::default()).await,
        Err(Error::NotFound)
    ));
    assert_eq!(std::fs::read(setup.path()).unwrap(), fore);

    let wal = std::path::PathBuf::from(format!("{}-wal", setup.path().display()));
    let id = &setup.id;
    l.add_betalkonto(ANNA, id, 1, &nytt, true).await.unwrap();
    assert!(!wal.exists());
    l.list(ANNA, id, &Filter::default()).await.unwrap();
    assert!(!wal.exists());
    assert!(l.change(ANNA, id, 1, 1, &bara("", "")).await.is_err());
    assert!(!wal.exists());
    l.remove(ANNA, id, 1).await.unwrap();
    assert!(!wal.exists());
}

/// Sort, nummer, clearingnummer, BIC och om betalkontot är förvalt.
type HistorisktKonto = (String, String, Option<String>, Option<String>, bool);

/// En leverantör som text: uppgifterna, läget och betalkontona per id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Historisk {
    uppgifter: BTreeMap<String, String>,
    aktiv: bool,
    betalkonton: BTreeMap<i64, HistorisktKonto>,
}

impl From<Leverantor> for Historisk {
    fn from(leverantor: Leverantor) -> Self {
        Self {
            uppgifter: Uppgift::ALLA
                .into_iter()
                .filter_map(|uppgift| {
                    Some((uppgift.as_str().to_owned(), leverantor.sparat(uppgift)?))
                })
                .collect(),
            aktiv: leverantor.aktiv,
            betalkonton: leverantor
                .betalkonton
                .into_iter()
                .map(|konto| {
                    (
                        konto.id,
                        (
                            konto.sort.as_str().to_owned(),
                            konto.nummer,
                            konto.clearingnummer,
                            konto.bic,
                            konto.forvalt,
                        ),
                    )
                })
                .collect(),
        }
    }
}

/// Registret som det var efter händelsen `upto`, byggt ur händelserna ensamma (krav H7).
async fn replay(setup: &Setup, upto: i64) -> BTreeMap<i64, Historisk> {
    #[derive(sqlx::FromRow)]
    struct Row {
        typ: String,
        nummer: i64,
        falt: Option<String>,
        fore_id: Option<i64>,
        efter: Option<String>,
        efter_id: Option<i64>,
        efter_sort: Option<String>,
        efter_clearingnummer: Option<String>,
        efter_bic: Option<String>,
        forvalt: Option<i64>,
    }
    let mut conn = organisation::open_file(&setup.path()).await.unwrap();
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT h.typ, h.nummer, f.falt, f.fore_id, f.efter, f.efter_id, f.efter_sort,
                f.efter_clearingnummer, f.efter_bic, f.forvalt
         FROM leverantorhandelse AS h
         LEFT JOIN leverantorhandelse_falt AS f ON f.handelse_id = h.id
         WHERE h.id <= ? ORDER BY h.id, f.ordning",
    )
    .bind(upto)
    .fetch_all(&mut conn)
    .await
    .unwrap();
    conn.close().await.unwrap();
    let mut registret: BTreeMap<i64, Historisk> = BTreeMap::new();
    for row in rows {
        if row.typ == "borttagen" {
            registret.remove(&row.nummer);
            continue;
        }
        let leverantor = registret.entry(row.nummer).or_default();
        match row.typ.as_str() {
            "registrerad" | "aktiverad" => leverantor.aktiv = true,
            "inaktiverad" => leverantor.aktiv = false,
            _ => {}
        }
        match row.falt.as_deref() {
            None => {}
            Some("betalkonto_tillagt") => {
                leverantor.betalkonton.insert(
                    row.efter_id.unwrap(),
                    (
                        row.efter_sort.unwrap(),
                        row.efter.unwrap(),
                        row.efter_clearingnummer,
                        row.efter_bic,
                        row.forvalt == Some(1),
                    ),
                );
            }
            Some("betalkonto_borttaget") => {
                leverantor
                    .betalkonton
                    .remove(&row.fore_id.unwrap())
                    .unwrap();
            }
            Some("betalkonto_forvalt") => {
                for (konto, forvalt) in [(row.fore_id, false), (row.efter_id, true)] {
                    leverantor.betalkonton.get_mut(&konto.unwrap()).unwrap().4 = forvalt;
                }
            }
            Some(uppgift) => {
                match row.efter {
                    Some(efter) => leverantor.uppgifter.insert(uppgift.to_owned(), efter),
                    None => leverantor.uppgifter.remove(uppgift),
                };
            }
        }
    }
    registret
}

/// Registret som det är nu, läst genom `maya-core`.
async fn registret(setup: &Setup) -> BTreeMap<i64, Historisk> {
    let filter = Filter {
        inaktiva: true,
        ..Filter::default()
    };
    leverantorer(setup)
        .list(ANNA, &setup.id, &filter)
        .await
        .unwrap()
        .leverantorer
        .into_iter()
        .map(|leverantor| (leverantor.nummer, leverantor.into()))
        .collect()
}

/// Krav H7 och D32: registret vid en tidigare tidpunkt går att läsa ur händelserna.
#[tokio::test]
async fn history() {
    let setup = grossisten().await;
    let l = leverantorer(&setup);
    let id = &setup.id;
    registrera(&setup, &bara("Molnbolaget GmbH", "DE"), &inget()).await;
    let handelse = async || -> i64 {
        setup
            .rows("SELECT CAST(max(id) AS TEXT) FROM leverantorhandelse")
            .await[0]
            .parse()
            .unwrap()
    };
    let mut lagen = vec![(handelse().await, registret(&setup).await)];

    // Användaren byter namn i Maya.
    let mut tx = setup.db.begin_write().await.unwrap();
    sqlx::query("UPDATE user_account SET name = 'Anna Svensson' WHERE id = 1")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let nya = Uppgifter {
        namn: "Grossisten AB".to_owned(),
        ort: String::new(),
        ..alla_uppgifter()
    };
    l.change(ANNA, id, 1, 1, &nya).await.unwrap();
    lagen.push((handelse().await, registret(&setup).await));
    // Ett byte av bankgiro: ett nytt förvalt, och det gamla tas bort.
    let gammalt = las(&setup, 1).await.betalkonton[0].id;
    l.add_betalkonto(ANNA, id, 1, &konto(Sort::Bankgiro, "5555-5551"), true)
        .await
        .unwrap();
    lagen.push((handelse().await, registret(&setup).await));
    l.remove_betalkonto(ANNA, id, 1, gammalt).await.unwrap();
    lagen.push((handelse().await, registret(&setup).await));
    l.set_aktiv(ANNA, id, 1, false).await.unwrap();
    lagen.push((handelse().await, registret(&setup).await));

    for (upto, da) in &lagen {
        assert_eq!(&replay(&setup, *upto).await, da, "händelse {upto}");
    }
    let forst = &lagen[0].1[&1];
    assert_eq!(forst.uppgifter["namn"], "Kontorsgrossisten AB");
    assert_eq!(forst.betalkonton[&gammalt].1, "9912346");
    assert!(forst.aktiv);
    let nu = &lagen.last().unwrap().1[&1];
    assert_eq!(nu.uppgifter["namn"], "Grossisten AB");
    assert!(!nu.betalkonton.contains_key(&gammalt));
    assert!(!nu.aktiv);

    // Historiken har den senaste först, med användarens namn vid tillfället.
    let vy = l.leverantor(ANNA, id, 1).await.unwrap();
    assert_eq!(
        vy.historik
            .iter()
            .map(|h| (h.typ, h.av.namn.as_str(), h.at.to_string()))
            .collect::<Vec<_>>(),
        [
            (HandelseTyp::Inaktiverad, "Anna Svensson", AT.to_owned()),
            (HandelseTyp::Andrad, "Anna Svensson", AT.to_owned()),
            (HandelseTyp::Andrad, "Anna Svensson", AT.to_owned()),
            (HandelseTyp::Andrad, "Anna Svensson", AT.to_owned()),
            (HandelseTyp::Registrerad, "Anna Andersson", AT.to_owned()),
        ]
    );
    assert!(vy.historik.iter().all(|h| h.forslag.is_none()));

    // En borttagen leverantör lämnar bara händelsen "borttagen", så den finns inte i det lästa.
    l.remove(ANNA, id, 2).await.unwrap();
    assert_eq!(
        replay(&setup, handelse().await).await,
        registret(&setup).await
    );
}
