use anyhow::Result;
use reqwest::Client;
use stoppagebackend::{
    app::{AppState, build_router},
    config::{db::create_pool, environment::Environment},
    service::cache::CacheClient,
};
use tokio::net::TcpListener;
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();

    let env = Environment::load()?;
    let db = create_pool(&env).await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    let cache = match env.redis_url.as_deref() {
        Some(redis_url) => match CacheClient::connect(redis_url).await {
            Ok(cache) => Some(cache),
            Err(error) => {
                tracing::warn!(%error, "redis unavailable; continuing with local response cache only");
                None
            }
        },
        None => None,
    };

    let address = env.bind_address();
    let state = AppState {
        db,
        env: env.clone(),
        cache,
        http_client: Client::new(),
    };
    let app = build_router(state)?;
    let listener = TcpListener::bind(address).await?;

    tracing::info!(%address, "server listening");
    axum::serve(listener, app).await?;

    Ok(())
}

fn init_tracing() {
    tracing_subscriber::registry()
        .with(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("stoppagebackend=debug,tower_http=info")),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();
}
