//! Godkännandet av en AI-klient i webben: sidan "Ge tillgång" och bekräftelsen med passkey
//! (krav O5–O11, O18 och O19).
//!
//! Server functions under `/api/oauth/` kräver session, som allt under `/api/` (krav S18).

use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use webauthn_rs_proto::PublicKeyCredential;

use crate::auth::{
    LoginStart, Problem, UserView, browser,
    messages::{Notice, Place, dialog_notice, problem_notice},
};

#[cfg(feature = "ssr")]
mod server;

/// Vad `/oauth/authorize` visar för en begäran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthorizeView {
    /// Begäran gäller: sidan "Ge tillgång".
    Ready(GrantView),
    /// Klienten eller adressen är okänd: felsidan, utan att webbläsaren skickas vidare (O6).
    Invalid,
    /// Felet skickas till klienten på den här adressen (O7).
    Redirect(String),
}

/// Uppgifterna på sidan "Ge tillgång" (krav W42, W43 och W51).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantView {
    pub user: UserView,
    /// Namnet som klienten uppgav, rensat enligt C4.
    pub client_name: Option<String>,
    /// Värden som svaret skickas till, i ASCII-form.
    pub redirect_host: String,
    /// Om svaret skickas till den här datorn.
    pub loopback: bool,
    /// Begärans värden, för formuläret "Avbryt" (O19).
    pub fields: Vec<(String, String)>,
    /// Sidans adress med samma begäran, för `next` i "Byt konto" (W52).
    pub next: String,
    /// Om begäran gäller `read propose` (krav W82 i spec 006).
    pub propose: bool,
    /// Om användaren redan har en tillgång med bara `read` för samma client id (krav W82).
    pub reads_already: bool,
}

impl GrantView {
    /// Ingressen, som följer begärans scope (krav W82).
    pub fn lead(&self) -> String {
        if !self.propose {
            return "Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan inte ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder.".to_owned();
        }
        let lead = "Programmet kan läsa alla dina företag i Maya, även dem du registrerar senare, och Mayas systemstatus. Det kan också föreslå ändringar, som du godkänner eller avvisar i Maya. I den här versionen gäller det kontoplanen och leverantörerna. Det kan inte själv ändra något. Det programmet läser lämnar Maya och kan skickas till AI-tjänsten som programmet använder.";
        if self.reads_already {
            format!(
                "Programmet har redan tillgång att läsa. Nu ber det om att också få föreslå ändringar. {lead}"
            )
        } else {
            lead.to_owned()
        }
    }
}

/// Kortet "AI-klienter" på `/konto` (krav W47).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiClientsView {
    pub grants: Vec<GrantRowView>,
    /// `<issuer>/mcp`, för kortets fot.
    pub mcp_url: String,
}

/// Ett godkännande som gäller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRowView {
    pub id: i64,
    /// `None` för ett program utan namn.
    pub client_name: Option<String>,
    /// Svensk tid till minuten.
    pub created_at: String,
    pub last_used_at: Option<String>,
    /// `None` om passkeyn är borttagen.
    pub passkey_name: Option<String>,
    /// Om tillgången har `propose` (krav W83 i spec 006).
    pub propose: bool,
}

impl GrantRowView {
    /// Namnet som kortet visar (krav W47).
    pub fn name(&self) -> String {
        self.client_name
            .clone()
            .unwrap_or_else(|| "Namnlöst program".to_owned())
    }

    /// Kommentaren under namnet, som följer tillgångens scope (krav W83).
    pub fn note(&self) -> String {
        let can = if self.propose {
            "Kan läsa och föreslå ändringar."
        } else {
            "Kan läsa, inte ändra."
        };
        match &self.passkey_name {
            Some(passkey) => format!("{can} Fick tillgång med passkeyn {passkey}."),
            None => can.to_owned(),
        }
    }

    /// Texten i dialogen "Koppla från" (krav W48 i spec 004 och W83).
    pub fn disconnect_text(&self) -> &'static str {
        if self.propose {
            "Programmet kan inte längre läsa eller föreslå något i Maya. Förslag som det har lämnat ligger kvar tills du godkänner eller avvisar dem."
        } else {
            "Programmet kan inte längre läsa något i Maya. Vill du använda det igen loggar du in från programmet på nytt."
        }
    }
}

/// Den inloggade användarens godkännanden som gäller, med den senast givna först.
#[server(prefix = "/api/oauth", endpoint = "grants", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn ai_clients() -> Result<AiClientsView, ServerFnError> {
    server::ai_clients().await
}

/// Kopplar från ett program (krav W48). Svarar med programmets namn, om det har något.
#[server(prefix = "/api/oauth", endpoint = "disconnect", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn disconnect(id: i64) -> Result<Option<String>, ServerFnError> {
    server::disconnect(id).await
}

/// Kontrollerar begäran i `query`, som den står i adressen, och svarar med vad sidan visar.
#[server(prefix = "/api/oauth", endpoint = "request", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn authorize_request(query: String) -> Result<AuthorizeView, ServerFnError> {
    server::authorize_request(query).await
}

/// Kontrollerar begäran på nytt och börjar bekräftelsen med passkey (krav O10).
#[server(prefix = "/api/oauth", endpoint = "start", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn start_grant(query: String) -> Result<LoginStart, ServerFnError> {
    server::start_grant(query).await
}

/// Kontrollerar passkeyn och svarar med klientens adress med `code`, `state` och `iss`.
/// Begärans värden kommer ur tillståndet, aldrig härifrån (krav O10).
#[server(prefix = "/api/oauth", endpoint = "finish", client = crate::auth::client::AuthClient, input = server_fn::codec::Json)]
pub async fn finish_grant(
    ceremony: String,
    credential: PublicKeyCredential,
) -> Result<String, ServerFnError> {
    server::finish_grant(ceremony, credential).await
}

/// Ger tillgång med en passkey och svarar med adressen att gå till (krav O10 och W55).
/// `email` är den inloggade användarens, för texten om en annan användares passkey.
pub async fn give_access(query: String, email: &str) -> Result<String, Notice> {
    let notice = |error: &ServerFnError| grant_notice(Problem::of(error), email);
    let started = start_grant(query).await.map_err(|error| notice(&error))?;
    let credential = browser::get(started.challenge)
        .await
        .map_err(|error| dialog_notice(Place::Grant, &error))?;
    finish_grant(started.ceremony, credential)
        .await
        .map_err(|error| notice(&error))
}

/// Meddelandet för ett fel från servern i bekräftelsen (krav W55).
pub fn grant_notice(problem: Problem, email: &str) -> Notice {
    match problem {
        Problem::NotUsersPasskey => Notice::danger(format!(
            "Passkeyn hör inte till kontot {email}. Välj en passkey för kontot under Inloggad som, eller byt konto."
        )),
        other => problem_notice(Place::Grant, other),
    }
}
