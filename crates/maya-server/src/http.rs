//! HTTP-routern: sidorna, webbfilerna, `/healthz` och `/mcp`, bakom sessionsgrinden.

use std::net::SocketAddr;

use axum::{
    Json, Router,
    extract::{FromRef, Request, State},
    http::StatusCode,
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, generate_route_list};
use maya_app::{App, shell};
use maya_core::{
    Database,
    auth::{Auth, Url},
    system_status,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use tower_http::{
    LatencyUnit,
    trace::{DefaultOnResponse, TraceLayer},
};
use tracing::{Level, error, info_span};

use crate::{assets, gate, mcp};

#[derive(Clone, FromRef)]
struct AppState {
    db: Database,
    leptos_options: LeptosOptions,
}

/// `address` är adressen som servern lyssnar på och `public_url` den som användarna öppnar.
/// Öppna MCP-sessioner stängs när `shutdown` avbryts.
pub fn router(
    db: Database,
    auth: Auth,
    public_url: &Url,
    address: SocketAddr,
    shutdown: &CancellationToken,
) -> Router {
    let mcp = mcp::service(db.clone(), address, shutdown);
    let leptos_options = LeptosOptions::builder().output_name("maya").build();
    let gate = gate::Gate::new(auth.clone(), public_url);
    // Sidornas server functions når kärnan genom Leptos context.
    let provide_database = {
        let db = db.clone();
        let public_url = public_url.clone();
        move || {
            provide_context(db.clone());
            provide_context(auth.clone());
            provide_context(public_url.clone());
        }
    };
    let state = AppState {
        db,
        leptos_options: leptos_options.clone(),
    };

    Router::new()
        .route("/healthz", get(healthz))
        .route_service("/mcp", mcp)
        .leptos_routes_with_context(
            &state,
            generate_route_list(App),
            provide_database,
            move || shell(leptos_options.clone()),
        )
        .fallback(asset_or_page)
        .with_state(state)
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
