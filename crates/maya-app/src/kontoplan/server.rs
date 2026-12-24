//! Serverdelen av kontoplanens server functions, och det som formulären utan JavaScript i
//! maya-server också använder: skapa kontoplanen, lägga till och ändra ett konto.

use http::{HeaderValue, header, request::Parts};
use leptos::prelude::*;
use leptos_axum::ResponseOptions;
use maya_core::{
    Database,
    auth::{Auth, Url, UserId},
    forslag::{self, AndringTyp, Forslag, ForslagVy, Forslaget, Status},
    kontoplan::{
        Andrat, Error, Filter, HandelseTyp, Klass, Konto, Kontoplan, NamnError, NummerError,
        NyttKonto, urval,
    },
    organisation::OrganisationId,
    rakenskapsar::{Rakenskapsar, foretagsform::Form},
};
use tracing::error;

use super::{
    AndringRad, BeslutStatus, BeslutatKort, Beslutssvar, Borttagning, FLIKAR, FlikView,
    ForslagKort, GruppView, Handling, HistorikRad, KontoPage, KontoRad, KontoView, KontoplanPage,
    KontoplanView, NamnFel, NewKontoPage, NewKontoView, NewKontoplanPage, NewKontoplanView,
    NummerFel, NyttKontoFel, Tomt, andringar_gjorda, genom, konton,
};
use crate::{
    auth::{Problem, current_session},
    time,
};

/// Cookien med beskedet efter en ändring, med företagets id, som cookien i W69 i spec 005
/// (krav S30). Den läses och tas bort när kontoplanen hämtas, så att beskedet visas en gång.
pub const NOTICE_COOKIE: &str = "maya_kontoplan";
/// Cookien gäller en minut, tiden det tar att komma fram till kontoplanen.
const NOTICE_MAX_AGE: u32 = 60;

/// Hur "Skapa kontoplan" gick.
#[derive(Debug)]
pub enum CreateOutcome {
    /// Kontoplanen skapades, eller fanns redan (krav U12). Båda leder till kontoplanen.
    Done {
        location: String,
        cookie: String,
    },
    NotFound,
    /// Orsaken står i serverns logg.
    Failed,
}

/// Hur "Lägg till konto" gick.
#[derive(Debug)]
pub enum AddOutcome {
    Done {
        location: String,
        cookie: String,
    },
    Invalid(NyttKontoFel),
    /// Kontoplanen finns inte, och sidan leder till "Skapa kontoplan".
    NoKontoplan {
        location: String,
    },
    NotFound,
    Failed,
}

/// Hur "Spara" på kontots sida gick.
#[derive(Debug)]
pub enum ChangeOutcome {
    /// Till kontoplanen, med beskedet. Också när kontot inte finns längre (krav J9).
    Done {
        location: String,
        cookie: String,
    },
    Invalid(NamnFel),
    NoKontoplan {
        location: String,
    },
    NotFound,
    Failed,
}

fn service(db: &Database, auth: &Auth) -> Kontoplan {
    Kontoplan::new(db, auth.clock().clone())
}

fn service_in_context() -> Kontoplan {
    service(&expect_context::<Database>(), &expect_context::<Auth>())
}

fn forslag_in_context() -> Forslag {
    Forslag::new(
        &expect_context::<Database>(),
        expect_context::<Auth>().clock().clone(),
    )
}

fn path(id: &OrganisationId, rest: &str) -> String {
    format!("/foretag/{id}/kontoplan{rest}")
}

/// Kontoplanen med kontots flik och, för ett inaktivt konto, inaktiva (krav W75 och W76).
fn konto_location(id: &OrganisationId, nummer: u16, aktiv: bool, hash: bool) -> String {
    let klass = nummer / 1000;
    let inaktiva = if aktiv { "" } else { "&inaktiva=1" };
    let hash = if hash {
        format!("#konto-{nummer}")
    } else {
        String::new()
    };
    path(id, &format!("?klass={klass}{inaktiva}{hash}"))
}

/// `Set-Cookie` för beskedet. `skapad` säger att kontoplanen just skapades, så att rubriken får
/// fokus (krav W72). Utan `notice` tas cookien bort.
pub fn notice_cookie(notice: Option<(&OrganisationId, &str, bool)>, secure: bool) -> String {
    let (value, max_age) = match notice {
        Some((id, text, skapad)) => {
            let text: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
            let kind = if skapad { "s" } else { "b" };
            (format!("{id}.{kind}.{text}"), NOTICE_MAX_AGE)
        }
        None => (String::new(), 0),
    };
    let mut cookie =
        format!("{NOTICE_COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

/// Beskedet i cookien, om den gäller företaget.
fn read_notice(id: &OrganisationId) -> Option<(String, bool)> {
    let parts = use_context::<Parts>()?;
    let jar = axum_extra::extract::CookieJar::from_headers(&parts.headers);
    let value = jar.get(NOTICE_COOKIE)?.value().to_owned();
    let mut fields = value.splitn(3, '.');
    let (cookie_id, kind, text) = (fields.next()?, fields.next()?, fields.next()?);
    if cookie_id != id.as_str() {
        return None;
    }
    let text = url::form_urlencoded::parse(format!("t={text}").as_bytes())
        .next()
        .map(|(_, text)| text.into_owned())?;
    Some((text, kind == "s"))
}

fn user() -> Result<UserId, ServerFnError> {
    // Grinden släpper inte igenom anrop till /api/ utan session, så det här händer inte.
    current_session()
        .map(|session| session.user.id)
        .ok_or_else(|| Problem::Failed.into_error())
}

fn secure() -> bool {
    use_context::<Url>().is_some_and(|url| url.scheme() == "https")
}

fn set_cookie(value: &str) {
    if let Some(response) = use_context::<ResponseOptions>() {
        response.append_header(
            header::SET_COOKIE,
            HeaderValue::from_str(value).expect("cookien är giltig"),
        );
    }
}

fn failed(error: impl std::fmt::Display) -> ServerFnError {
    error!("{error}");
    Problem::Failed.into_error()
}

fn logged(user: UserId, id: &OrganisationId, what: &str, error: &Error) {
    error!(user_id = user.0, organisation_id = %id, "{what}: {error}");
}

/// Skapar kontoplanen åt användaren (krav U1, U12 och S30).
pub async fn create(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    secure: bool,
) -> CreateOutcome {
    let Some(id) = OrganisationId::parse(id) else {
        return CreateOutcome::NotFound;
    };
    let text = match service(db, auth).create(user, &id).await {
        Ok(created) => format!(
            "Kontoplanen är skapad med {}.",
            konton(created.antal_konton)
        ),
        Err(Error::AlreadyExists) => {
            "Företaget har redan en kontoplan. Sidan är uppdaterad.".to_owned()
        }
        Err(Error::NotFound) => return CreateOutcome::NotFound,
        Err(other) => {
            logged(user, &id, "kontoplanen gick inte att skapa", &other);
            return CreateOutcome::Failed;
        }
    };
    let skapad = text.starts_with("Kontoplanen är skapad");
    CreateOutcome::Done {
        location: path(&id, ""),
        cookie: notice_cookie(Some((&id, &text, skapad)), secure),
    }
}

/// Lägger till ett eget konto (krav J4 och W75).
pub async fn add(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    nummer: &str,
    namn: &str,
    secure: bool,
) -> AddOutcome {
    let Some(id) = OrganisationId::parse(id) else {
        return AddOutcome::NotFound;
    };
    let service = service(db, auth);
    let input = NyttKonto {
        nummer: nummer.to_owned(),
        namn: namn.to_owned(),
    };
    let konto = match service.add(user, &id, &input).await {
        Ok(konto) => konto,
        Err(Error::Fields(fields)) => {
            let nummer = maya_core::kontoplan::parse_nummer(nummer).unwrap_or_default();
            return AddOutcome::Invalid(NyttKontoFel {
                nummer: fields.nummer.map(|error| nummer_fel(error, nummer)),
                namn: fields.namn.map(namn_fel),
            });
        }
        Err(Error::NoKontoplan) => {
            return AddOutcome::NoKontoplan {
                location: path(&id, "/ny"),
            };
        }
        Err(Error::NotFound) => return AddOutcome::NotFound,
        Err(other) => {
            logged(user, &id, "kontot gick inte att lägga till", &other);
            return AddOutcome::Failed;
        }
    };
    // Gruppens namn ur företagets fil, som kontots sida visar.
    let grupp = match service.konto(user, &id, konto.nummer).await {
        Ok(vy) => format!("{} {}", vy.kontogrupp.nummer, vy.kontogrupp.namn),
        Err(other) => {
            logged(user, &id, "kontot gick inte att läsa", &other);
            konto.kontogrupp.to_string()
        }
    };
    let text = format!(
        "Konto {} {} är tillagt i kontogrupp {grupp}.",
        konto.nummer, konto.namn
    );
    AddOutcome::Done {
        location: konto_location(&id, konto.nummer, konto.aktiv, true),
        cookie: notice_cookie(Some((&id, &text, false)), secure),
    }
}

/// Det som formuläret på kontots sida skickar: namnet och om kontot är aktivt.
#[derive(Clone, Copy, Debug)]
pub struct KontoFalt<'a> {
    pub namn: &'a str,
    pub aktiv: bool,
}

/// Byter namn och läge på kontot (krav J5, J6, J9 och W76).
pub async fn change(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    nummer: &str,
    KontoFalt { namn, aktiv }: KontoFalt<'_>,
    secure: bool,
) -> ChangeOutcome {
    let (Some(id), Ok(nummer)) = (OrganisationId::parse(id), nummer.parse::<u16>()) else {
        return ChangeOutcome::NotFound;
    };
    let (text, location) = match service(db, auth)
        .change(user, &id, nummer, namn, aktiv)
        .await
    {
        Ok(Andrat::Unchanged(konto)) => (
            format!("Inget ändrades på konto {nummer}."),
            konto_location(&id, nummer, konto.aktiv, true),
        ),
        Ok(Andrat::Changed {
            konto,
            namn_fore,
            aktiv_andrat,
        }) => {
            let mut parts = Vec::new();
            if namn_fore.is_some() {
                parts.push(format!("Konto {nummer} heter nu {}.", konto.namn));
            }
            if aktiv_andrat {
                parts.push(if konto.aktiv {
                    format!("Konto {nummer} {} är aktivt igen.", konto.namn)
                } else {
                    format!(
                        "Konto {nummer} {} är inaktiverat. Det visas när du väljer Visa inaktiva.",
                        konto.namn
                    )
                });
            }
            (
                parts.join(" "),
                konto_location(&id, nummer, konto.aktiv, true),
            )
        }
        Err(Error::Gone) => gone(&id, nummer),
        Err(Error::Namn(error)) => return ChangeOutcome::Invalid(namn_fel(error)),
        Err(Error::NoKontoplan) => {
            return ChangeOutcome::NoKontoplan {
                location: path(&id, "/ny"),
            };
        }
        Err(Error::NotFound) => return ChangeOutcome::NotFound,
        Err(other) => {
            logged(user, &id, "kontot gick inte att ändra", &other);
            return ChangeOutcome::Failed;
        }
    };
    ChangeOutcome::Done {
        location,
        cookie: notice_cookie(Some((&id, &text, false)), secure),
    }
}

/// Beskedet och adressen för ett konto som inte finns längre (krav J9).
fn gone(id: &OrganisationId, nummer: u16) -> (String, String) {
    (
        format!("Konto {nummer} finns inte längre."),
        konto_location(id, nummer, true, false),
    )
}

/// "Avbryt" på kontots sida: kontoplanen med kontots flik, utan ändring (krav W76).
pub async fn cancel_location(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    nummer: &str,
    secure: bool,
) -> ChangeOutcome {
    let (Some(id), Ok(nummer)) = (OrganisationId::parse(id), nummer.parse::<u16>()) else {
        return ChangeOutcome::NotFound;
    };
    match service(db, auth).konto(user, &id, nummer).await {
        Ok(vy) => ChangeOutcome::Done {
            location: konto_location(&id, nummer, vy.konto.aktiv, true),
            cookie: notice_cookie(None, secure),
        },
        Err(Error::Gone) => {
            let (text, location) = gone(&id, nummer);
            ChangeOutcome::Done {
                location,
                cookie: notice_cookie(Some((&id, &text, false)), secure),
            }
        }
        Err(Error::NoKontoplan) => ChangeOutcome::NoKontoplan {
            location: path(&id, "/ny"),
        },
        Err(Error::NotFound) => ChangeOutcome::NotFound,
        Err(other) => {
            logged(user, &id, "kontot gick inte att läsa", &other);
            ChangeOutcome::Failed
        }
    }
}

fn nummer_fel(error: NummerError, nummer: u16) -> NummerFel {
    match error {
        NummerError::Missing => NummerFel::Missing,
        NummerError::Format => NummerFel::Format,
        NummerError::Exists { namn } => NummerFel::Exists { nummer, namn },
        NummerError::ExistsInactive { namn } => NummerFel::ExistsInactive { nummer, namn },
    }
}

fn namn_fel(error: NamnError) -> NamnFel {
    match error {
        NamnError::Missing => NamnFel::Missing,
        NamnError::TooLong => NamnFel::TooLong,
        NamnError::Styrtecken => NamnFel::Styrtecken,
    }
}

/// Filtret i queryn (krav S33). `klass=5` och `klass=6` visar fliken 5–6.
fn filter(query: &str) -> Filter {
    let mut filter = Filter::default();
    for (key, value) in url::form_urlencoded::parse(query.trim_start_matches('?').as_bytes()) {
        match key.as_ref() {
            "klass" => {
                filter.klass = match Klass::parse(&value) {
                    Klass::En(5 | 6) => Klass::FemSex,
                    klass => klass,
                }
            }
            "sok" => filter.sok = value.trim().to_owned(),
            "inaktiva" => filter.inaktiva = !value.is_empty() && value != "0",
            _ => {}
        }
    }
    filter
}

fn klass_value(klass: Klass) -> String {
    match klass {
        Klass::Alla => String::new(),
        Klass::En(klass) => klass.to_string(),
        Klass::FemSex => "5-6".to_owned(),
    }
}

/// Kontoplanen med flik, sökning och inaktiva i queryn. Tomma värden står inte med.
fn filter_path(id: &OrganisationId, klass: &str, sok: &str, inaktiva: bool) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    if !klass.is_empty() {
        query.append_pair("klass", klass);
    }
    if !sok.is_empty() {
        query.append_pair("sok", sok);
    }
    if inaktiva {
        query.append_pair("inaktiva", "1");
    }
    let query = query.finish();
    if query.is_empty() {
        path(id, "")
    } else {
        path(id, &format!("?{query}"))
    }
}

pub async fn kontoplan_page(id: String, query: String) -> Result<KontoplanPage, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(KontoplanPage::NotFound);
    };
    let filter = filter(&query);
    let vy = match service_in_context().read(user, &id, &filter).await {
        Ok(vy) => vy,
        Err(Error::NotFound) => return Ok(KontoplanPage::NotFound),
        Err(other) => return Err(failed(other)),
    };
    let Some(kontoplan) = vy.kontoplan else {
        return Ok(KontoplanPage::NoKontoplan { id: id.to_string() });
    };
    let forslag = forslag_in_context().read(user, &id).await.map_err(failed)?;
    // Kontonas namn i dag, för ändringar utan namn i förslaget.
    let namn = if forslag.vantar.is_empty() && forslag.beslutade.is_empty() {
        Default::default()
    } else {
        let alla = Filter {
            inaktiva: true,
            ..Filter::default()
        };
        match service_in_context().read(user, &id, &alla).await {
            Ok(vy) => vy
                .kontoplan
                .map(|kontoplan| {
                    kontoplan
                        .konton
                        .into_iter()
                        .map(|konto| (konto.nummer, konto.namn))
                        .collect()
                })
                .unwrap_or_default(),
            Err(other) => return Err(failed(other)),
        }
    };
    let notice = read_notice(&id);
    if notice.is_some() {
        set_cookie(&notice_cookie(None, secure()));
    }

    let klass = klass_value(filter.klass);
    // Sökningen och "Visa inaktiva" behåller klassen som den står i adressen, så att
    // `klass=6` förblir `klass=6` (krav S33).
    let i_adressen = url::form_urlencoded::parse(query.trim_start_matches('?').as_bytes())
        .filter(|(key, _)| key == "klass")
        .map(|(_, value)| value.into_owned())
        .last()
        .filter(|_| filter.klass != Klass::Alla)
        .unwrap_or_else(|| klass.clone());
    let flikar = FLIKAR
        .iter()
        .map(|(value, label)| FlikView {
            label: (*label).to_owned(),
            count: kontoplan.antal.klass(Klass::parse(value)),
            href: filter_path(&id, value, &filter.sok, filter.inaktiva),
            selected: *value == klass,
        })
        .collect::<Vec<_>>();
    let flik = FLIKAR
        .iter()
        .find(|(value, _)| *value == klass)
        .map_or("Alla", |(_, label)| label);

    let mut grupper: Vec<GruppView> = Vec::new();
    for konto in &kontoplan.konton {
        let rubrik = kontoplan
            .kontogrupper
            .iter()
            .find(|grupp| grupp.nummer == konto.kontogrupp)
            .map_or_else(
                || konto.kontogrupp.to_string(),
                |grupp| format!("{} {}", grupp.nummer, grupp.namn),
            );
        let rad = KontoRad {
            nummer: konto.nummer,
            namn: konto.namn.clone(),
            aktiv: konto.aktiv,
            note: note(konto),
            i_forslag: forslag.konton.contains(&konto.nummer),
        };
        match grupper.last_mut() {
            Some(last) if last.rubrik == rubrik => last.konton.push(rad),
            _ => grupper.push(GruppView {
                rubrik,
                konton: vec![rad],
            }),
        }
    }

    let visas = kontoplan.konton.len();
    let tomt = (visas == 0).then(|| {
        let andra = kontoplan.antal.alla();
        if filter.sok.is_empty() {
            Tomt::Flik {
                text: if filter.klass == Klass::Alla {
                    "Inga konton att visa.".to_owned()
                } else {
                    format!("Inga konton i {flik}.")
                },
            }
        } else if filter.klass != Klass::Alla && andra > 0 {
            Tomt::AndraKlasser {
                text: format!("Inga konton i {flik} matchar \"{}\".", filter.sok),
                andra: format!("{} i andra kontoklasser matchar.", konton(andra)),
                href: filter_path(&id, "", &filter.sok, filter.inaktiva),
            }
        } else {
            Tomt::Ingen {
                href: filter_path(&id, "", "", filter.inaktiva),
            }
        }
    });

    let (besked, skapad_nu) = notice.map_or((None, false), |(text, skapad)| (Some(text), skapad));
    Ok(KontoplanPage::View(Box::new(KontoplanView {
        id: id.to_string(),
        name: vy.organisation.name,
        skapad: format!(
            "BAS 2026, urval för aktiebolag · skapad {} av {}",
            time::to_day(kontoplan.skapad_at),
            kontoplan.skapad_av
        ),
        flikar,
        rensa: (!filter.sok.is_empty()).then(|| filter_path(&id, &i_adressen, "", filter.inaktiva)),
        klass: i_adressen,
        sok: filter.sok,
        inaktiva: filter.inaktiva,
        visas,
        totalt: kontoplan.totalt,
        grupper,
        tomt,
        besked,
        skapad_nu,
        forslag: forslag
            .vantar
            .iter()
            .map(|forslaget| forslag_kort(user, forslaget, &namn))
            .collect(),
        beslutade: forslag
            .beslutade
            .iter()
            .filter_map(|forslaget| beslutat_kort(forslaget, &namn))
            .collect(),
    })))
}

/// Programmets namn i rubriken och beskeden (krav W77).
fn program(forslaget: &Forslaget) -> String {
    forslaget
        .program
        .clone()
        .unwrap_or_else(|| "ett namnlöst program".to_owned())
}

fn typ_text(typ: AndringTyp) -> &'static str {
    match typ {
        AndringTyp::LaggTill => "Lägg till",
        AndringTyp::BytNamn => "Byt namn",
        AndringTyp::Inaktivera => "Inaktivera",
        AndringTyp::Aktivera => "Aktivera",
        AndringTyp::TaBort => "Ta bort",
    }
}

/// "a", "a och b", "a, b och c".
fn lista(delar: &[String]) -> String {
    match delar {
        [] => String::new(),
        [ensam] => ensam.clone(),
        [forsta @ .., sista] => format!("{} och {sista}", forsta.join(", ")),
    }
}

/// Ändringarna i ett förslag. Namnet är det i förslaget, och för en ändring utan namn kontots
/// namn i dag, om kontot finns (krav W77).
fn andring_rader(
    forslaget: &Forslaget,
    namn: &std::collections::BTreeMap<u16, String>,
) -> Vec<AndringRad> {
    forslaget
        .andringar
        .iter()
        .map(|andring| AndringRad {
            typ: typ_text(andring.typ).to_owned(),
            nummer: andring.nummer,
            namn: andring
                .namn
                .clone()
                .or_else(|| namn.get(&andring.nummer).cloned())
                .unwrap_or_default(),
            note: match andring.typ {
                AndringTyp::LaggTill => andring
                    .kontogrupp
                    .as_ref()
                    .map(|grupp| format!("Kontogrupp {} {}", grupp.nummer, grupp.namn)),
                AndringTyp::BytNamn => andring
                    .namn_i_dag
                    .as_ref()
                    .map(|namn| format!("Heter i dag {namn}")),
                _ => None,
            },
            hinder: andring
                .hinder
                .as_ref()
                .map(|hinder| format!("Går inte: {}.", hinder.orsak(andring.nummer))),
        })
        .collect()
}

/// Kortet för ett förslag som väntar (krav W77 och G6).
fn forslag_kort(
    user: UserId,
    forslaget: &Forslaget,
    namn: &std::collections::BTreeMap<u16, String>,
) -> ForslagKort {
    let orsaker: Vec<String> = forslaget
        .hinder()
        .filter_map(|andring| Some(andring.hinder.as_ref()?.orsak(andring.nummer)))
        .collect();
    ForslagKort {
        id: forslaget.id,
        program: program(forslaget),
        tid: time::to_minute(forslaget.at),
        antal: forslaget.andringar.len(),
        genom: genom(forslaget.user_id == user, &forslaget.user_name),
        motivering: forslaget.motivering.clone(),
        andringar: andring_rader(forslaget, namn),
        hinder: (!orsaker.is_empty()).then(|| {
            format!(
                "Förslaget går inte att godkänna: {}. Avvisa det och be programmet föreslå på nytt.",
                lista(&orsaker)
            )
        }),
    }
}

/// Ett förslag under "Beslutade förslag" (krav W78). Ett ångrat förslag visar ångrandet.
fn beslutat_kort(
    forslaget: &Forslaget,
    namn: &std::collections::BTreeMap<u16, String>,
) -> Option<BeslutatKort> {
    let (status, beslut) = match forslaget.status {
        Status::Vantar => return None,
        Status::Godkant => (BeslutStatus::Godkant, forslaget.beslut.as_ref()?),
        Status::Avvisat => (BeslutStatus::Avvisat, forslaget.beslut.as_ref()?),
        Status::Angrat => (BeslutStatus::Angrat, forslaget.angrat.as_ref()?),
    };
    Some(BeslutatKort {
        id: forslaget.id,
        program: program(forslaget),
        tid: time::to_minute(beslut.at),
        av: beslut.user_name.clone(),
        status,
        andringar: andring_rader(forslaget, namn),
        angrabart: forslaget.angrabart,
    })
}

/// Godkänner, avvisar eller ångrar förslaget. Reglerna prövas i `maya-core` med kontoplanen som
/// den är nu, och webbläsaren skickar bara företagets id och förslagets id (krav S32, G6–G9).
pub async fn beslut(
    id: String,
    forslag_id: i64,
    handling: Handling,
) -> Result<Beslutssvar, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Err(Problem::Failed.into_error());
    };
    let service = forslag_in_context();
    let result = match handling {
        Handling::Godkann => service.approve(user, &id, forslag_id).await,
        Handling::Avvisa => service.reject(user, &id, forslag_id).await,
        Handling::Angra => service.undo(user, &id, forslag_id).await,
    };
    match result {
        Ok(forslaget) => {
            let program = program(&forslaget);
            let (text, angra) = match handling {
                Handling::Godkann => (
                    format!(
                        "Förslaget från {program} är godkänt. {}.",
                        andringar_gjorda(forslaget.andringar.len())
                    ),
                    forslaget.angrabart.then_some(forslaget.id),
                ),
                Handling::Avvisa => (
                    format!("Förslaget från {program} är avvisat. Inget har ändrats."),
                    None,
                ),
                Handling::Angra => (
                    format!("Förslaget från {program} är ångrat. Kontona är som före förslaget."),
                    None,
                ),
            };
            Ok(Beslutssvar::Done { text, angra })
        }
        // Förslaget har beslutats, eller kontona har ändrats, sedan sidan hämtades (krav S32).
        Err(forslag::Error::Changed | forslag::Error::Blocked(_) | forslag::Error::NotUndoable) => {
            Ok(Beslutssvar::Changed)
        }
        // Samma svar för ett okänt företag och för en annan användares (krav S32).
        Err(forslag::Error::NotFound | forslag::Error::NoKontoplan | forslag::Error::Gone) => {
            Err(Problem::Failed.into_error())
        }
        Err(other) => {
            error!(user_id = user.0, organisation_id = %id, forslag_id, "förslaget gick inte att {}: {other}", handling.verb());
            Err(Problem::Failed.into_error())
        }
    }
}

/// Kommentaren under namnet (krav W74).
fn note(konto: &Konto) -> Option<String> {
    if !konto.fran_urvalet {
        Some("Eget konto".to_owned())
    } else {
        konto
            .bas_namn
            .as_ref()
            .map(|namn| format!("Hette {namn} i BAS 2026"))
    }
}

pub async fn new_kontoplan(id: String) -> Result<NewKontoplanPage, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(NewKontoplanPage::NotFound);
    };
    let db = expect_context::<Database>();
    let auth = expect_context::<Auth>();
    let vy = match service(&db, &auth)
        .read(user, &id, &Filter::default())
        .await
    {
        Ok(vy) => vy,
        Err(Error::NotFound) => return Ok(NewKontoplanPage::NotFound),
        Err(other) => return Err(failed(other)),
    };
    if vy.kontoplan.is_some() {
        return Ok(NewKontoplanPage::HasKontoplan { id: id.to_string() });
    }
    let oversikt = Rakenskapsar::new(&db, auth.clock().clone())
        .oversikt(user, &id)
        .await
        .map_err(failed)?;
    let name = vy.organisation.name;
    let eget_kapital = oversikt
        .foretagsform
        .map(|foretagsform| foretagsform.form)
        .filter(|form| *form != Form::Aktiebolag)
        .map(|form| {
            let artikel = match form {
                Form::Handelsbolag | Form::Kommanditbolag => "ett",
                _ => "en",
            };
            format!(
                "{name} är {artikel} {}. Kontoplanen har eget kapital för aktiebolag, 2081 till 2099, som du ändrar efter att den har skapats.",
                form.label().to_lowercase()
            )
        });
    let urval = urval::urval();
    let konton = urval
        .konton
        .iter()
        .map(|konto| {
            let grupp = urval
                .kontogrupper
                .iter()
                .find(|grupp| grupp.nummer == konto.kontogrupp)
                .map_or_else(
                    || konto.kontogrupp.to_string(),
                    |grupp| format!("{} {}", grupp.nummer, grupp.namn),
                );
            (konto.nummer, konto.namn.to_owned(), grupp)
        })
        .collect();
    Ok(NewKontoplanPage::Form(NewKontoplanView {
        id: id.to_string(),
        name,
        konton,
        eget_kapital,
    }))
}

pub async fn new_konto(id: String) -> Result<NewKontoPage, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(NewKontoPage::NotFound);
    };
    match service_in_context()
        .read(user, &id, &Filter::default())
        .await
    {
        Ok(vy) => match vy.kontoplan {
            Some(kontoplan) => Ok(NewKontoPage::Form(NewKontoView {
                id: id.to_string(),
                kontogrupper: kontoplan
                    .kontogrupper
                    .into_iter()
                    .map(|grupp| (grupp.nummer, grupp.namn))
                    .collect(),
            })),
            None => Ok(NewKontoPage::NoKontoplan { id: id.to_string() }),
        },
        Err(Error::NotFound) => Ok(NewKontoPage::NotFound),
        Err(other) => Err(failed(other)),
    }
}

pub async fn konto_page(id: String, nummer: u16) -> Result<KontoPage, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(KontoPage::NotFound);
    };
    let vy = match service_in_context().konto(user, &id, nummer).await {
        Ok(vy) => vy,
        Err(Error::NotFound | Error::Gone) => return Ok(KontoPage::NotFound),
        Err(Error::NoKontoplan) => return Ok(KontoPage::NoKontoplan { id: id.to_string() }),
        Err(other) => return Err(failed(other)),
    };
    let konto = vy.konto;
    let ForslagVy { vantar, .. } = forslag_in_context().read(user, &id).await.map_err(failed)?;
    let forslag = vantar
        .iter()
        .filter_map(|forslaget| {
            let andring = forslaget
                .andringar
                .iter()
                .find(|andring| andring.nummer == nummer)?;
            let program = program(forslaget);
            let text = match andring.typ {
                AndringTyp::LaggTill => format!(
                    "Ett förslag från {program} vill lägga till ett konto med det här numret."
                ),
                typ => format!(
                    "Ett förslag från {program} vill {} kontot.",
                    match typ {
                        AndringTyp::BytNamn => "byta namn på",
                        AndringTyp::Inaktivera => "inaktivera",
                        AndringTyp::Aktivera => "aktivera",
                        _ => "ta bort",
                    }
                ),
            };
            Some((forslaget.id, text))
        })
        .collect();
    let ursprung = match (&konto.bas_namn, konto.fran_urvalet) {
        (_, false) => "Eget konto".to_owned(),
        (Some(namn), true) => format!("Från BAS 2026, hette {namn}"),
        (None, true) => "Från BAS 2026".to_owned(),
    };
    let historik = vy
        .historik
        .into_iter()
        .map(|handelse| HistorikRad {
            tid: time::to_minute(handelse.at),
            text: match handelse.typ {
                HandelseTyp::FranUrvalet => "Från BAS 2026, när kontoplanen skapades".to_owned(),
                HandelseTyp::Tillagt => "Tillagt".to_owned(),
                HandelseTyp::NamnAndrat => format!(
                    "Namnet ändrat från \"{}\" till \"{}\"",
                    handelse.namn_fore.unwrap_or_default(),
                    handelse.namn_efter.unwrap_or_default()
                ),
                HandelseTyp::Inaktiverat => "Inaktiverat".to_owned(),
                HandelseTyp::Aktiverat => "Aktiverat".to_owned(),
                HandelseTyp::Borttaget => "Borttaget".to_owned(),
            },
            av: handelse.user_name,
            forslag: handelse.forslag.map(|forslag| {
                format!(
                    "från förslag av {}",
                    forslag
                        .program
                        .unwrap_or_else(|| "ett namnlöst program".to_owned())
                )
            }),
        })
        .collect();
    Ok(KontoPage::View(KontoView {
        id: id.to_string(),
        nummer: konto.nummer,
        namn: konto.namn,
        aktiv: konto.aktiv,
        kontogrupp: format!("{} {}", vy.kontogrupp.nummer, vy.kontogrupp.namn),
        ursprung,
        fran_urvalet: konto.fran_urvalet,
        historik,
        forslag,
    }))
}

pub async fn remove(id: String, nummer: u16) -> Result<Borttagning, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Err(Problem::Failed.into_error());
    };
    match service_in_context().remove(user, &id, nummer).await {
        Ok(konto) => {
            let text = format!("Konto {nummer} {} är borttaget.", konto.namn);
            set_cookie(&notice_cookie(Some((&id, &text, false)), secure()));
            Ok(Borttagning::Done {
                location: konto_location(&id, nummer, konto.aktiv, false),
            })
        }
        // Kontot finns inte längre (krav J9 och S32).
        Err(Error::Gone) => {
            let (text, location) = gone(&id, nummer);
            set_cookie(&notice_cookie(Some((&id, &text, false)), secure()));
            Ok(Borttagning::Changed { location })
        }
        // Samma svar för ett okänt företag och för en annan användares (krav S32).
        Err(Error::NotFound | Error::NoKontoplan) => Err(Problem::Failed.into_error()),
        Err(other) => {
            logged(user, &id, "kontot gick inte att ta bort", &other);
            Err(Problem::Failed.into_error())
        }
    }
}
