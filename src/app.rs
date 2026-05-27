use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderValue, Method, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use reqwest::Client;
use sqlx::Executor;
use tower_http::{
    LatencyUnit,
    cors::{AllowOrigin, CorsLayer},
    trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer},
};
use tracing::Level;

use crate::{
    config::{db::DbPool, environment::Environment},
    module::{
        admin::route::router as admin_router, auth::route::router as auth_router,
        comment::route as comment_route, faucet::route as faucet_route,
        liquidity::route as liquidity_route, market::route as market_route,
        order::route as order_route, public_config::route as public_config_route,
    },
    service::cache::CacheClient,
};

#[derive(Clone)]
pub struct AppState {
    pub db: DbPool,
    pub env: Environment,
    pub cache: Option<CacheClient>,
    pub http_client: Client,
}

pub fn build_router(state: AppState) -> Result<Router> {
    let cors_layer = build_cors_layer(&state.env)?;

    Ok(Router::new()
        .route("/health", get(health_check))
        .nest("/auth", auth_router(state.clone()))
        .nest("/admin", admin_router(state.clone()))
        .merge(public_config_route::public_router())
        .merge(faucet_route::public_router())
        .merge(market_route::public_router())
        .merge(liquidity_route::public_router())
        .merge(comment_route::public_router())
        .merge(market_route::me_router(state.clone()))
        .merge(liquidity_route::me_router(state.clone()))
        .merge(comment_route::me_router(state.clone()))
        .merge(order_route::me_router(state.clone()))
        .with_state(state)
        .layer(cors_layer)
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                .on_response(
                    DefaultOnResponse::new()
                        .level(Level::INFO)
                        .latency_unit(LatencyUnit::Millis),
                ),
        ))
}

fn build_cors_layer(env: &Environment) -> Result<CorsLayer> {
    let allowed_origins = env
        .cors_allowed_origins
        .iter()
        .map(|origin| {
            HeaderValue::from_str(origin).with_context(|| {
                format!("invalid CORS_ALLOWED_ORIGINS/CORS_ALLOWED_ORIGIN value `{origin}`")
            })
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::OPTIONS])
        .allow_headers([header::ACCEPT, header::AUTHORIZATION, header::CONTENT_TYPE]))
}

#[derive(serde::Serialize)]
struct HealthResponse<'a> {
    status: &'a str,
}

async fn health_check(State(state): State<AppState>) -> impl IntoResponse {
    match state.db.execute("SELECT 1").await {
        Ok(_) => (StatusCode::OK, Json(HealthResponse { status: "ok" })),
        Err(error) => {
            tracing::error!(?error, "database health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(HealthResponse { status: "degraded" }),
            )
        }
    }
}
