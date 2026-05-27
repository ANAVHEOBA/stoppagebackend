use axum::{Json, extract::State};

use crate::{
    app::AppState,
    module::public_config::schema::{
        PublicContractsAddressesResponse, PublicContractsConfigResponse,
    },
};

pub async fn contracts_config(
    State(state): State<AppState>,
) -> Json<PublicContractsConfigResponse> {
    Json(PublicContractsConfigResponse {
        chain_id: state.env.xlayer_chain_id,
        contracts: PublicContractsAddressesResponse {
            conditional_tokens: state.env.xlayer_conditional_tokens_address.clone(),
            usdc: state.env.xlayer_usdc_address.clone(),
            market_factory: state.env.xlayer_market_factory_address.clone(),
            liquidity_manager: state.env.xlayer_liquidity_manager_address.clone(),
            pool_exchange: state.env.xlayer_exchange_address.clone(),
            orderbook_exchange: state.env.xlayer_orderbook_exchange_address.clone(),
            redemption: state.env.xlayer_redemption_address.clone(),
            neg_risk_adapter: state.env.xlayer_neg_risk_adapter_address.clone(),
        },
    })
}
