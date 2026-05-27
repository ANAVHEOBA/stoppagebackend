use axum::{
    Router, middleware as axum_middleware,
    routing::{get, post},
};

use crate::{
    app::AppState,
    middleware::user::require_auth,
    module::liquidity::controller::{
        add_outcome_liquidity, deposit_collateral, deposit_inventory, deposit_outcome_inventory,
        event_liquidity, market_outcome_liquidity, my_event_liquidity, my_market_liquidity,
        my_market_outcome_liquidity, remove_liquidity, remove_outcome_liquidity,
        split_add_multi_outcome, split_multi_outcome, withdraw_collateral, withdraw_inventory,
        withdraw_outcome_inventory,
    },
};

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/events/{event_id}/liquidity", get(event_liquidity))
        .route(
            "/markets/{market_id}/liquidity/outcomes",
            get(market_outcome_liquidity),
        )
}

pub fn me_router(state: AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/me/liquidity/markets/{market_id}",
            get(my_market_liquidity),
        )
        .route("/me/liquidity/events/{event_id}", get(my_event_liquidity))
        .route(
            "/me/liquidity/markets/{market_id}/outcomes",
            get(my_market_outcome_liquidity),
        )
        .route(
            "/me/liquidity/markets/{market_id}/deposit-inventory",
            post(deposit_inventory),
        )
        .route(
            "/me/liquidity/markets/{market_id}/deposit-collateral",
            post(deposit_collateral),
        )
        .route(
            "/me/liquidity/markets/{market_id}/split-multi-outcome",
            post(split_multi_outcome),
        )
        .route(
            "/me/liquidity/markets/{market_id}/split-add-multi-outcome",
            post(split_add_multi_outcome),
        )
        .route(
            "/me/liquidity/markets/{market_id}/remove",
            post(remove_liquidity),
        )
        .route(
            "/me/liquidity/markets/{market_id}/withdraw-inventory",
            post(withdraw_inventory),
        )
        .route(
            "/me/liquidity/markets/{market_id}/withdraw-collateral",
            post(withdraw_collateral),
        )
        .route(
            "/me/liquidity/markets/{market_id}/outcomes/{outcome_index}/deposit-inventory",
            post(deposit_outcome_inventory),
        )
        .route(
            "/me/liquidity/markets/{market_id}/outcomes/{outcome_index}/add",
            post(add_outcome_liquidity),
        )
        .route(
            "/me/liquidity/markets/{market_id}/outcomes/{outcome_index}/remove",
            post(remove_outcome_liquidity),
        )
        .route(
            "/me/liquidity/markets/{market_id}/outcomes/{outcome_index}/withdraw-inventory",
            post(withdraw_outcome_inventory),
        )
        .route_layer(axum_middleware::from_fn_with_state(state, require_auth))
}
