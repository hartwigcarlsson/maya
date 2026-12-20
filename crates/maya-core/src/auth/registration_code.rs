//! Engångskoder: form, inläsning, giltighet och spärren mot gissning.

use std::{collections::VecDeque, fmt};

use jiff::{SignedDuration, Timestamp};
use sqlx::{Sqlite, Transaction};
use tracing::warn;

use super::{
    Actor, Auth, AuthError, Event, FieldError, User, UserId, db_time, event, parse_time,
    random_bytes, sha256, user,
};

/// Crockford base32, utan I, L, O och U (krav K1).
const ALPHABET: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const LENGTH: usize = 12;
const LIFETIME: SignedDuration = SignedDuration::from_mins(60);
/// Tio felaktiga koder inom 15 minuter spärrar alla koder i 15 minuter (krav K7).
const LOCKOUT_FAILURES: usize = 10;
const LOCKOUT_WINDOW: SignedDuration = SignedDuration::from_mins(15);

/// En engångskod med 60 slumpade bitar. Visas i grupper om fyra: `7KQM-4XPD-R2HT`.
#[derive(Clone, PartialEq, Eq)]
pub struct RegistrationCode(String);

impl RegistrationCode {
    pub fn generate() -> Self {
        // 8 byte ger 64 bitar, och de 60 lägsta används.
        let bits = u64::from_le_bytes(random_bytes(8).try_into().expect("8 byte"));
        let alphabet = ALPHABET.as_bytes();
        let code = (0..LENGTH)
            .map(|i| char::from(alphabet[((bits >> (5 * i)) & 0x1f) as usize]))
            .collect();
        Self(code)
    }

    /// Läser en inskriven kod. Gemener, mellanslag och bindestreck spelar ingen roll, och O läses
    /// som 0 och I och L som 1.
    pub fn parse(input: &str) -> Option<Self> {
        let code: String = input
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            })
            .collect();
        (code.chars().count() == LENGTH && code.chars().all(|c| ALPHABET.contains(c)))
            .then_some(Self(code))
    }

    /// De tolv tecknen utan bindestreck. Det är dem som hashas.
    pub fn canonical(&self) -> &str {
        &self.0
    }

    fn hash(&self) -> Vec<u8> {
        sha256(self.0.as_bytes())
    }
}

impl fmt::Display for RegistrationCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (a, rest) = self.0.split_at(4);
        let (b, c) = rest.split_at(4);
        write!(f, "{a}-{b}-{c}")
    }
}

// Koden ska inte hamna i en logg av misstag.
impl fmt::Debug for RegistrationCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RegistrationCode(..)")
    }
}

/// Vad en ny kod ska gälla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeTarget {
    NewAccount,
    User(UserId),
}

/// Vad en giltig kod gäller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeTargetInfo {
    NewAccount,
    User(User),
}

/// En ny kod och när den slutar gälla.
#[derive(Debug)]
pub struct IssuedCode {
    pub code: RegistrationCode,
    pub expires_at: Timestamp,
}

/// En kod som gäller.
#[derive(Debug)]
pub struct CodeCheck {
    pub(super) id: i64,
    pub code: RegistrationCode,
    pub target: CodeTargetInfo,
    pub expires_at: Timestamp,
}

/// Felaktiga koder de senaste 15 minuterna, och när en spärr upphör. Ligger i minnet, så att
/// en omstart häver spärren.
#[derive(Debug, Default)]
pub(super) struct Lockout {
    failures: VecDeque<Timestamp>,
    locked_until: Option<Timestamp>,
}

impl Lockout {
    fn is_locked(&self, now: Timestamp) -> bool {
        self.locked_until.is_some_and(|until| now < until)
    }

    /// Räknar ett fel. Svarar `true` om felet gav en spärr.
    fn fail(&mut self, now: Timestamp) -> bool {
        self.failures.push_back(now);
        while self
            .failures
            .front()
            .is_some_and(|first| now - *first >= LOCKOUT_WINDOW)
        {
            self.failures.pop_front();
        }
        if self.failures.len() >= LOCKOUT_FAILURES {
            self.failures.clear();
            self.locked_until = Some(now + LOCKOUT_WINDOW);
            return true;
        }
        false
    }
}

impl Auth {
    /// Skapar en kod. En ny kod för en användare gör användarens tidigare oanvända koder
    /// ogiltiga (krav K6).
    pub async fn create_registration_code(
        &self,
        target: CodeTarget,
        actor: Actor,
    ) -> Result<IssuedCode, AuthError> {
        let code = RegistrationCode::generate();
        let now = self.clock.now_seconds();
        let expires_at = now + LIFETIME;
        let (hash, created, expires) = (code.hash(), db_time(now), db_time(expires_at));
        let user = match target {
            CodeTarget::NewAccount => None,
            CodeTarget::User(user) => Some(user),
        };
        let user_id = user.map(|user| user.0);

        let mut tx = self.db.begin_write().await?;
        if let Some(user_id) = user_id {
            sqlx::query!(
                "UPDATE registration_code SET revoked_at = ?
                 WHERE user_id = ? AND used_at IS NULL AND revoked_at IS NULL",
                created,
                user_id
            )
            .execute(&mut *tx)
            .await?;
        }
        let code_id = sqlx::query_scalar!(
            "INSERT INTO registration_code (code_hash, user_id, created_at, expires_at)
             VALUES (?, ?, ?, ?) RETURNING id",
            hash,
            user_id,
            created,
            expires
        )
        .fetch_one(&mut *tx)
        .await?;
        event(
            &mut tx,
            now,
            Event {
                kind: "registration_code_created",
                user,
                actor,
                passkey: None,
                via: None,
                code: Some(code_id),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(IssuedCode { code, expires_at })
    }

    /// Kontrollerar en inskriven kod. Ett fel räknas mot spärren i K7.
    pub async fn check_registration_code(&self, input: &str) -> Result<CodeCheck, AuthError> {
        if input.chars().all(|c| c.is_whitespace() || c == '-') {
            return Err(FieldError::CodeMissing.into());
        }
        let now = self.clock.now();
        if self.lockout().is_locked(now) {
            return Err(AuthError::CodeLocked);
        }
        let found = match RegistrationCode::parse(input) {
            Some(code) => self.usable_code(code).await?,
            None => None,
        };
        match found {
            Some(check) => Ok(check),
            None => {
                if self.lockout().fail(now) {
                    warn!(
                        "{LOCKOUT_FAILURES} felaktiga engångskoder inom {} minuter. Alla koder avvisas i {} minuter",
                        LOCKOUT_WINDOW.as_mins(),
                        LOCKOUT_WINDOW.as_mins()
                    );
                }
                Err(AuthError::CodeInvalid)
            }
        }
    }

    async fn usable_code(&self, code: RegistrationCode) -> Result<Option<CodeCheck>, AuthError> {
        let (hash, now) = (code.hash(), db_time(self.clock.now()));
        let Some(row) = sqlx::query!(
            "SELECT id, user_id, expires_at FROM registration_code
             WHERE code_hash = ? AND used_at IS NULL AND revoked_at IS NULL AND expires_at > ?",
            hash,
            now
        )
        .fetch_optional(self.db.read())
        .await?
        else {
            return Ok(None);
        };
        let target = match row.user_id {
            None => CodeTargetInfo::NewAccount,
            Some(id) => {
                CodeTargetInfo::User(user::by_id(self.db.read(), UserId(id)).await?.ok_or(
                    AuthError::Corrupt(format!("koden {} gäller ingen användare", row.id)),
                )?)
            }
        };
        Ok(Some(CodeCheck {
            id: row.id,
            code,
            target,
            expires_at: parse_time(&row.expires_at)?,
        }))
    }

    fn lockout(&self) -> std::sync::MutexGuard<'_, Lockout> {
        self.lockout.lock().expect("ingen panik med låset")
    }
}

/// Kontrollerar i transaktionen att koden fortfarande gäller, och för rätt användare.
pub(super) async fn ensure_usable(
    tx: &mut Transaction<'static, Sqlite>,
    code_id: i64,
    user: Option<UserId>,
    now: Timestamp,
) -> Result<(), AuthError> {
    let (now, user) = (db_time(now), user.map(|user| user.0));
    let usable = sqlx::query_scalar!(
        r#"SELECT EXISTS (
               SELECT 1 FROM registration_code
               WHERE id = ? AND user_id IS ? AND used_at IS NULL AND revoked_at IS NULL
                 AND expires_at > ?
           ) AS "usable!: bool""#,
        code_id,
        user,
        now
    )
    .fetch_one(&mut **tx)
    .await?;
    if usable {
        Ok(())
    } else {
        Err(AuthError::CodeInvalid)
    }
}

pub(super) async fn mark_used(
    tx: &mut Transaction<'static, Sqlite>,
    code_id: i64,
    now: Timestamp,
) -> Result<(), AuthError> {
    let now = db_time(now);
    sqlx::query!(
        "UPDATE registration_code SET used_at = ? WHERE id = ?",
        now,
        code_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::Row;

    use super::*;
    use crate::auth::tests::{Setup, close, minutes};

    #[test]
    fn code_format_is_crockford_base32_in_groups() {
        for _ in 0..100 {
            let code = RegistrationCode::generate().to_string();
            assert_eq!(code.len(), 14, "{code}");
            let groups: Vec<&str> = code.split('-').collect();
            assert_eq!(groups.len(), 3, "{code}");
            for group in groups {
                assert_eq!(group.len(), 4, "{code}");
                assert!(group.chars().all(|c| ALPHABET.contains(c)), "{code}");
            }
        }
    }

    #[test]
    fn code_format_input_is_forgiving() {
        let parse = |input| RegistrationCode::parse(input).map(|code| code.to_string());

        assert_eq!(parse("7kqm 4xpd r2ht").as_deref(), Some("7KQM-4XPD-R2HT"));
        assert_eq!(parse(" 7KQM-4XPD-R2HT ").as_deref(), Some("7KQM-4XPD-R2HT"));
        assert_eq!(parse("OIL0-oilo-0000").as_deref(), Some("0110-0110-0000"));
        for wrong in [
            "7KQM-4XPD-R2H",
            "7KQM-4XPD-R2HTX",
            "7KQM-4XPD-R2HU",
            "7KQM_4XPD_R2HT",
        ] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }

    #[tokio::test]
    async fn code_use_creates_one_account() {
        let setup = Setup::new().await;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let check = setup
            .auth
            .check_registration_code(&code.code.to_string())
            .await
            .unwrap();
        assert_eq!(check.target, CodeTargetInfo::NewAccount);
        assert_eq!(check.expires_at, code.expires_at);

        let started = setup
            .auth
            .start_new_account(&code.code.to_string(), "Anna Andersson", "anna@example.se")
            .await
            .unwrap();
        setup.finish(started, &mut setup.device()).await.unwrap();

        let error = setup
            .auth
            .check_registration_code(&code.code.to_string())
            .await
            .unwrap_err();
        assert!(matches!(error, AuthError::CodeInvalid), "{error}");
    }

    #[tokio::test]
    async fn code_use_ends_after_60_minutes() {
        let setup = Setup::new().await;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        assert!(close(code.expires_at, setup.clock.now() + minutes(60)));

        setup.advance(minutes(59));
        assert!(
            setup
                .auth
                .check_registration_code(&code.code.to_string())
                .await
                .is_ok()
        );
        setup.advance(minutes(1));
        let error = setup
            .auth
            .check_registration_code(&code.code.to_string())
            .await
            .unwrap_err();
        assert!(matches!(error, AuthError::CodeInvalid), "{error}");
    }

    #[tokio::test]
    async fn code_use_for_a_user_cannot_create_an_account() {
        let setup = Setup::new().await;
        let anna = setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna@example.se")
            .await
            .user;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::User(anna.id), Actor::Operator)
            .await
            .unwrap();

        let check = setup
            .auth
            .check_registration_code(&code.code.to_string())
            .await
            .unwrap();
        assert_eq!(check.target, CodeTargetInfo::User(anna.clone()));
        let error = setup
            .auth
            .start_new_account(&code.code.to_string(), "Bo Berg", "bo@example.se")
            .await
            .unwrap_err();
        assert!(matches!(error, AuthError::CodeInvalid), "{error}");

        // Koden ger användaren en passkey till, men inget nytt konto.
        let started = setup
            .auth
            .start_code_passkey(&code.code.to_string())
            .await
            .unwrap();
        let registered = setup.finish(started, &mut setup.device()).await.unwrap();
        assert!(!registered.new_account);
        assert_eq!(registered.user.id, anna.id);
        assert_eq!(setup.count("user_account").await, 1);
        assert_eq!(setup.count("passkey").await, 2);

        // En kod för ett nytt konto ger ingen passkey till någon befintlig användare.
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let error = setup
            .auth
            .start_code_passkey(&code.code.to_string())
            .await
            .unwrap_err();
        assert!(matches!(error, AuthError::CodeInvalid), "{error}");
    }

    #[tokio::test]
    async fn code_use_new_code_replaces_the_old_one() {
        let setup = Setup::new().await;
        let anna = setup
            .create_account(&mut setup.device(), "Anna Andersson", "anna@example.se")
            .await
            .user;
        let old = setup
            .auth
            .create_registration_code(CodeTarget::User(anna.id), Actor::Operator)
            .await
            .unwrap();
        let new = setup
            .auth
            .create_registration_code(CodeTarget::User(anna.id), Actor::Operator)
            .await
            .unwrap();

        assert!(matches!(
            setup
                .auth
                .check_registration_code(&old.code.to_string())
                .await,
            Err(AuthError::CodeInvalid)
        ));
        assert!(
            setup
                .auth
                .check_registration_code(&new.code.to_string())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn code_use_only_the_hash_is_stored() {
        let setup = Setup::new().await;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();

        let rows = sqlx::query("SELECT * FROM registration_code")
            .fetch_all(setup.auth.database().read())
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        let hash: Vec<u8> = rows[0].get("code_hash");
        assert_eq!(hash, sha256(code.code.canonical().as_bytes()));
        let dump = format!("{:?}", rows[0].columns());
        for column in 0..rows[0].len() {
            let value: Option<String> = rows[0].try_get(column).ok().flatten();
            let value = value.unwrap_or_default();
            assert!(
                !value.contains(code.code.canonical()) && !value.contains(&code.code.to_string()),
                "koden står i klartext i {dump}"
            );
        }
    }

    #[tokio::test]
    async fn code_lockout_after_ten_failures() {
        let setup = Setup::new().await;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let wrong = RegistrationCode::generate().to_string();

        for _ in 0..9 {
            setup.advance(minutes(1));
            let error = setup
                .auth
                .check_registration_code(&wrong)
                .await
                .unwrap_err();
            assert!(matches!(error, AuthError::CodeInvalid), "{error}");
        }
        assert!(
            setup
                .auth
                .check_registration_code(&code.code.to_string())
                .await
                .is_ok()
        );
        let error = setup.auth.check_registration_code("fel").await.unwrap_err();
        assert!(matches!(error, AuthError::CodeInvalid), "{error}");

        // Tio fel inom 15 minuter: också den giltiga koden nekas.
        for input in [wrong.as_str(), &code.code.to_string()] {
            let error = setup.auth.check_registration_code(input).await.unwrap_err();
            assert!(matches!(error, AuthError::CodeLocked), "{error}");
        }
        let error = setup
            .auth
            .start_new_account(&code.code.to_string(), "Anna Andersson", "anna@example.se")
            .await
            .unwrap_err();
        assert!(matches!(error, AuthError::CodeLocked), "{error}");

        setup.advance(minutes(14));
        assert!(matches!(
            setup
                .auth
                .check_registration_code(&code.code.to_string())
                .await,
            Err(AuthError::CodeLocked)
        ));
        setup.advance(minutes(1));
        assert!(
            setup
                .auth
                .check_registration_code(&code.code.to_string())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn code_lockout_counts_only_the_last_15_minutes() {
        let setup = Setup::new().await;
        let code = setup
            .auth
            .create_registration_code(CodeTarget::NewAccount, Actor::Operator)
            .await
            .unwrap();
        let wrong = RegistrationCode::generate().to_string();

        for _ in 0..10 {
            let _ = setup.auth.check_registration_code(&wrong).await;
            setup.advance(minutes(2));
        }

        assert!(
            setup
                .auth
                .check_registration_code(&code.code.to_string())
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn code_use_empty_input_is_a_field_error() {
        let setup = Setup::new().await;

        let error = setup
            .auth
            .check_registration_code("  - ")
            .await
            .unwrap_err();

        assert!(
            matches!(error, AuthError::Field(FieldError::CodeMissing)),
            "{error}"
        );
    }
}
