use chrono::Utc;
use ethers_core::types::U256;
use uuid::Uuid;

use crate::{
    app::AppState,
    module::{
        auth::{error::AuthError, model::ACCOUNT_KIND_SMART_ACCOUNT},
        liquidity::schema::*,
        market::model::MarketRecord,
    },
    service::{
        auth::normalize_wallet_address,
        jwt::AuthenticatedUser,
        liquidity::{
            chain_read, chain_write, eoa_write,
            format::{
                liquidity_position_response, liquidity_totals_response, outcome_liquidity_response,
                parse_amount,
            },
            view::build_market_response,
            wallet::{
                load_smart_account_context, load_wallet_account_context,
                maybe_load_managed_eoa_context,
            },
        },
    },
};

use super::context::load_public_market_context;

enum LiquidityWriteAction {
    DepositInventory {
        yes_amount: U256,
        no_amount: U256,
    },
    DepositCollateral {
        amount: U256,
    },
    Remove {
        yes_amount: U256,
        no_amount: U256,
    },
    WithdrawInventory {
        yes_amount: U256,
        no_amount: U256,
        recipient: String,
    },
    WithdrawCollateral {
        amount: U256,
        recipient: String,
    },
}

impl LiquidityWriteAction {
    fn name(&self) -> &'static str {
        match self {
            Self::DepositInventory { .. } => "deposit_inventory",
            Self::DepositCollateral { .. } => "deposit_collateral",
            Self::Remove { .. } => "remove",
            Self::WithdrawInventory { .. } => "withdraw_inventory",
            Self::WithdrawCollateral { .. } => "withdraw_collateral",
        }
    }
}

enum MultiOutcomeLiquidityWriteAction {
    Split {
        amount: U256,
    },
    SplitAdd {
        amount: U256,
    },
    DepositInventory {
        outcome_index: u32,
        amount: U256,
    },
    Add {
        outcome_index: u32,
        amount: U256,
    },
    Remove {
        outcome_index: u32,
        amount: U256,
    },
    WithdrawInventory {
        outcome_index: u32,
        amount: U256,
        recipient: String,
    },
}

impl MultiOutcomeLiquidityWriteAction {
    fn name(&self) -> &'static str {
        match self {
            Self::Split { .. } => "split_multi_outcome",
            Self::SplitAdd { .. } => "split_add_multi_outcome",
            Self::DepositInventory { .. } => "deposit_outcome_inventory",
            Self::Add { .. } => "add_outcome_liquidity",
            Self::Remove { .. } => "remove_outcome_liquidity",
            Self::WithdrawInventory { .. } => "withdraw_outcome_inventory",
        }
    }

    fn outcome_index(&self) -> Option<u32> {
        match self {
            Self::Split { .. } | Self::SplitAdd { .. } => None,
            Self::DepositInventory { outcome_index, .. }
            | Self::Add { outcome_index, .. }
            | Self::Remove { outcome_index, .. }
            | Self::WithdrawInventory { outcome_index, .. } => Some(*outcome_index),
        }
    }
}

pub async fn deposit_market_inventory(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: DepositInventoryRequest,
) -> Result<LiquidityWriteResponse, AuthError> {
    let yes_amount = parse_amount(&payload.liquidity.yes_amount, "liquidity.yes_amount", true)?;
    let no_amount = parse_amount(&payload.liquidity.no_amount, "liquidity.no_amount", true)?;
    ensure_inventory_pair_non_zero(yes_amount, no_amount)?;
    execute_market_write(
        state,
        authenticated_user,
        market_id,
        LiquidityWriteAction::DepositInventory {
            yes_amount,
            no_amount,
        },
    )
    .await
}

pub async fn deposit_market_collateral(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: DepositCollateralRequest,
) -> Result<LiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_write(
        state,
        authenticated_user,
        market_id,
        LiquidityWriteAction::DepositCollateral { amount },
    )
    .await
}

pub async fn remove_market_liquidity(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: RemoveLiquidityRequest,
) -> Result<LiquidityWriteResponse, AuthError> {
    let yes_amount = parse_amount(&payload.liquidity.yes_amount, "liquidity.yes_amount", true)?;
    let no_amount = parse_amount(&payload.liquidity.no_amount, "liquidity.no_amount", true)?;
    ensure_inventory_pair_non_zero(yes_amount, no_amount)?;
    execute_market_write(
        state,
        authenticated_user,
        market_id,
        LiquidityWriteAction::Remove {
            yes_amount,
            no_amount,
        },
    )
    .await
}

pub async fn withdraw_market_inventory(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: WithdrawInventoryRequest,
) -> Result<LiquidityWriteResponse, AuthError> {
    let yes_amount = parse_amount(&payload.liquidity.yes_amount, "liquidity.yes_amount", true)?;
    let no_amount = parse_amount(&payload.liquidity.no_amount, "liquidity.no_amount", true)?;
    ensure_inventory_pair_non_zero(yes_amount, no_amount)?;
    let wallet = load_wallet_account_context(state, authenticated_user.user_id).await?;
    let recipient = resolve_recipient(
        payload.liquidity.recipient.as_deref(),
        &wallet.wallet_address,
    )?;
    execute_market_write(
        state,
        authenticated_user,
        market_id,
        LiquidityWriteAction::WithdrawInventory {
            yes_amount,
            no_amount,
            recipient,
        },
    )
    .await
}

pub async fn withdraw_market_collateral(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: WithdrawCollateralRequest,
) -> Result<LiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    let wallet = load_wallet_account_context(state, authenticated_user.user_id).await?;
    let recipient = resolve_recipient(
        payload.liquidity.recipient.as_deref(),
        &wallet.wallet_address,
    )?;
    execute_market_write(
        state,
        authenticated_user,
        market_id,
        LiquidityWriteAction::WithdrawCollateral { amount, recipient },
    )
    .await
}

pub async fn split_market_multi_outcome(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: SplitMultiOutcomeRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::Split { amount },
    )
    .await
}

pub async fn split_add_market_multi_outcome(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    payload: SplitAddMultiOutcomeRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::SplitAdd { amount },
    )
    .await
}

pub async fn deposit_market_outcome_inventory(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    outcome_index: u32,
    payload: OutcomeLiquidityAmountRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::DepositInventory {
            outcome_index,
            amount,
        },
    )
    .await
}

pub async fn add_market_outcome_liquidity(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    outcome_index: u32,
    payload: OutcomeLiquidityAmountRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::Add {
            outcome_index,
            amount,
        },
    )
    .await
}

pub async fn remove_market_outcome_liquidity(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    outcome_index: u32,
    payload: OutcomeLiquidityAmountRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::Remove {
            outcome_index,
            amount,
        },
    )
    .await
}

pub async fn withdraw_market_outcome_inventory(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    outcome_index: u32,
    payload: WithdrawOutcomeInventoryRequest,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let amount = parse_amount(&payload.liquidity.amount, "liquidity.amount", false)?;
    let wallet = load_wallet_account_context(state, authenticated_user.user_id).await?;
    let recipient = resolve_recipient(
        payload.liquidity.recipient.as_deref(),
        &wallet.wallet_address,
    )?;
    execute_market_multi_outcome_write(
        state,
        authenticated_user,
        market_id,
        MultiOutcomeLiquidityWriteAction::WithdrawInventory {
            outcome_index,
            amount,
            recipient,
        },
    )
    .await
}

async fn execute_market_write(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    action: LiquidityWriteAction,
) -> Result<LiquidityWriteResponse, AuthError> {
    let context = load_public_market_context(state, market_id).await?;
    let wallet = load_wallet_account_context(state, authenticated_user.user_id).await?;
    let user_id = authenticated_user.user_id;
    let condition_id = context
        .market
        .condition_id
        .as_deref()
        .ok_or_else(|| AuthError::bad_request("market is not published on-chain"))?;
    let tx_hash = if wallet.account_kind == ACCOUNT_KIND_SMART_ACCOUNT {
        let signer = load_smart_account_context(state, user_id).await?;
        match &action {
            LiquidityWriteAction::DepositInventory {
                yes_amount,
                no_amount,
            } => chain_write::deposit_inventory(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::DepositCollateral { amount } => chain_write::deposit_collateral(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::Remove {
                yes_amount,
                no_amount,
            } => chain_write::remove_liquidity(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::WithdrawInventory {
                yes_amount,
                no_amount,
                recipient,
            } => chain_write::withdraw_inventory(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
                recipient,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::WithdrawCollateral { amount, recipient } => {
                chain_write::withdraw_collateral(
                    &state.env,
                    &state.http_client,
                    &signer,
                    condition_id,
                    *amount,
                    recipient,
                )
                .await
                .map(|tx| tx.tx_hash)
            }
        }
    } else if let Some(signer) = maybe_load_managed_eoa_context(state, user_id).await? {
        match &action {
            LiquidityWriteAction::DepositInventory {
                yes_amount,
                no_amount,
            } => eoa_write::deposit_inventory(
                &state.env,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::DepositCollateral { amount } => {
                eoa_write::deposit_collateral(&state.env, &signer, condition_id, *amount)
                    .await
                    .map(|tx| tx.tx_hash)
            }
            LiquidityWriteAction::Remove {
                yes_amount,
                no_amount,
            } => eoa_write::remove_liquidity(
                &state.env,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::WithdrawInventory {
                yes_amount,
                no_amount,
                recipient,
            } => eoa_write::withdraw_inventory(
                &state.env,
                &signer,
                condition_id,
                *yes_amount,
                *no_amount,
                recipient,
            )
            .await
            .map(|tx| tx.tx_hash),
            LiquidityWriteAction::WithdrawCollateral { amount, recipient } => {
                eoa_write::withdraw_collateral(
                    &state.env,
                    &signer,
                    condition_id,
                    *amount,
                    recipient,
                )
                .await
                .map(|tx| tx.tx_hash)
            }
        }
    } else {
        return Err(AuthError::forbidden(
            "liquidity write routes require a backend-managed EOA or smart-account wallet",
        ));
    }
    .map_err(|error| map_liquidity_chain_error(action.name(), error))?;

    let position =
        chain_read::get_liquidity_position(&state.env, condition_id, &wallet.wallet_address)
            .await
            .map_err(|error| AuthError::internal("market position read failed", error))?;
    let market_liquidity = chain_read::get_market_liquidity(&state.env, condition_id)
        .await
        .map_err(|error| AuthError::internal("market liquidity read failed", error))?;

    Ok(LiquidityWriteResponse {
        event: (&context.event).into(),
        on_chain: (&context.event).into(),
        market: build_market_response(state, &context.market).await?,
        wallet_address: wallet.wallet_address,
        action: action.name().to_owned(),
        tx_hash,
        position: liquidity_position_response(&position),
        market_liquidity: liquidity_totals_response(&market_liquidity),
        updated_at: Utc::now(),
    })
}

async fn execute_market_multi_outcome_write(
    state: &AppState,
    authenticated_user: AuthenticatedUser,
    market_id: Uuid,
    action: MultiOutcomeLiquidityWriteAction,
) -> Result<OutcomeLiquidityWriteResponse, AuthError> {
    let context = load_public_market_context(state, market_id).await?;
    ensure_multi_outcome_market(&context.market)?;
    if let Some(outcome_index) = action.outcome_index() {
        ensure_valid_outcome_index(&context.market, outcome_index)?;
    }

    let wallet = load_wallet_account_context(state, authenticated_user.user_id).await?;
    let user_id = authenticated_user.user_id;
    let condition_id = context
        .market
        .condition_id
        .as_deref()
        .ok_or_else(|| AuthError::bad_request("market is not published on-chain"))?;
    let tx_hash = if wallet.account_kind == ACCOUNT_KIND_SMART_ACCOUNT {
        let signer = load_smart_account_context(state, user_id).await?;
        match &action {
            MultiOutcomeLiquidityWriteAction::Split { amount } => chain_write::split_multi_outcome(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::SplitAdd { amount } => {
                chain_write::split_add_multi_outcome(
                    &state.env,
                    &state.http_client,
                    &signer,
                    condition_id,
                    *amount,
                )
                .await
                .map(|tx| tx.tx_hash)
            }
            MultiOutcomeLiquidityWriteAction::DepositInventory {
                outcome_index,
                amount,
            } => chain_write::deposit_outcome_inventory(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::Add {
                outcome_index,
                amount,
            } => chain_write::add_outcome_liquidity(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::Remove {
                outcome_index,
                amount,
            } => chain_write::remove_outcome_liquidity(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::WithdrawInventory {
                outcome_index,
                amount,
                recipient,
            } => chain_write::withdraw_outcome_inventory(
                &state.env,
                &state.http_client,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
                recipient,
            )
            .await
            .map(|tx| tx.tx_hash),
        }
    } else if let Some(signer) = maybe_load_managed_eoa_context(state, user_id).await? {
        match &action {
            MultiOutcomeLiquidityWriteAction::Split { amount } => {
                eoa_write::split_multi_outcome(&state.env, &signer, condition_id, *amount)
                    .await
                    .map(|tx| tx.tx_hash)
            }
            MultiOutcomeLiquidityWriteAction::SplitAdd { amount } => {
                eoa_write::split_add_multi_outcome(&state.env, &signer, condition_id, *amount)
                    .await
                    .map(|tx| tx.tx_hash)
            }
            MultiOutcomeLiquidityWriteAction::DepositInventory {
                outcome_index,
                amount,
            } => eoa_write::deposit_outcome_inventory(
                &state.env,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::Add {
                outcome_index,
                amount,
            } => eoa_write::add_outcome_liquidity(
                &state.env,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::Remove {
                outcome_index,
                amount,
            } => eoa_write::remove_outcome_liquidity(
                &state.env,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
            )
            .await
            .map(|tx| tx.tx_hash),
            MultiOutcomeLiquidityWriteAction::WithdrawInventory {
                outcome_index,
                amount,
                recipient,
            } => eoa_write::withdraw_outcome_inventory(
                &state.env,
                &signer,
                condition_id,
                *outcome_index,
                *amount,
                recipient,
            )
            .await
            .map(|tx| tx.tx_hash),
        }
    } else {
        return Err(AuthError::forbidden(
            "liquidity write routes require a backend-managed EOA or smart-account wallet",
        ));
    }
    .map_err(|error| map_liquidity_chain_error(action.name(), error))?;

    let position =
        chain_read::get_liquidity_position(&state.env, condition_id, &wallet.wallet_address)
            .await
            .map_err(|error| AuthError::internal("market position read failed", error))?;
    let position_outcomes =
        load_outcome_responses(state, &context.market, Some(&wallet.wallet_address)).await?;
    let market_outcomes = load_outcome_responses(state, &context.market, None).await?;

    Ok(OutcomeLiquidityWriteResponse {
        event: (&context.event).into(),
        on_chain: (&context.event).into(),
        market: build_market_response(state, &context.market).await?,
        wallet_address: wallet.wallet_address,
        action: action.name().to_owned(),
        tx_hash,
        claimable_collateral_amount: liquidity_position_response(&position)
            .claimable_collateral_amount,
        position_outcomes,
        market_outcomes,
        updated_at: Utc::now(),
    })
}

fn ensure_inventory_pair_non_zero(yes_amount: U256, no_amount: U256) -> Result<(), AuthError> {
    if yes_amount.is_zero() && no_amount.is_zero() {
        return Err(AuthError::bad_request(
            "at least one liquidity amount must be greater than zero",
        ));
    }

    Ok(())
}

fn resolve_recipient(raw: Option<&str>, default_wallet: &str) -> Result<String, AuthError> {
    match raw {
        Some(value) => normalize_wallet_address(value),
        None => Ok(default_wallet.to_owned()),
    }
}

fn map_liquidity_chain_error(context: &'static str, error: anyhow::Error) -> AuthError {
    let message = error.to_string();
    if message.contains("MARKET_MAKER_ROLE") {
        return AuthError::forbidden(message);
    }
    if message.contains("managed EOA wallet has insufficient native OKB")
        || message.contains("operator wallet cannot top up managed EOA gas")
        || message.contains("insufficient funds for gas * price + value")
        || message.contains("failed to submit managed EOA gas top-up transaction")
    {
        return AuthError::bad_request(message);
    }
    if message.contains("SecurityGuards:")
        || message.contains("Insufficient")
        || message.contains("No active position")
        || message.contains("transaction reverted:")
    {
        return AuthError::bad_request(message);
    }

    AuthError::internal(context, error)
}

fn ensure_multi_outcome_market(market: &MarketRecord) -> Result<(), AuthError> {
    if market.outcomes.len() <= 2 {
        return Err(AuthError::bad_request(
            "outcome-level liquidity routes require a market with more than two outcomes",
        ));
    }

    Ok(())
}

fn ensure_valid_outcome_index(market: &MarketRecord, outcome_index: u32) -> Result<(), AuthError> {
    if market.outcomes.get(outcome_index as usize).is_none() {
        return Err(AuthError::bad_request(
            "outcome_index must reference a valid market outcome",
        ));
    }

    Ok(())
}

async fn load_outcome_responses(
    state: &AppState,
    market: &MarketRecord,
    wallet_address: Option<&str>,
) -> Result<Vec<OutcomeLiquidityResponse>, AuthError> {
    let condition_id = market
        .condition_id
        .as_deref()
        .ok_or_else(|| AuthError::bad_request("market is not published on-chain"))?;
    let mut outcomes = Vec::with_capacity(market.outcomes.len());

    for (outcome_index, outcome_label) in market.outcomes.iter().enumerate() {
        let liquidity = match wallet_address {
            Some(wallet_address) => chain_read::get_outcome_position(
                &state.env,
                condition_id,
                wallet_address,
                outcome_index as u32,
            )
            .await
            .map_err(|error| AuthError::internal("outcome position read failed", error))?,
            None => {
                chain_read::get_outcome_liquidity(&state.env, condition_id, outcome_index as u32)
                    .await
                    .map_err(|error| AuthError::internal("outcome liquidity read failed", error))?
            }
        };

        outcomes.push(outcome_liquidity_response(
            outcome_index as i32,
            outcome_label.clone(),
            &liquidity,
        ));
    }

    Ok(outcomes)
}
