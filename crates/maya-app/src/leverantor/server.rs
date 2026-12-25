//! Serverdelen av leverantörernas server functions, och det som formulären i maya-server också
//! använder.

use http::{HeaderValue, header, request::Parts};
use leptos::prelude::*;
use leptos_axum::ResponseOptions;
use maya_core::{
    Database,
    auth::{Auth, Url, UserId},
    leverantor::{
        AndradUppgift, Andrat, Andring, BetalkontoHinder, BetalkontoInput, Error, FieldErrors,
        Filter, Handelse, HandelseTyp, Konflikt, Leverantor, LeverantorVy, Leverantorer,
        OrganisationsnummerProblem, Samtidigt as Fran, Sort, Uppgift, Uppgifter, Varde,
        forslag::{self, Forslag, ForslagVy, Forslaget, Forslagsandring, Status, Typ},
        land::{land, lander},
    },
    organisation::{OrganisationId, Organisations},
};
use tracing::error;

use super::{
    AngraView, BeskedView, Beslut, BeslutatForslag, BetalasTill, BetalkontoRad, EditLeverantorView,
    Falt, FaltFel, ForslagBesked, ForslagInnehall, ForslagRad, Handling, HistorikRad,
    LeverantorForslag, LeverantorRad, LeverantorView, LeverantorerView, NewBetalkontoView,
    NewLeverantorView, RemoveLeverantorView, Samtidigt, Tomt, filter_query, parse_nummer, raknord,
};
use crate::{
    auth::{Problem, current_session},
    kontoplan::{BeslutStatus, genom, lista},
    time,
};

/// Cookien med beskedet efter en ändring (krav S36 och W90). Den bär företagets id, vilket besked
/// det är och id:t för det som texten läses ur, aldrig texten, som kan ha ett personnummer.
pub const NOTICE_COOKIE: &str = "maya_leverantor";
/// Cookien gäller en minut, tiden det tar att komma fram till sidan med beskedet.
const NOTICE_MAX_AGE: u32 = 60;

/// Vilket besked cookien bär. Texterna läses ur företagets fil när sidan visas. Undantaget är
/// namnet på en borttagen leverantör, som inte finns kvar där.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Besked {
    /// Leverantören registrerades i händelsen (krav W90).
    Registrerad {
        handelse: i64,
    },
    /// Uppgifterna ändrades i händelsen (krav W99).
    Andrad {
        handelse: i64,
    },
    /// Ett betalkonto ändrades i händelsen (krav W106).
    Betalkonto {
        handelse: i64,
    },
    /// Formuläret sparades utan ändringar.
    Oforandrad {
        nummer: i64,
    },
    Inaktiverad {
        nummer: i64,
    },
    Aktiverad {
        nummer: i64,
    },
    /// Betalkontot fanns inte längre (krav W106).
    BetalkontoSaknas {
        nummer: i64,
    },
    /// Det förvalda betalkontot togs inte bort, eftersom det finns fler (krav V24).
    BetalkontoForvalt {
        nummer: i64,
    },
    /// Leverantören togs inte bort, eftersom ett förslag väntar (krav V17).
    ForslagVantar {
        nummer: i64,
    },
    /// På listan: leverantören är borttagen (krav W95).
    Borttagen {
        namn: String,
    },
    /// På listan: leverantören finns inte längre (krav W93).
    Saknas {
        nummer: i64,
    },
    /// På listan: förslaget är godkänt, avvisat eller ångrat (krav W104).
    Beslutat {
        beslut: Beslut,
        forslag: i64,
    },
    /// På listan: förslaget var redan beslutat (krav S38).
    RedanBeslutat {
        forslag: i64,
    },
    /// På listan: förslaget gick inte att godkänna eller ångra, eftersom registret har ändrats
    /// (krav G14 och G15).
    Hindrat {
        beslut: Beslut,
        forslag: i64,
    },
}

impl Besked {
    /// Sorten och värdet i cookien.
    fn cookie(&self) -> (&'static str, String) {
        let (sort, tal) = match self {
            Self::Registrerad { handelse } => ("registrerad", handelse),
            Self::Andrad { handelse } => ("andrad", handelse),
            Self::Betalkonto { handelse } => ("betalkonto", handelse),
            Self::Oforandrad { nummer } => ("oforandrad", nummer),
            Self::Inaktiverad { nummer } => ("inaktiverad", nummer),
            Self::Aktiverad { nummer } => ("aktiverad", nummer),
            Self::BetalkontoSaknas { nummer } => ("betalkonto-saknas", nummer),
            Self::BetalkontoForvalt { nummer } => ("betalkonto-forvalt", nummer),
            Self::ForslagVantar { nummer } => ("forslag-vantar", nummer),
            Self::Saknas { nummer } => ("saknas", nummer),
            Self::Beslutat { beslut, forslag } => (
                match beslut {
                    Beslut::Godkann => "forslag-godkant",
                    Beslut::Avvisa => "forslag-avvisat",
                    Beslut::Angra => "forslag-angrat",
                },
                forslag,
            ),
            Self::RedanBeslutat { forslag } => ("forslag-redan-beslutat", forslag),
            Self::Hindrat { beslut, forslag } => (
                match beslut {
                    Beslut::Angra => "forslag-angra-hindrat",
                    _ => "forslag-godkann-hindrat",
                },
                forslag,
            ),
            Self::Borttagen { namn } => {
                let namn = url::form_urlencoded::byte_serialize(namn.as_bytes()).collect();
                return ("borttagen", namn);
            }
        };
        (sort, tal.to_string())
    }

    fn parse(sort: &str, varde: &str) -> Option<Self> {
        if sort == "borttagen" {
            let (namn, _) = url::form_urlencoded::parse(varde.as_bytes()).next()?;
            return Some(Self::Borttagen {
                namn: namn.into_owned(),
            });
        }
        let tal: i64 = varde.parse().ok()?;
        let beslutat = |beslut| Self::Beslutat {
            beslut,
            forslag: tal,
        };
        let hindrat = |beslut| Self::Hindrat {
            beslut,
            forslag: tal,
        };
        Some(match sort {
            "registrerad" => Self::Registrerad { handelse: tal },
            "andrad" => Self::Andrad { handelse: tal },
            "betalkonto" => Self::Betalkonto { handelse: tal },
            "oforandrad" => Self::Oforandrad { nummer: tal },
            "inaktiverad" => Self::Inaktiverad { nummer: tal },
            "aktiverad" => Self::Aktiverad { nummer: tal },
            "betalkonto-saknas" => Self::BetalkontoSaknas { nummer: tal },
            "betalkonto-forvalt" => Self::BetalkontoForvalt { nummer: tal },
            "forslag-vantar" => Self::ForslagVantar { nummer: tal },
            "saknas" => Self::Saknas { nummer: tal },
            "forslag-godkant" => beslutat(Beslut::Godkann),
            "forslag-avvisat" => beslutat(Beslut::Avvisa),
            "forslag-angrat" => beslutat(Beslut::Angra),
            "forslag-redan-beslutat" => Self::RedanBeslutat { forslag: tal },
            "forslag-godkann-hindrat" => hindrat(Beslut::Godkann),
            "forslag-angra-hindrat" => hindrat(Beslut::Angra),
            _ => return None,
        })
    }
}

/// Hur ett formulär för leverantören gick.
#[derive(Debug)]
pub enum Outcome {
    /// Till sidan med beskedet i cookien. Också när leverantören inte finns längre.
    Done {
        location: String,
        cookie: String,
    },
    Invalid(Vec<FaltFel>),
    /// Uppgifterna har ändrats sedan sidan öppnades, och inget är sparat (krav W93). Fälten är de
    /// som formuläret ska visa.
    Samtidigt {
        falt: Box<Falt>,
        samtidigt: Samtidigt,
    },
    NotFound,
    /// Orsaken står i serverns logg.
    Failed,
}

/// Hur en knapp på leverantörens sida eller på listan gick.
#[derive(Debug)]
pub enum HandlingOutcome {
    Done {
        location: String,
        cookie: String,
    },
    NotFound,
    /// Formuläret kommer inte från någon av Mayas sidor.
    Ogiltig,
    /// Orsaken står i serverns logg.
    Failed,
}

fn service(db: &Database, auth: &Auth) -> Leverantorer {
    Leverantorer::new(db, auth.clock().clone())
}

fn path(id: &OrganisationId, rest: &str) -> String {
    format!("/foretag/{id}/leverantorer{rest}")
}

/// `Set-Cookie` för beskedet.
pub fn notice_cookie(id: &OrganisationId, besked: Besked, secure: bool) -> String {
    let (sort, varde) = besked.cookie();
    cookie(&format!("{id}.{sort}.{varde}"), NOTICE_MAX_AGE, secure)
}

fn cookie(value: &str, max_age: u32, secure: bool) -> String {
    let mut cookie =
        format!("{NOTICE_COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}");
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
}

/// Beskedet i cookien, om den gäller företaget.
fn read_besked(id: &OrganisationId) -> Option<Besked> {
    let parts = use_context::<Parts>()?;
    let jar = axum_extra::extract::CookieJar::from_headers(&parts.headers);
    let value = jar.get(NOTICE_COOKIE)?.value().to_owned();
    let mut fields = value.splitn(3, '.');
    let (cookie_id, sort, varde) = (fields.next()?, fields.next()?, fields.next()?);
    (cookie_id == id.as_str())
        .then(|| Besked::parse(sort, varde))
        .flatten()
}

/// Tar bort cookien, så att beskedet visas en gång.
fn clear_besked() {
    let secure = use_context::<Url>().is_some_and(|url| url.scheme() == "https");
    if let Some(response) = use_context::<ResponseOptions>() {
        response.append_header(
            header::SET_COOKIE,
            HeaderValue::from_str(&cookie("", 0, secure)).expect("cookien är giltig"),
        );
    }
}

fn user() -> Result<UserId, ServerFnError> {
    // Grinden släpper inte igenom anrop till /api/ utan session, så det här händer inte.
    current_session()
        .map(|session| session.user.id)
        .ok_or_else(|| Problem::Failed.into_error())
}

fn failed(error: impl std::fmt::Display) -> ServerFnError {
    error!("{error}");
    Problem::Failed.into_error()
}

fn uppgifter(falt: &Falt) -> Uppgifter {
    Uppgifter {
        namn: falt.namn.clone(),
        land: falt.land.clone(),
        organisationsnummer: falt.organisationsnummer.clone(),
        momsregistreringsnummer: falt.momsregistreringsnummer.clone(),
        adress: falt.adress.clone(),
        postnummer: falt.postnummer.clone(),
        ort: falt.ort.clone(),
        epost: falt.epost.clone(),
        betalningsvillkor: falt.betalningsvillkor.clone(),
    }
}

fn betalkonto(falt: &Falt) -> BetalkontoInput {
    BetalkontoInput {
        sort: Sort::parse(&falt.sort),
        nummer: falt.nummer.clone(),
        clearingnummer: falt.clearingnummer.clone(),
        bic: falt.bic.clone(),
    }
}

/// Felen vid fälten, i fältens ordning på sidan (krav W89 och W91). `land` är landskoden i
/// formuläret.
fn falt_fel(id: &OrganisationId, errors: &FieldErrors, land: &str) -> Vec<FaltFel> {
    let uppgift = |uppgift: Uppgift| {
        Some(FaltFel {
            falt: uppgift.as_str().to_owned(),
            namn: uppgift.rubrik().to_owned(),
            text: errors.text(uppgift, land)?,
            oppna: match (uppgift, &errors.organisationsnummer) {
                (
                    Uppgift::Organisationsnummer,
                    Some(OrganisationsnummerProblem::Exists { nummer, .. }),
                ) => Some(path(id, &format!("/{nummer}"))),
                _ => None,
            },
        })
    };
    let konto = |falt: &str, namn: &str, text: Option<&str>| {
        Some(FaltFel {
            falt: falt.to_owned(),
            namn: namn.to_owned(),
            text: text?.to_owned(),
            oppna: None,
        })
    };
    let betalkonto = &errors.betalkonto;
    [
        uppgift(Uppgift::Namn),
        uppgift(Uppgift::Land),
        uppgift(Uppgift::Organisationsnummer),
        uppgift(Uppgift::Momsregistreringsnummer),
        uppgift(Uppgift::Betalningsvillkor),
        konto("sort", "Betalkontots sort", betalkonto.sort_text()),
        konto(
            "clearingnummer",
            "Clearingnummer",
            betalkonto.clearingnummer_text(),
        ),
        konto("nummer", "Betalkontots nummer", betalkonto.nummer_text()),
        konto("bic", "BIC", betalkonto.bic_text()),
        uppgift(Uppgift::Epost),
        uppgift(Uppgift::Adress),
        uppgift(Uppgift::Postnummer),
        uppgift(Uppgift::Ort),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Registrerar leverantören i formuläret (krav S36 och W90).
pub async fn register(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    falt: &Falt,
    secure: bool,
) -> Outcome {
    let Some(id) = OrganisationId::parse(id) else {
        return Outcome::NotFound;
    };
    match service(db, auth)
        .register(user, &id, &uppgifter(falt), &betalkonto(falt))
        .await
    {
        Ok(registrerad) => Outcome::Done {
            location: path(&id, &format!("/{}", registrerad.leverantor.nummer)),
            cookie: notice_cookie(
                &id,
                Besked::Registrerad {
                    handelse: registrerad.handelse.id,
                },
                secure,
            ),
        },
        Err(Error::Fields(errors)) => Outcome::Invalid(falt_fel(&id, &errors, &falt.land)),
        Err(Error::NotFound) => Outcome::NotFound,
        Err(other) => {
            // `Display` har inga uppgifter om leverantören (krav H8).
            error!(user_id = user.0, organisation_id = %id, "leverantören gick inte att registrera: {other}");
            Outcome::Failed
        }
    }
}

/// Sidan med beskedet, dit ett formulär leder.
fn done(id: &OrganisationId, rest: &str, besked: Besked, secure: bool) -> (String, String) {
    (path(id, rest), notice_cookie(id, besked, secure))
}

/// Listan med beskedet att leverantören inte finns längre (krav W93).
fn saknas(id: &OrganisationId, nummer: i64, secure: bool) -> (String, String) {
    done(id, "", Besked::Saknas { nummer }, secure)
}

/// Sparar formuläret i "Ändra leverantör" (krav V19, W93 och W99).
pub async fn change(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    nummer: &str,
    falt: &Falt,
    secure: bool,
) -> Outcome {
    let (Some(id), Some(nummer)) = (OrganisationId::parse(id), parse_nummer(nummer)) else {
        return Outcome::NotFound;
    };
    // Ett id som inte är ett tal hör inte till leverantören, och händelserna börjar på 1.
    let handelse = falt.handelse.parse().unwrap_or(0);
    let besked = match service(db, auth)
        .change(user, &id, nummer, handelse, &uppgifter(falt))
        .await
    {
        Ok(Andrat::Changed { handelse, .. }) => Besked::Andrad {
            handelse: handelse.id,
        },
        Ok(Andrat::Unchanged(_)) => Besked::Oforandrad { nummer },
        Err(Error::Konflikt(konflikt)) => {
            let (falt, samtidigt) = samtidigt(user, falt, &konflikt);
            return Outcome::Samtidigt {
                falt: Box::new(falt),
                samtidigt,
            };
        }
        Err(other) => return not_saved(user, &id, nummer, &other, falt, secure),
    };
    let (location, cookie) = done(&id, &format!("/{nummer}"), besked, secure);
    Outcome::Done { location, cookie }
}

/// Lägger till betalkontot i "Lägg till betalkonto" (krav V22, V23 och W106).
pub async fn add_betalkonto(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    nummer: &str,
    falt: &Falt,
    secure: bool,
) -> Outcome {
    let (Some(id), Some(nummer)) = (OrganisationId::parse(id), parse_nummer(nummer)) else {
        return Outcome::NotFound;
    };
    let forvalt = falt.forvalt == "1";
    let besked = match service(db, auth)
        .add_betalkonto(user, &id, nummer, &betalkonto(falt), forvalt)
        .await
    {
        Ok(Andrat::Changed { handelse, .. }) => Besked::Betalkonto {
            handelse: handelse.id,
        },
        Ok(Andrat::Unchanged(_)) => Besked::Oforandrad { nummer },
        Err(other) => return not_saved(user, &id, nummer, &other, falt, secure),
    };
    let (location, cookie) = done(&id, &format!("/{nummer}"), besked, secure);
    Outcome::Done { location, cookie }
}

/// Ett formulär för en leverantör som finns gick inte att spara.
fn not_saved(
    user: UserId,
    id: &OrganisationId,
    nummer: i64,
    error: &Error,
    falt: &Falt,
    secure: bool,
) -> Outcome {
    match error {
        Error::Fields(errors) => Outcome::Invalid(falt_fel(id, errors, &falt.land)),
        Error::NotFound => Outcome::NotFound,
        Error::Gone => {
            let (location, cookie) = saknas(id, nummer, secure);
            Outcome::Done { location, cookie }
        }
        other => {
            // `Display` har inga uppgifter om leverantören (krav H8).
            error!(user_id = user.0, organisation_id = %id, "leverantören gick inte att ändra: {other}");
            Outcome::Failed
        }
    }
}

/// Knapparna på leverantörens sida: inaktivera, aktivera och betalkontona (krav W92 och W106).
/// `betalkonto` är betalkontots id i formuläret.
pub async fn handla(
    db: &Database,
    auth: &Auth,
    user: UserId,
    (id, nummer): (&str, &str),
    handling: Handling,
    betalkonto: &str,
    secure: bool,
) -> HandlingOutcome {
    let (Some(id), Some(nummer)) = (OrganisationId::parse(id), parse_nummer(nummer)) else {
        return HandlingOutcome::NotFound;
    };
    let service = service(db, auth);
    // Ett id som inte är ett tal är inte ett betalkonto på leverantören.
    let konto = betalkonto.parse().unwrap_or(0);
    let svar = match handling {
        Handling::Inaktivera => service.set_aktiv(user, &id, nummer, false).await,
        Handling::Aktivera => service.set_aktiv(user, &id, nummer, true).await,
        Handling::GorForvalt => service.set_forvalt(user, &id, nummer, konto).await,
        Handling::TaBort => service.remove_betalkonto(user, &id, nummer, konto).await,
    };
    let besked = match (svar, handling) {
        // Beskedet är detsamma när leverantören redan var det (krav W92).
        (Ok(_), Handling::Inaktivera) => Besked::Inaktiverad { nummer },
        (Ok(_), Handling::Aktivera) => Besked::Aktiverad { nummer },
        (Ok(Andrat::Changed { handelse, .. }), _) => Besked::Betalkonto {
            handelse: handelse.id,
        },
        (Ok(Andrat::Unchanged(_)), _) => Besked::Oforandrad { nummer },
        (Err(Error::Betalkonto(BetalkontoHinder::Gone)), _) => Besked::BetalkontoSaknas { nummer },
        (Err(Error::Betalkonto(BetalkontoHinder::Forvalt)), _) => {
            Besked::BetalkontoForvalt { nummer }
        }
        (Err(error), _) => return not_done(user, &id, nummer, &error, secure),
    };
    let (location, cookie) = done(&id, &format!("/{nummer}"), besked, secure);
    HandlingOutcome::Done { location, cookie }
}

/// Tar bort leverantören (krav V17 och W95).
pub async fn remove(
    db: &Database,
    auth: &Auth,
    user: UserId,
    (id, nummer): (&str, &str),
    secure: bool,
) -> HandlingOutcome {
    let (Some(id), Some(nummer)) = (OrganisationId::parse(id), parse_nummer(nummer)) else {
        return HandlingOutcome::NotFound;
    };
    let (location, cookie) = match service(db, auth).remove(user, &id, nummer).await {
        Ok(leverantor) => done(
            &id,
            "",
            Besked::Borttagen {
                namn: leverantor.namn,
            },
            secure,
        ),
        Err(Error::ForslagVantar) => done(
            &id,
            &format!("/{nummer}"),
            Besked::ForslagVantar { nummer },
            secure,
        ),
        Err(error) => return not_done(user, &id, nummer, &error, secure),
    };
    HandlingOutcome::Done { location, cookie }
}

fn not_done(
    user: UserId,
    id: &OrganisationId,
    nummer: i64,
    error: &Error,
    secure: bool,
) -> HandlingOutcome {
    match error {
        Error::NotFound => HandlingOutcome::NotFound,
        Error::Gone => {
            let (location, cookie) = saknas(id, nummer, secure);
            HandlingOutcome::Done { location, cookie }
        }
        other => {
            error!(user_id = user.0, organisation_id = %id, "leverantören gick inte att ändra: {other}");
            HandlingOutcome::Failed
        }
    }
}

/// Godkänner, avvisar eller ångrar förslaget. Webbläsaren skickar bara förslagets id, och reglerna
/// prövas i `maya-core` med registret som det är nu (krav S38, G14 och G15).
pub async fn beslut(
    db: &Database,
    auth: &Auth,
    user: UserId,
    id: &str,
    beslut: Beslut,
    forslag: &str,
    secure: bool,
) -> HandlingOutcome {
    let Some(id) = OrganisationId::parse(id) else {
        return HandlingOutcome::NotFound;
    };
    // Inget förslag har id 0.
    let forslag = forslag.parse().unwrap_or(0);
    let service = Forslag::new(db, auth.clock().clone());
    let svar = match beslut {
        Beslut::Godkann => service.approve(user, &id, forslag).await,
        Beslut::Avvisa => service.reject(user, &id, forslag).await,
        Beslut::Angra => service.undo(user, &id, forslag).await,
    };
    let besked = match svar {
        Ok(_) => Besked::Beslutat { beslut, forslag },
        Err(forslag::Error::Changed) => Besked::RedanBeslutat { forslag },
        Err(forslag::Error::Blocked(_) | forslag::Error::NotUndoable(_)) => {
            Besked::Hindrat { beslut, forslag }
        }
        Err(forslag::Error::NotFound) => return HandlingOutcome::NotFound,
        Err(forslag::Error::Gone) => return HandlingOutcome::Ogiltig,
        Err(other) => {
            // `Display` har inga uppgifter ur förslaget (krav H8).
            error!(user_id = user.0, organisation_id = %id, forslag_id = forslag, "beslutet gick inte att spara: {other}");
            return HandlingOutcome::Failed;
        }
    };
    let (location, cookie) = done(&id, "", besked, secure);
    HandlingOutcome::Done { location, cookie }
}

/// Uppgifternas ordning i formuläret.
const PA_SIDAN: [Uppgift; 9] = [
    Uppgift::Namn,
    Uppgift::Land,
    Uppgift::Organisationsnummer,
    Uppgift::Momsregistreringsnummer,
    Uppgift::Betalningsvillkor,
    Uppgift::Epost,
    Uppgift::Adress,
    Uppgift::Postnummer,
    Uppgift::Ort,
];

fn falt_mut(falt: &mut Falt, uppgift: Uppgift) -> &mut String {
    match uppgift {
        Uppgift::Namn => &mut falt.namn,
        Uppgift::Land => &mut falt.land,
        Uppgift::Organisationsnummer => &mut falt.organisationsnummer,
        Uppgift::Momsregistreringsnummer => &mut falt.momsregistreringsnummer,
        Uppgift::Adress => &mut falt.adress,
        Uppgift::Postnummer => &mut falt.postnummer,
        Uppgift::Ort => &mut falt.ort,
        Uppgift::Epost => &mut falt.epost,
        Uppgift::Betalningsvillkor => &mut falt.betalningsvillkor,
    }
}

/// Uppgiften som den står i sitt fält: landskoden, och annars som den visas (krav W99).
fn i_faltet(uppgift: Uppgift, varde: Option<&Varde>) -> String {
    varde.map_or_else(String::new, |varde| {
        if uppgift == Uppgift::Land {
            varde.sparat.clone()
        } else {
            varde.visat.clone()
        }
    })
}

/// Radbrytningarna i en adress som kommatecken, för en text på en rad.
fn pa_en_rad(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|rad| !rad.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Formuläret efter en ändring från en gammal flik (krav W93): ett fält som bara den andra har
/// ändrat får det sparade värdet, och annars står det kvar som användaren skrev.
fn samtidigt(user: UserId, skickat: &Falt, konflikt: &Konflikt) -> (Falt, Samtidigt) {
    let mut falt = Falt {
        handelse: konflikt.handelse.to_string(),
        ..skickat.clone()
    };
    let mut markta = Vec::new();
    for uppgift in PA_SIDAN {
        let Some(andrad) = konflikt
            .falt
            .iter()
            .find(|andrad| andrad.uppgift == uppgift)
        else {
            continue;
        };
        let skrivet = falt_mut(&mut falt, uppgift);
        if let Some(text) = samtidigt_text(andrad, skrivet) {
            markta.push((uppgift.as_str().to_owned(), text));
        }
        if andrad.samtidigt == Fran::BaraAndra {
            *skrivet = i_faltet(uppgift, andrad.efter.as_ref());
        }
    }
    let kontrollera = match markta.len() {
        0 => "Kontrollera uppgifterna och spara igen.".to_owned(),
        1 => "Ett fält är märkt nedan. Kontrollera det och spara igen.".to_owned(),
        antal => format!(
            "{} fält är märkta nedan. Kontrollera dem och spara igen.",
            raknord(antal)
        ),
    };
    let text = match &konflikt.av {
        Some(av) if av.id == user => format!(
            "Du ändrade leverantören i ett annat fönster medan du hade sidan öppen, så inget sparades. {kontrollera}"
        ),
        Some(av) => format!(
            "{} ändrade leverantören medan du hade sidan öppen, så inget sparades. {kontrollera}",
            av.namn
        ),
        None => format!(
            "Leverantören har ändrats sedan du öppnade sidan, så inget sparades. {kontrollera}"
        ),
    };
    (falt, Samtidigt { text, markta })
}

/// Texten under ett fält som någon annan har ändrat (krav W93). `None` när användaren skrev det
/// som redan är sparat.
fn samtidigt_text(andrad: &AndradUppgift, skrivet: &str) -> Option<String> {
    let visat = |varde: &Option<Varde>| {
        varde
            .as_ref()
            .map_or_else(|| "tomt".to_owned(), |varde| pa_en_rad(&varde.visat))
    };
    let (av, fore, efter) = (&andrad.av.namn, visat(&andrad.fore), visat(&andrad.efter));
    match andrad.samtidigt {
        Fran::BaraAndra => Some(format!(
            "Ändrat av {av} från {fore} till {efter} medan du hade sidan öppen. Fältet har det sparade värdet."
        )),
        Fran::Samma => None,
        Fran::Olika => {
            let skrivet = match andrad.uppgift {
                Uppgift::Land => land(skrivet.trim()).map_or(skrivet, |land| land.namn),
                _ => skrivet,
            };
            let skrivet = pa_en_rad(skrivet);
            let du = if skrivet.is_empty() {
                "Du tömde fältet.".to_owned()
            } else {
                format!("Du skrev {skrivet}.")
            };
            Some(format!(
                "{du} {av} ändrade samtidigt från {fore} till {efter}, som är det sparade värdet."
            ))
        }
    }
}

/// "30 dagar" eller "1 dag".
fn dagar(antal: &str) -> String {
    let ord = if antal == "1" { "dag" } else { "dagar" };
    format!("{antal} {ord}")
}

/// Texten för en ändring i historiken (krav W94).
fn andring_text(andring: &Andring) -> String {
    let (uppgift, fore, efter) = match andring {
        Andring::BetalkontoTillagt(konto) => {
            return format!("Betalkonto tillagt: {}", konto.beskrivning());
        }
        Andring::BetalkontoBorttaget(konto) => {
            return format!("Betalkonto borttaget: {}", konto.beskrivning());
        }
        Andring::ForvaltBetalkonto { fore, efter } => {
            return format!(
                "Förvalt betalkonto ändrat från {} till {}",
                fore.beskrivning(),
                efter.beskrivning()
            );
        }
        Andring::Uppgift {
            uppgift,
            fore,
            efter,
        } => (*uppgift, fore.as_ref(), efter.as_ref()),
    };
    let rubrik = uppgift.rubrik();
    // Adress, ort och e-postadress är n-genus.
    let (andrat, tillagt, borttaget) = match uppgift {
        Uppgift::Adress | Uppgift::Ort | Uppgift::Epost => ("ändrad", "tillagd", "borttagen"),
        _ => ("ändrat", "tillagt", "borttaget"),
    };
    let text = |varde: &Varde| match uppgift {
        Uppgift::Namn => format!("\"{}\"", varde.visat),
        Uppgift::Betalningsvillkor => dagar(&varde.visat),
        _ => pa_en_rad(&varde.visat),
    };
    match (fore, efter) {
        (Some(fore), Some(efter)) => {
            // Enheten står en gång: "från 30 till 45 dagar".
            let fran = match uppgift {
                Uppgift::Betalningsvillkor => fore.visat.clone(),
                _ => text(fore),
            };
            format!("{rubrik} {andrat} från {fran} till {}", text(efter))
        }
        (None, Some(efter)) => format!("{rubrik} {tillagt}: {}", text(efter)),
        (Some(fore), None) => format!("{rubrik} {borttaget}, var {}", text(fore)),
        (None, None) => format!("{rubrik} {andrat}"),
    }
}

fn historik_rad(handelse: &Handelse) -> HistorikRad {
    HistorikRad {
        tid: time::to_minute(handelse.at),
        texter: match handelse.typ {
            // Uppgifterna från registreringen står inte i historiken.
            HandelseTyp::Registrerad => vec!["Registrerad".to_owned()],
            HandelseTyp::Andrad => handelse.andringar.iter().map(andring_text).collect(),
            HandelseTyp::Inaktiverad => vec!["Inaktiverad".to_owned()],
            HandelseTyp::Aktiverad => vec!["Aktiverad".to_owned()],
            HandelseTyp::Borttagen => vec!["Borttagen".to_owned()],
        },
        av: handelse.av.namn.clone(),
        forslag: handelse
            .forslag
            .as_ref()
            .map(|forslag| format!("från förslag av {}", program(forslag.program.as_deref()))),
    }
}

/// Fler ändringar än så räknas i beskedet i stället för att stå där (krav W99).
const I_BESKEDET: usize = 3;

/// Beskedet på leverantörens sida. `None` när det inte gäller leverantören.
fn besked_text(besked: &Besked, vy: &LeverantorVy) -> Option<String> {
    let leverantor = &vy.leverantor;
    let texter = |id: i64| {
        let handelse = vy.historik.iter().find(|handelse| handelse.id == id)?;
        Some(historik_rad(handelse).texter)
    };
    let meningar = |texter: &[String]| {
        texter
            .iter()
            .map(|text| format!("{text}."))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match besked {
        Besked::Andrad { handelse } => {
            let texter = texter(*handelse)?;
            Some(if texter.len() > I_BESKEDET {
                format!(
                    "Leverantören är sparad. {} uppgifter är ändrade, se historiken.",
                    texter.len()
                )
            } else {
                format!("Leverantören är sparad. {}", meningar(&texter))
            })
        }
        Besked::Betalkonto { handelse } => Some(meningar(&texter(*handelse)?)),
        Besked::Oforandrad { nummer }
        | Besked::Inaktiverad { nummer }
        | Besked::Aktiverad { nummer }
        | Besked::BetalkontoSaknas { nummer }
        | Besked::BetalkontoForvalt { nummer }
        | Besked::ForslagVantar { nummer }
            if *nummer != leverantor.nummer =>
        {
            None
        }
        Besked::Oforandrad { .. } => Some("Inget ändrades.".to_owned()),
        Besked::Inaktiverad { .. } => Some(format!(
            "{} är inaktiverad. Den visas när du väljer Visa inaktiva.",
            leverantor.namn
        )),
        Besked::Aktiverad { .. } => Some(format!("{} är aktiv igen.", leverantor.namn)),
        Besked::BetalkontoSaknas { .. } => {
            Some("Betalkontot finns inte längre. Sidan är uppdaterad.".to_owned())
        }
        Besked::BetalkontoForvalt { .. } => Some(
            "Det förvalda betalkontot är inte borttaget. Gör ett annat konto till förvalt först."
                .to_owned(),
        ),
        Besked::ForslagVantar { .. } => {
            Some("Leverantören är inte borttagen, eftersom ett förslag om den väntar.".to_owned())
        }
        // Registreringen har en egen ruta, och de andra står på listan.
        Besked::Registrerad { .. }
        | Besked::Borttagen { .. }
        | Besked::Saknas { .. }
        | Besked::Beslutat { .. }
        | Besked::RedanBeslutat { .. }
        | Besked::Hindrat { .. } => None,
    }
}

/// Programmets namn i texterna.
fn program(namn: Option<&str>) -> &str {
    namn.unwrap_or("ett namnlöst program")
}

/// Beskedet på listan efter ett beslut (krav S38 och W104). `None` när förslaget inte är bland de
/// senast beslutade.
fn forslag_besked(besked: &Besked, vy: &ForslagVy) -> Option<ForslagBesked> {
    let text = |text: &str| {
        Some(ForslagBesked {
            text: text.to_owned(),
            angra: None,
        })
    };
    let (beslut, id) = match besked {
        Besked::Beslutat { beslut, forslag } => (*beslut, *forslag),
        Besked::RedanBeslutat { .. } => {
            return text("Förslaget har redan beslutats. Sidan är uppdaterad.");
        }
        Besked::Hindrat {
            beslut: Beslut::Angra,
            ..
        } => {
            return text(
                "Förslaget gick inte att ångra, eftersom leverantörsregistret har ändrats. Orsaken står under Beslutade förslag.",
            );
        }
        Besked::Hindrat { .. } => {
            return text(
                "Förslaget gick inte att godkänna, eftersom leverantörsregistret har ändrats. Orsaken står i förslaget.",
            );
        }
        _ => return None,
    };
    let forslaget = vy.beslutade.iter().find(|forslaget| forslaget.id == id)?;
    let fran = format!("Förslaget från {}", program(forslaget.program.as_deref()));
    match beslut {
        Beslut::Avvisa => text(&format!("{fran} är avvisat. Inget har ändrats.")),
        Beslut::Angra => text(&format!("{fran} är ångrat.")),
        Beslut::Godkann => {
            let (nummer, namn) = forslaget.nummer.zip(forslaget.namn.as_deref())?;
            let gjort = match forslaget.typ {
                Typ::Registrera => format!("{namn} är registrerad som leverantör {nummer}."),
                Typ::Andra => format!("Leverantör {nummer} {namn} är ändrad."),
            };
            Some(ForslagBesked {
                text: format!("{fran} är godkänt. {gjort}"),
                angra: forslaget.angrabart().then_some(id),
            })
        }
    }
}

/// Det som förslaget vill (krav W102). `i_dag` är leverantören nu, för ett förslag som väntar.
fn innehall(forslaget: &Forslaget, i_dag: Option<&Leverantor>) -> ForslagInnehall {
    let byter_forvalt = forslaget
        .andringar
        .iter()
        .any(|andring| matches!(andring, Forslagsandring::ForvaltBetalkonto { .. }));
    let vantar = forslaget.status == Status::Vantar;
    let konton = i_dag.map_or(&[][..], |leverantor| &leverantor.betalkonton);
    let med_sort = |sort: Sort, nummer: String| format!("{} {nummer}", sort.rubrik());
    let rader = forslaget
        .andringar
        .iter()
        .map(|andring| match andring {
            Forslagsandring::Uppgift {
                uppgift,
                fore,
                efter,
                i_dag,
            } => {
                let text = |varde: &Varde| match uppgift {
                    Uppgift::Betalningsvillkor => dagar(&varde.visat),
                    _ => varde.visat.clone(),
                };
                ForslagRad {
                    uppgift: uppgift.rubrik().to_owned(),
                    fore: if vantar { i_dag } else { fore }.as_ref().map(text),
                    efter: efter.as_ref().map_or_else(|| "Tas bort".to_owned(), text),
                    note: None,
                    num: matches!(
                        uppgift,
                        Uppgift::Organisationsnummer | Uppgift::Momsregistreringsnummer
                    ),
                }
            }
            Forslagsandring::BetalkontoTillagt { konto, forvalt } => {
                // Byts det förvalda har bytet en egen rad.
                let forvalt = (*forvalt && !byter_forvalt).then(|| "Blir förvalt".to_owned());
                let bic = konto.bic.as_ref().map(|bic| format!("BIC {bic}"));
                let note: Vec<String> = bic.into_iter().chain(forvalt).collect();
                ForslagRad {
                    uppgift: "Nytt betalkonto".to_owned(),
                    fore: None,
                    efter: med_sort(konto.sort, konto.visat()),
                    note: (!note.is_empty()).then(|| note.join(" · ")),
                    num: true,
                }
            }
            Forslagsandring::BetalkontoBorttaget(konto) => ForslagRad {
                uppgift: "Betalkonto".to_owned(),
                fore: (!vantar || konton.iter().any(|annat| annat.id == konto.id))
                    .then(|| med_sort(konto.sort, konto.visat())),
                efter: "Tas bort".to_owned(),
                note: None,
                num: true,
            },
            Forslagsandring::ForvaltBetalkonto { fore, efter, .. } => ForslagRad {
                uppgift: "Förvalt betalkonto".to_owned(),
                fore: if vantar {
                    konton.iter().find(|konto| konto.forvalt)
                } else {
                    Some(fore)
                }
                .map(|konto| med_sort(konto.sort, konto.visat())),
                efter: med_sort(efter.sort, efter.visat()),
                note: None,
                num: true,
            },
        })
        .collect();
    ForslagInnehall {
        ny: forslaget.typ == Typ::Registrera,
        nummer: forslaget.nummer,
        namn: forslaget.namn.clone(),
        rader,
    }
}

/// Kortet för ett förslag som väntar (krav W102 och W103).
fn vantande(user: UserId, forslaget: &Forslaget, leverantorer: &[Leverantor]) -> LeverantorForslag {
    let i_dag = leverantorer
        .iter()
        .find(|leverantor| Some(leverantor.nummer) == forslaget.nummer);
    let orsaker: Vec<String> = forslaget
        .hinder
        .iter()
        .map(forslag::Hinder::orsak)
        .collect();
    LeverantorForslag {
        id: forslaget.id,
        program: program(forslaget.program.as_deref()).to_owned(),
        tid: time::to_minute(forslaget.at),
        genom: genom(forslaget.user_id == user, &forslaget.user_name),
        motivering: forslaget.motivering.clone().unwrap_or_default(),
        innehall: innehall(forslaget, i_dag),
        andrar_betalning: forslaget.andrar_betalning(),
        hinder: (!orsaker.is_empty()).then(|| {
            format!(
                "Förslaget går inte att godkänna: {}. Avvisa det och be programmet föreslå på nytt.",
                lista(&orsaker)
            )
        }),
    }
}

/// Raden under "Beslutade förslag" (krav W104). Ett ångrat förslag visar ångrandet.
fn beslutat(forslaget: &Forslaget) -> Option<BeslutatForslag> {
    let (status, beslut) = match forslaget.status {
        Status::Vantar => return None,
        Status::Godkant => (BeslutStatus::Godkant, forslaget.beslut.as_ref()?),
        Status::Avvisat => (BeslutStatus::Avvisat, forslaget.beslut.as_ref()?),
        Status::Angrat => (BeslutStatus::Angrat, forslaget.angrat.as_ref()?),
    };
    let angra = (status == BeslutStatus::Godkant).then(|| AngraView {
        gar: forslaget.angrabart(),
        hint: match &forslaget.angra_hinder {
            Some(hinder) => Some(format!("Går inte att ångra, eftersom {}.", hinder.orsak())),
            None => (forslaget.typ == Typ::Registrera)
                .then(|| "Ångra tar bort leverantören.".to_owned()),
        },
    });
    Some(BeslutatForslag {
        id: forslaget.id,
        program: program(forslaget.program.as_deref()).to_owned(),
        tid: time::to_minute(beslut.at),
        av: beslut.user_name.clone(),
        status,
        innehall: innehall(forslaget, None),
        raderat: forslaget.raderat(),
        angra,
    })
}

/// Förslagen i företaget, som användaren är kopplad till.
async fn las_forslag(user: UserId, id: &OrganisationId) -> Result<ForslagVy, ServerFnError> {
    let clock = expect_context::<Auth>().clock().clone();
    Forslag::new(&expect_context::<Database>(), clock)
        .read(user, id)
        .await
        .map_err(failed)
}

/// Filtret i queryn (krav S37).
fn filter(query: &str) -> Filter {
    let mut filter = Filter::default();
    for (key, value) in url::form_urlencoded::parse(query.trim_start_matches('?').as_bytes()) {
        match key.as_ref() {
            "sok" => filter.sok = value.trim().to_owned(),
            "inaktiva" => filter.inaktiva = value == "1",
            _ => {}
        }
    }
    filter
}

/// Listan med sökningen och inaktiva i queryn. Tomma värden står inte med.
fn filter_path(id: &OrganisationId, sok: &str, inaktiva: bool) -> String {
    path(id, &filter_query(sok, inaktiva))
}

fn rad(leverantor: &Leverantor, forslag: &ForslagVy) -> LeverantorRad {
    let forvalt = leverantor.betalkonton.iter().find(|konto| konto.forvalt);
    LeverantorRad {
        nummer: leverantor.nummer,
        namn: leverantor.namn.clone(),
        land: (leverantor.land != "SE").then(|| {
            land(&leverantor.land)
                .map_or_else(|| leverantor.land.clone(), |land| land.namn.to_owned())
        }),
        organisationsnummer: leverantor.visat(Uppgift::Organisationsnummer),
        betalas_till: forvalt.map(|konto| BetalasTill {
            sort: konto.sort.rubrik().to_owned(),
            nummer: konto.visat(),
            fler: leverantor.betalkonton.len() - 1,
        }),
        aktiv: leverantor.aktiv,
        i_forslag: forslag.leverantorer.contains(&leverantor.nummer),
    }
}

pub async fn leverantorer_page(
    id: String,
    query: String,
) -> Result<Option<LeverantorerView>, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(None);
    };
    let filter = filter(&query);
    let service = service(&expect_context::<Database>(), &expect_context::<Auth>());
    let hittade = match service.list(user, &id, &filter).await {
        Ok(hittade) => hittade,
        Err(Error::NotFound) => return Ok(None),
        Err(other) => return Err(failed(other)),
    };
    let forslag = las_forslag(user, &id).await?;
    // Leverantörerna som förslagen vill ändra kan vara utanför filtret.
    let i_forslag = if forslag.leverantorer.is_empty() {
        Vec::new()
    } else {
        let alla = Filter {
            inaktiva: true,
            ..Filter::default()
        };
        let alla = service.list(user, &id, &alla).await.map_err(failed)?;
        alla.leverantorer
    };
    let cookie = read_besked(&id);
    let forslag_besked = cookie
        .as_ref()
        .and_then(|besked| forslag_besked(besked, &forslag));
    let besked = match cookie {
        Some(Besked::Borttagen { namn }) => Some(format!("{namn} är borttagen.")),
        Some(Besked::Saknas { nummer }) => Some(format!("Leverantör {nummer} finns inte längre.")),
        _ => None,
    };
    if besked.is_some() || forslag_besked.is_some() {
        clear_besked();
    }
    let tomt = hittade.leverantorer.is_empty().then(|| {
        if filter.sok.is_empty() {
            Tomt::AllaInaktiva {
                href: filter_path(&id, "", true),
            }
        } else {
            Tomt::IngenTraff {
                href: filter_path(&id, "", filter.inaktiva),
            }
        }
    });
    Ok(Some(LeverantorerView {
        id: id.to_string(),
        name: hittade.organisation.name,
        rensa: (!filter.sok.is_empty()).then(|| filter_path(&id, "", filter.inaktiva)),
        sok: filter.sok,
        inaktiva: filter.inaktiva,
        totalt: hittade.totalt,
        leverantorer: hittade
            .leverantorer
            .iter()
            .map(|leverantor| rad(leverantor, &forslag))
            .collect(),
        tomt,
        besked,
        forslag_besked,
        forslag: forslag
            .vantar
            .iter()
            .map(|forslaget| vantande(user, forslaget, &i_forslag))
            .collect(),
        beslutade: forslag.beslutade.iter().filter_map(beslutat).collect(),
    }))
}

pub async fn new_leverantor(id: String) -> Result<Option<NewLeverantorView>, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(&id) else {
        return Ok(None);
    };
    let organisation = Organisations::new(&expect_context::<Database>())
        .get(user, &id)
        .await
        .map_err(failed)?;
    Ok(organisation.map(|_| NewLeverantorView {
        id: id.to_string(),
        lander: alla_lander(),
    }))
}

/// Landskoderna och namnen i listans ordning (krav V5).
fn alla_lander() -> Vec<(String, String)> {
    lander()
        .iter()
        .map(|land| (land.kod.to_owned(), land.namn.to_owned()))
        .collect()
}

/// Leverantören med historiken, eller `None` när företaget eller leverantören inte finns (krav
/// S35).
async fn las(
    id: &str,
    nummer: i64,
) -> Result<Option<(OrganisationId, LeverantorVy)>, ServerFnError> {
    let user = user()?;
    let Some(id) = OrganisationId::parse(id) else {
        return Ok(None);
    };
    let service = service(&expect_context::<Database>(), &expect_context::<Auth>());
    match service.leverantor(user, &id, nummer).await {
        Ok(vy) => Ok(Some((id, vy))),
        Err(Error::NotFound | Error::Gone) => Ok(None),
        Err(other) => Err(failed(other)),
    }
}

/// Den första andra leverantören med samma namn, utan hänsyn till skiftläge (krav V20).
async fn samma_namn(
    id: &OrganisationId,
    leverantor: &Leverantor,
) -> Result<Option<i64>, ServerFnError> {
    let service = service(&expect_context::<Database>(), &expect_context::<Auth>());
    let filter = Filter {
        inaktiva: true,
        ..Filter::default()
    };
    let lista = service.list(user()?, id, &filter).await.map_err(failed)?;
    let namn = leverantor.namn.to_lowercase();
    Ok(lista
        .leverantorer
        .iter()
        .filter(|annan| annan.nummer != leverantor.nummer && annan.namn.to_lowercase() == namn)
        .map(|annan| annan.nummer)
        .min())
}

pub async fn leverantor_page(
    id: String,
    nummer: i64,
) -> Result<Option<LeverantorView>, ServerFnError> {
    let Some((id, vy)) = las(&id, nummer).await? else {
        return Ok(None);
    };
    let leverantor = &vy.leverantor;
    let registrering = vy
        .historik
        .last()
        .ok_or_else(|| failed("en leverantör utan händelser"))?;
    let besked = match read_besked(&id) {
        Some(Besked::Registrerad { handelse }) if handelse == registrering.id => {
            Some(BeskedView::Registrerad {
                samma_namn: samma_namn(&id, leverantor).await?,
            })
        }
        Some(besked) => besked_text(&besked, &vy).map(BeskedView::Text),
        None => None,
    };
    if besked.is_some() {
        clear_besked();
    }
    let mut adress: Vec<String> = leverantor
        .adress
        .iter()
        .flat_map(|adress| adress.lines().map(str::to_owned))
        .collect();
    let ort: Vec<&str> = [&leverantor.postnummer, &leverantor.ort]
        .into_iter()
        .filter_map(|del| del.as_deref())
        .collect();
    if !ort.is_empty() {
        adress.push(ort.join(" "));
    }
    Ok(Some(LeverantorView {
        id: id.to_string(),
        nummer,
        namn: leverantor.namn.clone(),
        aktiv: leverantor.aktiv,
        registrerad: time::to_day(registrering.at),
        registrerad_av: registrering.av.namn.clone(),
        land: leverantor.visat(Uppgift::Land).unwrap_or_default(),
        organisationsnummer: leverantor.visat(Uppgift::Organisationsnummer),
        momsregistreringsnummer: leverantor.visat(Uppgift::Momsregistreringsnummer),
        betalningsvillkor: leverantor
            .visat(Uppgift::Betalningsvillkor)
            .map(|antal| dagar(&antal)),
        betalkonton: leverantor
            .betalkonton
            .iter()
            .map(|konto| BetalkontoRad {
                id: konto.id,
                sort: konto.sort.rubrik().to_owned(),
                nummer: konto.visat(),
                bic: konto.bic.clone(),
                forvalt: konto.forvalt,
                beskrivning: konto.beskrivning(),
            })
            .collect(),
        epost: leverantor.epost.clone(),
        adress,
        historik: vy.historik.iter().map(historik_rad).collect(),
        besked,
        forslag: las_forslag(user()?, &id)
            .await?
            .vantar
            .iter()
            .filter(|forslaget| forslaget.nummer == Some(nummer))
            .map(|forslaget| {
                let program = program(forslaget.program.as_deref()).to_owned();
                (forslaget.id, program)
            })
            .collect(),
    }))
}

pub async fn edit_leverantor(
    id: String,
    nummer: i64,
) -> Result<Option<EditLeverantorView>, ServerFnError> {
    let Some((id, vy)) = las(&id, nummer).await? else {
        return Ok(None);
    };
    let leverantor = &vy.leverantor;
    let mut falt = Falt {
        handelse: vy
            .historik
            .first()
            .map(|handelse| handelse.id.to_string())
            .unwrap_or_default(),
        ..Falt::default()
    };
    for uppgift in PA_SIDAN {
        let varde = leverantor.sparat(uppgift).map(|sparat| Varde {
            visat: leverantor.visat(uppgift).unwrap_or_else(|| sparat.clone()),
            sparat,
        });
        *falt_mut(&mut falt, uppgift) = i_faltet(uppgift, varde.as_ref());
    }
    Ok(Some(EditLeverantorView {
        id: id.to_string(),
        nummer,
        namn: leverantor.namn.clone(),
        falt,
        lander: alla_lander(),
    }))
}

pub async fn new_betalkonto(
    id: String,
    nummer: i64,
) -> Result<Option<NewBetalkontoView>, ServerFnError> {
    Ok(las(&id, nummer).await?.map(|(id, vy)| NewBetalkontoView {
        id: id.to_string(),
        nummer,
        namn: vy.leverantor.namn,
        har_konton: !vy.leverantor.betalkonton.is_empty(),
    }))
}

pub async fn remove_leverantor_page(
    id: String,
    nummer: i64,
) -> Result<Option<RemoveLeverantorView>, ServerFnError> {
    Ok(las(&id, nummer)
        .await?
        .map(|(id, vy)| RemoveLeverantorView {
            id: id.to_string(),
            nummer,
            namn: vy.leverantor.namn,
        }))
}
