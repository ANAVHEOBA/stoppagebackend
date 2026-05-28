use axum::{
    Json,
    extract::{Extension, Multipart, Path, Query, State},
    response::Response,
};
use serde_json::json;

use crate::{
    app::AppState,
    module::{
        auth::error::AuthError,
        market::schema::{
            AdminEventDetailResponse, AdminEventMarketsQuery, AdminEventMarketsResponse,
            AdminListEventsQuery, BootstrapEventLiquidityRequest, BootstrapMarketLiquidityRequest,
            CategoryMarketsQuery, ConfigureMarketAutoCreateSeriesRequest,
            ConfigureMarketAutoResolveRequest, CreateEventMarketLadderRequest,
            CreateEventMarketsRequest, CreateEventMarketsResponse, CreateEventRequest,
            CreateEventResponse, CreateMarketRequest, CreateMarketResponse,
            CreateMatchEventRequest, DisputeMarketResolutionRequest,
            EmergencyMarketResolutionRequest, EventDetailResponse, EventLiquidityBootstrapResponse,
            EventMarketsQuery, EventMarketsResponse, ListEventsQuery, ListMarketsQuery,
            MarketAutoCreateSeriesResponse, MarketAutoResolveConfigResponse,
            MarketLiquidityBootstrapResponse, MarketPriceHistoryQuery, MarketPricesResponse,
            MarketResolutionWorkflowResponse, MarketTradesResponse, MarketTradingStatusResponse,
            MarketsHomeQuery, MatchMarketCatalogResponse, NegRiskRegistrationResponse,
            ProposeMarketResolutionRequest, RegisterNegRiskEventRequest, SearchMarketsQuery,
            SetMarketPricesRequest, UpdateEventMatchupImagesResponse, UpdateEventMatchupRequest,
            UpdateMarketRequest, UpdateMarketResponse,
        },
    },
    service::{
        cache::{self, HOT_FEED_TTL_SECS, LONG_TTL_SECS, SHORT_TTL_SECS, STANDARD_TTL_SECS},
        jwt::AuthenticatedUser,
        market::{
            EventMatchupImageFileInput, UpdateEventMatchupImagesInput, admin_get_event_by_id,
            admin_get_event_markets, admin_list_events, bootstrap_event_liquidity,
            bootstrap_market_liquidity, create_event, create_event_market_ladder,
            create_event_markets, create_market, create_match_event_bundle,
            dispute_market_resolution, emergency_market_resolution, finalize_market_resolution,
            get_category_by_slug, get_event_by_id, get_event_markets, get_market_activity,
            get_market_by_condition_id, get_market_by_id, get_market_by_slug, get_market_liquidity,
            get_market_orderbook, get_market_outcomes, get_market_price_history, get_market_quote,
            get_market_resolution, get_market_trades, get_markets_home, get_match_market_catalog,
            get_related_markets, list_categories, list_events, list_markets, list_tags,
            pause_market, propose_market_resolution, publish_existing_event,
            publish_existing_event_markets, register_event_neg_risk, search_markets,
            set_market_prices, unpause_market, update_event_matchup, update_event_matchup_images,
            update_market,
        },
        market_auto_create::configure_market_auto_create_series,
        market_auto_resolution::configure_market_auto_resolve_coinbase,
    },
};
use uuid::Uuid;

pub async fn markets_home(
    State(state): State<AppState>,
    Query(query): Query<MarketsHomeQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:home", &query)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_markets_home(&state, query).await },
    )
    .await
}

pub async fn markets_index(
    State(state): State<AppState>,
    Query(query): Query<ListMarketsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:index", &query)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { list_markets(&state, query).await },
    )
    .await
}

pub async fn markets_search(
    State(state): State<AppState>,
    Query(query): Query<SearchMarketsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:search", &query)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { search_markets(&state, query).await },
    )
    .await
}

pub async fn market_show(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:show:id", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_by_id(&state, market_id).await },
    )
    .await
}

pub async fn market_show_by_slug(
    State(state): State<AppState>,
    Path(slug): Path<String>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:show:slug", &slug)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_by_slug(&state, slug).await },
    )
    .await
}

pub async fn market_show_by_condition(
    State(state): State<AppState>,
    Path(condition_id): Path<String>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:show:condition", &condition_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_by_condition_id(&state, condition_id).await },
    )
    .await
}

pub async fn market_outcomes(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:outcomes", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_outcomes(&state, market_id).await },
    )
    .await
}

pub async fn market_activity(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:activity", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_activity(&state, market_id).await },
    )
    .await
}

pub async fn market_quote(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:quote", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { get_market_quote(&state, market_id).await },
    )
    .await
}

pub async fn market_price_history(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
    Query(query): Query<MarketPriceHistoryQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key(
        "markets:price_history",
        &json!({ "market_id": market_id, "query": query }),
    )?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { get_market_price_history(&state, market_id, query).await },
    )
    .await
}

pub async fn market_orderbook(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:orderbook", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { get_market_orderbook(&state, market_id).await },
    )
    .await
}

pub async fn market_trades(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MarketTradesResponse>, AuthError> {
    Ok(Json(get_market_trades(&state, market_id).await?))
}

pub async fn market_liquidity(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:liquidity", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { get_market_liquidity(&state, market_id).await },
    )
    .await
}

pub async fn market_resolution(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:resolution", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_market_resolution(&state, market_id).await },
    )
    .await
}

pub async fn market_related(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("markets:related", &market_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_related_markets(&state, market_id).await },
    )
    .await
}

pub async fn events_index(
    State(state): State<AppState>,
    Query(query): Query<ListEventsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("events:index", &query)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        HOT_FEED_TTL_SECS,
        move || async move { list_events(&state, query).await },
    )
    .await
}

pub async fn event_show(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("events:show", &event_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_event_by_id(&state, event_id).await },
    )
    .await
}

pub async fn event_markets(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Query(query): Query<EventMarketsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key(
        "events:markets",
        &json!({ "event_id": event_id, "query": query }),
    )?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        HOT_FEED_TTL_SECS,
        move || async move { get_event_markets(&state, event_id, query).await },
    )
    .await
}

pub async fn categories_index(State(state): State<AppState>) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("categories:index", &())?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        LONG_TTL_SECS,
        move || async move { list_categories(&state).await },
    )
    .await
}

pub async fn category_show(
    State(state): State<AppState>,
    Path(slug): Path<String>,
    Query(query): Query<CategoryMarketsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("categories:show", &json!({ "slug": slug, "query": query }))?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        STANDARD_TTL_SECS,
        move || async move { get_category_by_slug(&state, slug, query).await },
    )
    .await
}

pub async fn tags_index(State(state): State<AppState>) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("tags:index", &())?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        LONG_TTL_SECS,
        move || async move { list_tags(&state).await },
    )
    .await
}

pub async fn create_event_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Json(payload): Json<CreateEventRequest>,
) -> Result<Json<CreateEventResponse>, AuthError> {
    Ok(Json(
        create_event(&state, authenticated_user, payload).await?,
    ))
}

pub async fn create_match_event_bundle_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Json(payload): Json<CreateMatchEventRequest>,
) -> Result<Json<AdminEventMarketsResponse>, AuthError> {
    Ok(Json(
        create_match_event_bundle(&state, authenticated_user, payload).await?,
    ))
}

pub async fn admin_match_market_catalog(
    State(state): State<AppState>,
    Path(sport_slug): Path<String>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("admin:events:matches:catalog", &sport_slug)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        LONG_TTL_SECS,
        move || async move {
            let response: MatchMarketCatalogResponse =
                get_match_market_catalog(&state, sport_slug).await?;
            Ok(response)
        },
    )
    .await
}

pub async fn admin_events_index(
    State(state): State<AppState>,
    Query(query): Query<AdminListEventsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("admin:events:index", &query)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { admin_list_events(&state, query).await },
    )
    .await
}

pub async fn admin_event_show(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("admin:events:show", &event_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { admin_get_event_by_id(&state, event_id).await },
    )
    .await
}

pub async fn admin_event_markets(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Query(query): Query<AdminEventMarketsQuery>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key(
        "admin:events:markets",
        &json!({ "event_id": event_id, "query": query }),
    )?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { admin_get_event_markets(&state, event_id, query).await },
    )
    .await
}

pub async fn create_event_markets_draft(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<CreateEventMarketsRequest>,
) -> Result<Json<CreateEventMarketsResponse>, AuthError> {
    Ok(Json(create_event_markets(&state, event_id, payload).await?))
}

pub async fn publish_event_shell(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
) -> Result<Json<EventDetailResponse>, AuthError> {
    Ok(Json(publish_existing_event(&state, event_id).await?))
}

pub async fn publish_event_markets_batch(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
) -> Result<Json<EventMarketsResponse>, AuthError> {
    Ok(Json(
        publish_existing_event_markets(&state, event_id).await?,
    ))
}

pub async fn update_event_matchup_draft(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<UpdateEventMatchupRequest>,
) -> Result<Json<AdminEventDetailResponse>, AuthError> {
    Ok(Json(
        update_event_matchup(&state, event_id, payload.matchup).await?,
    ))
}

pub async fn update_event_matchup_images_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(event_id): Path<Uuid>,
    multipart: Multipart,
) -> Result<Json<UpdateEventMatchupImagesResponse>, AuthError> {
    let payload = parse_matchup_image_upload(multipart).await?;

    Ok(Json(
        update_event_matchup_images(&state, authenticated_user, event_id, payload).await?,
    ))
}

pub async fn create_event_market_ladder_draft(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<CreateEventMarketLadderRequest>,
) -> Result<Json<CreateEventMarketsResponse>, AuthError> {
    Ok(Json(
        create_event_market_ladder(&state, event_id, payload).await?,
    ))
}

pub async fn create_market_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Json(payload): Json<CreateMarketRequest>,
) -> Result<Json<CreateMarketResponse>, AuthError> {
    Ok(Json(
        create_market(&state, authenticated_user, payload).await?,
    ))
}

pub async fn configure_market_auto_create_series_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Json(payload): Json<ConfigureMarketAutoCreateSeriesRequest>,
) -> Result<Json<MarketAutoCreateSeriesResponse>, AuthError> {
    Ok(Json(
        configure_market_auto_create_series(&state, authenticated_user, payload).await?,
    ))
}

pub async fn update_market_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<UpdateMarketRequest>,
) -> Result<Json<UpdateMarketResponse>, AuthError> {
    Ok(Json(update_market(&state, market_id, payload).await?))
}

pub async fn set_market_prices_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<SetMarketPricesRequest>,
) -> Result<Json<MarketPricesResponse>, AuthError> {
    Ok(Json(set_market_prices(&state, market_id, payload).await?))
}

pub async fn configure_market_auto_resolve_coinbase_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<ConfigureMarketAutoResolveRequest>,
) -> Result<Json<MarketAutoResolveConfigResponse>, AuthError> {
    Ok(Json(
        configure_market_auto_resolve_coinbase(&state, market_id, payload).await?,
    ))
}

async fn parse_matchup_image_upload(
    mut multipart: Multipart,
) -> Result<UpdateEventMatchupImagesInput, AuthError> {
    let mut scope: Option<String> = None;
    let mut home: Option<EventMatchupImageFileInput> = None;
    let mut away: Option<EventMatchupImageFileInput> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|error| AuthError::bad_request(format!("invalid multipart body: {error}")))?
    {
        let field_name = field.name().unwrap_or_default().to_owned();

        match field_name.as_str() {
            "scope" | "folder" => {
                let raw_scope = field.text().await.map_err(|error| {
                    AuthError::bad_request(format!("invalid scope field: {error}"))
                })?;

                let trimmed = raw_scope.trim();
                if !trimmed.is_empty() {
                    scope = Some(trimmed.to_owned());
                }
            }
            "home_file" | "home_image" | "home" => {
                if home.is_some() {
                    return Err(AuthError::bad_request(
                        "home image can only be uploaded once per request",
                    ));
                }

                home = Some(read_matchup_image_field(field_name.as_str(), field).await?);
            }
            "away_file" | "away_image" | "away" => {
                if away.is_some() {
                    return Err(AuthError::bad_request(
                        "away image can only be uploaded once per request",
                    ));
                }

                away = Some(read_matchup_image_field(field_name.as_str(), field).await?);
            }
            _ => {}
        }
    }

    Ok(UpdateEventMatchupImagesInput { scope, home, away })
}

async fn read_matchup_image_field(
    field_name: &str,
    field: axum::extract::multipart::Field<'_>,
) -> Result<EventMatchupImageFileInput, AuthError> {
    let content_type = field
        .content_type()
        .map(str::to_owned)
        .ok_or_else(|| AuthError::bad_request(format!("{field_name} content type is required")))?;
    let file_name = field.file_name().map(str::to_owned).unwrap_or_else(|| {
        let extension = default_matchup_image_extension(&content_type);
        format!("{field_name}.{extension}")
    });
    let bytes = field
        .bytes()
        .await
        .map_err(|error| AuthError::bad_request(format!("invalid {field_name} payload: {error}")))?
        .to_vec();

    Ok(EventMatchupImageFileInput {
        file_name,
        content_type,
        bytes,
    })
}

fn default_matchup_image_extension(content_type: &str) -> &'static str {
    match content_type {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/svg+xml" => "svg",
        "image/avif" => "avif",
        _ => "bin",
    }
}

pub async fn bootstrap_market_liquidity_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<BootstrapMarketLiquidityRequest>,
) -> Result<Json<MarketLiquidityBootstrapResponse>, AuthError> {
    Ok(Json(
        bootstrap_market_liquidity(&state, market_id, payload).await?,
    ))
}

pub async fn bootstrap_event_liquidity_draft(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<BootstrapEventLiquidityRequest>,
) -> Result<Json<EventLiquidityBootstrapResponse>, AuthError> {
    Ok(Json(
        bootstrap_event_liquidity(&state, event_id, payload).await?,
    ))
}

pub async fn pause_market_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MarketTradingStatusResponse>, AuthError> {
    Ok(Json(pause_market(&state, market_id).await?))
}

pub async fn unpause_market_draft(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MarketTradingStatusResponse>, AuthError> {
    Ok(Json(unpause_market(&state, market_id).await?))
}

pub async fn propose_market_resolution_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<ProposeMarketResolutionRequest>,
) -> Result<Json<MarketResolutionWorkflowResponse>, AuthError> {
    Ok(Json(
        propose_market_resolution(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn dispute_market_resolution_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<DisputeMarketResolutionRequest>,
) -> Result<Json<MarketResolutionWorkflowResponse>, AuthError> {
    Ok(Json(
        dispute_market_resolution(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn finalize_market_resolution_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MarketResolutionWorkflowResponse>, AuthError> {
    Ok(Json(
        finalize_market_resolution(&state, authenticated_user, market_id).await?,
    ))
}

pub async fn emergency_market_resolution_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<EmergencyMarketResolutionRequest>,
) -> Result<Json<MarketResolutionWorkflowResponse>, AuthError> {
    Ok(Json(
        emergency_market_resolution(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn register_event_neg_risk_draft(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<RegisterNegRiskEventRequest>,
) -> Result<Json<NegRiskRegistrationResponse>, AuthError> {
    Ok(Json(
        register_event_neg_risk(&state, authenticated_user, event_id, payload).await?,
    ))
}
