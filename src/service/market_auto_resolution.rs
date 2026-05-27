use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use reqwest::StatusCode;
use serde::Deserialize;
use tokio::time::{Duration, MissedTickBehavior, interval};
use uuid::Uuid;

use crate::{
    app::AppState,
    module::{
        auth::{crud as auth_crud, error::AuthError},
        market::{
            crud,
            model::{MarketRecord, PendingMarketAutoResolutionRecord},
            schema::{
                ConfigureMarketAutoResolveRequest, MarketAutoResolveConfigResponse,
                ProposeMarketResolutionFieldsRequest, ProposeMarketResolutionRequest,
            },
        },
    },
    service::{
        auth::normalize_wallet_address,
        jwt::AuthenticatedUser,
        market::{finalize_market_resolution, propose_market_resolution},
    },
};

const PROVIDER_COINBASE: &str = "coinbase";
const COINBASE_SPOT_PRICE_URL: &str = "https://api.exchange.coinbase.com/products";
const MAX_ERROR_LEN: usize = 500;

#[derive(Debug, Default, Clone, Copy)]
struct AutoResolutionStats {
    scanned: usize,
    captured_starts: usize,
    captured_ends: usize,
    proposed: usize,
    finalized: usize,
    skipped: usize,
    failed: usize,
}

#[derive(Debug, Deserialize)]
struct CoinbaseTickerResponse {
    price: String,
}

pub fn spawn_market_auto_resolution_worker(state: AppState) {
    let interval_secs = state.env.market_auto_resolution_interval_secs;
    if interval_secs == 0 {
        tracing::info!("market auto-resolution worker disabled");
        return;
    }

    tokio::spawn(async move {
        tracing::info!(interval_secs, "market auto-resolution worker started");

        if let Err(error) = process_market_auto_resolutions_once(&state).await {
            tracing::warn!(%error, "initial market auto-resolution run failed");
        }

        let mut ticker = interval(Duration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        ticker.tick().await;

        loop {
            ticker.tick().await;

            if let Err(error) = process_market_auto_resolutions_once(&state).await {
                tracing::warn!(%error, "scheduled market auto-resolution run failed");
            }
        }
    });
}

pub async fn configure_market_auto_resolve_coinbase(
    state: &AppState,
    market_id: Uuid,
    payload: ConfigureMarketAutoResolveRequest,
) -> Result<MarketAutoResolveConfigResponse, AuthError> {
    let market = crud::get_market_by_id(&state.db, market_id)
        .await?
        .ok_or_else(|| AuthError::not_found("market not found"))?;
    let event = crud::get_market_event_by_id(&state.db, market.event_db_id)
        .await?
        .ok_or_else(|| AuthError::not_found("market event not found"))?;

    ensure_binary_direction_market(&market)?;
    if market.publication_status != "published" || market.condition_id.is_none() {
        return Err(AuthError::bad_request(
            "auto-resolution requires a published market with an on-chain condition id",
        ));
    }

    let product_id = normalize_product_id(&payload.auto_resolve.product_id)?;
    let start_time = payload.auto_resolve.start_time.unwrap_or_else(Utc::now);
    if start_time >= market.end_time {
        return Err(AuthError::bad_request(
            "auto-resolution start_time must be before market end_time",
        ));
    }

    validate_direction_indices(
        market.outcome_count,
        payload.auto_resolve.up_outcome_index,
        payload.auto_resolve.down_outcome_index,
        payload.auto_resolve.tie_outcome_index,
    )?;

    let existing =
        crud::get_market_auto_resolution_config_by_market_id(&state.db, market_id).await?;
    let preserve_prices = existing
        .as_ref()
        .is_some_and(|value| value.product_id == product_id && value.start_time == start_time);

    let config = crud::upsert_market_auto_resolution_config(
        &state.db,
        &crate::module::market::model::NewMarketAutoResolutionConfigRecord {
            market_id,
            provider: PROVIDER_COINBASE.to_owned(),
            product_id,
            start_time,
            start_price: preserve_prices
                .then(|| {
                    existing
                        .as_ref()
                        .and_then(|value| value.start_price.clone())
                })
                .flatten(),
            start_price_captured_at: preserve_prices
                .then(|| {
                    existing
                        .as_ref()
                        .and_then(|value| value.start_price_captured_at)
                })
                .flatten(),
            end_price: preserve_prices
                .then(|| existing.as_ref().and_then(|value| value.end_price.clone()))
                .flatten(),
            end_price_captured_at: preserve_prices
                .then(|| {
                    existing
                        .as_ref()
                        .and_then(|value| value.end_price_captured_at)
                })
                .flatten(),
            up_outcome_index: payload.auto_resolve.up_outcome_index,
            down_outcome_index: payload.auto_resolve.down_outcome_index,
            tie_outcome_index: payload.auto_resolve.tie_outcome_index,
            last_error: None,
        },
    )
    .await?;

    let config = if config.start_price.is_none() && config.start_time <= Utc::now() {
        match fetch_coinbase_spot_price(state, &config.product_id).await {
            Ok(price) => {
                crud::update_market_auto_resolution_start_price(
                    &state.db,
                    market_id,
                    &price,
                    Utc::now(),
                )
                .await?
            }
            Err(error) => {
                crud::update_market_auto_resolution_error(
                    &state.db,
                    market_id,
                    Some(&truncate_error(&error)),
                )
                .await?
            }
        }
    } else {
        config
    };

    Ok(MarketAutoResolveConfigResponse::from_records(
        &event, &market, &config,
    ))
}

pub async fn process_market_auto_resolutions_once(state: &AppState) -> Result<()> {
    let Some(actor) = resolve_actor_user(state).await? else {
        tracing::debug!("market auto-resolution skipped because no actor user is configured");
        return Ok(());
    };

    let records = crud::list_pending_market_auto_resolution_records(&state.db)
        .await
        .context("failed to load pending market auto-resolution records")?;

    if records.is_empty() {
        tracing::debug!("market auto-resolution skipped because there are no configured markets");
        return Ok(());
    }

    let mut stats = AutoResolutionStats {
        scanned: records.len(),
        ..AutoResolutionStats::default()
    };

    for record in records {
        match process_pending_record(state, &actor, record).await {
            Ok(outcome) => match outcome {
                RecordOutcome::CapturedStart => stats.captured_starts += 1,
                RecordOutcome::CapturedEnd => stats.captured_ends += 1,
                RecordOutcome::Proposed => stats.proposed += 1,
                RecordOutcome::Finalized => stats.finalized += 1,
                RecordOutcome::Skipped => stats.skipped += 1,
            },
            Err(error) => {
                stats.failed += 1;
                tracing::warn!(error = %error, "market auto-resolution step failed");
            }
        }
    }

    tracing::info!(
        scanned = stats.scanned,
        captured_starts = stats.captured_starts,
        captured_ends = stats.captured_ends,
        proposed = stats.proposed,
        finalized = stats.finalized,
        skipped = stats.skipped,
        failed = stats.failed,
        "market auto-resolution completed"
    );

    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum RecordOutcome {
    CapturedStart,
    CapturedEnd,
    Proposed,
    Finalized,
    Skipped,
}

async fn process_pending_record(
    state: &AppState,
    actor: &AuthenticatedUser,
    mut record: PendingMarketAutoResolutionRecord,
) -> Result<RecordOutcome> {
    ensure_pending_record_supported(&record)?;
    let now = Utc::now();

    if record.start_price.is_none() && now >= record.start_time {
        let start_price = fetch_coinbase_spot_price(state, &record.product_id).await?;
        let captured_at = Utc::now();
        crud::update_market_auto_resolution_start_price(
            &state.db,
            record.market_id,
            &start_price,
            captured_at,
        )
        .await?;
        record.start_price = Some(start_price);
        record.start_price_captured_at = Some(captured_at);

        return Ok(RecordOutcome::CapturedStart);
    }

    match record.resolution_status.as_deref() {
        Some("proposed") => {
            let Some(dispute_deadline) = record.dispute_deadline else {
                return Err(anyhow!(
                    "proposed market auto-resolution record is missing dispute_deadline"
                ));
            };

            if now < dispute_deadline {
                return Ok(RecordOutcome::Skipped);
            }

            finalize_market_resolution(state, actor.clone(), record.market_id).await?;
            crud::update_market_auto_resolution_error(&state.db, record.market_id, None).await?;
            return Ok(RecordOutcome::Finalized);
        }
        Some("disputed") | Some("finalized") | Some("emergency_resolved") => {
            return Ok(RecordOutcome::Skipped);
        }
        Some(_) | None => {}
    }

    if now < record.end_time {
        return Ok(RecordOutcome::Skipped);
    }

    let Some(start_price) = record.start_price.clone() else {
        return Err(anyhow!(
            "market reached end_time before a start price was captured"
        ));
    };

    if record.end_price.is_none() {
        let end_price = fetch_coinbase_spot_price(state, &record.product_id).await?;
        let captured_at = Utc::now();
        crud::update_market_auto_resolution_end_price(
            &state.db,
            record.market_id,
            &end_price,
            captured_at,
        )
        .await?;
        record.end_price = Some(end_price);
        record.end_price_captured_at = Some(captured_at);

        return Ok(RecordOutcome::CapturedEnd);
    }

    let end_price = record
        .end_price
        .clone()
        .ok_or_else(|| anyhow!("end price is missing after capture"))?;
    let winning_outcome = determine_winning_outcome(
        &start_price,
        &end_price,
        record.up_outcome_index,
        record.down_outcome_index,
        record.tie_outcome_index,
    )?;

    let notes = format!(
        "Auto-proposed from Coinbase product {} using start price {} captured at {} and end price {} captured at {}.",
        record.product_id,
        start_price,
        format_timestamp(record.start_price_captured_at),
        end_price,
        format_timestamp(record.end_price_captured_at),
    );

    propose_market_resolution(
        state,
        actor.clone(),
        record.market_id,
        ProposeMarketResolutionRequest {
            resolution: ProposeMarketResolutionFieldsRequest {
                winning_outcome,
                notes: Some(notes),
            },
        },
    )
    .await?;
    crud::update_market_auto_resolution_error(&state.db, record.market_id, None).await?;

    Ok(RecordOutcome::Proposed)
}

pub(crate) async fn resolve_actor_user(state: &AppState) -> Result<Option<AuthenticatedUser>> {
    if let Some(raw_user_id) = state.env.market_auto_resolution_actor_user_id.as_deref() {
        let user_id = Uuid::parse_str(raw_user_id)
            .with_context(|| "invalid MARKET_AUTO_RESOLUTION_ACTOR_USER_ID")?;
        let exists = auth_crud::get_user_by_id(&state.db, user_id)
            .await?
            .is_some();
        if !exists {
            return Err(anyhow!(
                "MARKET_AUTO_RESOLUTION_ACTOR_USER_ID does not exist in users"
            ));
        }

        return Ok(Some(AuthenticatedUser { user_id }));
    }

    for wallet_address in &state.env.admin_wallet_addresses {
        let normalized = match normalize_wallet_address(wallet_address) {
            Ok(value) => value,
            Err(_) => continue,
        };

        if let Some(user) = auth_crud::find_user_by_wallet_address(&state.db, &normalized).await? {
            return Ok(Some(AuthenticatedUser { user_id: user.id }));
        }
    }

    Ok(None)
}

async fn fetch_coinbase_spot_price(state: &AppState, product_id: &str) -> Result<String> {
    let url = format!("{COINBASE_SPOT_PRICE_URL}/{product_id}/ticker");
    let response = state
        .http_client
        .get(url)
        .header("user-agent", "sabibackend/0.1")
        .send()
        .await
        .context("failed to call Coinbase public ticker API")?;

    if response.status() == StatusCode::NOT_FOUND {
        return Err(anyhow!("Coinbase product `{product_id}` was not found"));
    }

    let response = response
        .error_for_status()
        .context("Coinbase public ticker API returned an error response")?;
    let payload = response
        .json::<CoinbaseTickerResponse>()
        .await
        .context("failed to decode Coinbase public ticker response")?;

    normalize_price_string(&payload.price)
}

fn ensure_binary_direction_market(market: &MarketRecord) -> Result<(), AuthError> {
    if market.market_type != "binary" || market.outcome_count != 2 {
        return Err(AuthError::bad_request(
            "auto-resolution currently supports binary two-outcome markets only",
        ));
    }

    Ok(())
}

fn ensure_pending_record_supported(record: &PendingMarketAutoResolutionRecord) -> Result<()> {
    if record.provider != PROVIDER_COINBASE {
        return Err(anyhow!(
            "unsupported auto-resolution provider `{}`",
            record.provider
        ));
    }
    if record.publication_status != "published" {
        return Err(anyhow!("market is not published"));
    }
    if record.condition_id.is_empty() {
        return Err(anyhow!("market is missing a condition id"));
    }

    validate_direction_indices(
        i32::try_from(record.outcomes.len()).unwrap_or(i32::MAX),
        record.up_outcome_index,
        record.down_outcome_index,
        record.tie_outcome_index,
    )
    .map_err(|error| anyhow!(error.to_string()))?;

    Ok(())
}

fn validate_direction_indices(
    outcome_count: i32,
    up_outcome_index: i32,
    down_outcome_index: i32,
    tie_outcome_index: i32,
) -> Result<(), AuthError> {
    for (label, index) in [
        ("up_outcome_index", up_outcome_index),
        ("down_outcome_index", down_outcome_index),
        ("tie_outcome_index", tie_outcome_index),
    ] {
        if index < 0 || index >= outcome_count {
            return Err(AuthError::bad_request(format!(
                "{label} must be between 0 and {}",
                outcome_count.saturating_sub(1)
            )));
        }
    }

    if up_outcome_index == down_outcome_index {
        return Err(AuthError::bad_request(
            "up_outcome_index and down_outcome_index must be different",
        ));
    }

    Ok(())
}

fn determine_winning_outcome(
    start_price: &str,
    end_price: &str,
    up_outcome_index: i32,
    down_outcome_index: i32,
    tie_outcome_index: i32,
) -> Result<i32> {
    let start = parse_price(start_price)
        .with_context(|| format!("invalid stored start price `{start_price}`"))?;
    let end = parse_price(end_price)
        .with_context(|| format!("invalid stored end price `{end_price}`"))?;

    if end > start {
        Ok(up_outcome_index)
    } else if end < start {
        Ok(down_outcome_index)
    } else {
        Ok(tie_outcome_index)
    }
}

fn normalize_product_id(raw: &str) -> Result<String, AuthError> {
    let product_id = raw.trim().to_uppercase();
    if product_id.is_empty() {
        return Err(AuthError::bad_request("product_id is required"));
    }
    if !product_id
        .chars()
        .all(|value| value.is_ascii_uppercase() || value.is_ascii_digit() || value == '-')
    {
        return Err(AuthError::bad_request(
            "product_id must contain only A-Z, 0-9, and '-'",
        ));
    }

    Ok(product_id)
}

fn normalize_price_string(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Coinbase returned an empty price"));
    }
    parse_price(trimmed)?;
    Ok(trimmed.to_owned())
}

fn parse_price(raw: &str) -> Result<f64> {
    let value = raw.parse::<f64>()?;
    if !value.is_finite() || value < 0.0 {
        return Err(anyhow!("price must be a finite non-negative number"));
    }
    Ok(value)
}

fn format_timestamp(value: Option<DateTime<Utc>>) -> String {
    value
        .map(|timestamp| timestamp.to_rfc3339())
        .unwrap_or_else(|| "unknown time".to_owned())
}

fn truncate_error(error: &anyhow::Error) -> String {
    let mut message = error.to_string();
    if message.len() > MAX_ERROR_LEN {
        message.truncate(MAX_ERROR_LEN);
    }
    message
}

#[cfg(test)]
mod tests {
    use super::{determine_winning_outcome, normalize_product_id};

    #[test]
    fn normalizes_coinbase_product_id() {
        assert_eq!(normalize_product_id(" btc-usd ").unwrap(), "BTC-USD");
    }

    #[test]
    fn chooses_tie_outcome_on_equal_price() {
        assert_eq!(determine_winning_outcome("100", "100", 0, 1, 0).unwrap(), 0);
    }

    #[test]
    fn chooses_down_outcome_when_price_falls() {
        assert_eq!(determine_winning_outcome("101", "100", 0, 1, 0).unwrap(), 1);
    }
}
