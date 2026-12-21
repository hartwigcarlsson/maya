//! En authenticator i mjukvara för testerna, med passkey-client och passkey-authenticator från
//! 1Password. Den tar emot och svarar med samma JSON som webbläsaren skickar, så att testerna
//! prövar översättningen mellan passkey-types och webauthn-rs-proto.

use std::collections::BTreeMap;

use passkey_authenticator::{
    Authenticator, CredentialStore, DiscoverabilitySupport, StoreInfo, UiHint, UserCheck,
    UserValidationMethod,
};
use passkey_client::{Client, DefaultClientData};
use passkey_crypto::AvailableBackend;
use passkey_types::{
    Passkey,
    ctap2::{
        Aaguid, Ctap2Error, StatusCode,
        make_credential::{Options, PublicKeyCredentialRpEntity, PublicKeyCredentialUserEntity},
    },
    webauthn::{self, PublicKeyCredentialDescriptor},
};
use serde_json::Value;
use webauthn_rs::prelude::Url;

/// En användare som alltid bekräftar och alltid är verifierad, som med fingeravtryck.
struct VerifiedUser;

#[async_trait::async_trait]
impl UserValidationMethod for VerifiedUser {
    type PasskeyItem = Passkey;

    async fn check_user<'a>(
        &self,
        _hint: UiHint<'a, Self::PasskeyItem>,
        _presence: bool,
        _verification: bool,
    ) -> Result<UserCheck, Ctap2Error> {
        Ok(UserCheck {
            presence: true,
            verification: true,
        })
    }

    fn is_presence_enabled(&self) -> bool {
        true
    }

    fn is_verification_enabled(&self) -> Option<bool> {
        Some(true)
    }
}

/// Enhetens passkeys. `MemoryStore` i passkey-authenticator hittar bara passkeys genom deras
/// credential-id, så en inloggning utan användare skulle aldrig hitta någon.
#[derive(Default)]
struct Store(BTreeMap<Vec<u8>, Passkey>);

#[async_trait::async_trait]
impl CredentialStore for Store {
    type PasskeyItem = Passkey;

    async fn find_credentials(
        &self,
        ids: Option<&[PublicKeyCredentialDescriptor]>,
        rp_id: &str,
        _user_handle: Option<&[u8]>,
    ) -> Result<Vec<Passkey>, StatusCode> {
        let found: Vec<Passkey> = match ids {
            Some(ids) if !ids.is_empty() => ids
                .iter()
                .filter_map(|id| self.0.get(&*id.id))
                .filter(|passkey| passkey.rp_id == rp_id)
                .cloned()
                .collect(),
            // Utan lista: bara discoverable credentials, alltså de som har ett user handle.
            _ => self
                .0
                .values()
                .filter(|passkey| passkey.rp_id == rp_id && passkey.user_handle.is_some())
                .cloned()
                .collect(),
        };
        if found.is_empty() {
            Err(Ctap2Error::NoCredentials.into())
        } else {
            Ok(found)
        }
    }

    async fn save_credential(
        &mut self,
        passkey: Passkey,
        _user: PublicKeyCredentialUserEntity,
        _rp: PublicKeyCredentialRpEntity,
        _options: Options,
    ) -> Result<(), StatusCode> {
        self.0.insert(passkey.credential_id.to_vec(), passkey);
        Ok(())
    }

    async fn update_credential(&mut self, passkey: &Passkey) -> Result<(), StatusCode> {
        self.0
            .insert(passkey.credential_id.to_vec(), passkey.clone());
        Ok(())
    }

    async fn get_info(&self) -> StoreInfo {
        // Full: en passkey blir discoverable bara när servern begär det.
        StoreInfo {
            discoverability: DiscoverabilitySupport::Full,
        }
    }
}

type SoftClient =
    Client<Store, VerifiedUser, AvailableBackend, public_suffix::PublicSuffixList, ()>;

/// En enhet med egna passkeys, som svarar på anrop från en viss origin.
pub struct SoftAuthenticator {
    client: SoftClient,
    origin: Url,
}

impl SoftAuthenticator {
    pub fn new(origin: Url) -> Self {
        let mut authenticator = Authenticator::new(
            Aaguid::new_empty(),
            Store::default(),
            VerifiedUser,
            AvailableBackend,
        );
        // Som en säkerhetsnyckel: räknaren ökar vid varje inloggning.
        authenticator.set_make_credentials_with_signature_counter(true);
        Self {
            client: Client::new(authenticator).allows_insecure_localhost(true),
            origin,
        }
    }

    /// Svarar på serverns `CreationChallengeResponse` med en `RegisterPublicKeyCredential`.
    pub async fn register(&mut self, challenge: Value) -> Value {
        let options: webauthn::CredentialCreationOptions =
            serde_json::from_value(challenge).expect("registreringen går inte att läsa");
        let credential = self
            .client
            .register(&self.origin, options, DefaultClientData)
            .await
            .expect("authenticatorn kunde inte registrera");
        serde_json::to_value(credential).unwrap()
    }

    /// Svarar på serverns `RequestChallengeResponse` med en `PublicKeyCredential`.
    pub async fn login(&mut self, challenge: Value) -> Value {
        let options: webauthn::CredentialRequestOptions =
            serde_json::from_value(challenge).expect("inloggningen går inte att läsa");
        let credential = self
            .client
            .authenticate(&self.origin, options, DefaultClientData)
            .await
            .expect("authenticatorn kunde inte logga in");
        serde_json::to_value(credential).unwrap()
    }

    /// Sätter räknaren för alla passkeys på enheten, som i en kopia som togs tidigare.
    pub fn set_counter(&mut self, counter: u32) {
        for passkey in self.client.authenticator_mut().store_mut().0.values_mut() {
            passkey.counter = Some(counter);
        }
    }

    /// Antalet passkeys på enheten.
    pub fn passkey_count(&self) -> usize {
        self.client.authenticator().store().0.len()
    }
}
