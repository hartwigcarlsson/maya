//! WebAuthn ovanpå webauthn-rs: inställningarna och början och slutet på varje ceremoni.
//!
//! Två saker i svaren till webbläsaren skiljer sig från vad webauthn-rs ger som standard:
//! registreringen kräver en discoverable credential (krav P1), och inloggningen öppnar
//! webbläsarens dialog i stället för autofill (krav I1).
//!
//! Bekräftelsen när en AI-klient får tillgång (krav O18) är en inloggning med en känd användare:
//! bara hennes passkeys står i `allowCredentials`.

use webauthn_rs::prelude::{
    AuthenticationResult, CreationChallengeResponse, CredentialID, DiscoverableAuthentication,
    Passkey, PasskeyAuthentication, PasskeyRegistration, PublicKeyCredential,
    RegisterPublicKeyCredential, RequestChallengeResponse, Url, Uuid, Webauthn, WebauthnBuilder,
    WebauthnError,
};
use webauthn_rs_proto::{ResidentKeyRequirement, UserVerificationPolicy};

/// Namnet som passkey-dialogen visar för tjänsten.
const RP_NAME: &str = "Maya";

/// Varför inställningarna inte gick att bygga.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("adressen {0} har inget värdnamn")]
    NoHost(Url),
    #[error("WebAuthn går inte att ställa in för {url}: {source}")]
    Webauthn { url: Url, source: WebauthnError },
}

/// Varför en registrering eller inloggning inte gick igenom.
#[derive(Debug, thiserror::Error)]
pub enum CeremonyError {
    /// Signaturräknaren har inte ökat, så passkeyn kan vara kopierad (krav P6).
    #[error("passkeyns signaturräknare har inte ökat")]
    PossiblyCopied,
    /// Svaret saknar user handle eller har ett som inte är en UUID.
    #[error("svaret har inget giltigt user handle")]
    NoUserHandle,
    /// Bekräftelsen gjordes med en passkey som inte hör till användaren (krav O18).
    #[error("passkeyn hör inte till användaren")]
    NotListed,
    #[error("WebAuthn nekade: {0}")]
    Rejected(WebauthnError),
}

impl From<WebauthnError> for CeremonyError {
    fn from(error: WebauthnError) -> Self {
        match error {
            WebauthnError::CredentialPossibleCompromise => Self::PossiblyCopied,
            WebauthnError::InvalidUserUniqueId => Self::NoUserHandle,
            other => Self::Rejected(other),
        }
    }
}

/// Maya som relying party: RP ID och den enda origin som godtas kommer från den offentliga adressen.
#[derive(Clone, Debug)]
pub struct RelyingParty {
    webauthn: std::sync::Arc<Webauthn>,
}

impl RelyingParty {
    pub fn new(public_url: &Url) -> Result<Self, SetupError> {
        let rp_id = public_url
            .host_str()
            .ok_or_else(|| SetupError::NoHost(public_url.clone()))?;
        let webauthn = WebauthnBuilder::new(rp_id, public_url)
            .and_then(|builder| builder.rp_name(RP_NAME).build())
            .map_err(|source| SetupError::Webauthn {
                url: public_url.clone(),
                source,
            })?;
        Ok(Self {
            webauthn: std::sync::Arc::new(webauthn),
        })
    }

    /// Börjar registrera en passkey. `exclude` är användarens befintliga passkeys (krav P5).
    pub fn start_registration(
        &self,
        user_handle: Uuid,
        email: &str,
        name: &str,
        exclude: Vec<CredentialID>,
    ) -> Result<(CreationChallengeResponse, PasskeyRegistration), CeremonyError> {
        let exclude = (!exclude.is_empty()).then_some(exclude);
        let (mut challenge, state) =
            self.webauthn
                .start_passkey_registration(user_handle, email, name, exclude)?;
        // webauthn-rs begär ingen resident key, och kontrollerar inte heller i svaret om en
        // skapades. Utan den kan inloggningen inte starta utan e-postadress.
        let selection = challenge
            .public_key
            .authenticator_selection
            .get_or_insert_with(Default::default);
        selection.resident_key = Some(ResidentKeyRequirement::Required);
        selection.require_resident_key = true;
        selection.user_verification = UserVerificationPolicy::Required;
        Ok((challenge, state))
    }

    pub fn finish_registration(
        &self,
        credential: &RegisterPublicKeyCredential,
        state: &PasskeyRegistration,
    ) -> Result<Passkey, CeremonyError> {
        Ok(self
            .webauthn
            .finish_passkey_registration(credential, state)?)
    }

    /// Börjar en inloggning utan användare. Webbläsaren låter användaren välja passkey.
    pub fn start_login(
        &self,
    ) -> Result<(RequestChallengeResponse, DiscoverableAuthentication), CeremonyError> {
        let (mut challenge, state) = self.webauthn.start_discoverable_authentication()?;
        // webauthn-rs sätter `mediation: conditional`, alltså autofill i ett fält. Maya har en
        // knapp som ska öppna dialogen direkt.
        challenge.mediation = None;
        Ok((challenge, state))
    }

    /// Vilken användare och vilken passkey svaret kommer från, innan det är kontrollerat.
    pub fn identify(
        &self,
        credential: &PublicKeyCredential,
    ) -> Result<(Uuid, CredentialID), CeremonyError> {
        let (user_handle, credential_id) = self
            .webauthn
            .identify_discoverable_authentication(credential)?;
        Ok((user_handle, credential_id.to_vec()))
    }

    /// Kontrollerar inloggningen mot den sparade passkeyn. Räknaren måste ha ökat, utom när
    /// både den sparade och den nya är 0.
    pub fn finish_login(
        &self,
        credential: &PublicKeyCredential,
        state: DiscoverableAuthentication,
        passkey: &Passkey,
    ) -> Result<AuthenticationResult, CeremonyError> {
        Ok(self
            .webauthn
            .finish_discoverable_authentication_v2(credential, state, passkey)?)
    }

    /// Börjar en bekräftelse med en inloggad användares passkeys. Webbläsaren erbjuder bara
    /// dem, och user verification krävs.
    pub fn start_confirm(
        &self,
        passkeys: &[Passkey],
    ) -> Result<(RequestChallengeResponse, PasskeyAuthentication), CeremonyError> {
        let (mut challenge, state) = self.webauthn.start_passkey_authentication(passkeys)?;
        challenge.mediation = None;
        Ok((challenge, state))
    }

    /// Kontrollerar bekräftelsen. En passkey som inte fanns i listan ger `NotListed`, och
    /// räknaren kontrolleras som vid inloggningen.
    pub fn finish_confirm(
        &self,
        credential: &PublicKeyCredential,
        state: &PasskeyAuthentication,
    ) -> Result<AuthenticationResult, CeremonyError> {
        self.webauthn
            .finish_passkey_authentication(credential, state)
            .map_err(|error| match error {
                WebauthnError::CredentialNotFound => CeremonyError::NotListed,
                other => other.into(),
            })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::auth::soft_authenticator::SoftAuthenticator;

    fn localhost() -> Url {
        "http://localhost:3000".parse().unwrap()
    }

    fn register(rp: &RelyingParty, user_handle: Uuid) -> (Value, PasskeyRegistration) {
        let (challenge, state) = rp
            .start_registration(user_handle, "anna@example.se", "Anna Andersson", Vec::new())
            .unwrap();
        (serde_json::to_value(challenge).unwrap(), state)
    }

    #[test]
    fn registration_requires_resident_key() {
        let rp = RelyingParty::new(&localhost()).unwrap();

        let (challenge, _) = register(&rp, Uuid::new_v4());

        let options = &challenge["publicKey"];
        assert_eq!(
            options["authenticatorSelection"],
            json!({
                "residentKey": "required",
                "requireResidentKey": true,
                "userVerification": "required",
            }),
            "{challenge:#}"
        );
        assert_eq!(options["attestation"], "none", "{challenge:#}");
        assert_eq!(options["rp"]["id"], "localhost");
    }

    #[test]
    fn login_is_not_conditional_mediation() {
        let rp = RelyingParty::new(&localhost()).unwrap();

        let (challenge, _) = rp.start_login().unwrap();

        let challenge = serde_json::to_value(challenge).unwrap();
        assert!(challenge.get("mediation").is_none(), "{challenge:#}");
        assert_eq!(challenge["publicKey"]["userVerification"], "required");
        assert_eq!(
            challenge["publicKey"]["allowCredentials"],
            json!([]),
            "{challenge:#}"
        );
    }

    #[tokio::test]
    async fn soft_authenticator_logs_in_without_email() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let mut device = SoftAuthenticator::new(localhost());
        let user_handle = Uuid::new_v4();

        let (challenge, state) = register(&rp, user_handle);
        let response = device.register(challenge).await;
        let passkey = rp
            .finish_registration(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();

        let (challenge, state) = rp.start_login().unwrap();
        let response = device.login(serde_json::to_value(challenge).unwrap()).await;
        let credential: PublicKeyCredential = serde_json::from_value(response).unwrap();
        let (found_handle, credential_id) = rp.identify(&credential).unwrap();
        assert_eq!(found_handle, user_handle);
        assert_eq!(&credential_id, passkey.cred_id());

        let result = rp.finish_login(&credential, state, &passkey).unwrap();
        assert!(result.user_verified());
        assert_eq!(result.cred_id(), passkey.cred_id());
    }

    #[tokio::test]
    async fn counter_not_increased_is_rejected() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let mut device = SoftAuthenticator::new(localhost());
        let (challenge, state) = register(&rp, Uuid::new_v4());
        let response = device.register(challenge).await;
        let mut passkey = rp
            .finish_registration(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();

        // En första inloggning ökar räknaren, och den nya räknaren sparas.
        let (challenge, state) = rp.start_login().unwrap();
        let response = device.login(serde_json::to_value(challenge).unwrap()).await;
        let result = rp
            .finish_login(&serde_json::from_value(response).unwrap(), state, &passkey)
            .unwrap();
        passkey.update_credential(&result);
        assert!(result.counter() > 0, "räknaren används inte");
        let saved = serde_json::to_value(&passkey).unwrap();

        // En kopia av passkeyn har samma räknare som när den kopierades.
        device.set_counter(result.counter() - 1);
        let (challenge, state) = rp.start_login().unwrap();
        let response = device.login(serde_json::to_value(challenge).unwrap()).await;
        let error = rp
            .finish_login(&serde_json::from_value(response).unwrap(), state, &passkey)
            .unwrap_err();

        assert!(matches!(error, CeremonyError::PossiblyCopied), "{error}");
        assert_eq!(serde_json::to_value(&passkey).unwrap(), saved);
    }

    /// Två passkeys för samma användare, på var sin enhet.
    async fn two_passkeys(
        rp: &RelyingParty,
    ) -> (SoftAuthenticator, Passkey, SoftAuthenticator, Passkey) {
        let user_handle = Uuid::new_v4();
        let mut first = SoftAuthenticator::new(localhost());
        let (challenge, state) = register(rp, user_handle);
        let response = first.register(challenge).await;
        let first_passkey = rp
            .finish_registration(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();
        let mut second = SoftAuthenticator::new(localhost());
        let (challenge, state) = register(rp, user_handle);
        let response = second.register(challenge).await;
        let second_passkey = rp
            .finish_registration(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();
        (first, first_passkey, second, second_passkey)
    }

    #[tokio::test]
    async fn confirm_lists_the_users_passkeys() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let (_, first, _, second) = two_passkeys(&rp).await;

        let (challenge, _) = rp.start_confirm(&[first.clone(), second.clone()]).unwrap();

        let listed: Vec<Vec<u8>> = challenge
            .public_key
            .allow_credentials
            .iter()
            .map(|credential| credential.id.to_vec())
            .collect();
        assert_eq!(
            listed,
            [first.cred_id().to_vec(), second.cred_id().to_vec()]
        );
        let challenge = serde_json::to_value(challenge).unwrap();
        assert!(challenge.get("mediation").is_none(), "{challenge:#}");
        assert_eq!(
            challenge["publicKey"]["userVerification"], "required",
            "{challenge:#}"
        );
        assert_eq!(
            challenge["publicKey"]["allowCredentials"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[tokio::test]
    async fn confirm_with_one_of_the_users_passkeys() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let (_, first, mut second_device, second) = two_passkeys(&rp).await;

        let (challenge, state) = rp.start_confirm(&[first, second.clone()]).unwrap();
        let response = second_device
            .login(serde_json::to_value(challenge).unwrap())
            .await;
        let result = rp
            .finish_confirm(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();

        assert!(result.user_verified());
        assert_eq!(result.cred_id(), second.cred_id());
    }

    #[tokio::test]
    async fn confirm_rejects_a_passkey_not_in_the_list() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let (_, first, _, _) = two_passkeys(&rp).await;
        // En annan användares enhet. Utan lista svarar den med sin egen passkey, som en
        // webbläsare som inte följer `allowCredentials`.
        let (mut other_device, _, _, _) = two_passkeys(&rp).await;

        let (challenge, state) = rp.start_confirm(&[first]).unwrap();
        let mut challenge = serde_json::to_value(challenge).unwrap();
        challenge["publicKey"]["allowCredentials"] = json!([]);
        let response = other_device.login(challenge).await;
        let error = rp
            .finish_confirm(&serde_json::from_value(response).unwrap(), &state)
            .unwrap_err();

        assert!(matches!(error, CeremonyError::NotListed), "{error}");
    }

    #[tokio::test]
    async fn confirm_rejects_a_copy_with_lower_counter() {
        let rp = RelyingParty::new(&localhost()).unwrap();
        let (mut device, mut passkey, _, _) = two_passkeys(&rp).await;

        let (challenge, state) = rp.start_confirm(std::slice::from_ref(&passkey)).unwrap();
        let response = device.login(serde_json::to_value(challenge).unwrap()).await;
        let result = rp
            .finish_confirm(&serde_json::from_value(response).unwrap(), &state)
            .unwrap();
        passkey.update_credential(&result);
        assert!(result.counter() > 0, "räknaren används inte");

        device.set_counter(result.counter() - 1);
        let (challenge, state) = rp.start_confirm(&[passkey]).unwrap();
        let response = device.login(serde_json::to_value(challenge).unwrap()).await;
        let error = rp
            .finish_confirm(&serde_json::from_value(response).unwrap(), &state)
            .unwrap_err();

        assert!(matches!(error, CeremonyError::PossiblyCopied), "{error}");
    }

    #[test]
    fn ip_address_has_no_valid_rp_id() {
        // webauthn-rs själv godtar en IP-adress. Kontrollen av adressen görs vid start i
        // maya-server (krav S8), så här prövas bara att en adress utan värd nekas.
        let url: Url = "data:text/plain,x".parse().unwrap();
        assert!(matches!(
            RelyingParty::new(&url),
            Err(SetupError::NoHost(_))
        ));
    }
}
