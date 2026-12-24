//! Serverdelen av godkännandets server functions: kärnan och loggen.

use leptos::prelude::*;
use maya_core::{
    auth::Url,
    oauth::{
        AuthorizeParams, GrantError, GrantId, OAuth, OAuthError, RequestError, SCOPE_PROPOSE,
        has_scope, is_loopback,
    },
};
use tracing::{error, info};
use webauthn_rs_proto::PublicKeyCredential;

use super::{AiClientsView, AuthorizeView, GrantRowView, GrantView};
use crate::auth::{LoginStart, Problem, current_session, server::problem, server::user_view};
use crate::time;

fn oauth() -> OAuth {
    expect_context::<OAuth>()
}

fn session() -> Result<maya_core::auth::Session, ServerFnError> {
    // Grinden släpper inte igenom /oauth/authorize eller /api/oauth/ utan session.
    current_session().ok_or_else(|| Problem::Failed.into_error())
}

fn grant_problem(grant_error: GrantError) -> ServerFnError {
    match grant_error {
        GrantError::Request(_) => Problem::InvalidRequest.into_error(),
        GrantError::Auth(auth_error) => problem(auth_error),
        GrantError::OAuth(oauth_error) => {
            error!("godkännandet gick inte att spara: {oauth_error}");
            Problem::Failed.into_error()
        }
    }
}

pub async fn ai_clients() -> Result<AiClientsView, ServerFnError> {
    let session = session()?;
    let oauth = oauth();
    let grants = oauth.grants(session.user.id).await.map_err(|failed| {
        error!("AI-klienterna gick inte att läsa: {failed}");
        Problem::Failed.into_error()
    })?;
    Ok(AiClientsView {
        grants: grants
            .into_iter()
            .map(|grant| GrantRowView {
                id: grant.id.0,
                client_name: grant.client_name,
                created_at: time::to_minute(grant.created_at),
                last_used_at: grant.last_used_at.map(time::to_minute),
                passkey_name: grant.passkey_name,
                propose: has_scope(&grant.scope, SCOPE_PROPOSE),
            })
            .collect(),
        mcp_url: oauth.resource().to_owned(),
    })
}

pub async fn disconnect(id: i64) -> Result<Option<String>, ServerFnError> {
    let session = session()?;
    match oauth().disconnect(session.user.id, GrantId(id)).await {
        // Kärnan loggar att godkännandet upphörde, med orsaken (krav T8).
        Ok(info) => Ok(info.client_name),
        Err(OAuthError::NotFound) => {
            info!(
                user_id = session.user.id.0,
                grant_id = id,
                "godkännandet att koppla från finns inte"
            );
            Err(Problem::Failed.into_error())
        }
        Err(failed) => {
            error!("programmet gick inte att koppla från: {failed}");
            Err(Problem::Failed.into_error())
        }
    }
}

pub async fn authorize_request(query: String) -> Result<AuthorizeView, ServerFnError> {
    let session = session()?;
    let params = AuthorizeParams::from_query(&query);
    let oauth = oauth();
    let request = match oauth.check_request(&params).await {
        Ok(request) => request,
        Err(RequestError::Page) => return Ok(AuthorizeView::Invalid),
        Err(RequestError::Redirect(location)) => return Ok(AuthorizeView::Redirect(location)),
    };
    let redirect = request.redirect_uri.parse::<Url>().ok();
    let loopback = redirect.as_ref().is_some_and(is_loopback);
    // `Url` skriver en värd med lånade tecken i ASCII-form (krav W51).
    let redirect_host = redirect
        .as_ref()
        .and_then(Url::host_str)
        .unwrap_or_default()
        .to_owned();
    let propose = has_scope(&request.scope, SCOPE_PROPOSE);
    let reads_already = propose
        && oauth
            .reads_only(session.user.id, &request.client.id)
            .await
            .map_err(|failed| {
                error!("tillgången med read gick inte att läsa: {failed}");
                Problem::Failed.into_error()
            })?;
    Ok(AuthorizeView::Ready(GrantView {
        user: user_view(&session.user),
        client_name: request.client.name.clone(),
        redirect_host,
        loopback,
        fields: params
            .pairs()
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?.to_owned())))
            .collect(),
        next: format!("/oauth/authorize?{}", params.to_query()),
        propose,
        reads_already,
    }))
}

pub async fn start_grant(query: String) -> Result<LoginStart, ServerFnError> {
    let session = session()?;
    let started = oauth()
        .start_grant(&session, &AuthorizeParams::from_query(&query))
        .await
        .map_err(grant_problem)?;
    Ok(LoginStart {
        ceremony: started.ceremony,
        challenge: started.challenge,
    })
}

pub async fn finish_grant(
    ceremony: String,
    credential: PublicKeyCredential,
) -> Result<String, ServerFnError> {
    let session = session()?;
    let granted = oauth()
        .finish_grant(&session, &ceremony, &credential)
        .await
        .map_err(grant_problem)?;
    Ok(granted.location)
}
