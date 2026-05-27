use axum::{
    Json,
    extract::{Extension, Path, State},
    response::Response,
};
use uuid::Uuid;

use crate::{
    app::AppState,
    module::{auth::error::AuthError, liquidity::schema::*},
    service::{
        cache::{self, SHORT_TTL_SECS},
        jwt::AuthenticatedUser,
        liquidity::{
            add_market_outcome_liquidity, deposit_market_collateral, deposit_market_inventory,
            deposit_market_outcome_inventory, get_event_liquidity, get_market_outcome_liquidity,
            get_my_event_liquidity, get_my_market_liquidity, get_my_market_outcome_liquidity,
            remove_market_liquidity, remove_market_outcome_liquidity,
            split_add_market_multi_outcome, split_market_multi_outcome, withdraw_market_collateral,
            withdraw_market_inventory, withdraw_market_outcome_inventory,
        },
    },
};

pub async fn event_liquidity(
    State(state): State<AppState>,
    Path(event_id): Path<Uuid>,
) -> Result<Response, AuthError> {
    let cache_client = state.cache.clone();
    let key = cache::build_cache_key("events:liquidity", &event_id)?;

    cache::cached_json_response(
        cache_client.as_ref(),
        key,
        SHORT_TTL_SECS,
        move || async move { get_event_liquidity(&state, event_id).await },
    )
    .await
}

pub async fn my_market_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MyMarketLiquidityResponse>, AuthError> {
    Ok(Json(
        get_my_market_liquidity(&state, authenticated_user, market_id).await?,
    ))
}

pub async fn market_outcome_liquidity(
    State(state): State<AppState>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MarketOutcomeLiquidityResponse>, AuthError> {
    Ok(Json(get_market_outcome_liquidity(&state, market_id).await?))
}

pub async fn my_market_outcome_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
) -> Result<Json<MyMarketOutcomeLiquidityResponse>, AuthError> {
    Ok(Json(
        get_my_market_outcome_liquidity(&state, authenticated_user, market_id).await?,
    ))
}

pub async fn my_event_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(event_id): Path<Uuid>,
) -> Result<Json<MyEventLiquidityResponse>, AuthError> {
    Ok(Json(
        get_my_event_liquidity(&state, authenticated_user, event_id).await?,
    ))
}

pub async fn deposit_inventory(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<DepositInventoryRequest>,
) -> Result<Json<LiquidityWriteResponse>, AuthError> {
    Ok(Json(
        deposit_market_inventory(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn deposit_collateral(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<DepositCollateralRequest>,
) -> Result<Json<LiquidityWriteResponse>, AuthError> {
    Ok(Json(
        deposit_market_collateral(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn split_multi_outcome(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<SplitMultiOutcomeRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        split_market_multi_outcome(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn split_add_multi_outcome(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<SplitAddMultiOutcomeRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        split_add_market_multi_outcome(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn remove_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<RemoveLiquidityRequest>,
) -> Result<Json<LiquidityWriteResponse>, AuthError> {
    Ok(Json(
        remove_market_liquidity(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn withdraw_inventory(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<WithdrawInventoryRequest>,
) -> Result<Json<LiquidityWriteResponse>, AuthError> {
    Ok(Json(
        withdraw_market_inventory(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn withdraw_collateral(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path(market_id): Path<Uuid>,
    Json(payload): Json<WithdrawCollateralRequest>,
) -> Result<Json<LiquidityWriteResponse>, AuthError> {
    Ok(Json(
        withdraw_market_collateral(&state, authenticated_user, market_id, payload).await?,
    ))
}

pub async fn deposit_outcome_inventory(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path((market_id, outcome_index)): Path<(Uuid, u32)>,
    Json(payload): Json<OutcomeLiquidityAmountRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        deposit_market_outcome_inventory(
            &state,
            authenticated_user,
            market_id,
            outcome_index,
            payload,
        )
        .await?,
    ))
}

pub async fn add_outcome_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path((market_id, outcome_index)): Path<(Uuid, u32)>,
    Json(payload): Json<OutcomeLiquidityAmountRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        add_market_outcome_liquidity(
            &state,
            authenticated_user,
            market_id,
            outcome_index,
            payload,
        )
        .await?,
    ))
}

pub async fn remove_outcome_liquidity(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path((market_id, outcome_index)): Path<(Uuid, u32)>,
    Json(payload): Json<OutcomeLiquidityAmountRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        remove_market_outcome_liquidity(
            &state,
            authenticated_user,
            market_id,
            outcome_index,
            payload,
        )
        .await?,
    ))
}

pub async fn withdraw_outcome_inventory(
    State(state): State<AppState>,
    Extension(authenticated_user): Extension<AuthenticatedUser>,
    Path((market_id, outcome_index)): Path<(Uuid, u32)>,
    Json(payload): Json<WithdrawOutcomeInventoryRequest>,
) -> Result<Json<OutcomeLiquidityWriteResponse>, AuthError> {
    Ok(Json(
        withdraw_market_outcome_inventory(
            &state,
            authenticated_user,
            market_id,
            outcome_index,
            payload,
        )
        .await?,
    ))
}
