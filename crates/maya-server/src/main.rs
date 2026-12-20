//! Programmet `maya`.

#![recursion_limit = "256"]

mod assets;

use axum::{
    Router,
    extract::{Request, State},
    response::{IntoResponse, Response},
};
use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, generate_route_list};
use maya_app::{App, shell};

#[tokio::main]
async fn main() {
    let options = LeptosOptions::builder().output_name("maya").build();
    let app = Router::new()
        .leptos_routes(&options, generate_route_list(App), {
            let options = options.clone();
            move || shell(options.clone())
        })
        .fallback(fallback)
        .with_state(options);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000")
        .await
        .expect("porten är ledig");
    axum::serve(listener, app).await.expect("servern körs");
}

async fn fallback(State(options): State<LeptosOptions>, request: Request) -> Response {
    if let Some(response) = assets::response(request.uri().path(), request.headers()) {
        return response;
    }
    leptos_axum::render_app_async(move || shell(options.clone()))(request)
        .await
        .into_response()
}
