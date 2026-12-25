//! HTTP-routern: sidorna, webbfilerna, `/healthz`, OAuth och `/mcp`, bakom sessionsgrinden.

use std::net::SocketAddr;

use axum::{
    Json, Router,
    extract::{FromRef, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::{any_service, get, post},
};
use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, generate_route_list};
use maya_app::{App, shell};
use maya_core::{
    Database,
    auth::{Auth, Url},
    oauth::OAuth,
    system_status,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use tower_http::{
    LatencyUnit,
    trace::{DefaultOnResponse, TraceLayer},
};
use tracing::{Level, error, info_span};

use crate::{
    assets, bearer, gate, kontoplan_form, leverantor_form, mcp, oauth, organisation_form,
    rakenskapsar_form,
};

#[derive(Clone, FromRef)]
struct AppState {
    db: Database,
    leptos_options: LeptosOptions,
    pages: Pages,
}

/// Det som sidorna och deras server functions når genom Leptos context. Samma för sidorna som
/// renderas av Leptos routes och för de som formulären i `organisation_form` renderar på nytt.
#[derive(Clone)]
pub struct Pages {
    db: Database,
    auth: Auth,
    oauth: OAuth,
    public_url: Url,
    pub options: LeptosOptions,
}

impl Pages {
    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn oauth(&self) -> &OAuth {
        &self.oauth
    }

    pub fn auth(&self) -> &Auth {
        &self.auth
    }

    /// Om webbläsaren når Maya med https, så att cookies får `Secure`.
    pub fn secure(&self) -> bool {
        self.public_url.scheme() == "https"
    }

    pub fn provide(&self) {
        provide_context(self.db.clone());
        provide_context(self.auth.clone());
        provide_context(self.oauth.clone());
        provide_context(self.public_url.clone());
    }
}

/// `address` är adressen som servern lyssnar på och `public_url` den som användarna öppnar.
/// Öppna MCP-sessioner stängs när `shutdown` avbryts.
pub fn router(
    db: Database,
    oauth: OAuth,
    public_url: &Url,
    address: SocketAddr,
    shutdown: &CancellationToken,
) -> Router {
    let auth = oauth.auth().clone();
    let own = mcp::OwnAddresses::new(address, public_url);
    let (mcp, sessions) = mcp::service(db.clone(), oauth.clone(), &own, public_url, shutdown);
    let bearer = bearer::Bearer::new(oauth.clone(), &own, sessions);
    // Krav M7–M12: token och scope före tjänsten, och Origin och Host före token.
    let mcp = any_service(mcp).layer(middleware::from_fn_with_state(bearer, bearer::check));
    let leptos_options = LeptosOptions::builder().output_name("maya").build();
    let gate = gate::Gate::new(auth.clone(), public_url);
    let pages = Pages {
        db: db.clone(),
        auth,
        oauth: oauth.clone(),
        public_url: public_url.clone(),
        options: leptos_options.clone(),
    };
    // Sidornas server functions når kärnan genom Leptos context.
    let context = {
        let pages = pages.clone();
        move || pages.provide()
    };
    let state = AppState {
        db,
        leptos_options: leptos_options.clone(),
        pages,
    };

    Router::new()
        .route("/healthz", get(healthz))
        .route("/mcp", mcp)
        // Formulären utan JavaScript. Leptos lägger till GET för samma sökvägar.
        .route("/foretag", post(organisation_form::post))
        .route("/foretag/nytt", post(organisation_form::post))
        .route(
            "/foretag/{id}/rakenskapsar/nytt",
            post(rakenskapsar_form::post),
        )
        .route("/foretag/{id}/rakenskapsar", get(rakenskapsar_form::redirect))
        .route("/foretag/{id}/kontoplan/ny", post(kontoplan_form::create_post))
        .route(
            "/foretag/{id}/kontoplan/nytt-konto",
            post(kontoplan_form::add_post),
        )
        .route(
            "/foretag/{id}/kontoplan/konto/{nummer}",
            post(kontoplan_form::change_post),
        )
        .route(
            "/foretag/{id}/leverantorer",
            post(leverantor_form::beslut_post),
        )
        .route(
            "/foretag/{id}/leverantorer/ny",
            post(leverantor_form::register_post),
        )
        .route(
            "/foretag/{id}/leverantorer/{nummer}",
            post(leverantor_form::handling_post),
        )
        .route(
            "/foretag/{id}/leverantorer/{nummer}/andra",
            post(leverantor_form::change_post),
        )
        .route(
            "/foretag/{id}/leverantorer/{nummer}/betalkonto",
            post(leverantor_form::betalkonto_post),
        )
        .route(
            "/foretag/{id}/leverantorer/{nummer}/ta-bort",
            post(leverantor_form::remove_post),
        )
        // "Avbryt" på sidan "Ge tillgång" (O19). Leptos svarar på GET för samma väg.
        .route("/oauth/authorize", post(oauth::cancel))
        .leptos_routes_with_context(
            &state,
            generate_route_list(App),
            context,
            move || shell(leptos_options.clone()),
        )
        .fallback(asset_or_page)
        .with_state(state)
        .merge(oauth::routes(oauth))
        // Utanför routern, så att grinden också gäller fallback och routes som läggs till senare.
        .layer(middleware::from_fn_with_state(gate, gate::gate))
        .layer(
            TraceLayer::new_for_http()
                // Bara sökvägen loggas. En query kan innehålla sådant som inte hör hemma i en logg.
                .make_span_with(|request: &Request| {
                    info_span!("http", method = %request.method(), path = request.uri().path())
                })
                .on_response(
                    DefaultOnResponse::new()
                        .level(Level::INFO)
                        .latency_unit(LatencyUnit::Millis),
                )
                // Svaret är redan loggat med sin statuskod.
                .on_failure(()),
        )
}

async fn healthz(State(db): State<Database>) -> Response {
    match system_status(&db).await {
        Ok(status) => Json(json!({
            "status": "ok",
            "version": status.version,
            "schema_version": status.schema_version,
        }))
        .into_response(),
        Err(error) => {
            error!("{error}");
            let body = json!({ "status": "error", "version": env!("CARGO_PKG_VERSION") });
            (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
        }
    }
}

/// En webbfil om sökvägen är en sådan, annars appen, som visar att sidan inte finns.
async fn asset_or_page(State(options): State<LeptosOptions>, request: Request) -> Response {
    if let Some(response) = assets::response(request.uri().path(), request.headers()) {
        return response;
    }
    leptos_axum::render_app_async(move || shell(options.clone()))(request)
        .await
        .into_response()
}
