//! Förslagen (krav Q4). Triggers och CHECK prövas med SQL direkt mot företagets fil, utan resten
//! av `maya-core`.

use crate::kontoplan::tests::File;

const BESLUT: &str =
    "beslut_at = '2026-12-23T13:00:00Z', beslut_user_id = 1, beslut_user_name = 'Anna'";
const ANGRAT: &str =
    "angrat_at = '2026-12-23T14:00:00Z', angrat_user_id = 1, angrat_user_name = 'Anna'";

/// Ett företag med en kontoplan och förslaget 1, som väntar och har två ändringar.
async fn file() -> File {
    let mut file = File::with_kontoplan().await;
    file.ok(
        "INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id, client_id,
                              client_name)
         VALUES (1, 'Två konton som saknas.', 'vantar', '2026-12-23T12:00:00Z', 1, 'Anna', 7,
                 'cHYwIVcBPm_MGL00w8hgr', 'Claude Code (maya)');
         INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer, namn)
         VALUES (1, 1, 'lagg_till', 6995, 'Molntjänster'), (1, 2, 'inaktivera', 1930, NULL);",
    )
    .await;
    file
}

/// Felet från en trigger som stoppar ett statusbyte eller ett ändrat beslut.
fn assert_status_trigger(statement: &str, error: &str) {
    assert!(
        error.contains(
            "forslag.status goes from vantar to godkant or avvisat, and from godkant to angrat"
        ) || error.contains("forslag decision is set once"),
        "{statement}: {error}"
    );
}

async fn status(file: &mut File) -> String {
    file.scalar("SELECT status FROM forslag WHERE id = 1").await
}

/// Förslag och ändringar raderas aldrig, och ändringarna ändras aldrig (krav G5).
#[tokio::test]
async fn sql_permanent_rows() {
    let mut file = file().await;
    for statement in ["DELETE FROM forslag", "DELETE FROM forslag WHERE id = 1"] {
        let error = file.err(statement).await;
        assert!(error.contains("forslag rows are never deleted"), "{error}");
    }
    for statement in [
        "DELETE FROM forslag_andring",
        "DELETE FROM forslag_andring WHERE ordning = 2",
    ] {
        let error = file.err(statement).await;
        assert!(
            error.contains("forslag_andring rows are never deleted"),
            "{error}"
        );
    }
    for statement in [
        "UPDATE forslag_andring SET namn = 'Moln' WHERE ordning = 1",
        "UPDATE forslag_andring SET nummer = 1940 WHERE ordning = 2",
        "UPDATE forslag_andring SET typ = 'ta_bort' WHERE ordning = 2",
        "UPDATE forslag_andring SET ordning = ordning",
    ] {
        let error = file.err(statement).await;
        assert!(
            error.contains("forslag_andring rows never change"),
            "{error}"
        );
    }
    // Ändringarna är som de skrevs.
    assert_eq!(
        file.scalar(
            "SELECT group_concat(ordning || ' ' || typ || ' ' || nummer || ' ' || coalesce(namn, '-'), '; ')
             FROM forslag_andring"
        )
        .await,
        "1 lagg_till 6995 Molntjänster; 2 inaktivera 1930 -"
    );
}

/// Bara statusen och beslutet ändras: motivering, användare, tillgång, klient och programmets
/// namn gör det aldrig (krav G5).
#[tokio::test]
async fn sql_permanent_fields() {
    let mut file = file().await;
    for statement in [
        "UPDATE forslag SET motivering = 'Annan'",
        "UPDATE forslag SET at = '2026-12-24T12:00:00Z'",
        "UPDATE forslag SET user_id = 2",
        "UPDATE forslag SET user_name = 'Bertil'",
        "UPDATE forslag SET grant_id = 8",
        "UPDATE forslag SET client_id = 'xFapycSxBj_N98b39disy'",
        "UPDATE forslag SET client_name = 'Annat program'",
        "UPDATE forslag SET id = 2",
    ] {
        let error = file.err(statement).await;
        assert!(
            error.contains("forslag never changes except"),
            "{statement}: {error}"
        );
        // Inte heller tillsammans med ett tillåtet statusbyte.
        let error = file
            .err(&format!("{statement}, status = 'godkant', {BESLUT}"))
            .await;
        assert!(
            error.contains("forslag never changes except"),
            "{statement}: {error}"
        );
    }
    assert_eq!(status(&mut file).await, "vantar");
}

/// Statusen går från väntar till godkänt eller avvisat och från godkänt till ångrat, och aldrig
/// på något annat sätt (krav G5).
#[tokio::test]
async fn sql_permanent_status() {
    // Från väntar.
    let mut file = file().await;
    for statement in [
        "UPDATE forslag SET status = 'vantar'".to_owned(),
        format!("UPDATE forslag SET status = 'angrat', {BESLUT}, {ANGRAT}"),
        format!("UPDATE forslag SET status = 'angrat', {ANGRAT}"),
        "UPDATE forslag SET status = 'okand'".to_owned(),
    ] {
        let error = file.err(&statement).await;
        assert!(
            error.contains("forslag.status") || error.contains("CHECK constraint failed"),
            "{statement}: {error}"
        );
    }
    assert_eq!(status(&mut file).await, "vantar");

    // Till avvisat, och sedan ingenstans.
    file.ok(&format!("UPDATE forslag SET status = 'avvisat', {BESLUT}"))
        .await;
    for statement in [
        "UPDATE forslag SET status = 'vantar', beslut_at = NULL, beslut_user_id = NULL, beslut_user_name = NULL".to_owned(),
        "UPDATE forslag SET status = 'godkant'".to_owned(),
        format!("UPDATE forslag SET status = 'angrat', {ANGRAT}"),
        "UPDATE forslag SET status = 'avvisat'".to_owned(),
    ] {
        let error = file.err(&statement).await;
        assert_status_trigger(&statement, &error);
    }
    assert_eq!(status(&mut file).await, "avvisat");

    // Till godkänt och sedan ångrat, och därefter ingenstans.
    let mut file = self::file().await;
    file.ok(&format!("UPDATE forslag SET status = 'godkant', {BESLUT}"))
        .await;
    for statement in [
        "UPDATE forslag SET status = 'vantar', beslut_at = NULL, beslut_user_id = NULL, beslut_user_name = NULL",
        "UPDATE forslag SET status = 'avvisat'",
        "UPDATE forslag SET status = 'godkant'",
    ] {
        let error = file.err(statement).await;
        assert_status_trigger(statement, &error);
    }
    file.ok(&format!("UPDATE forslag SET status = 'angrat', {ANGRAT}"))
        .await;
    for statement in [
        "UPDATE forslag SET status = 'vantar', beslut_at = NULL, beslut_user_id = NULL, beslut_user_name = NULL, angrat_at = NULL, angrat_user_id = NULL, angrat_user_name = NULL",
        "UPDATE forslag SET status = 'godkant', angrat_at = NULL, angrat_user_id = NULL, angrat_user_name = NULL",
        "UPDATE forslag SET status = 'avvisat'",
        "UPDATE forslag SET status = 'angrat'",
    ] {
        let error = file.err(statement).await;
        assert_status_trigger(statement, &error);
    }
    assert_eq!(
        file.scalar(
            "SELECT status || ' ' || beslut_at || ' ' || beslut_user_name || ' ' || angrat_at
             FROM forslag"
        )
        .await,
        "angrat 2026-12-23T13:00:00Z Anna 2026-12-23T14:00:00Z"
    );
}

/// Beslutets och ångrandets kolumner sätts en gång, tillsammans med statusbytet, och ändras
/// sedan aldrig (krav G5).
#[tokio::test]
async fn sql_permanent_decision() {
    let mut file = file().await;
    // Ett statusbyte utan beslutets kolumner, och med bara några av dem.
    for statement in [
        "UPDATE forslag SET status = 'godkant'",
        "UPDATE forslag SET status = 'avvisat'",
        "UPDATE forslag SET status = 'godkant', beslut_at = '2026-12-23T13:00:00Z'",
        "UPDATE forslag SET status = 'godkant', beslut_at = '2026-12-23T13:00:00Z', beslut_user_id = 1",
        "UPDATE forslag SET status = 'godkant', beslut_user_id = 1, beslut_user_name = 'Anna'",
        "UPDATE forslag SET status = 'godkant', beslut_at = 'i dag', beslut_user_id = 1, beslut_user_name = 'Anna'",
        "UPDATE forslag SET status = 'godkant', beslut_at = '2026-12-23T13:00:00Z', beslut_user_id = 1, beslut_user_name = ''",
    ] {
        assert!(
            file.err(statement)
                .await
                .contains("CHECK constraint failed"),
            "{statement}"
        );
    }
    // Beslutets kolumner utan statusbyte.
    let error = file.err(&format!("UPDATE forslag SET {BESLUT}")).await;
    assert!(error.contains("forslag.status"), "{error}");
    // Ångrandets kolumner på ett förslag som väntar eller godkänns.
    let error = file
        .err(&format!(
            "UPDATE forslag SET status = 'godkant', {BESLUT}, {ANGRAT}"
        ))
        .await;
    assert!(error.contains("CHECK constraint failed"), "{error}");

    file.ok(&format!("UPDATE forslag SET status = 'godkant', {BESLUT}"))
        .await;
    // Beslutet ändras inte, varken ensamt eller med ångrandet.
    for statement in [
        "UPDATE forslag SET beslut_at = '2026-12-24T13:00:00Z'".to_owned(),
        "UPDATE forslag SET beslut_user_name = 'Bertil'".to_owned(),
        format!("UPDATE forslag SET status = 'angrat', {ANGRAT}, beslut_user_id = 2"),
        format!(
            "UPDATE forslag SET status = 'angrat', {ANGRAT}, beslut_at = '2026-12-24T13:00:00Z'"
        ),
        format!(
            "UPDATE forslag SET status = 'angrat', {ANGRAT}, beslut_at = NULL, beslut_user_id = NULL, beslut_user_name = NULL"
        ),
    ] {
        let error = file.err(&statement).await;
        assert_status_trigger(&statement, &error);
    }
    // Ångrandet kräver alla tre kolumnerna.
    for statement in [
        "UPDATE forslag SET status = 'angrat'",
        "UPDATE forslag SET status = 'angrat', angrat_at = '2026-12-23T14:00:00Z'",
        "UPDATE forslag SET status = 'angrat', angrat_at = '2026-12-23T14:00:00Z', angrat_user_id = 1",
    ] {
        assert!(
            file.err(statement)
                .await
                .contains("CHECK constraint failed"),
            "{statement}"
        );
    }
    file.ok(&format!("UPDATE forslag SET status = 'angrat', {ANGRAT}"))
        .await;
    for statement in [
        "UPDATE forslag SET angrat_at = '2026-12-24T14:00:00Z'",
        "UPDATE forslag SET angrat_user_name = 'Bertil'",
        "UPDATE forslag SET beslut_user_name = 'Bertil'",
    ] {
        let error = file.err(statement).await;
        assert_status_trigger(statement, &error);
    }
}

/// Ett nytt förslag väntar, en ändring hör till ett förslag som finns och som väntar, och ett
/// nummer står en gång per förslag (krav G1, G2, D27).
#[tokio::test]
async fn sql_permanent_new_rows() {
    let mut file = file().await;
    let error = file
        .err(
            "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (2, 1, 'ta_bort', 1930)",
        )
        .await;
    assert!(error.contains("FOREIGN KEY constraint failed"), "{error}");
    for status in ["godkant", "avvisat", "angrat"] {
        let error = file
            .err(&format!(
                "INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id,
                                      client_id, client_name, beslut_at, beslut_user_id,
                                      beslut_user_name)
                 VALUES (2, 'M', '{status}', '2026-12-23T12:00:00Z', 1, 'Anna', 7,
                         'cHYwIVcBPm_MGL00w8hgr', NULL, '2026-12-23T13:00:00Z', 1, 'Anna')"
            ))
            .await;
        assert!(error.contains("a new forslag is waiting"), "{error}");
    }
    // Samma nummer två gånger, och samma ordning två gånger.
    for statement in [
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'ta_bort', 1930)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 2, 'ta_bort', 1940)",
    ] {
        let error = file.err(statement).await;
        assert!(error.contains("UNIQUE constraint failed"), "{error}");
    }
    // Namn bara för lägg till och byt namn, typen ur G2, ordningen 1–100.
    for statement in [
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'lagg_till', 1940)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'byt_namn', 1940)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer, namn) VALUES (1, 3, 'ta_bort', 1940, 'Bank')",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'andra', 1940)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 0, 'ta_bort', 1940)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 101, 'ta_bort', 1940)",
        "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'ta_bort', 999)",
    ] {
        assert!(
            file.err(statement)
                .await
                .contains("CHECK constraint failed"),
            "{statement}"
        );
    }
    // Motiveringen har 1–2 000 tecken.
    for motivering in [String::new(), "ö".repeat(2001)] {
        let error = file
            .with_name(
                "INSERT INTO forslag (motivering, status, at, user_id, user_name, grant_id,
                                      client_id, client_name)
                 VALUES (?, 'vantar', '2026-12-23T12:00:00Z', 1, 'Anna', 7,
                         'cHYwIVcBPm_MGL00w8hgr', NULL)",
                &motivering,
            )
            .await
            .unwrap();
        assert!(error.contains("CHECK constraint failed"), "{error}");
    }
    let motivering = "å".repeat(1000) + "\n" + &"ä".repeat(999);
    assert_eq!(
        file.with_name(
            "INSERT INTO forslag (id, motivering, status, at, user_id, user_name, grant_id,
                                  client_id, client_name)
             VALUES (3, ?, 'vantar', '2026-12-23T12:00:00Z', 1, 'Anna', 7,
                     'cHYwIVcBPm_MGL00w8hgr', NULL)",
            &motivering,
        )
        .await,
        None
    );
    // En ändring läggs inte till i ett förslag som är beslutat.
    file.ok(&format!(
        "UPDATE forslag SET status = 'avvisat', {BESLUT} WHERE id = 1"
    ))
    .await;
    let error = file
        .err(
            "INSERT INTO forslag_andring (forslag_id, ordning, typ, nummer) VALUES (1, 3, 'ta_bort', 1940)",
        )
        .await;
    assert!(
        error.contains("forslag_andring is added while the forslag is waiting"),
        "{error}"
    );
}
