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
    // Det nya betalkontot blir förvalt i stället för ett annat.
    let forvalt = "falt, fore, fore_id, fore_sort, efter, efter_sort) VALUES (1, 13,
                   'betalkonto_forvalt', '9912346', 1, 'bankgiro', '55555551', 'bankgiro')";
    file.ok(&format!(
        "INSERT INTO leverantorforslag_falt (forslag_id, ordning, {forvalt}"
    ))
    .await;
    assert_check(
        &mut file,
        &format!("INSERT INTO leverantorhandelse_falt (handelse_id, ordning, {forvalt}"),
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
    forslag::{
        AngraHinder, Avsandare, Forslag, Forslaget, Forslagsandring, Hinder, KontoFel,
        MotiveringFel, NyKontoandring, NyttForslag, Ogiltigt, Status, Typ,
    },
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
        ("991–23", vec![1]),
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

// Förslagen (krav G11–G17 och Q3).

/// Ett personnummer och betalkontot med det på Nordea (krav M29 och M35).
const PERSONNUMMER: &str = "811218-9876";
const PERSONKONTO_IBAN: &str = "SE25 3000 0000 0081 1218 9876";

fn forslagen(setup: &Setup) -> Forslag {
    Forslag::new(&setup.db, Clock::frozen_at(AT.parse().unwrap()))
}

fn avsandare() -> Avsandare {
    Avsandare {
        grant_id: 7,
        client_id: "cHYwIVcBPm_MGL00w8hgr".to_owned(),
        client_name: Some("Claude Code (maya)".to_owned()),
    }
}

/// Ett förslag med uppgifterna, om en ny leverantör utan `nummer`.
fn nytt(nummer: Option<i64>, uppgifter: &[(Uppgift, &str)]) -> NyttForslag {
    NyttForslag {
        motivering: "Står på fakturan.".to_owned(),
        nummer,
        uppgifter: uppgifter
            .iter()
            .map(|(uppgift, text)| (*uppgift, (*text).to_owned()))
            .collect(),
        betalkonton: Vec::new(),
    }
}

fn med_konton(
    nummer: Option<i64>,
    uppgifter: &[(Uppgift, &str)],
    betalkonton: Vec<NyKontoandring>,
) -> NyttForslag {
    NyttForslag {
        betalkonton,
        ..nytt(nummer, uppgifter)
    }
}

fn lagg_till(sort: Sort, nummer: &str, forvalt: bool) -> NyKontoandring {
    NyKontoandring::LaggTill {
        konto: konto(sort, nummer),
        forvalt,
    }
}

fn personkonto() -> NyKontoandring {
    NyKontoandring::LaggTill {
        konto: BetalkontoInput {
            clearingnummer: "3300".to_owned(),
            ..konto(Sort::Bankkonto, "8112189876")
        },
        forvalt: false,
    }
}

/// Sparar förslaget och svarar med id:t.
async fn foresla(setup: &Setup, forslag: &NyttForslag) -> i64 {
    let sparat = forslagen(setup)
        .create(ANNA, &setup.id, forslag, &avsandare())
        .await
        .unwrap();
    assert_eq!(sparat.status, Status::Vantar);
    sparat.id
}

/// Felen i ett förslag som inte sparas.
async fn ogiltigt(setup: &Setup, forslag: &NyttForslag) -> Ogiltigt {
    match forslagen(setup)
        .create(ANNA, &setup.id, forslag, &avsandare())
        .await
    {
        Err(super::forslag::Error::Invalid(ogiltigt)) => *ogiltigt,
        other => panic!("väntade ett ogiltigt förslag: {other:?}"),
    }
}

/// Förslaget så som webben läser det.
async fn las_forslag(setup: &Setup, id: i64) -> Forslaget {
    let vy = forslagen(setup).read(ANNA, &setup.id).await.unwrap();
    vy.vantar
        .into_iter()
        .chain(vy.beslutade)
        .find(|forslag| forslag.id == id)
        .unwrap()
}

async fn godkann(setup: &Setup, id: i64) -> Forslaget {
    forslagen(setup).approve(ANNA, &setup.id, id).await.unwrap()
}

/// Hindren som "Godkänn" svarar med. Webben läser samma hinder, och inget ändras.
async fn blocked(setup: &Setup, id: i64) -> Vec<Hinder> {
    let fore = dump(setup).await;
    let last = las_forslag(setup, id).await;
    assert!(!last.godkannbart());
    let hinder = match forslagen(setup).approve(ANNA, &setup.id, id).await {
        Err(super::forslag::Error::Blocked(hinder)) => hinder,
        other => panic!("väntade hinder: {other:?}"),
    };
    assert_eq!(last.hinder, hinder);
    assert_eq!(last.status, Status::Vantar);
    assert_eq!(dump(setup).await, fore);
    hinder
}

/// Orsaken till att förslaget inte går att ångra. Webben läser samma orsak, och inget ändras.
async fn not_undoable(setup: &Setup, id: i64) -> AngraHinder {
    let fore = dump(setup).await;
    let last = las_forslag(setup, id).await;
    assert!(!last.angrabart());
    let hinder = match forslagen(setup).undo(ANNA, &setup.id, id).await {
        Err(super::forslag::Error::NotUndoable(hinder)) => hinder,
        other => panic!("väntade att det inte går att ångra: {other:?}"),
    };
    assert_eq!(last.angra_hinder.as_ref(), Some(&hinder));
    assert_eq!(dump(setup).await, fore);
    hinder
}

/// Raderna för ett förslag, i ordning.
async fn forslag_falt(setup: &Setup, id: i64) -> Vec<String> {
    setup
        .rows(&format!(
            "SELECT falt || ': ' || coalesce(fore, '-') || ' ' || coalesce(fore_id, '-') || ' > '
                    || coalesce(efter, '-') || ' ' || coalesce(efter_id, '-') || ' '
                    || coalesce(efter_clearingnummer, efter_bic, '-') || ' '
                    || coalesce(forvalt, '-')
             FROM leverantorforslag_falt WHERE forslag_id = {id} ORDER BY ordning"
        ))
        .await
}

/// Krav G11 och G12: ett förslag har avsändaren, innehållet och värdena före, och ändrar inget.
#[tokio::test]
async fn forslag_create() {
    let setup = grossisten().await;
    let register = registret(&setup).await;
    let fore = handelser(&setup).await;
    let gammalt = las(&setup, 1).await.betalkonton[0].id;

    let registrera = foresla(
        &setup,
        &NyttForslag {
            motivering: "  Från fakturan 4711.\n".to_owned(),
            ..med_konton(
                None,
                &[
                    (Uppgift::Namn, " Snabbfrakt AB "),
                    (Uppgift::Land, "SE"),
                    (Uppgift::Betalningsvillkor, "30"),
                    (Uppgift::Ort, ""),
                ],
                vec![
                    lagg_till(Sort::Bankgiro, "991-2346", false),
                    NyKontoandring::LaggTill {
                        konto: BetalkontoInput {
                            bic: "deutdeff".to_owned(),
                            ..konto(Sort::Iban, "DE89 3704 0044 0532 0130 00")
                        },
                        forvalt: true,
                    },
                ],
            )
        },
    )
    .await;
    let andra = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[
                (Uppgift::Namn, "Kontorsgrossen AB"),
                // Samma som i registret, så den hör inte till förslaget.
                (Uppgift::Ort, "Stockholm"),
                (Uppgift::Postnummer, ""),
                (Uppgift::Betalningsvillkor, "45"),
            ],
            vec![
                NyKontoandring::TaBort(gammalt),
                NyKontoandring::LaggTill {
                    konto: BetalkontoInput {
                        clearingnummer: "6789".to_owned(),
                        ..konto(Sort::Bankkonto, "123 45 67")
                    },
                    forvalt: false,
                },
                lagg_till(Sort::Bankgiro, "5555-5551", true),
            ],
        ),
    )
    .await;
    assert_eq!((registrera, andra), (1, 2));
    assert_eq!(
        setup
            .rows(
                "SELECT id || ' ' || typ || ' ' || coalesce(nummer, '-') || ' ' || motivering || ' '
                        || status || ' ' || at || ' ' || user_id || ' ' || user_name || ' '
                        || grant_id || ' ' || client_id || ' ' || client_name
                 FROM leverantorforslag ORDER BY id"
            )
            .await,
        [
            format!(
                "1 registrera - Från fakturan 4711. vantar {AT} 1 Anna Andersson 7 \
                 cHYwIVcBPm_MGL00w8hgr Claude Code (maya)"
            ),
            format!(
                "2 andra 1 Står på fakturan. vantar {AT} 1 Anna Andersson 7 \
                 cHYwIVcBPm_MGL00w8hgr Claude Code (maya)"
            ),
        ]
    );
    // Det nya betalkontot som ska vara förvalt står först.
    assert_eq!(
        forslag_falt(&setup, 1).await,
        [
            "namn: - - > Snabbfrakt AB - - -",
            "land: - - > SE - - -",
            "betalningsvillkor: - - > 30 - - -",
            "betalkonto_tillagt: - - > DE89370400440532013000 - DEUTDEFF 1",
            "betalkonto_tillagt: - - > 9912346 - - 0",
        ]
    );
    assert_eq!(
        forslag_falt(&setup, 2).await,
        [
            "namn: Kontorsgrossisten AB - > Kontorsgrossen AB - - -".to_owned(),
            "postnummer: 111 22 - > - - - -".to_owned(),
            "betalningsvillkor: 30 - > 45 - - -".to_owned(),
            "betalkonto_tillagt: - - > 55555551 - - 1".to_owned(),
            "betalkonto_tillagt: - - > 1234567 - 6789 0".to_owned(),
            format!("betalkonto_forvalt: 9912346 {gammalt} > 55555551 - - -"),
            format!("betalkonto_borttaget: 9912346 {gammalt} > - - - 1"),
        ]
    );
    // Inget i registret har ändrats.
    assert_eq!(registret(&setup).await, register);
    assert_eq!(handelser(&setup).await, fore);

    // Webben läser förslagen, det äldsta först.
    let vy = forslagen(&setup).read(ANNA, &setup.id).await.unwrap();
    assert_eq!(vy.organisation.id, setup.id);
    assert!(vy.beslutade.is_empty());
    assert_eq!(vy.leverantorer.iter().copied().collect::<Vec<_>>(), [1]);
    let [forsta, andra] = &vy.vantar[..] else {
        panic!("två förslag");
    };
    assert_eq!((forsta.typ, forsta.nummer), (Typ::Registrera, None));
    assert_eq!((andra.typ, andra.nummer), (Typ::Andra, Some(1)));
    assert_eq!(andra.namn.as_deref(), Some("Kontorsgrossisten AB"));
    assert_eq!(forsta.motivering.as_deref(), Some("Från fakturan 4711."));
    assert_eq!(forsta.program.as_deref(), Some("Claude Code (maya)"));
    assert_eq!(
        (forsta.user_id, forsta.user_name.as_str()),
        (ANNA, "Anna Andersson")
    );
    assert_eq!(forsta.at.to_string(), AT);
    assert!(forsta.godkannbart() && andra.godkannbart());
    assert!(!forsta.angrabart() && forsta.beslut.is_none());
    let Forslagsandring::Uppgift { efter, i_dag, .. } = &forsta.andringar[1] else {
        panic!("landet");
    };
    assert_eq!(efter.as_ref().unwrap().visat, "Sverige");
    assert_eq!(i_dag, &None);
    let Forslagsandring::Uppgift { fore, i_dag, .. } = &andra.andringar[2] else {
        panic!("betalningsvillkoret");
    };
    assert_eq!(fore.as_ref().unwrap().visat, "30");
    assert_eq!(fore, i_dag);
    let Forslagsandring::ForvaltBetalkonto { fore, efter, .. } = &andra.andringar[5] else {
        panic!("det förvalda");
    };
    assert_eq!((fore.id, fore.visat().as_str()), (gammalt, "991-2346"));
    assert_eq!(efter.beskrivning(), "bankgiro 5555-5551");
    assert!(forsta.andrar_betalning() && andra.andrar_betalning());
}

/// Krav G13 och M34: ett förslag som inte går att genomföra ger alla fel och sparas inte.
#[tokio::test]
async fn forslag_create_errors() {
    let setup = grossisten().await;
    let andras = registrera(
        &setup,
        &bara("Molnbolaget GmbH", "DE"),
        &konto(Sort::Iban, "DE89 3704 0044 0532 0130 00"),
    )
    .await;
    let andras_konto = las(&setup, andras).await.betalkonton[0].id;
    let eget = las(&setup, 1).await.betalkonton[0].id;
    let tomt = Ogiltigt::default();
    let fel = |uppgifter: FieldErrors| Ogiltigt {
        uppgifter,
        ..Ogiltigt::default()
    };
    let kontofel = |betalkonton: Vec<(usize, KontoFel)>| Ogiltigt {
        betalkonton,
        ..Ogiltigt::default()
    };
    let nummerfel = |nummer| {
        KontoFel::Falt(BetalkontoErrors {
            nummer: Some(nummer),
            ..BetalkontoErrors::default()
        })
    };
    let ny = [(Uppgift::Namn, "Snabbfrakt AB"), (Uppgift::Land, "SE")];

    for (forslag, vantat) in [
        // Namn och land krävs för en ny leverantör.
        (
            nytt(None, &[]),
            fel(FieldErrors {
                namn: Some(NamnError::Missing),
                land: Some(LandError),
                ..FieldErrors::default()
            }),
        ),
        (
            nytt(None, &[(Uppgift::Namn, "X"), (Uppgift::Land, "Sverige")]),
            fel(FieldErrors {
                land: Some(LandError),
                ..FieldErrors::default()
            }),
        ),
        (
            nytt(Some(1), &[(Uppgift::Namn, "")]),
            fel(FieldErrors {
                namn: Some(NamnError::Missing),
                ..FieldErrors::default()
            }),
        ),
        (
            nytt(
                None,
                &[ny[0], ny[1], (Uppgift::Organisationsnummer, "5566778899")],
            ),
            fel(FieldErrors {
                organisationsnummer: Some(OrganisationsnummerProblem::Exists {
                    nummer: 1,
                    namn: "Kontorsgrossisten AB".to_owned(),
                    aktiv: true,
                }),
                ..FieldErrors::default()
            }),
        ),
        // Ett nytt land prövar uppgifterna som står kvar.
        (
            nytt(Some(1), &[(Uppgift::Land, "DE")]),
            fel(FieldErrors {
                momsregistreringsnummer: Some(MomsregistreringsnummerError::Prefix),
                ..FieldErrors::default()
            }),
        ),
        (
            med_konton(
                None,
                &ny,
                vec![lagg_till(Sort::Bankgiro, "991-2345", false)],
            ),
            kontofel(vec![(
                1,
                nummerfel(NummerError::Bankgiro(GiroError::CheckDigit)),
            )]),
        ),
        (
            med_konton(
                Some(1),
                &[],
                vec![
                    lagg_till(Sort::Bankgiro, "991-2346", false),
                    lagg_till(Sort::Bankgiro, "5555-5551", false),
                    lagg_till(Sort::Bankgiro, "55555551", false),
                ],
            ),
            kontofel(vec![
                (1, nummerfel(NummerError::Exists)),
                (3, nummerfel(NummerError::Exists)),
            ]),
        ),
        (
            med_konton(
                Some(1),
                &[],
                vec![
                    NyKontoandring::TaBort(andras_konto),
                    NyKontoandring::GorForvalt(andras_konto),
                ],
            ),
            kontofel(vec![(1, KontoFel::FinnsInte), (2, KontoFel::FinnsInte)]),
        ),
        (
            med_konton(
                Some(1),
                &[],
                vec![NyKontoandring::TaBort(eget), NyKontoandring::TaBort(eget)],
            ),
            kontofel(vec![(2, KontoFel::FinnsInte)]),
        ),
        (
            med_konton(
                None,
                &ny,
                vec![
                    NyKontoandring::TaBort(eget),
                    NyKontoandring::GorForvalt(eget),
                ],
            ),
            kontofel(vec![
                (1, KontoFel::KraverNummer),
                (2, KontoFel::KraverNummer),
            ]),
        ),
        // Det förvalda tas bort, och det nya är inte märkt som förvalt.
        (
            med_konton(
                Some(1),
                &[],
                vec![
                    NyKontoandring::TaBort(eget),
                    lagg_till(Sort::Bankgiro, "5555-5551", false),
                ],
            ),
            kontofel(vec![(1, KontoFel::Forvalt)]),
        ),
        (
            med_konton(
                Some(1),
                &[],
                vec![
                    lagg_till(Sort::Bankgiro, "5555-5551", true),
                    lagg_till(Sort::Plusgiro, "28 65 43-4", true),
                ],
            ),
            kontofel(vec![(2, KontoFel::FleraForvalda)]),
        ),
        (
            nytt(Some(17), &[(Uppgift::Namn, "X")]),
            Ogiltigt {
                leverantor_saknas: true,
                ..tomt.clone()
            },
        ),
        // Inget, samma värden och det betalkonto som redan är förvalt.
        (
            nytt(Some(1), &[]),
            Ogiltigt {
                andrar_inget: true,
                ..tomt.clone()
            },
        ),
        (
            med_konton(
                Some(1),
                &[
                    (Uppgift::Namn, "Kontorsgrossisten AB"),
                    (Uppgift::Organisationsnummer, "556677-8899"),
                    (Uppgift::Adress, "Exempelgatan 1\nPort B"),
                ],
                vec![NyKontoandring::GorForvalt(eget)],
            ),
            Ogiltigt {
                andrar_inget: true,
                ..tomt.clone()
            },
        ),
        (
            NyttForslag {
                motivering: " \n ".to_owned(),
                ..nytt(None, &ny)
            },
            Ogiltigt {
                motivering: Some(MotiveringFel::Missing),
                ..tomt.clone()
            },
        ),
        (
            NyttForslag {
                motivering: "å".repeat(2001),
                ..nytt(None, &ny)
            },
            Ogiltigt {
                motivering: Some(MotiveringFel::TooLong),
                ..tomt.clone()
            },
        ),
        // Alla på en gång.
        (
            NyttForslag {
                motivering: String::new(),
                ..med_konton(
                    Some(1),
                    &[(Uppgift::Land, "XX"), (Uppgift::Betalningsvillkor, "400")],
                    vec![
                        lagg_till(Sort::Bankkonto, "1234567", false),
                        NyKontoandring::TaBort(andras_konto),
                    ],
                )
            },
            Ogiltigt {
                motivering: Some(MotiveringFel::Missing),
                uppgifter: FieldErrors {
                    land: Some(LandError),
                    betalningsvillkor: Some(BetalningsvillkorError),
                    ..FieldErrors::default()
                },
                betalkonton: vec![
                    (
                        1,
                        KontoFel::Falt(BetalkontoErrors {
                            clearingnummer: Some(ClearingnummerError::Missing),
                            ..BetalkontoErrors::default()
                        }),
                    ),
                    (2, KontoFel::FinnsInte),
                ],
                ..tomt.clone()
            },
        ),
    ] {
        assert_eq!(ogiltigt(&setup, &forslag).await, vantat, "{forslag:?}");
    }
    assert_eq!(setup.count("leverantorforslag").await, 0);
    assert_eq!(setup.count("leverantorforslag_falt").await, 0);
    // Den längsta motiveringen går att spara, och ett fel nämner inga uppgifter i loggen (H8).
    foresla(
        &setup,
        &NyttForslag {
            motivering: "å".repeat(2000),
            ..nytt(None, &ny)
        },
    )
    .await;
    let error = forslagen(&setup)
        .create(
            ANNA,
            &setup.id,
            &nytt(None, &[(Uppgift::Organisationsnummer, "5566778899")]),
            &avsandare(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "förslaget går inte att spara");
}

/// Krav G16: högst 20 förslag om leverantörer väntar, räknat för sig från kontoplanens.
#[tokio::test]
async fn forslag_limit() {
    let setup = Setup::created().await;
    let kontoplanens = crate::forslag::Forslag::new(
        &setup.db,
        Clock::frozen_at("2026-12-25T12:00:00Z".parse().unwrap()),
    );
    for nummer in 0..20 {
        kontoplanens
            .create(
                ANNA,
                &setup.id,
                &crate::forslag::NyttForslag {
                    motivering: "Konto.".to_owned(),
                    andringar: vec![crate::forslag::NyAndring {
                        typ: crate::forslag::AndringTyp::LaggTill,
                        nummer: 4100 + nummer,
                        namn: Some("Test".to_owned()),
                    }],
                },
                &avsandare(),
            )
            .await
            .unwrap();
    }
    let ny = nytt(None, &[(Uppgift::Namn, "X"), (Uppgift::Land, "SE")]);
    for _ in 0..20 {
        foresla(&setup, &ny).await;
    }
    let f = forslagen(&setup);
    // Också ett ogiltigt förslag får det svaret.
    for forslag in [&ny, &nytt(None, &[])] {
        assert!(matches!(
            f.create(ANNA, &setup.id, forslag, &avsandare()).await,
            Err(super::forslag::Error::TooMany)
        ));
    }
    assert_eq!(setup.count("leverantorforslag").await, 20);
    f.reject(ANNA, &setup.id, 5).await.unwrap();
    assert_eq!(foresla(&setup, &ny).await, 21);
    assert!(matches!(
        f.create(ANNA, &setup.id, &ny, &avsandare()).await,
        Err(super::forslag::Error::TooMany)
    ));
}

/// Krav G16 och V21: 21 samtidiga förslag ger 20 sparade, även utan kontoplan.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forslag_limit_concurrently() {
    let setup = Setup::new().await;
    let mut tasks = JoinSet::new();
    for _ in 0..21 {
        let (f, id) = (forslagen(&setup), setup.id.clone());
        let ny = nytt(None, &[(Uppgift::Namn, "X"), (Uppgift::Land, "SE")]);
        tasks.spawn(async move { f.create(ANNA, &id, &ny, &avsandare()).await });
    }
    let (mut saved, mut too_many) = (0, 0);
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(_) => saved += 1,
            Err(super::forslag::Error::TooMany) => too_many += 1,
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!((saved, too_many), (20, 1));
    assert_eq!(setup.count("leverantorforslag").await, 20);
}

/// Krav G14 och H7: allt i förslaget genomförs i en händelse, som pekar på förslaget.
#[tokio::test]
async fn forslag_approve() {
    let setup = grossisten().await;
    let gammalt = las(&setup, 1).await.betalkonton[0].id;
    let id = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[(Uppgift::Namn, "Kontorsgrossen AB")],
            vec![
                NyKontoandring::TaBort(gammalt),
                lagg_till(Sort::Bankgiro, "5555-5551", true),
            ],
        ),
    )
    .await;
    // Ett annat fält får ändras medan förslaget väntar.
    let nya = Uppgifter {
        betalningsvillkor: "10".to_owned(),
        ..alla_uppgifter()
    };
    leverantorer(&setup)
        .change(ANNA, &setup.id, 1, 1, &nya)
        .await
        .unwrap();

    let forslaget = godkann(&setup, id).await;
    assert_eq!(forslaget.status, Status::Godkant);
    assert_eq!(forslaget.namn.as_deref(), Some("Kontorsgrossen AB"));
    let beslut = forslaget.beslut.as_ref().unwrap();
    assert_eq!(
        (
            beslut.at.to_string(),
            beslut.user_id,
            beslut.user_name.as_str()
        ),
        (AT.to_owned(), ANNA, "Anna Andersson")
    );
    assert!(forslaget.angrabart());
    let leverantor = las(&setup, 1).await;
    assert_eq!(leverantor.namn, "Kontorsgrossen AB");
    assert_eq!(leverantor.betalningsvillkor, Some(10));
    let [kontot] = &leverantor.betalkonton[..] else {
        panic!("ett betalkonto");
    };
    assert_eq!((kontot.nummer.as_str(), kontot.forvalt), ("55555551", true));
    assert_eq!(
        handelser(&setup).await[2..],
        [format!("andrad 1 {AT} 1 Anna Andersson {id}")]
    );
    assert_eq!(
        falt(&setup, 3).await,
        [
            "namn: Kontorsgrossisten AB > Kontorsgrossen AB",
            "betalkonto_tillagt: - > 55555551",
            "betalkonto_forvalt: 9912346 > 55555551",
            "betalkonto_borttaget: 9912346 > -",
        ]
    );
    let vy = leverantorer(&setup)
        .leverantor(ANNA, &setup.id, 1)
        .await
        .unwrap();
    let fran = vy.historik[0].forslag.as_ref().unwrap();
    assert_eq!(
        (fran.id, fran.program.as_deref()),
        (id, Some("Claude Code (maya)"))
    );
    assert_eq!(replay(&setup, 3).await, registret(&setup).await);

    // En registrering med tre betalkonton, där det sista är förvalt.
    let id = foresla(
        &setup,
        &med_konton(
            None,
            &[(Uppgift::Namn, "Snabbfrakt AB"), (Uppgift::Land, "SE")],
            vec![
                lagg_till(Sort::Bankgiro, "991-2346", false),
                lagg_till(Sort::Plusgiro, "28 65 43-4", false),
                lagg_till(Sort::Iban, "DE89 3704 0044 0532 0130 00", true),
            ],
        ),
    )
    .await;
    let forslaget = godkann(&setup, id).await;
    assert_eq!(forslaget.nummer, Some(2));
    assert_eq!(forslaget.namn.as_deref(), Some("Snabbfrakt AB"));
    let ny = las(&setup, 2).await;
    assert_eq!(
        ny.betalkonton
            .iter()
            .map(|konto| (konto.nummer.as_str(), konto.forvalt))
            .collect::<Vec<_>>(),
        [
            ("DE89370400440532013000", true),
            ("9912346", false),
            ("2865434", false)
        ]
    );
    assert_eq!(
        handelser(&setup).await[3..],
        [format!("registrerad 2 {AT} 1 Anna Andersson {id}")]
    );
    assert_eq!(replay(&setup, 4).await, registret(&setup).await);

    // Ett beslutat förslag går inte att besluta igen, och ett okänt finns inte.
    let f = forslagen(&setup);
    for svar in [
        f.approve(ANNA, &setup.id, id).await,
        f.reject(ANNA, &setup.id, id).await,
    ] {
        assert!(matches!(svar, Err(super::forslag::Error::Changed)));
    }
    for svar in [
        f.approve(ANNA, &setup.id, 99).await,
        f.reject(ANNA, &setup.id, 99).await,
        f.undo(ANNA, &setup.id, 99).await,
    ] {
        assert!(matches!(svar, Err(super::forslag::Error::Gone)));
    }
}

/// Krav G14 och V8: har det som förslaget ändrar fått ett annat värde ändras inget.
#[tokio::test]
async fn forslag_approve_blocked() {
    let setup = grossisten().await;
    let (l, id) = (leverantorer(&setup), &setup.id);
    let forsta = las(&setup, 1).await.betalkonton[0].id;
    let (leverantor, _) = changed(
        l.add_betalkonto(ANNA, id, 1, &konto(Sort::Plusgiro, "28 65 43-4"), false)
            .await,
    );
    let andra = leverantor.betalkonton[1].id;

    let villkor = foresla(
        &setup,
        &nytt(Some(1), &[(Uppgift::Betalningsvillkor, "60")]),
    )
    .await;
    let ta_bort = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[(Uppgift::Namn, "Nytt namn AB")],
            vec![NyKontoandring::TaBort(andra)],
        ),
    )
    .await;
    let gor_forvalt = foresla(
        &setup,
        &med_konton(Some(1), &[], vec![NyKontoandring::GorForvalt(andra)]),
    )
    .await;
    let nytt_forvalt = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[],
            vec![lagg_till(Sort::Bankgiro, "5555-5551", true)],
        ),
    )
    .await;
    let lagg_till_konto = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[],
            vec![lagg_till(Sort::Bankgiro, "5555-5551", false)],
        ),
    )
    .await;

    let nya = Uppgifter {
        betalningsvillkor: "20".to_owned(),
        ..alla_uppgifter()
    };
    let handelse = senaste(&setup, 1).await;
    l.change(ANNA, id, 1, handelse, &nya).await.unwrap();
    let hinder = blocked(&setup, villkor).await;
    assert_eq!(hinder, [Hinder::UppgiftAndrad(Uppgift::Betalningsvillkor)]);
    assert_eq!(
        hinder[0].orsak(),
        "betalningsvillkoret har ändrats sedan förslaget skapades"
    );
    let Forslagsandring::Uppgift {
        fore, efter, i_dag, ..
    } = &las_forslag(&setup, villkor).await.andringar[0]
    else {
        panic!("betalningsvillkoret");
    };
    assert_eq!(
        [fore, i_dag, efter].map(|varde| varde.as_ref().unwrap().visat.clone()),
        ["30", "20", "60"]
    );

    // Användaren gör det andra kontot till förvalt: det går inte att ta bort, och förslagen om
    // att byta det förvalda utgår från ett annat.
    l.set_forvalt(ANNA, id, 1, andra).await.unwrap();
    let hinder = blocked(&setup, ta_bort).await;
    assert_eq!(
        hinder[0].orsak(),
        "betalkontot plusgiro 28 65 43-4 är förvalt, och leverantören har fler betalkonton"
    );
    assert_eq!(blocked(&setup, gor_forvalt).await, [Hinder::ForvaltAndrat]);
    assert_eq!(blocked(&setup, nytt_forvalt).await, [Hinder::ForvaltAndrat]);
    assert_eq!(
        Hinder::ForvaltAndrat.orsak(),
        "det förvalda betalkontot har ändrats sedan förslaget skapades"
    );

    // Kontot är borta: varken namnet eller något annat i förslaget ändras.
    l.set_forvalt(ANNA, id, 1, forsta).await.unwrap();
    l.remove_betalkonto(ANNA, id, 1, andra).await.unwrap();
    for forslag in [ta_bort, gor_forvalt] {
        let hinder = blocked(&setup, forslag).await;
        assert_eq!(hinder.len(), 1);
        assert_eq!(
            hinder[0].orsak(),
            "betalkontot plusgiro 28 65 43-4 finns inte längre"
        );
    }
    assert_eq!(las(&setup, 1).await.namn, "Kontorsgrossisten AB");

    // Användaren lägger själv till kontot som ett förslag har.
    l.add_betalkonto(ANNA, id, 1, &konto(Sort::Bankgiro, "5555-5551"), false)
        .await
        .unwrap();
    let hinder = blocked(&setup, lagg_till_konto).await;
    assert_eq!(
        hinder[0].orsak(),
        "leverantören har redan betalkontot bankgiro 5555-5551"
    );
}

/// Krav G14: ett betalkonto blir inte förvalt i stället för ett som förslaget inte kände till.
#[tokio::test]
async fn forslag_approve_first_konto() {
    let setup = Setup::new().await;
    registrera(&setup, &bara("A", "SE"), &inget()).await;
    let forslag = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[],
            vec![lagg_till(Sort::Bankgiro, "5555-5551", false)],
        ),
    )
    .await;
    let (_, handelse) = changed(
        leverantorer(&setup)
            .add_betalkonto(
                ANNA,
                &setup.id,
                1,
                &konto(Sort::Bankgiro, "991-2346"),
                false,
            )
            .await,
    );
    assert_eq!(handelse.id, 2);
    assert_eq!(blocked(&setup, forslag).await, [Hinder::ForvaltAndrat]);
}

/// Krav G14 och V8: det andra förslaget med samma organisationsnummer går inte att godkänna, och
/// landet och numren prövas på nytt mot varandra.
#[tokio::test]
async fn forslag_approve_unique_number() {
    let setup = Setup::new().await;
    let (l, id) = (leverantorer(&setup), &setup.id);
    let mut forslag = Vec::new();
    for namn in ["Första AB", "Andra AB"] {
        forslag.push(
            foresla(
                &setup,
                &nytt(
                    None,
                    &[
                        (Uppgift::Namn, namn),
                        (Uppgift::Land, "SE"),
                        (Uppgift::Organisationsnummer, "556677-8899"),
                    ],
                ),
            )
            .await,
        );
    }
    godkann(&setup, forslag[0]).await;
    let hinder = blocked(&setup, forslag[1]).await;
    assert_eq!(
        hinder,
        [Hinder::HarRedan {
            uppgift: Uppgift::Organisationsnummer,
            nummer: 1,
            namn: "Första AB".to_owned(),
        }]
    );
    assert_eq!(hinder[0].orsak(), "Första AB har redan organisationsnumret");

    // Förslaget har ett svenskt momsregistreringsnummer, men landet byts innan det godkänns.
    registrera(&setup, &bara("Tredje", "SE"), &inget()).await;
    let moms = [(Uppgift::Momsregistreringsnummer, "SE556677889901")];
    let forslag = foresla(&setup, &nytt(Some(2), &moms)).await;
    let handelse = senaste(&setup, 2).await;
    l.change(ANNA, id, 2, handelse, &bara("Tredje", "DE"))
        .await
        .unwrap();
    assert_eq!(
        blocked(&setup, forslag).await,
        [Hinder::UppgiftAndrad(Uppgift::Land)]
    );
    // Förslaget byter landet, men momsregistreringsnumret är ifyllt sedan dess.
    let forslag = foresla(&setup, &nytt(Some(2), &[(Uppgift::Land, "FR")])).await;
    let nya = Uppgifter {
        momsregistreringsnummer: "DE123456789".to_owned(),
        ..bara("Tredje", "DE")
    };
    let handelse = senaste(&setup, 2).await;
    l.change(ANNA, id, 2, handelse, &nya).await.unwrap();
    assert_eq!(
        blocked(&setup, forslag).await,
        [Hinder::UppgiftAndrad(Uppgift::Momsregistreringsnummer)]
    );
}

/// Krav G14 och V21: två samtidiga godkännanden av samma förslag ger en leverantör.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forslag_approve_concurrently() {
    let setup = Setup::new().await;
    let ny = nytt(None, &[(Uppgift::Namn, "X"), (Uppgift::Land, "SE")]);
    let forslag = foresla(&setup, &ny).await;
    let mut tasks = JoinSet::new();
    for _ in 0..8 {
        let (f, id) = (forslagen(&setup), setup.id.clone());
        tasks.spawn(async move { f.approve(ANNA, &id, forslag).await });
    }
    let (mut approved, mut decided) = (0, 0);
    while let Some(result) = tasks.join_next().await {
        match result.unwrap() {
            Ok(_) => approved += 1,
            Err(super::forslag::Error::Changed) => decided += 1,
            Err(error) => panic!("{error}"),
        }
    }
    assert_eq!((approved, decided), (1, 7));
    assert_eq!(setup.count("leverantor").await, 1);
}

/// Krav G15: avvisa ändrar inget i registret, och ångra sätter tillbaka värdena före.
#[tokio::test]
async fn forslag_undo() {
    let setup = grossisten().await;
    let (l, f, id) = (leverantorer(&setup), forslagen(&setup), &setup.id);
    for (sort, nummer) in [
        (Sort::Plusgiro, "28 65 43-4"),
        (Sort::Iban, "DE89 3704 0044 0532 0130 00"),
    ] {
        let input = BetalkontoInput {
            bic: if sort == Sort::Iban { "DEUTDEFF" } else { "" }.to_owned(),
            ..konto(sort, nummer)
        };
        l.add_betalkonto(ANNA, id, 1, &input, false).await.unwrap();
    }
    let fore = las(&setup, 1).await;
    let [bankgiro, plusgiro, iban] = [0, 1, 2].map(|plats| fore.betalkonton[plats].id);

    // Avvisa.
    let forslag = foresla(&setup, &nytt(Some(1), &[(Uppgift::Namn, "X")])).await;
    let antal = setup.count("leverantorhandelse").await;
    let avvisat = f.reject(ANNA, id, forslag).await.unwrap();
    assert_eq!(avvisat.status, Status::Avvisat);
    assert_eq!(avvisat.beslut.unwrap().user_name, "Anna Andersson");
    assert_eq!(las(&setup, 1).await, fore);
    assert_eq!(setup.count("leverantorhandelse").await, antal);
    for svar in [
        f.approve(ANNA, id, forslag).await,
        f.undo(ANNA, id, forslag).await,
    ] {
        assert!(matches!(svar, Err(super::forslag::Error::Changed)));
    }

    // Ångra en ändring av uppgifterna och alla betalkonton. Kontona får sina id och sin ordning.
    let forslag = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[(Uppgift::Namn, "X"), (Uppgift::Epost, "")],
            vec![
                NyKontoandring::TaBort(bankgiro),
                NyKontoandring::TaBort(iban),
                lagg_till(Sort::Bankgiro, "5555-5551", true),
            ],
        ),
    )
    .await;
    godkann(&setup, forslag).await;
    assert_eq!(las(&setup, 1).await.betalkonton.len(), 2);
    let angrat = f.undo(ANNA, id, forslag).await.unwrap();
    assert_eq!(angrat.status, Status::Angrat);
    assert_eq!(angrat.angrat.unwrap().user_name, "Anna Andersson");
    assert!(angrat.beslut.is_some());
    assert_eq!(las(&setup, 1).await, fore);
    let rader = handelser(&setup).await;
    assert_eq!(
        rader[rader.len() - 2..],
        [
            format!("andrad 1 {AT} 1 Anna Andersson {forslag}"),
            format!("andrad 1 {AT} 1 Anna Andersson {forslag}"),
        ]
    );
    let sista = senaste(&setup, 1).await;
    assert_eq!(replay(&setup, sista).await, registret(&setup).await);
    assert!(matches!(
        f.undo(ANNA, id, forslag).await,
        Err(super::forslag::Error::Changed)
    ));

    // Alla betalkonton bort på en gång, det förvalda sist, och tillbaka.
    let forslag = foresla(
        &setup,
        &med_konton(
            Some(1),
            &[],
            [bankgiro, plusgiro, iban]
                .map(NyKontoandring::TaBort)
                .to_vec(),
        ),
    )
    .await;
    godkann(&setup, forslag).await;
    assert!(las(&setup, 1).await.betalkonton.is_empty());
    f.undo(ANNA, id, forslag).await.unwrap();
    assert_eq!(las(&setup, 1).await, fore);

    // Ångra en registrering tar bort leverantören, och numret används inte igen.
    let ny = med_konton(
        None,
        &[(Uppgift::Namn, "Snabbfrakt AB"), (Uppgift::Land, "SE")],
        vec![lagg_till(Sort::Bankgiro, "991-2346", false)],
    );
    let forslag = foresla(&setup, &ny).await;
    assert_eq!(godkann(&setup, forslag).await.nummer, Some(2));
    let angrat = f.undo(ANNA, id, forslag).await.unwrap();
    assert_eq!((angrat.status, angrat.nummer), (Status::Angrat, Some(2)));
    assert!(matches!(l.leverantor(ANNA, id, 2).await, Err(Error::Gone)));
    let rader = handelser(&setup).await;
    assert_eq!(
        rader.last().unwrap(),
        &format!("borttagen 2 {AT} 1 Anna Andersson {forslag}")
    );
    let forslag = foresla(&setup, &ny).await;
    assert_eq!(godkann(&setup, forslag).await.nummer, Some(3));
}

/// Krav G15: när ett godkänt förslag inte går att ångra, och varför.
#[tokio::test]
async fn forslag_undo_blocked() {
    let setup = grossisten().await;
    let (l, f, id) = (leverantorer(&setup), forslagen(&setup), &setup.id);
    let byt = async |namn: &str| {
        let forslag = foresla(&setup, &nytt(Some(1), &[(Uppgift::Namn, namn)])).await;
        godkann(&setup, forslag).await;
        forslag
    };

    // En ändring i webben, även en som sätter tillbaka värdet.
    let forslag = byt("A").await;
    for namn in ["B", "A"] {
        let handelse = senaste(&setup, 1).await;
        let nya = Uppgifter {
            namn: namn.to_owned(),
            ..alla_uppgifter()
        };
        l.change(ANNA, id, 1, handelse, &nya).await.unwrap();
    }
    let hinder = not_undoable(&setup, forslag).await;
    assert_eq!(hinder, AngraHinder::Andrad);
    assert_eq!(
        hinder.orsak(),
        "leverantören har ändrats efter godkännandet"
    );

    // Inaktiverad och aktiverad igen.
    let forslag = byt("C").await;
    for aktiv in [false, true] {
        l.set_aktiv(ANNA, id, 1, aktiv).await.unwrap();
    }
    assert_eq!(not_undoable(&setup, forslag).await, AngraHinder::Andrad);

    // Ett annat förslag som väntar, och sedan är godkänt.
    let forslag = byt("D").await;
    let annat = foresla(&setup, &nytt(Some(1), &[(Uppgift::Ort, "Lund")])).await;
    let hinder = not_undoable(&setup, forslag).await;
    assert_eq!(hinder, AngraHinder::AnnatForslag);
    assert_eq!(hinder.orsak(), "ett annat förslag om leverantören väntar");
    godkann(&setup, annat).await;
    assert_eq!(not_undoable(&setup, forslag).await, AngraHinder::Andrad);
    assert!(las_forslag(&setup, annat).await.angrabart());

    // En annan leverantör har fått organisationsnumret.
    let forslag = foresla(
        &setup,
        &nytt(
            Some(1),
            &[
                (Uppgift::Organisationsnummer, ""),
                (Uppgift::Betalningsvillkor, "5"),
            ],
        ),
    )
    .await;
    godkann(&setup, forslag).await;
    assert!(las_forslag(&setup, forslag).await.angrabart());
    registrera(&setup, &med_nummer("Tagaren", "SE", "5566778899"), &inget()).await;
    let hinder = not_undoable(&setup, forslag).await;
    assert_eq!(hinder.orsak(), "Tagaren har fått organisationsnumret");

    // En registrering som har ändrats, och en vars leverantör är borttagen.
    let forslag = foresla(
        &setup,
        &nytt(None, &[(Uppgift::Namn, "Ny"), (Uppgift::Land, "SE")]),
    )
    .await;
    let nummer = godkann(&setup, forslag).await.nummer.unwrap();
    l.set_aktiv(ANNA, id, nummer, false).await.unwrap();
    assert_eq!(not_undoable(&setup, forslag).await, AngraHinder::Andrad);
    l.remove(ANNA, id, nummer).await.unwrap();
    assert_eq!(not_undoable(&setup, forslag).await, AngraHinder::Borttagen);

    // De tio senast beslutade.
    for _ in 0..8 {
        let forslag = foresla(&setup, &nytt(Some(1), &[(Uppgift::Namn, "Y")])).await;
        f.reject(ANNA, id, forslag).await.unwrap();
    }
    let vy = f.read(ANNA, id).await.unwrap();
    assert!(vy.vantar.is_empty() && vy.leverantorer.is_empty());
    let beslutade: Vec<_> = vy.beslutade.iter().map(|forslag| forslag.id).collect();
    assert_eq!(beslutade, (5..=14).rev().collect::<Vec<_>>());
}

/// Krav G17, V17 och D34: innehållet i förslagen raderas med leverantören, och finns varken i
/// tabellerna eller i filens bytes.
#[tokio::test]
async fn forslag_content_is_deleted() {
    let setup = grossisten().await;
    let (l, f, id) = (leverantorer(&setup), forslagen(&setup), &setup.id);
    let hemligt = |nummer: Option<i64>, land: &[(Uppgift, &str)]| {
        let mut uppgifter = vec![
            (Uppgift::Namn, "Hemlighuset Unikum"),
            (Uppgift::Organisationsnummer, PERSONNUMMER),
            (Uppgift::Adress, "Gömstället 7"),
            (Uppgift::Epost, "unik@hemlig.example"),
        ];
        uppgifter.extend(land);
        NyttForslag {
            motivering: format!("Lönnliga skäl {}", "z".repeat(1500)),
            ..med_konton(
                nummer,
                &uppgifter,
                vec![lagg_till(Sort::Iban, "DE89 3704 0044 0532 0130 00", true)],
            )
        }
    };
    let varden = [
        "Hemlighuset",
        "8112189876",
        "Gömstället 7",
        "unik@hemlig.example",
        "DE89370400440532013000",
        "Lönnliga skäl",
    ];
    let finns = async |vantat: bool| {
        let text = dump(&setup).await;
        let bytes = std::fs::read(setup.path()).unwrap();
        for varde in varden {
            assert_eq!(text.contains(varde), vantat, "{varde} i tabellerna");
            assert_eq!(contains(&bytes, varde), vantat, "{varde} i filens bytes");
        }
    };
    let ny = [(Uppgift::Land, "SE")];

    // En avvisad registrering.
    let avvisat = foresla(&setup, &hemligt(None, &ny)).await;
    finns(true).await;
    let svar = f.reject(ANNA, id, avvisat).await.unwrap();
    assert!(svar.raderat() && svar.andringar.is_empty());
    finns(false).await;

    // En ångrad registrering.
    let angrat = foresla(&setup, &hemligt(None, &ny)).await;
    godkann(&setup, angrat).await;
    finns(true).await;
    f.undo(ANNA, id, angrat).await.unwrap();
    finns(false).await;

    // En borttagen leverantör med tre beslutade förslag: ett godkänt, ett ångrat och ett avvisat.
    let nummer = registrera(&setup, &bara("Tillfällig", "SE"), &inget()).await;
    let mut beslutade = Vec::new();
    for _ in 0..3 {
        let forslag = foresla(&setup, &hemligt(Some(nummer), &[])).await;
        match beslutade.len() {
            0 => drop(f.reject(ANNA, id, forslag).await.unwrap()),
            1 => {
                godkann(&setup, forslag).await;
                f.undo(ANNA, id, forslag).await.unwrap();
            }
            _ => drop(godkann(&setup, forslag).await),
        }
        beslutade.push(forslag);
    }
    // Innehållet i en avvisad ändring finns kvar så länge leverantören finns.
    let avvisad = las_forslag(&setup, beslutade[0]).await;
    assert!(!avvisad.raderat() && avvisad.andringar.len() == 5);

    // En leverantör med ett förslag som väntar går inte att ta bort.
    let vantar = foresla(&setup, &nytt(Some(nummer), &[(Uppgift::Ort, "Lund")])).await;
    let fore = dump(&setup).await;
    assert!(matches!(
        l.remove(ANNA, id, nummer).await,
        Err(Error::ForslagVantar)
    ));
    assert_eq!(dump(&setup).await, fore);
    f.reject(ANNA, id, vantar).await.unwrap();
    // Ett förslag om en annan leverantör hindrar inte, och dess innehåll står kvar.
    let annans = foresla(&setup, &nytt(Some(1), &[(Uppgift::Ort, "Kiruna")])).await;
    l.remove(ANNA, id, nummer).await.unwrap();
    finns(false).await;

    assert_eq!(
        setup
            .rows("SELECT DISTINCT CAST(forslag_id AS TEXT) FROM leverantorforslag_falt")
            .await,
        [annans.to_string()]
    );
    assert_eq!(
        setup
            .rows(
                "SELECT typ || ' ' || status || ' ' || coalesce(nummer, '-') || ' '
                        || coalesce(motivering, '-') || ' ' || user_name || ' ' || client_name
                        || ' ' || coalesce(beslut_user_name, '-') || ' '
                        || coalesce(angrat_user_name, '-')
                 FROM leverantorforslag ORDER BY id"
            )
            .await,
        [
            ("registrera avvisat - -", "Anna Andersson -"),
            ("registrera angrat 2 -", "Anna Andersson Anna Andersson"),
            ("andra avvisat 3 -", "Anna Andersson -"),
            ("andra angrat 3 -", "Anna Andersson Anna Andersson"),
            ("andra godkant 3 -", "Anna Andersson -"),
            ("andra avvisat 3 -", "Anna Andersson -"),
            ("andra vantar 1 Står på fakturan.", "- -"),
        ]
        .map(|(forst, sist)| format!("{forst} Anna Andersson Claude Code (maya) {sist}"))
    );
    assert!(las_forslag(&setup, beslutade[2]).await.raderat());
}

/// Krav M35: ett personnummer som redan finns sparas med samma svar som ett nytt, och hindret
/// visas bara för användaren i webben.
#[tokio::test]
async fn forslag_personnummer() {
    let setup = Setup::new().await;
    let anna = Uppgifter {
        momsregistreringsnummer: "SE811218987601".to_owned(),
        ..med_nummer("Anna Snickare", "SE", PERSONNUMMER)
    };
    registrera(
        &setup,
        &anna,
        &BetalkontoInput {
            clearingnummer: "3300".to_owned(),
            ..konto(Sort::Bankkonto, "8112189876")
        },
    )
    .await;
    leverantorer(&setup)
        .add_betalkonto(
            ANNA,
            &setup.id,
            1,
            &konto(Sort::Iban, PERSONKONTO_IBAN),
            false,
        )
        .await
        .unwrap();
    let har_redan = |uppgift| Hinder::HarRedan {
        uppgift,
        nummer: 1,
        namn: "Anna Snickare".to_owned(),
    };

    // En ny leverantör med hennes nummer, och en med ett som inte finns.
    let ny = |nummer| {
        nytt(
            None,
            &[
                (Uppgift::Namn, "Snickaren"),
                (Uppgift::Land, "SE"),
                (Uppgift::Organisationsnummer, nummer),
            ],
        )
    };
    let finns = foresla(&setup, &ny(PERSONNUMMER)).await;
    let finns_inte = foresla(&setup, &ny("640823-3234")).await;
    assert_eq!(
        blocked(&setup, finns).await,
        [har_redan(Uppgift::Organisationsnummer)]
    );
    assert!(las_forslag(&setup, finns_inte).await.godkannbart());

    // Det nummer hon redan har.
    for (uppgift, varde) in [
        (Uppgift::Organisationsnummer, "19811218-9876"),
        (Uppgift::Momsregistreringsnummer, "SE 811218-9876 01"),
    ] {
        let forslag = foresla(&setup, &nytt(Some(1), &[(uppgift, varde)])).await;
        assert_eq!(blocked(&setup, forslag).await, [har_redan(uppgift)]);
    }
    // Tillsammans med en annan ändring hör det inte till förslaget, som går att godkänna.
    let forslag = foresla(
        &setup,
        &nytt(
            Some(1),
            &[
                (Uppgift::Organisationsnummer, PERSONNUMMER),
                (Uppgift::Ort, "Lund"),
            ],
        ),
    )
    .await;
    let last = las_forslag(&setup, forslag).await;
    assert!(last.godkannbart() && last.andringar.len() == 1);

    // En utländsk leverantör med samma siffror byter land, så att numret blir personnumret.
    registrera(&setup, &med_nummer("B", "DE", "8112189876"), &inget()).await;
    let forslag = foresla(&setup, &nytt(Some(2), &[(Uppgift::Land, "SE")])).await;
    assert_eq!(
        blocked(&setup, forslag).await,
        [har_redan(Uppgift::Organisationsnummer)]
    );

    // Betalkontona med personnumret, som hon redan har.
    for (andring, visat) in [
        (personkonto(), "bankkonto 3300 8112189876"),
        (
            lagg_till(Sort::Iban, PERSONKONTO_IBAN, true),
            "IBAN SE25 3000 0000 0081 1218 9876",
        ),
    ] {
        let forslag = foresla(&setup, &med_konton(Some(1), &[], vec![andring])).await;
        let hinder = blocked(&setup, forslag).await;
        assert_eq!(
            hinder[0].orsak(),
            format!("leverantören har redan betalkontot {visat}")
        );
    }
    // Två gånger i samma förslag är ett fel som inte säger något om registret.
    let ogiltigt = ogiltigt(
        &setup,
        &med_konton(Some(1), &[], vec![personkonto(), personkonto()]),
    )
    .await;
    assert_eq!(ogiltigt.betalkonton.len(), 1);
    assert_eq!(ogiltigt.betalkonton[0].0, 2);

    // Ett fel om ett annat fält säger inget om personnumret.
    let fel = async |nummer| {
        let mut forslag = ny(nummer);
        forslag
            .uppgifter
            .insert(Uppgift::Betalningsvillkor, "400".to_owned());
        super::tests::ogiltigt(&setup, &forslag).await
    };
    let med = fel(PERSONNUMMER).await;
    assert_eq!(med, fel("640823-3234").await);
    assert!(med.uppgifter.organisationsnummer.is_none());
}

/// Krav M29 och M35: vilka betalkonton som är personnummer.
#[test]
fn forslag_personnummer_konton() {
    for (sort, clearingnummer, nummer, vantat) in [
        (Sort::Bankkonto, "3300", "8112189876", true),
        (Sort::Bankkonto, "3782", "8112189876", true),
        (Sort::Bankkonto, "3301", "8112189876", false),
        (Sort::Bankkonto, "3300", "8152189876", false),
        (Sort::Bankkonto, "3300", "112189876", false),
        (Sort::Iban, "", "SE2530000000008112189876", true),
        (Sort::Iban, "", "SE2550000000008112189876", false),
        (Sort::Iban, "", "DE2530000000008112189876", false),
        (Sort::Bankgiro, "", "9912346", false),
    ] {
        let konto = super::Betalkonto {
            id: 1,
            sort,
            nummer: nummer.to_owned(),
            clearingnummer: (!clearingnummer.is_empty()).then(|| clearingnummer.to_owned()),
            bic: None,
            forvalt: true,
        };
        assert_eq!(konto.is_personnummer(), vantat, "{sort:?} {nummer}");
    }
}

/// Krav V21: förslagen nås bara genom användarens koppling, och filen är oförändrad.
#[tokio::test]
async fn forslag_access() {
    let setup = grossisten().await;
    let f = forslagen(&setup);
    let andring = nytt(Some(1), &[(Uppgift::Namn, "X")]);
    let vantar = foresla(&setup, &andring).await;
    let godkant = foresla(&setup, &nytt(Some(1), &[(Uppgift::Ort, "Lund")])).await;
    godkann(&setup, godkant).await;
    let okant = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    let fore = std::fs::read(setup.path()).unwrap();
    for (user, id) in [(BERTIL, &setup.id), (BERTIL, &okant), (ANNA, &okant)] {
        for error in [
            f.create(user, id, &andring, &avsandare()).await.err(),
            f.create(user, id, &nytt(None, &[]), &avsandare())
                .await
                .err(),
            f.read(user, id).await.err(),
            f.approve(user, id, vantar).await.err(),
            f.reject(user, id, vantar).await.err(),
            f.undo(user, id, godkant).await.err(),
            f.approve(user, id, 99).await.err(),
        ] {
            assert!(
                matches!(error, Some(super::forslag::Error::NotFound)),
                "{error:?}"
            );
        }
    }
    assert_eq!(std::fs::read(setup.path()).unwrap(), fore);
    f.reject(ANNA, &setup.id, vantar).await.unwrap();
    let wal = std::path::PathBuf::from(format!("{}-wal", setup.path().display()));
    assert!(!wal.exists());
}
