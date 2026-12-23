//! Inloggning: WebAuthn, användare, engångskoder, passkeys och sessioner.
//!
//! [`Auth`] samlar allt som webben och kommandot behöver. Varje funktion som ändrar data tar
//! emot vem som gör ändringen och skriver kontots händelse i samma transaktion (krav I10).

mod passkey;
mod registration_code;
mod session;
mod user;
mod webauthn;

#[cfg(any(test, feature = "test-support"))]
pub mod soft_authenticator;

#[cfg(test)]
pub(crate) mod tests;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jiff::{SignedDuration, Timestamp, civil::Date};
use rand::{TryRng, rngs::SysRng};
use sha2::{Digest, Sha256};
use sqlx::{Sqlite, Transaction};
use webauthn_rs::prelude::{
    CreationChallengeResponse, DiscoverableAuthentication, PasskeyAuthentication,
    PasskeyRegistration, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse, Uuid,
};

use crate::Database;

pub use passkey::{PasskeyId, PasskeyInfo, RemovedPasskey};
pub use registration_code::{CodeCheck, CodeTarget, CodeTargetInfo, IssuedCode, RegistrationCode};
pub use session::{NewSession, Session};
pub use user::{Email, FieldError, Name, User, UserId};
pub use webauthn::{CeremonyError, RelyingParty, SetupError};
pub use webauthn_rs::prelude::Url;

/// Så länge en påbörjad registrering eller inloggning gäller (krav P2). Samma som webauthn-rs
/// sätter som timeout i svaret till webbläsaren.
const CEREMONY_LIFETIME: SignedDuration = SignedDuration::from_mins(5);

/// Vem som gör en ändring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Actor {
    /// En inloggad användare, eller den som just har skapat sitt konto.
    User(UserId),
    /// Den som kör servern, till exempel med `maya registration-code`.
    Operator,
}

impl Actor {
    fn id(self) -> Option<i64> {
        match self {
            Self::User(id) => Some(id.0),
            Self::Operator => None,
        }
    }
}

/// Tiden som inloggningen räknar med. Testerna kan flytta den framåt.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    offset_seconds: Arc<AtomicI64>,
    /// En hel sekund som klockan står still på, i testerna.
    frozen_at: Option<i64>,
}

impl Clock {
    /// En klocka som står still på den hela sekund då den skapas och bara går när testet
    /// flyttar den. Så kan ett test pröva en gräns på en sekund utan att sekunden hinner ticka.
    #[cfg(test)]
    pub(crate) fn frozen() -> Self {
        Self {
            offset_seconds: Arc::default(),
            frozen_at: Some(Timestamp::now().as_second()),
        }
    }

    pub fn now(&self) -> Timestamp {
        let base = match self.frozen_at {
            Some(second) => {
                Timestamp::from_second(second).expect("tiden ligger inom jiffs gränser")
            }
            None => Timestamp::now(),
        };
        base + SignedDuration::from_secs(self.offset_seconds.load(Ordering::Relaxed))
    }

    /// Nu, i hela sekunder, som tiderna i databasen.
    pub fn now_seconds(&self) -> Timestamp {
        Timestamp::from_second(self.now().as_second()).expect("tiden ligger inom jiffs gränser")
    }

    /// Flyttar klockan framåt. Bara för tester.
    pub fn advance(&self, duration: SignedDuration) {
        self.offset_seconds
            .fetch_add(duration.as_secs(), Ordering::Relaxed);
    }

    /// Flyttar klockan så att dagen i svensk tid blir `day`, med samma tid på dygnet som nu.
    /// För `MAYA_TODAY` i debug-bygget och för tester.
    pub fn moved_to(self, day: Date) -> Self {
        let now = self.now().in_tz(SWEDEN).expect("tidszonsdatan är inbyggd");
        let moved = day
            .to_datetime(now.time())
            .in_tz(SWEDEN)
            .expect("tidszonsdatan är inbyggd");
        self.advance(moved.timestamp().duration_since(now.timestamp()));
        self
    }

    /// Dagens datum i svensk tid.
    pub fn today(&self) -> Date {
        self.now()
            .in_tz(SWEDEN)
            .expect("tidszonsdatan är inbyggd")
            .date()
    }

    /// En klocka som står still på `time`. Bara för tester.
    #[cfg(test)]
    pub(crate) fn frozen_at(time: Timestamp) -> Self {
        Self {
            offset_seconds: Arc::default(),
            frozen_at: Some(time.as_second()),
        }
    }
}

/// Tidszonen för dagens datum (W7 i spec 001).
const SWEDEN: &str = "Europe/Stockholm";

/// Varför något i inloggningen inte gick.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("ogiltigt fält: {0:?}")]
    Field(FieldError),
    #[error("engångskoden gäller inte")]
    CodeInvalid,
    #[error("för många felaktiga engångskoder")]
    CodeLocked,
    #[error("registreringen eller inloggningen har gått ut")]
    Expired,
    #[error("passkeyn hör inte till något konto")]
    UnknownPasskey,
    /// Bekräftelsen gjordes med en passkey som inte hör till den inloggade användaren (O18).
    #[error("passkeyn hör inte till den inloggade användaren")]
    NotUsersPasskey,
    #[error("passkeyns signaturräknare har inte ökat, så passkeyn kan vara kopierad")]
    PossiblyCopied,
    #[error("den sista passkeyn kan inte tas bort")]
    LastPasskey,
    #[error("passkeyn finns inte")]
    PasskeyNotFound,
    #[error(transparent)]
    Ceremony(CeremonyError),
    #[error("databasen: {0}")]
    Database(#[from] sqlx::Error),
    #[error("databasen innehåller ett ogiltigt värde: {0}")]
    Corrupt(String),
}

impl From<FieldError> for AuthError {
    fn from(error: FieldError) -> Self {
        Self::Field(error)
    }
}

impl From<CeremonyError> for AuthError {
    fn from(error: CeremonyError) -> Self {
        match error {
            CeremonyError::PossiblyCopied => Self::PossiblyCopied,
            CeremonyError::NoUserHandle => Self::UnknownPasskey,
            CeremonyError::NotListed => Self::NotUsersPasskey,
            other => Self::Ceremony(other),
        }
    }
}

/// En påbörjad registrering: id:t som webbläsaren skickar tillbaka och svaret till dialogen.
#[derive(Debug)]
pub struct StartedRegistration {
    pub ceremony: String,
    pub challenge: CreationChallengeResponse,
}

/// En påbörjad inloggning.
#[derive(Debug)]
pub struct StartedLogin {
    pub ceremony: String,
    pub challenge: RequestChallengeResponse,
}

/// En påbörjad bekräftelse med den inloggade användarens passkeys (krav O10).
#[derive(Debug)]
pub struct StartedConfirm {
    pub ceremony: String,
    pub challenge: RequestChallengeResponse,
}

/// En registrerad passkey.
#[derive(Clone, Debug)]
pub struct Registered {
    pub user: User,
    pub passkey_id: PasskeyId,
    pub passkey_name: String,
    /// Om registreringen skapade kontot.
    pub new_account: bool,
    /// Om registreringen gjordes med en engångskod, och användaren då ska loggas in.
    pub with_code: bool,
}

/// En lyckad inloggning.
#[derive(Clone, Debug)]
pub struct LoggedIn {
    pub user: User,
    pub passkey_id: PasskeyId,
}

/// Vad en registrering gäller.
#[derive(Debug)]
enum RegistrationKind {
    NewAccount {
        code_id: i64,
        user_handle: Uuid,
        email: Email,
        name: Name,
    },
    CodeForUser {
        code_id: i64,
        user: UserId,
    },
    Session {
        user: UserId,
    },
}

#[derive(Debug)]
enum Ceremony {
    Registration {
        state: PasskeyRegistration,
        kind: RegistrationKind,
    },
    Login {
        state: DiscoverableAuthentication,
    },
    /// Bunden till sessionen och till begäran som bekräftas, så att webbläsaren aldrig skickar
    /// begärans värden en andra gång (krav O10).
    Confirm {
        state: PasskeyAuthentication,
        session_hash: Vec<u8>,
        request: Box<crate::oauth::AuthorizeRequest>,
    },
}

/// Inloggningen för en databas och en offentlig adress.
#[derive(Clone)]
pub struct Auth {
    db: Database,
    rp: RelyingParty,
    clock: Clock,
    ceremonies: Arc<Mutex<HashMap<String, (Timestamp, Ceremony)>>>,
    lockout: Arc<Mutex<registration_code::Lockout>>,
}

impl Auth {
    pub fn new(db: Database, public_url: &Url, clock: Clock) -> Result<Self, SetupError> {
        Ok(Self {
            db,
            rp: RelyingParty::new(public_url)?,
            clock,
            ceremonies: Arc::default(),
            lockout: Arc::default(),
        })
    }

    pub fn database(&self) -> &Database {
        &self.db
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Om det finns någon användare.
    pub async fn has_users(&self) -> Result<bool, AuthError> {
        Ok(
            sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM user_account) AS "exists!: bool""#)
                .fetch_one(self.db.read())
                .await?,
        )
    }

    /// Börjar skapa ett konto med en engångskod. Fälten och adressen kontrolleras innan
    /// webbläsarens dialog öppnas, så att ingen passkey sparas för ett konto som inte blir till.
    pub async fn start_new_account(
        &self,
        code: &str,
        name: &str,
        email: &str,
    ) -> Result<StartedRegistration, AuthError> {
        let check = self.check_registration_code(code).await?;
        if check.target != CodeTargetInfo::NewAccount {
            return Err(AuthError::CodeInvalid);
        }
        let name = Name::parse(name)?;
        let email = Email::parse(email)?;
        if user::by_email(self.db.read(), &email).await?.is_some() {
            return Err(FieldError::EmailTaken.into());
        }
        let user_handle = Uuid::new_v4();
        let (challenge, state) =
            self.rp
                .start_registration(user_handle, email.as_str(), name.as_str(), Vec::new())?;
        let kind = RegistrationKind::NewAccount {
            code_id: check.id,
            user_handle,
            email,
            name,
        };
        Ok(self.registration_started(challenge, state, kind))
    }

    /// Börjar lägga till en passkey hos användaren som koden gäller.
    pub async fn start_code_passkey(&self, code: &str) -> Result<StartedRegistration, AuthError> {
        let check = self.check_registration_code(code).await?;
        let CodeTargetInfo::User(user) = check.target else {
            return Err(AuthError::CodeInvalid);
        };
        let kind = RegistrationKind::CodeForUser {
            code_id: check.id,
            user: user.id,
        };
        self.start_passkey_for(&user, kind).await
    }

    /// Börjar lägga till en passkey för en inloggad användare.
    pub async fn start_session_passkey(
        &self,
        user: UserId,
    ) -> Result<StartedRegistration, AuthError> {
        let found = user::by_id(self.db.read(), user)
            .await?
            .ok_or(AuthError::Corrupt(format!(
                "användaren {} finns inte",
                user.0
            )))?;
        self.start_passkey_for(&found, RegistrationKind::Session { user })
            .await
    }

    async fn start_passkey_for(
        &self,
        user: &User,
        kind: RegistrationKind,
    ) -> Result<StartedRegistration, AuthError> {
        let exclude = passkey::credential_ids(self.db.read(), user.id).await?;
        let (challenge, state) =
            self.rp
                .start_registration(user.user_handle, &user.email, &user.name, exclude)?;
        Ok(self.registration_started(challenge, state, kind))
    }

    fn registration_started(
        &self,
        challenge: CreationChallengeResponse,
        state: PasskeyRegistration,
        kind: RegistrationKind,
    ) -> StartedRegistration {
        let ceremony = self.remember(Ceremony::Registration { state, kind });
        StartedRegistration {
            ceremony,
            challenge,
        }
    }

    /// Sparar passkeyn som webbläsaren skapade. Ett nytt konto, dess passkey och att koden
    /// förbrukas sparas i samma transaktion (krav P3). `user_agent` ger passkeyns namn.
    pub async fn finish_registration(
        &self,
        ceremony: &str,
        credential: &RegisterPublicKeyCredential,
        user_agent: &str,
    ) -> Result<Registered, AuthError> {
        let Ceremony::Registration { state, kind } = self.take(ceremony)? else {
            return Err(AuthError::Expired);
        };
        let passkey = self.rp.finish_registration(credential, &state)?;
        let now = self.clock.now_seconds();
        let mut tx = self.db.begin_write().await?;

        let (user, with_code, new_account) = match kind {
            RegistrationKind::NewAccount {
                code_id,
                user_handle,
                email,
                name,
            } => {
                registration_code::ensure_usable(&mut tx, code_id, None, now).await?;
                let user = user::insert(&mut tx, user_handle, &email, &name, now).await?;
                event(
                    &mut tx,
                    now,
                    Event::new("account_created", user.id, Actor::User(user.id)),
                )
                .await?;
                (user, Some(code_id), true)
            }
            RegistrationKind::CodeForUser { code_id, user } => {
                registration_code::ensure_usable(&mut tx, code_id, Some(user), now).await?;
                (
                    user::by_id(&mut *tx, user)
                        .await?
                        .ok_or(AuthError::CodeInvalid)?,
                    Some(code_id),
                    false,
                )
            }
            RegistrationKind::Session { user } => (
                user::by_id(&mut *tx, user)
                    .await?
                    .ok_or(AuthError::Corrupt(format!(
                        "användaren {} finns inte",
                        user.0
                    )))?,
                None,
                false,
            ),
        };

        let actor = Actor::User(user.id);
        let name = passkey::unique_name(
            &passkey::base_name(user_agent),
            &passkey::names(&mut *tx, user.id).await?,
        );
        let passkey_id = passkey::insert(&mut tx, user.id, &passkey, &name, now).await?;
        let mut added = Event::new("passkey_added", user.id, actor);
        added.passkey = Some((passkey_id, name.clone()));
        added.via = Some(if with_code.is_some() {
            "registration_code"
        } else {
            "session"
        });
        added.code = with_code;
        event(&mut tx, now, added).await?;
        if let Some(code_id) = with_code {
            registration_code::mark_used(&mut tx, code_id, now).await?;
            let mut used = Event::new("registration_code_used", user.id, actor);
            used.code = Some(code_id);
            event(&mut tx, now, used).await?;
        }
        tx.commit().await?;

        Ok(Registered {
            user,
            passkey_id,
            passkey_name: name,
            new_account,
            with_code: with_code.is_some(),
        })
    }

    /// Börjar en inloggning utan användare (krav I1).
    pub fn start_login(&self) -> Result<StartedLogin, AuthError> {
        let (challenge, state) = self.rp.start_login()?;
        let ceremony = self.remember(Ceremony::Login { state });
        Ok(StartedLogin {
            ceremony,
            challenge,
        })
    }

    /// Kontrollerar inloggningen och skapar en ny session. En gammal token från samma
    /// webbläsare raderas (krav I6).
    pub async fn finish_login(
        &self,
        ceremony: &str,
        credential: &PublicKeyCredential,
        persistent: bool,
        replaces: Option<&str>,
    ) -> Result<(LoggedIn, NewSession), AuthError> {
        let Ceremony::Login { state } = self.take(ceremony)? else {
            return Err(AuthError::Expired);
        };
        let (user_handle, credential_id) = self.rp.identify(credential)?;
        let Some((user, passkey_id, mut stored)) =
            passkey::for_login(self.db.read(), user_handle, &credential_id).await?
        else {
            // Passkeyn kan vara borttagen fast den finns kvar på enheten (krav I9).
            let user_id = user::by_handle(self.db.read(), user_handle)
                .await?
                .map(|user| user.id.0);
            tracing::info!(user_id, "misslyckad inloggning: okänd passkey");
            return Err(AuthError::UnknownPasskey);
        };
        let result = self
            .rp
            .finish_login(credential, state, &stored)
            .map_err(|error| {
                if matches!(error, CeremonyError::PossiblyCopied) {
                    tracing::warn!(
                        user_id = user.id.0,
                        passkey_id = passkey_id.0,
                        "inloggningen stoppades: passkeyns signaturräknare har inte ökat, den kan vara kopierad"
                    );
                } else {
                    tracing::info!(
                        user_id = user.id.0,
                        passkey_id = passkey_id.0,
                        "misslyckad inloggning: {error}"
                    );
                }
                AuthError::from(error)
            })?;
        stored.update_credential(&result);

        let now = self.clock.now_seconds();
        let mut tx = self.db.begin_write().await?;
        passkey::record_use(&mut tx, passkey_id, &stored, now).await?;
        if let Some(old) = replaces {
            session::delete(&mut tx, old).await?;
        }
        let session = session::insert(&mut tx, user.id, passkey_id, persistent, now).await?;
        tx.commit().await?;
        Ok((LoggedIn { user, passkey_id }, session))
    }

    /// Börjar en bekräftelse av `request` med passkeys som hör till användaren i `session`
    /// (krav O10 och O18).
    pub(crate) async fn start_confirm(
        &self,
        session: &Session,
        request: crate::oauth::AuthorizeRequest,
    ) -> Result<StartedConfirm, AuthError> {
        let passkeys: Vec<_> = passkey::for_confirm(self.db.read(), session.user.id)
            .await?
            .into_iter()
            .map(|(_, passkey)| passkey)
            .collect();
        let (challenge, state) = self.rp.start_confirm(&passkeys)?;
        let ceremony = self.remember(Ceremony::Confirm {
            state,
            session_hash: session.token_hash.clone(),
            request: Box::new(request),
        });
        Ok(StartedConfirm {
            ceremony,
            challenge,
        })
    }

    /// Kontrollerar bekräftelsen och svarar med passkeyn och begäran ur tillståndet. Räknaren
    /// och senast använd sparas som vid en inloggning (krav O18 och P6). En ceremoni från en
    /// annan session räknas som okänd.
    pub(crate) async fn finish_confirm(
        &self,
        session: &Session,
        ceremony: &str,
        credential: &PublicKeyCredential,
    ) -> Result<(PasskeyId, crate::oauth::AuthorizeRequest), AuthError> {
        let Ceremony::Confirm {
            state,
            session_hash,
            request,
        } = self.take(ceremony)?
        else {
            return Err(AuthError::Expired);
        };
        if session_hash != session.token_hash {
            return Err(AuthError::Expired);
        }
        let user_id = session.user.id.0;
        let result = self.rp.finish_confirm(credential, &state).map_err(|error| {
            match &error {
                CeremonyError::PossiblyCopied => tracing::warn!(
                    user_id,
                    "bekräftelsen stoppades: passkeyns signaturräknare har inte ökat, den kan vara kopierad"
                ),
                CeremonyError::NotListed => {
                    tracing::info!(user_id, "bekräftelsen nekades: en annan användares passkey");
                }
                other => tracing::info!(user_id, "misslyckad bekräftelse: {other}"),
            }
            AuthError::from(error)
        })?;
        let Some((passkey_id, mut stored)) = passkey::for_confirm(self.db.read(), session.user.id)
            .await?
            .into_iter()
            .find(|(_, passkey)| passkey.cred_id() == result.cred_id())
        else {
            // Passkeyn togs bort under bekräftelsen.
            return Err(AuthError::NotUsersPasskey);
        };
        stored.update_credential(&result);
        let now = self.clock.now_seconds();
        let mut tx = self.db.begin_write().await?;
        passkey::record_use(&mut tx, passkey_id, &stored, now).await?;
        tx.commit().await?;
        Ok((passkey_id, *request))
    }

    /// Skapar en kort session direkt efter en registrering med engångskod (krav W13).
    pub async fn create_session(
        &self,
        registered: &Registered,
        replaces: Option<&str>,
    ) -> Result<NewSession, AuthError> {
        let now = self.clock.now_seconds();
        let mut tx = self.db.begin_write().await?;
        if let Some(old) = replaces {
            session::delete(&mut tx, old).await?;
        }
        let session = session::insert(
            &mut tx,
            registered.user.id,
            registered.passkey_id,
            false,
            now,
        )
        .await?;
        tx.commit().await?;
        Ok(session)
    }

    /// Sparar tillståndet för en ceremoni under ett nytt slumpat id.
    fn remember(&self, ceremony: Ceremony) -> String {
        let id = random_token(16);
        let now = self.clock.now();
        let mut ceremonies = self.ceremonies.lock().expect("ingen panik med låset");
        ceremonies.retain(|_, (started, _)| now - *started <= CEREMONY_LIFETIME);
        ceremonies.insert(id.clone(), (now, ceremony));
        id
    }

    /// Tar ut tillståndet, så att det bara kan användas en gång.
    fn take(&self, id: &str) -> Result<Ceremony, AuthError> {
        let (started, ceremony) = self
            .ceremonies
            .lock()
            .expect("ingen panik med låset")
            .remove(id)
            .ok_or(AuthError::Expired)?;
        if self.clock.now() - started > CEREMONY_LIFETIME {
            return Err(AuthError::Expired);
        }
        Ok(ceremony)
    }
}

/// En rad i `account_event`.
struct Event {
    kind: &'static str,
    user: Option<UserId>,
    actor: Actor,
    passkey: Option<(PasskeyId, String)>,
    via: Option<&'static str>,
    code: Option<i64>,
}

impl Event {
    fn new(kind: &'static str, user: UserId, actor: Actor) -> Self {
        Self {
            kind,
            user: Some(user),
            actor,
            passkey: None,
            via: None,
            code: None,
        }
    }
}

async fn event(
    tx: &mut Transaction<'static, Sqlite>,
    now: Timestamp,
    event: Event,
) -> Result<(), AuthError> {
    let at = db_time(now);
    let user = event.user.map(|user| user.0);
    let actor = event.actor.id();
    let (passkey_id, passkey_name) = event
        .passkey
        .map(|(id, name)| (Some(id.0), Some(name)))
        .unwrap_or_default();
    sqlx::query!(
        "INSERT INTO account_event
             (at, kind, user_id, actor_id, passkey_id, passkey_name, via, registration_code_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        at,
        event.kind,
        user,
        actor,
        passkey_id,
        passkey_name,
        event.via,
        event.code,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// En tid som databasen sparar den: UTC med hela sekunder, till exempel `2026-12-20T14:32:07Z`.
pub(crate) fn db_time(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

pub(crate) fn parse_time(text: &str) -> Result<Timestamp, AuthError> {
    text.parse()
        .map_err(|_| AuthError::Corrupt(format!("ogiltig tid {text:?}")))
}

pub(crate) fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

/// `bytes` slumpade byte från operativsystemet, i base64url utan utfyllnad.
pub(crate) fn random_token(bytes: usize) -> String {
    URL_SAFE_NO_PAD.encode(random_bytes(bytes))
}

fn random_bytes(count: usize) -> Vec<u8> {
    let mut bytes = vec![0; count];
    SysRng
        .try_fill_bytes(&mut bytes)
        .expect("operativsystemets slumpkälla svarar inte");
    bytes
}

#[cfg(test)]
fn base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
