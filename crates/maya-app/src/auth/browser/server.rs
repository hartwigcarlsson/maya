//! Funktionerna i `web.rs` utan verkan, för servern.

use webauthn_rs_proto::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

use crate::auth::messages::DialogError;

pub fn supported() -> bool {
    false
}

pub async fn create(
    _challenge: CreationChallengeResponse,
) -> Result<RegisterPublicKeyCredential, DialogError> {
    Err(DialogError::Unsupported)
}

pub async fn get(_challenge: RequestChallengeResponse) -> Result<PublicKeyCredential, DialogError> {
    Err(DialogError::Unsupported)
}

pub fn current_path() -> String {
    "/".to_owned()
}

pub fn go_to(_path: &str) {}

pub fn leave_notice(_key: &str, _text: &str) {}

pub fn take_notice(_key: &str) -> Option<String> {
    None
}

pub fn take_hash() -> Option<String> {
    None
}

pub fn focus(_id: &str) {}

pub fn focus_first(_ids: &[&str]) {}

pub fn exists(_id: &str) -> bool {
    false
}
