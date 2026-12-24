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

// Genom `maya-core` (krav Q4).

use std::collections::BTreeSet;

use super::{
    AndringFel, AndringTyp, Avsandare, Blockerad, Error, Forslag, ForslagFel, Forslaget, Hinder,
    NyAndring, NyttForslag, Ogiltigt, Status,
};
use crate::{
    auth::Clock,
    kontoplan::{
        NamnError, NyttKonto,
        tests::{ANNA, BERTIL, Setup},
        urval,
    },
    organisation::OrganisationId,
};

const AT: &str = "2026-12-23T12:00:00Z";

impl Setup {
    /// Med klockan på 2026-12-23 kl. 13.00 svensk tid, som `kontoplan()`.
    fn forslag(&self) -> Forslag {
        Forslag::new(&self.db, Clock::frozen_at(AT.parse().unwrap()))
    }

    /// Kontona som text, "nummer namn aktiv grupp ursprung", i ordning.
    async fn konto_rows(&self) -> Vec<String> {
        self.rows(
            "SELECT nummer || ' ' || namn || ' ' || aktiv || ' ' || kontogrupp || ' '
                    || fran_urvalet
             FROM konto ORDER BY nummer",
        )
        .await
    }

    async fn konto_row(&self, nummer: u16) -> Option<String> {
        self.konto_rows()
            .await
            .into_iter()
            .find(|row| row.starts_with(&format!("{nummer} ")))
    }

    /// Sparar ett förslag från Claude Code och svarar med id:t.
    async fn propose(&self, andringar: Vec<NyAndring>) -> i64 {
        self.forslag()
            .create(
                ANNA,
                &self.id,
                &forslag("Konton som saknas.", andringar),
                &avsandare(),
            )
            .await
            .unwrap()
            .id
    }

    /// Ändrar namn och läge i webben, som användaren.
    async fn web_change(&self, nummer: u16, namn: &str, aktiv: bool) {
        self.kontoplan()
            .change(ANNA, &self.id, nummer, namn, aktiv)
            .await
            .unwrap();
    }

    async fn web_add(&self, nummer: &str, namn: &str) {
        self.kontoplan()
            .add(
                ANNA,
                &self.id,
                &NyttKonto {
                    nummer: nummer.to_owned(),
                    namn: namn.to_owned(),
                },
            )
            .await
            .unwrap();
    }

    async fn web_remove(&self, nummer: u16) {
        self.kontoplan()
            .remove(ANNA, &self.id, nummer)
            .await
            .unwrap();
    }

    /// Förslaget med id:t, bland dem som väntar och dem som är beslutade.
    async fn read_forslag(&self, id: i64) -> Forslaget {
        let vy = self.forslag().read(ANNA, &self.id).await.unwrap();
        vy.vantar
            .into_iter()
            .chain(vy.beslutade)
            .find(|forslag| forslag.id == id)
            .unwrap()
    }
}

fn avsandare() -> Avsandare {
    Avsandare {
        grant_id: 7,
        client_id: "cHYwIVcBPm_MGL00w8hgr".to_owned(),
        client_name: Some("Claude Code (maya)".to_owned()),
    }
}

fn forslag(motivering: &str, andringar: Vec<NyAndring>) -> NyttForslag {
    NyttForslag {
        motivering: motivering.to_owned(),
        andringar,
    }
}

fn andring(typ: AndringTyp, nummer: i64, namn: Option<&str>) -> NyAndring {
    NyAndring {
        typ,
        nummer,
        namn: namn.map(str::to_owned),
    }
}

fn lagg_till(nummer: i64, namn: &str) -> NyAndring {
    andring(AndringTyp::LaggTill, nummer, Some(namn))
}

fn byt_namn(nummer: i64, namn: &str) -> NyAndring {
    andring(AndringTyp::BytNamn, nummer, Some(namn))
}

fn inaktivera(nummer: i64) -> NyAndring {
    andring(AndringTyp::Inaktivera, nummer, None)
}

fn aktivera(nummer: i64) -> NyAndring {
    andring(AndringTyp::Aktivera, nummer, None)
}

fn ta_bort(nummer: i64) -> NyAndring {
    andring(AndringTyp::TaBort, nummer, None)
}

fn invalid(result: Result<Forslaget, Error>) -> Ogiltigt {
    match result {
        Err(Error::Invalid(ogiltigt)) => ogiltigt,
        other => panic!("väntade ett ogiltigt förslag: {other:?}"),
    }
}

/// Nummer som inte finns i urvalet, från 1000.
fn nya_nummer(antal: usize) -> Vec<i64> {
    let urval: BTreeSet<u16> = urval::urval().konton.iter().map(|k| k.nummer).collect();
    (1000..=8999u16)
        .filter(|nummer| !urval.contains(nummer))
        .take(antal)
        .map(i64::from)
        .collect()
}

/// Ett giltigt förslag sparas med motivering, ändringar, tid, användare, tillgång, klient och
/// programmets namn, och kontoplanen ändras inte (krav G1, G2 och M25).
#[tokio::test]
async fn create() {
    let setup = Setup::created().await;
    setup
        .web_change(6992, "Övriga externa kostnader, ej avdragsgilla", false)
        .await;
    let konton = setup.konto_rows().await;
    let last = setup.last_event().await;

    let sparat = setup
        .forslag()
        .create(
            ANNA,
            &setup.id,
            &forslag(
                "  Två konton som saknas.\nOch ett som byter namn.  ",
                vec![
                    lagg_till(6995, " Molntjänster "),
                    byt_namn(1930, "Bankkonto"),
                    inaktivera(1940),
                    aktivera(6992),
                    // Ett namn för en typ utan namn används inte.
                    andring(AndringTyp::TaBort, 6991, Some("Ignoreras")),
                ],
            ),
            &avsandare(),
        )
        .await
        .unwrap();
    assert_eq!(sparat.id, 1);
    assert_eq!(sparat.status, Status::Vantar);
    assert_eq!(
        sparat.motivering,
        "Två konton som saknas.\nOch ett som byter namn."
    );
    assert_eq!(sparat.program.as_deref(), Some("Claude Code (maya)"));
    assert_eq!(sparat.user_name, "Anna Andersson");
    assert_eq!(sparat.andringar.len(), 5);
    assert!(sparat.godkannbart());

    assert_eq!(
        setup
            .rows(
                "SELECT id || ' | ' || motivering || ' | ' || status || ' | ' || at || ' | '
                        || user_id || ' | ' || user_name || ' | ' || grant_id || ' | '
                        || client_id || ' | ' || client_name || ' | '
                        || coalesce(beslut_at, '-') || ' ' || coalesce(angrat_at, '-')
                 FROM forslag"
            )
            .await,
        [format!(
            "1 | Två konton som saknas.\nOch ett som byter namn. | vantar | {AT} | 1 | \
             Anna Andersson | 7 | cHYwIVcBPm_MGL00w8hgr | Claude Code (maya) | - -"
        )]
    );
    assert_eq!(
        setup
            .rows(
                "SELECT forslag_id || ' ' || ordning || ' ' || typ || ' ' || nummer || ' '
                        || coalesce(namn, '-')
                 FROM forslag_andring ORDER BY ordning"
            )
            .await,
        [
            "1 1 lagg_till 6995 Molntjänster",
            "1 2 byt_namn 1930 Bankkonto",
            "1 3 inaktivera 1940 -",
            "1 4 aktivera 6992 -",
            "1 5 ta_bort 6991 -",
        ]
    );
    // Kontoplanen är oförändrad, och händelsen för förslaget har inget kontonummer.
    assert_eq!(setup.konto_rows().await, konton);
    assert_eq!(
        setup.events_after(last).await,
        [format!(
            "forslag_skapat - - - - - - 1 {AT} 1 Anna Andersson"
        )]
    );

    // Ett program utan namn sparas med NULL.
    let id = setup
        .forslag()
        .create(
            ANNA,
            &setup.id,
            &forslag("Ett konto.", vec![lagg_till(6996, "Prov")]),
            &Avsandare {
                client_name: None,
                ..avsandare()
            },
        )
        .await
        .unwrap()
        .id;
    assert_eq!(
        setup
            .rows(&format!(
                "SELECT coalesce(client_name, 'NULL') FROM forslag WHERE id = {id}"
            ))
            .await,
        ["NULL"]
    );

    // 2 000 tecken med å, ä och ö och 100 ändringar godtas.
    let motivering = "å".repeat(1000) + &"äö".repeat(500);
    let andringar = nya_nummer(102)
        .into_iter()
        .filter(|nummer| ![6995, 6996].contains(nummer))
        .take(100)
        .map(|nummer| lagg_till(nummer, "Prov"))
        .collect();
    let sparat = setup
        .forslag()
        .create(
            ANNA,
            &setup.id,
            &forslag(&motivering, andringar),
            &avsandare(),
        )
        .await
        .unwrap();
    assert_eq!(sparat.andringar.len(), 100);
    assert_eq!(sparat.motivering.chars().count(), 2000);
}

/// Ett förslag med en ändring som inte går sparas inte, och felen säger vilken ändring och
/// varför (krav G3 och M23).
#[tokio::test]
async fn create_invalid() {
    let setup = Setup::created().await;
    setup
        .web_change(6992, "Övriga externa kostnader, ej avdragsgilla", false)
        .await;
    setup
        .web_change(6982, "Föreningsavgifter, ej avdragsgilla", false)
        .await;
    let konton = setup.konto_rows().await;
    let events = setup.count("kontohandelse").await;
    let f = setup.forslag();
    let create = |forslag: NyttForslag| {
        let f = f.clone();
        let id = setup.id.clone();
        async move { f.create(ANNA, &id, &forslag, &avsandare()).await }
    };

    let ogiltigt = invalid(
        create(forslag(
            "Flera fel.",
            vec![
                lagg_till(1930, "Bank"),
                ta_bort(999),
                andring(AndringTyp::BytNamn, 6994, None),
                inaktivera(1940),
                ta_bort(1940),
                lagg_till(6992, "Annat"),
                aktivera(6970),
                inaktivera(6982),
                byt_namn(6993, "Prov"),
                byt_namn(6990, &"ö".repeat(201)),
                byt_namn(6991, "Rad\nbrytning"),
                byt_namn(6570, "Bankkostnader"),
                lagg_till(9000, "Prov"),
                byt_namn(6540, "  "),
                aktivera(-1),
                ta_bort(6590),
            ],
        ))
        .await,
    );
    assert_eq!(ogiltigt.forslag, []);
    assert_eq!(
        ogiltigt.andringar,
        [
            (
                1,
                AndringFel::Hinder(Hinder::FinnsRedan {
                    namn: "Företagskonto".to_owned(),
                    aktiv: true
                })
            ),
            (2, AndringFel::Nummer),
            (3, AndringFel::Namn(NamnError::Missing)),
            (4, AndringFel::FleraAndringar),
            (5, AndringFel::FleraAndringar),
            (
                6,
                AndringFel::Hinder(Hinder::FinnsRedan {
                    namn: "Övriga externa kostnader, ej avdragsgilla".to_owned(),
                    aktiv: false
                })
            ),
            (7, AndringFel::Hinder(Hinder::RedanAktivt)),
            (8, AndringFel::Hinder(Hinder::RedanInaktivt)),
            (9, AndringFel::Hinder(Hinder::FinnsInte)),
            (10, AndringFel::Namn(NamnError::TooLong)),
            (11, AndringFel::Namn(NamnError::Styrtecken)),
            (
                12,
                AndringFel::Hinder(Hinder::HeterRedan {
                    namn: "Bankkostnader".to_owned()
                })
            ),
            (13, AndringFel::Nummer),
            (14, AndringFel::Namn(NamnError::Missing)),
            (15, AndringFel::Nummer),
        ]
    );
    // Felen för hela förslaget.
    for (motivering, fel) in [
        ("", ForslagFel::MotiveringSaknas),
        (" \n ", ForslagFel::MotiveringSaknas),
    ] {
        let ogiltigt = invalid(create(forslag(motivering, vec![lagg_till(6995, "Prov")])).await);
        assert_eq!(ogiltigt.forslag, [fel]);
        assert_eq!(ogiltigt.andringar, []);
    }
    let ogiltigt = invalid(create(forslag(&"ö".repeat(2001), vec![lagg_till(6995, "Prov")])).await);
    assert_eq!(ogiltigt.forslag, [ForslagFel::MotiveringForLang]);
    let ogiltigt = invalid(create(forslag("Inga.", vec![])).await);
    assert_eq!(ogiltigt.forslag, [ForslagFel::IngaAndringar]);
    let manga = nya_nummer(101)
        .into_iter()
        .map(|nummer| lagg_till(nummer, "Prov"))
        .collect();
    let ogiltigt = invalid(create(forslag("", manga)).await);
    assert_eq!(
        ogiltigt.forslag,
        [ForslagFel::MotiveringSaknas, ForslagFel::ForMangaAndringar]
    );
    assert_eq!(ogiltigt.andringar, []);

    // Inget sparades.
    assert_eq!(setup.count("forslag").await, 0);
    assert_eq!(setup.count("forslag_andring").await, 0);
    assert_eq!(setup.count("kontohandelse").await, events);
    assert_eq!(setup.konto_rows().await, konton);

    // Utan kontoplan.
    let tom = Setup::new().await;
    assert!(matches!(
        tom.forslag()
            .create(
                ANNA,
                &tom.id,
                &forslag("Ett.", vec![lagg_till(6995, "Prov")]),
                &avsandare()
            )
            .await,
        Err(Error::NoKontoplan)
    ));
    assert_eq!(tom.count("forslag").await, 0);
}

/// Högst 20 förslag väntar (krav G4).
#[tokio::test]
async fn limit() {
    let setup = Setup::created().await;
    let nummer = nya_nummer(21);
    for &nummer in &nummer[..20] {
        setup.propose(vec![lagg_till(nummer, "Prov")]).await;
    }
    let f = setup.forslag();
    let ny = forslag("Ett till.", vec![lagg_till(nummer[20], "Prov")]);
    assert!(matches!(
        f.create(ANNA, &setup.id, &ny, &avsandare()).await,
        Err(Error::TooMany)
    ));
    assert_eq!(setup.count("forslag").await, 20);
    f.reject(ANNA, &setup.id, 1).await.unwrap();
    assert_eq!(
        f.create(ANNA, &setup.id, &ny, &avsandare())
            .await
            .unwrap()
            .id,
        21
    );
    assert!(matches!(
        f.create(ANNA, &setup.id, &ny, &avsandare()).await,
        Err(Error::TooMany)
    ));
}

/// Godkänn genomför alla ändringar i ordning eller ingen (krav G6).
#[tokio::test]
async fn approve() {
    let setup = Setup::created().await;
    let id = setup
        .propose(vec![
            lagg_till(6995, "Molntjänster"),
            byt_namn(1930, "Bankkonto"),
            inaktivera(1940),
        ])
        .await;
    let last = setup.last_event().await;
    let godkant = setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
    assert_eq!(godkant.status, Status::Godkant);
    let beslut = godkant.beslut.as_ref().unwrap();
    assert_eq!(
        (
            beslut.at.to_string(),
            beslut.user_id,
            beslut.user_name.as_str()
        ),
        (AT.to_owned(), ANNA, "Anna Andersson")
    );
    assert_eq!(godkant.andringar.len(), 3);
    assert!(godkant.angrabart);
    assert_eq!(
        setup.konto_row(6995).await.unwrap(),
        "6995 Molntjänster 1 69 0"
    );
    assert_eq!(
        setup.konto_row(1930).await.unwrap(),
        "1930 Bankkonto 1 19 1"
    );
    assert_eq!(
        setup.konto_row(1940).await.unwrap(),
        "1940 Övriga bankkonton 0 19 1"
    );
    assert_eq!(
        setup.events_after(last).await,
        [
            format!("tillagt 6995 - Molntjänster 69 0 1 1 {AT} 1 Anna Andersson"),
            format!("namn_andrat 1930 Företagskonto Bankkonto - - - 1 {AT} 1 Anna Andersson"),
            format!("inaktiverat 1940 - - - - - 1 {AT} 1 Anna Andersson"),
            format!("forslag_godkant - - - - - - 1 {AT} 1 Anna Andersson"),
        ]
    );
    assert_eq!(
        setup
            .rows("SELECT status || ' ' || beslut_at || ' ' || beslut_user_id || ' ' || beslut_user_name FROM forslag")
            .await,
        [format!("godkant {AT} 1 Anna Andersson")]
    );
    // Ett godkänt förslag godkänns inte igen.
    assert!(matches!(
        setup.forslag().approve(ANNA, &setup.id, id).await,
        Err(Error::Changed)
    ));

    // Samma två ändringar och inaktivera 1940 sist, där 1940 har inaktiverats i webben sedan
    // förslaget skapades.
    let setup = Setup::created().await;
    let id = setup
        .propose(vec![
            lagg_till(6995, "Molntjänster"),
            byt_namn(1930, "Bankkonto"),
            inaktivera(1940),
        ])
        .await;
    setup.web_change(1940, "Övriga bankkonton", false).await;
    let konton = setup.konto_rows().await;
    let events = setup.count("kontohandelse").await;
    match setup.forslag().approve(ANNA, &setup.id, id).await {
        Err(Error::Blocked(blockerade)) => {
            assert_eq!(
                blockerade,
                [Blockerad {
                    ordning: 3,
                    nummer: 1940,
                    hinder: Hinder::RedanInaktivt
                }]
            );
            assert_eq!(
                blockerade[0].hinder.orsak(1940),
                "konto 1940 är redan inaktivt"
            );
        }
        other => panic!("väntade Blocked: {other:?}"),
    }
    assert_eq!(setup.konto_row(6995).await, None);
    assert_eq!(
        setup.konto_row(1930).await.unwrap(),
        "1930 Företagskonto 1 19 1"
    );
    assert_eq!(setup.konto_rows().await, konton);
    assert_eq!(setup.count("kontohandelse").await, events);
    assert_eq!(setup.rows("SELECT status FROM forslag").await, ["vantar"]);
    // Förslaget går fortfarande att avvisa.

    // Godkänn på ett avvisat förslag, och ett förslag som inte finns.
    setup.forslag().reject(ANNA, &setup.id, id).await.unwrap();
    assert!(matches!(
        setup.forslag().approve(ANNA, &setup.id, id).await,
        Err(Error::Changed)
    ));
    assert!(matches!(
        setup.forslag().approve(ANNA, &setup.id, 99).await,
        Err(Error::Gone)
    ));
    assert_eq!(setup.count("kontohandelse").await, events + 1);
}

/// Avvisa ändrar inget i kontoplanen (krav G7).
#[tokio::test]
async fn reject() {
    let setup = Setup::created().await;
    let id = setup.propose(vec![lagg_till(6995, "Molntjänster")]).await;
    let konton = setup.konto_rows().await;
    let last = setup.last_event().await;
    let avvisat = setup.forslag().reject(ANNA, &setup.id, id).await.unwrap();
    assert_eq!(avvisat.status, Status::Avvisat);
    assert_eq!(avvisat.beslut.as_ref().unwrap().user_name, "Anna Andersson");
    assert!(!avvisat.angrabart);
    assert_eq!(setup.konto_rows().await, konton);
    assert_eq!(
        setup.events_after(last).await,
        [format!(
            "forslag_avvisat - - - - - - 1 {AT} 1 Anna Andersson"
        )]
    );
    assert_eq!(
        setup
            .rows("SELECT status || ' ' || beslut_at || ' ' || beslut_user_name FROM forslag")
            .await,
        [format!("avvisat {AT} Anna Andersson")]
    );
    for result in [
        setup.forslag().reject(ANNA, &setup.id, id).await,
        setup.forslag().undo(ANNA, &setup.id, id).await,
        setup.forslag().reject(ANNA, &setup.id, 99).await,
    ] {
        assert!(
            matches!(result, Err(Error::Changed | Error::Gone)),
            "{result:?}"
        );
    }
    // Ett godkänt förslag avvisas inte.
    let id = setup.propose(vec![lagg_till(6995, "Molntjänster")]).await;
    setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
    assert!(matches!(
        setup.forslag().reject(ANNA, &setup.id, id).await,
        Err(Error::Changed)
    ));
}

/// Ångra ger kontoplanen som före förslaget, och går inte när ett av kontona har ändrats efter
/// godkännandet (krav G8).
#[tokio::test]
async fn undo() {
    let setup = Setup::created().await;
    // 6992 är inaktivt och aktiveras, 6991 är inaktivt och tas bort.
    setup
        .web_change(6992, "Övriga externa kostnader, ej avdragsgilla", false)
        .await;
    setup
        .web_change(6991, "Övriga externa kostnader, avdragsgilla", false)
        .await;
    let fore = setup.konto_rows().await;
    let id = setup
        .propose(vec![
            lagg_till(6995, "Molntjänster"),
            byt_namn(1930, "Bankkonto"),
            inaktivera(1940),
            aktivera(6992),
            ta_bort(6991),
        ])
        .await;
    // Ångra på ett förslag som väntar.
    assert!(matches!(
        setup.forslag().undo(ANNA, &setup.id, id).await,
        Err(Error::Changed)
    ));
    setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
    assert_ne!(setup.konto_rows().await, fore);
    let last = setup.last_event().await;

    let angrat = setup.forslag().undo(ANNA, &setup.id, id).await.unwrap();
    assert_eq!(angrat.status, Status::Angrat);
    assert!(!angrat.angrabart);
    assert_eq!(setup.konto_rows().await, fore);
    // Kontot från urvalet är tillbaka med sitt ursprung, så att namnet i BAS 2026 läses som förut.
    let konto = setup
        .kontoplan()
        .konto(ANNA, &setup.id, 6991)
        .await
        .unwrap()
        .konto;
    assert!(konto.fran_urvalet && !konto.aktiv && konto.bas_namn.is_none());
    assert_eq!(
        setup.events_after(last).await,
        [
            format!(
                "tillagt 6991 - Övriga externa kostnader, avdragsgilla 69 1 0 1 {AT} 1 Anna Andersson"
            ),
            format!("inaktiverat 6992 - - - - - 1 {AT} 1 Anna Andersson"),
            format!("aktiverat 1940 - - - - - 1 {AT} 1 Anna Andersson"),
            format!("namn_andrat 1930 Bankkonto Företagskonto - - - 1 {AT} 1 Anna Andersson"),
            format!("borttaget 6995 Molntjänster - 69 0 1 1 {AT} 1 Anna Andersson"),
            format!("forslag_angrat - - - - - - 1 {AT} 1 Anna Andersson"),
        ]
    );
    // Godkännandet står kvar.
    assert_eq!(
        setup
            .rows(
                "SELECT status || ' ' || beslut_at || ' ' || beslut_user_name || ' ' || angrat_at
                        || ' ' || angrat_user_id || ' ' || angrat_user_name
                 FROM forslag"
            )
            .await,
        [format!("angrat {AT} Anna Andersson {AT} 1 Anna Andersson")]
    );
    assert!(matches!(
        setup.forslag().undo(ANNA, &setup.id, id).await,
        Err(Error::Changed)
    ));

    // Ett namnbyte efter godkännandet, ett tillagt konto som har tagits bort, ett borttaget
    // konto som har lagts till igen, och en ändring genom ett annat godkänt förslag.
    let setup = Setup::created().await;
    let namn = setup.propose(vec![byt_namn(1930, "Bankkonto")]).await;
    let tillagt = setup.propose(vec![lagg_till(6995, "Molntjänster")]).await;
    let borttaget = setup.propose(vec![ta_bort(6991)]).await;
    let inaktiverat = setup.propose(vec![inaktivera(1940)]).await;
    for id in [namn, tillagt, borttaget, inaktiverat] {
        setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
        assert!(setup.read_forslag(id).await.angrabart);
    }
    let aktiverat = setup.propose(vec![aktivera(1940)]).await;
    setup
        .forslag()
        .approve(ANNA, &setup.id, aktiverat)
        .await
        .unwrap();
    setup.web_change(1930, "Företagets bankkonto", true).await;
    setup.web_remove(6995).await;
    setup.web_add("6991", "Avdragsgilla kostnader").await;
    let konton = setup.konto_rows().await;
    let events = setup.count("kontohandelse").await;
    for id in [namn, tillagt, borttaget, inaktiverat] {
        assert!(!setup.read_forslag(id).await.angrabart);
        assert!(matches!(
            setup.forslag().undo(ANNA, &setup.id, id).await,
            Err(Error::NotUndoable)
        ));
    }
    assert_eq!(setup.konto_rows().await, konton);
    assert_eq!(setup.count("kontohandelse").await, events);
    assert_eq!(
        setup.rows("SELECT group_concat(status) FROM forslag").await,
        ["godkant,godkant,godkant,godkant,godkant"]
    );
    // Det senare förslaget går att ångra.
    assert!(setup.read_forslag(aktiverat).await.angrabart);
    setup
        .forslag()
        .undo(ANNA, &setup.id, aktiverat)
        .await
        .unwrap();
    assert_eq!(
        setup.konto_row(1940).await.unwrap(),
        "1940 Övriga bankkonton 0 19 1"
    );
}

/// Skapat, godkänt, avvisat och ångrat har förslagets id och inget kontonummer, och ändringarna
/// från godkänn och ångra har förslagets id. Ändringar i webben har inget (krav H4 och G1).
#[tokio::test]
async fn events() {
    let setup = Setup::created().await;
    let last = setup.last_event().await;
    let forsta = setup.propose(vec![lagg_till(6995, "Molntjänster")]).await;
    let andra = setup.propose(vec![ta_bort(6991)]).await;
    setup
        .forslag()
        .approve(ANNA, &setup.id, forsta)
        .await
        .unwrap();
    setup
        .forslag()
        .reject(ANNA, &setup.id, andra)
        .await
        .unwrap();
    setup.forslag().undo(ANNA, &setup.id, forsta).await.unwrap();
    setup.web_change(1930, "Bankkonto", true).await;
    assert_eq!(
        setup.events_after(last).await,
        [
            format!("forslag_skapat - - - - - - 1 {AT} 1 Anna Andersson"),
            format!("forslag_skapat - - - - - - 2 {AT} 1 Anna Andersson"),
            format!("tillagt 6995 - Molntjänster 69 0 1 1 {AT} 1 Anna Andersson"),
            format!("forslag_godkant - - - - - - 1 {AT} 1 Anna Andersson"),
            format!("forslag_avvisat - - - - - - 2 {AT} 1 Anna Andersson"),
            format!("borttaget 6995 Molntjänster - 69 0 1 1 {AT} 1 Anna Andersson"),
            format!("forslag_angrat - - - - - - 1 {AT} 1 Anna Andersson"),
            format!("namn_andrat 1930 Företagskonto Bankkonto - - - - {AT} 1 Anna Andersson"),
        ]
    );
    // Kontots historik säger vilket förslag och program ändringen kom från.
    let historik = setup
        .kontoplan()
        .konto(ANNA, &setup.id, 1930)
        .await
        .unwrap()
        .historik;
    assert_eq!(historik[0].forslag, None);
    setup.web_add("6995", "Molntjänster").await;
    let id = setup.propose(vec![byt_namn(6995, "Moln")]).await;
    setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
    let historik = setup
        .kontoplan()
        .konto(ANNA, &setup.id, 6995)
        .await
        .unwrap()
        .historik;
    let fran = historik[0].forslag.as_ref().unwrap();
    assert_eq!(
        (fran.id, fran.program.as_deref()),
        (id, Some("Claude Code (maya)"))
    );
    assert_eq!(historik[1].forslag, None);
}

/// Det som kontoplanens sida och kontots sida behöver om förslagen (krav W77, W74, W76 och
/// W78).
#[tokio::test]
async fn views() {
    let setup = Setup::created().await;
    setup
        .web_change(5410, "Förbrukningsinventarier", false)
        .await;
    let forsta = setup
        .propose(vec![
            lagg_till(6995, "Molntjänster"),
            byt_namn(1930, "Bank"),
            inaktivera(1940),
            ta_bort(6991),
        ])
        .await;
    let finns = setup.propose(vec![lagg_till(6960, "Programvaror")]).await;
    let borta = setup.propose(vec![ta_bort(6992)]).await;
    let inaktivt = setup.propose(vec![inaktivera(6990)]).await;
    let aktivt = setup
        .propose(vec![byt_namn(6570, "Bankavgifter"), aktivera(5410)])
        .await;
    setup.web_add("6960", "Programvaror").await;
    setup.web_remove(6992).await;
    setup
        .web_change(6990, "Övriga externa kostnader", false)
        .await;
    setup
        .web_change(5410, "Förbrukningsinventarier", true)
        .await;

    let vy = setup.forslag().read(ANNA, &setup.id).await.unwrap();
    assert_eq!(
        vy.vantar.iter().map(|f| f.id).collect::<Vec<_>>(),
        [forsta, finns, borta, inaktivt, aktivt]
    );
    assert_eq!(vy.beslutade, []);
    assert_eq!(
        vy.konton,
        BTreeSet::from([1930, 1940, 5410, 6570, 6960, 6990, 6991, 6992, 6995])
    );

    let f = &vy.vantar[0];
    assert!(f.godkannbart());
    assert_eq!(f.program.as_deref(), Some("Claude Code (maya)"));
    assert_eq!(f.user_id, ANNA);
    assert_eq!(f.motivering, "Konton som saknas.");
    let lagg = &f.andringar[0];
    assert_eq!(
        (lagg.ordning, lagg.typ, lagg.nummer, lagg.namn.as_deref()),
        (1, AndringTyp::LaggTill, 6995, Some("Molntjänster"))
    );
    let grupp = lagg.kontogrupp.as_ref().unwrap();
    assert_eq!(
        (grupp.nummer, grupp.namn.as_str()),
        (69, "Övriga externa kostnader")
    );
    assert_eq!(lagg.namn_i_dag, None);
    let byt = &f.andringar[1];
    assert_eq!(byt.namn_i_dag.as_deref(), Some("Företagskonto"));
    assert_eq!(byt.kontogrupp, None);
    assert!(f.andringar.iter().all(|a| a.hinder.is_none()));

    let orsaker = |f: &Forslaget| {
        f.andringar
            .iter()
            .map(|a| a.hinder.as_ref().map(|h| h.orsak(a.nummer)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        orsaker(&vy.vantar[1]),
        [Some("konto 6960 finns redan (Programvaror)".to_owned())]
    );
    assert_eq!(
        orsaker(&vy.vantar[2]),
        [Some("konto 6992 finns inte längre".to_owned())]
    );
    assert_eq!(
        orsaker(&vy.vantar[3]),
        [Some("konto 6990 är redan inaktivt".to_owned())]
    );
    assert_eq!(
        orsaker(&vy.vantar[4]),
        [None, Some("konto 5410 är redan aktivt".to_owned())]
    );
    for f in &vy.vantar[1..] {
        assert!(!f.godkannbart());
        assert_eq!(f.hinder().count(), 1);
    }
    // Ett förslag med ett nummer som har tagits bort har inget namn i dag.
    assert_eq!(vy.vantar[2].andringar[0].namn_i_dag, None);

    // De tio senast beslutade, det senaste beslutet först, med status, tid och namn.
    setup
        .forslag()
        .approve(ANNA, &setup.id, forsta)
        .await
        .unwrap();
    for id in [finns, borta, inaktivt, aktivt] {
        setup.forslag().reject(ANNA, &setup.id, id).await.unwrap();
    }
    let mut avvisade = Vec::new();
    for nummer in nya_nummer(8).into_iter().filter(|n| *n != 6995).take(7) {
        let id = setup.propose(vec![lagg_till(nummer, "Prov")]).await;
        setup.forslag().reject(ANNA, &setup.id, id).await.unwrap();
        avvisade.push(id);
    }
    let vy = setup.forslag().read(ANNA, &setup.id).await.unwrap();
    assert_eq!(vy.vantar, []);
    assert_eq!(vy.konton, BTreeSet::new());
    let mut vantat: Vec<i64> = avvisade.iter().rev().copied().collect();
    vantat.extend([aktivt, inaktivt, borta]);
    assert_eq!(
        vy.beslutade.iter().map(|f| f.id).collect::<Vec<_>>(),
        vantat
    );
    // Det godkända är det elfte och syns inte. Ångras det kommer det först.
    setup.forslag().undo(ANNA, &setup.id, forsta).await.unwrap();
    let vy = setup.forslag().read(ANNA, &setup.id).await.unwrap();
    assert_eq!(vy.beslutade.len(), 10);
    assert_eq!(vy.beslutade[0].id, forsta);
    let angrat = &vy.beslutade[0];
    assert_eq!(angrat.status, Status::Angrat);
    assert_eq!(angrat.beslut.as_ref().unwrap().user_name, "Anna Andersson");
    assert_eq!(angrat.angrat.as_ref().unwrap().user_name, "Anna Andersson");
    assert_eq!(angrat.andringar.len(), 4);
    assert!(angrat.andringar.iter().all(|a| a.hinder.is_none()));
    let avvisat = &vy.beslutade[1];
    assert_eq!(avvisat.status, Status::Avvisat);
    assert!(avvisat.angrat.is_none() && !avvisat.angrabart);

    // Ett godkänt förslag går att ångra tills ett av kontona ändras.
    let id = setup.propose(vec![byt_namn(6540, "IT")]).await;
    setup.forslag().approve(ANNA, &setup.id, id).await.unwrap();
    let vy = setup.forslag().read(ANNA, &setup.id).await.unwrap();
    assert_eq!(
        (vy.beslutade[0].id, vy.beslutade[0].status),
        (id, Status::Godkant)
    );
    assert!(vy.beslutade[0].angrabart);
    setup.web_change(6540, "IT-tjänster", true).await;
    assert!(!setup.read_forslag(id).await.angrabart);

    // Utan kontoplan finns inga förslag.
    let tom = Setup::new().await;
    let vy = tom.forslag().read(ANNA, &tom.id).await.unwrap();
    assert_eq!((vy.vantar.len(), vy.beslutade.len()), (0, 0));
}

/// Användare 2 får samma svar för användare 1:s företag som för ett okänt, i varje publik
/// funktion, och inget ändras (krav J8).
#[tokio::test]
async fn access() {
    let setup = Setup::created().await;
    let id = setup.propose(vec![lagg_till(6995, "Molntjänster")]).await;
    let f = setup.forslag();
    let unknown = OrganisationId::parse("V1StGXR8_Z5jdHi6B-myT").unwrap();
    let before = (
        setup.count("forslag").await,
        setup.count("kontohandelse").await,
        setup.rows("SELECT status FROM forslag").await,
    );
    let ny = forslag("Ett.", vec![lagg_till(6996, "Prov")]);
    for org in [&setup.id, &unknown] {
        assert!(matches!(
            f.create(BERTIL, org, &ny, &avsandare()).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(f.read(BERTIL, org).await, Err(Error::NotFound)));
        assert!(matches!(
            f.approve(BERTIL, org, id).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            f.reject(BERTIL, org, id).await,
            Err(Error::NotFound)
        ));
        assert!(matches!(
            f.undo(BERTIL, org, id).await,
            Err(Error::NotFound)
        ));
    }
    let after = (
        setup.count("forslag").await,
        setup.count("kontohandelse").await,
        setup.rows("SELECT status FROM forslag").await,
    );
    assert_eq!(after, before);

    // Filen stängs efter varje anrop.
    let wal = std::path::PathBuf::from(format!("{}-wal", setup.path().display()));
    f.read(ANNA, &setup.id).await.unwrap();
    assert!(!wal.exists());
    f.approve(ANNA, &setup.id, id).await.unwrap();
    assert!(!wal.exists());
    f.undo(ANNA, &setup.id, id).await.unwrap();
    assert!(!wal.exists());
    let id = f
        .create(ANNA, &setup.id, &ny, &avsandare())
        .await
        .unwrap()
        .id;
    assert!(!wal.exists());
    f.reject(ANNA, &setup.id, id).await.unwrap();
    assert!(!wal.exists());
    assert!(f.reject(ANNA, &setup.id, id).await.is_err());
    assert!(!wal.exists());
}
