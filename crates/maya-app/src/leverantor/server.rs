//! Serverdelen av leverantörernas server functions, och det som formulären i maya-server också
//! använder.

use leptos::prelude::*;
use maya_core::{
    Database,
    auth::{Auth, UserId},
    leverantor::{
        BetalkontoInput, Error, FieldErrors, Filter, Leverantor, Leverantorer,
        OrganisationsnummerProblem, Sort, Uppgift, Uppgifter,
        land::{land, lander},
    },
    organisation::{OrganisationId, Organisations},
};
use tracing::error;

use super::{
    BetalasTill, Falt, FaltFel, LeverantorRad, LeverantorerView, NewLeverantorView, Tomt,
    filter_query,
};
use crate::auth::{Problem, current_session};

/// Cookien med beskedet efter en ändring (krav S36 och W90). Den bär företagets id, vilket besked
/// det är och id:t för det som texten läses ur, aldrig texten, som kan ha ett personnummer.
pub const NOTICE_COOKIE: &str = "maya_leverantor";
/// Cookien gäller en minut, tiden det tar att komma fram till sidan med beskedet.
const NOTICE_MAX_AGE: u32 = 60;

/// Vilket besked cookien bär.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Besked {
    /// Leverantören registrerades i händelsen (krav W90).
    Registrerad { handelse: i64 },
}

/// Hur "Registrera leverantör" gick.
#[derive(Debug)]
pub enum RegisterOutcome {
    /// Till leverantörens sida, med beskedet.
    Done {
        location: String,
        cookie: String,
    },
    Invalid(Vec<FaltFel>),
    NotFound,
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
    let value = match besked {
        Besked::Registrerad { handelse } => format!("registrerad.{handelse}"),
    };
    let mut cookie = format!(
        "{NOTICE_COOKIE}={id}.{value}; HttpOnly; SameSite=Lax; Path=/; Max-Age={NOTICE_MAX_AGE}"
    );
    if secure {
        cookie.push_str("; Secure");
    }
    cookie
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
) -> RegisterOutcome {
    let Some(id) = OrganisationId::parse(id) else {
        return RegisterOutcome::NotFound;
    };
    match service(db, auth)
        .register(user, &id, &uppgifter(falt), &betalkonto(falt))
        .await
    {
        Ok(registrerad) => RegisterOutcome::Done {
            location: path(&id, &format!("/{}", registrerad.leverantor.nummer)),
            cookie: notice_cookie(
                &id,
                Besked::Registrerad {
                    handelse: registrerad.handelse.id,
                },
                secure,
            ),
        },
        Err(Error::Fields(errors)) => RegisterOutcome::Invalid(falt_fel(&id, &errors, &falt.land)),
        Err(Error::NotFound) => RegisterOutcome::NotFound,
        Err(other) => {
            // `Display` har inga uppgifter om leverantören (krav H8).
            error!(user_id = user.0, organisation_id = %id, "leverantören gick inte att registrera: {other}");
            RegisterOutcome::Failed
        }
    }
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

fn rad(leverantor: &Leverantor) -> LeverantorRad {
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
    let lista = match service.list(user, &id, &filter).await {
        Ok(lista) => lista,
        Err(Error::NotFound) => return Ok(None),
        Err(other) => return Err(failed(other)),
    };
    let tomt = lista.leverantorer.is_empty().then(|| {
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
        name: lista.organisation.name,
        rensa: (!filter.sok.is_empty()).then(|| filter_path(&id, "", filter.inaktiva)),
        sok: filter.sok,
        inaktiva: filter.inaktiva,
        totalt: lista.totalt,
        leverantorer: lista.leverantorer.iter().map(rad).collect(),
        tomt,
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
        lander: lander()
            .iter()
            .map(|land| (land.kod.to_owned(), land.namn.to_owned()))
            .collect(),
    }))
}
