use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::{
    app::AppState,
    module::{
        auth::error::AuthError,
        market::{
            crud,
            model::{MarketAutoCreateSeriesRecord, MarketRecord, NewMarketAutoCreateSeriesRecord},
            schema::{
                ConfigureCoinbaseAutoCreateSeriesFieldsRequest,
                ConfigureMarketAutoCreateSeriesRequest, ConfigureMarketAutoResolveRequest,
                CreateEventPublishMode, CreateEventPublishRequest, CreateMarketRequest,
                CreateStandaloneMarketChainRequest, CreateStandaloneMarketMetadataRequest,
                MarketAutoCreateSeriesResponse,
            },
        },
    },
    service::{
        auth::normalize_wallet_address,
        jwt::AuthenticatedUser,
        market::create_market,
        market_auto_resolution::{configure_market_auto_resolve_coinbase, resolve_actor_user},
    },
};
use tokio::time::{Duration as TokioDuration, MissedTickBehavior, interval};

const PROVIDER_COINBASE: &str = "coinbase";

#[derive(Debug, Default, Clone, Copy)]
struct AutoCreateStats {
    scanned_series: usize,
    created_markets: usize,
    skipped_slots: usize,
    failed_slots: usize,
}

pub fn spawn_market_auto_create_worker(state: AppState) {
    let interval_secs = state.env.market_auto_create_interval_secs;
    if interval_secs == 0 {
        tracing::info!("market auto-create worker disabled");
        return;
    }

    tokio::spawn(async move {
        tracing::info!(interval_secs, "market auto-create worker started");

        if let Err(error) = process_market_auto_create_once(&state).await {
            tracing::warn!(%error, "initial market auto-create run failed");
        }

        let mut ticker = interval(TokioDuration::from_secs(interval_secs));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        ticker.tick().await;

        loop {
            ticker.tick().await;

            if let Err(error) = process_market_auto_create_once(&state).await {
                tracing::warn!(%error, "scheduled market auto-create run failed");
            }
        }
    });
}

pub async fn configure_market_auto_create_series(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    payload: ConfigureMarketAutoCreateSeriesRequest,
) -> Result<MarketAutoCreateSeriesResponse, AuthError> {
    let series = build_auto_create_series_record(authenticated_user.user_id, payload.series)?;
    let record = crud::upsert_market_auto_create_series(&state.db, &series).await?;

    Ok(MarketAutoCreateSeriesResponse::from_record(&record))
}

pub async fn process_market_auto_create_once(state: &AppState) -> Result<()> {
    let Some(actor) = resolve_actor_user(state).await? else {
        tracing::debug!("market auto-create skipped because no actor user is configured");
        return Ok(());
    };

    let series_records = crud::list_active_market_auto_create_series(&state.db)
        .await
        .context("failed to load active market auto-create series")?;

    if series_records.is_empty() {
        tracing::debug!("market auto-create skipped because there are no active series");
        return Ok(());
    }

    let mut stats = AutoCreateStats {
        scanned_series: series_records.len(),
        ..AutoCreateStats::default()
    };

    for series in series_records {
        match process_series(state, &actor, series).await {
            Ok(series_stats) => {
                stats.created_markets += series_stats.created_markets;
                stats.skipped_slots += series_stats.skipped_slots;
                stats.failed_slots += series_stats.failed_slots;
            }
            Err(error) => {
                stats.failed_slots += 1;
                tracing::warn!(error = %error, "market auto-create series run failed");
            }
        }
    }

    tracing::info!(
        scanned_series = stats.scanned_series,
        created_markets = stats.created_markets,
        skipped_slots = stats.skipped_slots,
        failed_slots = stats.failed_slots,
        "market auto-create completed"
    );

    Ok(())
}

async fn process_series(
    state: &AppState,
    actor: &AuthenticatedUser,
    mut series: MarketAutoCreateSeriesRecord,
) -> Result<AutoCreateStats> {
    validate_existing_series(&series)?;

    let now = Utc::now();
    if now < series.start_time {
        return Ok(AutoCreateStats::default());
    }

    let cadence = i64::from(series.cadence_seconds);
    let first_slot_start = series.start_time;
    let latest_slot_start = slot_start_for_time(first_slot_start, cadence, now);
    let mut next_slot_start = series
        .last_created_slot_start
        .map(|value| value + Duration::seconds(cadence))
        .unwrap_or(first_slot_start);

    let mut stats = AutoCreateStats::default();
    while next_slot_start <= latest_slot_start {
        let slot_end =
            next_slot_start + Duration::seconds(i64::from(series.market_duration_seconds));
        let slot_slug = build_slot_slug(&series.slug_prefix, next_slot_start);

        let slot_market = crud::get_market_by_slug(&state.db, &slot_slug)
            .await
            .with_context(|| format!("failed to look up auto-created market `{slot_slug}`"))?;

        if slot_market.is_none() && slot_end <= now {
            tracing::warn!(
                series_id = %series.id,
                slug_prefix = %series.slug_prefix,
                slot_start = %next_slot_start,
                slot_end = %slot_end,
                "skipping stale auto-create market slot because it has already ended"
            );
            series = crud::update_market_auto_create_series_last_created_slot_start(
                &state.db,
                series.id,
                next_slot_start,
            )
            .await?;
            stats.skipped_slots += 1;
            next_slot_start += Duration::seconds(cadence);
            continue;
        }

        match ensure_slot_market_and_auto_resolution(
            state,
            actor,
            &series,
            slot_market,
            next_slot_start,
            slot_end,
            &slot_slug,
            now,
        )
        .await
        {
            Ok(slot_was_created) => {
                series = crud::update_market_auto_create_series_last_created_slot_start(
                    &state.db,
                    series.id,
                    next_slot_start,
                )
                .await?;
                if slot_was_created {
                    stats.created_markets += 1;
                } else {
                    stats.skipped_slots += 1;
                }
            }
            Err(error) => {
                stats.failed_slots += 1;
                tracing::warn!(
                    series_id = %series.id,
                    slug_prefix = %series.slug_prefix,
                    slot_start = %next_slot_start,
                    error = %error,
                    "market auto-create slot failed"
                );
            }
        }

        next_slot_start += Duration::seconds(cadence);
    }

    Ok(stats)
}

async fn ensure_slot_market_and_auto_resolution(
    state: &AppState,
    actor: &AuthenticatedUser,
    series: &MarketAutoCreateSeriesRecord,
    existing_market: Option<MarketRecord>,
    slot_start: DateTime<Utc>,
    slot_end: DateTime<Utc>,
    slot_slug: &str,
    now: DateTime<Utc>,
) -> Result<bool> {
    let (market_id, was_created) = match existing_market {
        Some(market) => (market.id, false),
        None => {
            let title = build_slot_title(&series.title_prefix, slot_start, slot_end);
            let request = build_create_market_request(
                series,
                title,
                slot_slug.to_owned(),
                slot_start,
                slot_end,
            );

            match create_market(state, actor.clone(), request).await {
                Ok(response) => (response.market.id, true),
                Err(error) if error.is_conflict() => (
                    crud::get_market_by_slug(&state.db, slot_slug)
                        .await?
                        .ok_or_else(|| {
                            anyhow!("market slug `{slot_slug}` conflicted but no record was found")
                        })?
                        .id,
                    false,
                ),
                Err(error) => return Err(anyhow!(error.to_string())),
            }
        }
    };

    if now >= slot_end
        && crud::get_market_auto_resolution_config_by_market_id(&state.db, market_id)
            .await?
            .is_none()
    {
        return Err(anyhow!(
            "market exists for slot `{slot_slug}` but auto-resolution was never configured before expiry"
        ));
    }

    if now < slot_end {
        configure_market_auto_resolve_coinbase(
            state,
            market_id,
            ConfigureMarketAutoResolveRequest {
                auto_resolve:
                    crate::module::market::schema::ConfigureCoinbaseAutoResolveFieldsRequest {
                        product_id: series.product_id.clone(),
                        start_time: Some(slot_start),
                        up_outcome_index: series.up_outcome_index,
                        down_outcome_index: series.down_outcome_index,
                        tie_outcome_index: series.tie_outcome_index,
                    },
            },
        )
        .await?;
    }

    Ok(was_created)
}

fn build_auto_create_series_record(
    created_by_user_id: Uuid,
    series: ConfigureCoinbaseAutoCreateSeriesFieldsRequest,
) -> Result<NewMarketAutoCreateSeriesRecord, AuthError> {
    let product_id = normalize_product_id(&series.product_id)?;
    let title_prefix = normalize_required_text(&series.title_prefix, "title_prefix")?;
    let slug_prefix = normalize_slug_like(&series.slug_prefix, "slug_prefix")?;
    let category_slug = normalize_slug_like(&series.category_slug, "category_slug")?;
    let subcategory_slug = series
        .subcategory_slug
        .as_deref()
        .map(|value| normalize_slug_like(value, "subcategory_slug"))
        .transpose()?;
    let tag_slugs = normalize_slug_list(&series.tag_slugs, "tag_slugs")?;
    let rules_text = normalize_required_text(&series.rules, "rules")?;
    let resolution_timezone =
        normalize_required_text(&series.resolution_timezone, "resolution_timezone")?;
    let oracle_address = normalize_wallet_address(&series.oracle_address)?;
    let outcomes = normalize_binary_outcomes(&series.outcomes)?;

    if series.cadence_seconds <= 0 {
        return Err(AuthError::bad_request(
            "cadence_seconds must be greater than zero",
        ));
    }
    if series.market_duration_seconds <= 0 {
        return Err(AuthError::bad_request(
            "market_duration_seconds must be greater than zero",
        ));
    }

    validate_direction_indices(
        outcomes.len() as i32,
        series.up_outcome_index,
        series.down_outcome_index,
        series.tie_outcome_index,
    )?;

    Ok(NewMarketAutoCreateSeriesRecord {
        id: Uuid::new_v4(),
        provider: PROVIDER_COINBASE.to_owned(),
        product_id,
        title_prefix,
        slug_prefix,
        category_slug,
        subcategory_slug,
        tag_slugs,
        image_url: normalize_optional_text(series.image_url.as_deref()),
        summary_text: normalize_optional_text(series.summary.as_deref()),
        rules_text,
        context_text: normalize_optional_text(series.context.as_deref()),
        additional_context: normalize_optional_text(series.additional_context.as_deref()),
        resolution_sources: normalize_text_list(&series.resolution_sources),
        resolution_timezone,
        start_time: series.start_time,
        cadence_seconds: series.cadence_seconds,
        market_duration_seconds: series.market_duration_seconds,
        oracle_address,
        outcomes,
        up_outcome_index: series.up_outcome_index,
        down_outcome_index: series.down_outcome_index,
        tie_outcome_index: series.tie_outcome_index,
        featured: series.featured,
        breaking: series.breaking,
        searchable: series.searchable,
        visible: series.visible,
        hide_resolved_by_default: series.hide_resolved_by_default,
        active: series.active,
        last_created_slot_start: None,
        created_by_user_id,
    })
}

fn validate_existing_series(series: &MarketAutoCreateSeriesRecord) -> Result<()> {
    validate_direction_indices(
        series.outcomes.len() as i32,
        series.up_outcome_index,
        series.down_outcome_index,
        series.tie_outcome_index,
    )
    .map_err(|error| anyhow!(error.to_string()))
}

fn build_create_market_request(
    series: &MarketAutoCreateSeriesRecord,
    title: String,
    slug: String,
    slot_start: DateTime<Utc>,
    slot_end: DateTime<Utc>,
) -> CreateMarketRequest {
    let resolution_sources = if series.resolution_sources.is_empty() {
        vec![format!("Coinbase Exchange {}", series.product_id)]
    } else {
        series.resolution_sources.clone()
    };

    CreateMarketRequest {
        market: CreateStandaloneMarketMetadataRequest {
            title,
            slug,
            category_slug: series.category_slug.clone(),
            subcategory_slug: series.subcategory_slug.clone(),
            tag_slugs: series.tag_slugs.clone(),
            image_url: series.image_url.clone(),
            summary: series.summary_text.clone(),
            rules: series.rules_text.clone(),
            context: series.context_text.clone(),
            additional_context: series.additional_context.clone(),
            resolution_sources,
            resolution_timezone: series.resolution_timezone.clone(),
            starts_at: Some(slot_start),
            sort_at: Some(slot_start),
            end_time: slot_end,
            outcomes: series.outcomes.clone(),
            featured: series.featured,
            breaking: series.breaking,
            searchable: series.searchable,
            visible: series.visible,
            hide_resolved_by_default: series.hide_resolved_by_default,
        },
        chain: CreateStandaloneMarketChainRequest {
            oracle_address: series.oracle_address.clone(),
            neg_risk: false,
        },
        publish: CreateEventPublishRequest {
            mode: CreateEventPublishMode::Publish,
        },
    }
}

fn build_slot_title(
    title_prefix: &str,
    slot_start: DateTime<Utc>,
    slot_end: DateTime<Utc>,
) -> String {
    format!(
        "{title_prefix} ({})",
        format_slot_window(slot_start, slot_end)
    )
}

fn build_slot_slug(slug_prefix: &str, slot_start: DateTime<Utc>) -> String {
    format!("{}-{}", slug_prefix, slot_start.format("%Y%m%d%H%M%S"))
}

fn format_slot_window(slot_start: DateTime<Utc>, slot_end: DateTime<Utc>) -> String {
    format!(
        "{} to {} UTC",
        slot_start.format("%Y-%m-%d %H:%M"),
        slot_end.format("%H:%M")
    )
}

fn slot_start_for_time(
    anchor: DateTime<Utc>,
    cadence_seconds: i64,
    now: DateTime<Utc>,
) -> DateTime<Utc> {
    let elapsed = now.signed_duration_since(anchor).num_seconds();
    let slot_index = elapsed.div_euclid(cadence_seconds);
    anchor + Duration::seconds(slot_index * cadence_seconds)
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

fn normalize_slug_like(raw: &str, field_name: &str) -> Result<String, AuthError> {
    let normalized = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|value| {
            if value.is_ascii_alphanumeric() {
                value
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("-");

    if normalized.is_empty() {
        return Err(AuthError::bad_request(format!(
            "{field_name} must contain letters or numbers"
        )));
    }

    Ok(normalized)
}

fn normalize_slug_list(values: &[String], field_name: &str) -> Result<Vec<String>, AuthError> {
    values
        .iter()
        .map(|value| normalize_slug_like(value, field_name))
        .collect()
}

fn normalize_required_text(raw: &str, field_name: &str) -> Result<String, AuthError> {
    let normalized = raw.trim();
    if normalized.is_empty() {
        return Err(AuthError::bad_request(format!("{field_name} is required")));
    }

    Ok(normalized.to_owned())
}

fn normalize_optional_text(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn normalize_text_list(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn normalize_binary_outcomes(values: &[String]) -> Result<Vec<String>, AuthError> {
    let normalized = normalize_text_list(values);
    if normalized.len() != 2 {
        return Err(AuthError::bad_request(
            "series outcomes must contain exactly two values",
        ));
    }
    if normalized[0] == normalized[1] {
        return Err(AuthError::bad_request(
            "series outcomes must be distinct values",
        ));
    }
    Ok(normalized)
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

#[cfg(test)]
mod tests {
    use super::{build_slot_slug, slot_start_for_time};
    use chrono::{TimeZone, Utc};

    #[test]
    fn derives_slot_start_from_anchor_and_now() {
        let anchor = Utc.with_ymd_and_hms(2026, 4, 11, 12, 0, 0).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 4, 11, 12, 7, 30).unwrap();

        assert_eq!(
            slot_start_for_time(anchor, 300, now),
            anchor + chrono::Duration::minutes(5)
        );
    }

    #[test]
    fn builds_timestamped_slot_slug() {
        let slot_start = Utc.with_ymd_and_hms(2026, 4, 11, 12, 5, 0).unwrap();
        assert_eq!(
            build_slot_slug("btc-up-down-5m", slot_start),
            "btc-up-down-5m-20260411120500"
        );
    }
}
