//! Leverantörerna (krav Q3 i spec 007). Triggers och CHECK prövas med SQL direkt mot företagets
//! fil, utan resten av `maya-core`.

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
