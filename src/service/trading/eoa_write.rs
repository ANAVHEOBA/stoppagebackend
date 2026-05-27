use anyhow::{Context, Result, anyhow};
use ethers_contract::Contract;
use ethers_core::{
    types::{Address, U64, U256},
    utils::format_units,
};
use ethers_middleware::SignerMiddleware;
use ethers_providers::{Http, Provider};
use ethers_signers::LocalWallet;

use crate::{
    config::environment::Environment,
    service::{
        liquidity::wallet::ManagedEoaSignerContext,
        managed_eoa::{ensure_relay_gas_balance, signer_middleware},
    },
};

use super::{
    abi::{conditional_tokens_abi, erc20_abi, exchange_write_abi},
    write_support::{conditional_tokens_approval_query_reverted, parse_bytes32},
};

const TRADE_GAS_BUFFER_UNITS: u64 = 450_000;

type EoaMiddleware = SignerMiddleware<Provider<Http>, LocalWallet>;

pub struct TradeTxResult {
    pub tx_hash: String,
}

pub async fn buy_outcome(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: i32,
    usdc_amount: U256,
) -> Result<TradeTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .buy_outcome(condition_id, outcome_index, usdc_amount)
        .await?;
    Ok(TradeTxResult { tx_hash })
}

pub async fn sell_outcome(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: i32,
    token_amount: U256,
) -> Result<TradeTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .sell_outcome(condition_id, outcome_index, token_amount)
        .await?;
    Ok(TradeTxResult { tx_hash })
}

pub async fn split_position(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    collateral_amount: U256,
) -> Result<TradeTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .split_position(condition_id, collateral_amount)
        .await?;
    Ok(TradeTxResult { tx_hash })
}

pub async fn merge_positions(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    pair_token_amount: U256,
) -> Result<TradeTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .merge_positions(condition_id, pair_token_amount)
        .await?;
    Ok(TradeTxResult { tx_hash })
}

struct WriteContracts {
    wallet_address: Address,
    exchange: Contract<EoaMiddleware>,
    usdc: Contract<EoaMiddleware>,
    conditional_tokens: Contract<EoaMiddleware>,
}

impl WriteContracts {
    async fn new(env: &Environment, signer: &ManagedEoaSignerContext) -> Result<Self> {
        ensure_relay_gas_balance(env, signer, TRADE_GAS_BUFFER_UNITS).await?;

        let client = signer_middleware(env, signer).await?;
        let wallet_address = signer
            .wallet_address
            .parse::<Address>()
            .context("invalid managed EOA wallet address")?;

        Ok(Self {
            wallet_address,
            exchange: Contract::new(
                env.xlayer_exchange_address
                    .parse::<Address>()
                    .context("invalid XLAYER_EXCHANGE_ADDRESS")?,
                exchange_write_abi()?,
                client.clone(),
            ),
            usdc: Contract::new(
                env.xlayer_usdc_address
                    .parse::<Address>()
                    .context("invalid XLAYER_USDC_ADDRESS")?,
                erc20_abi()?,
                client.clone(),
            ),
            conditional_tokens: Contract::new(
                env.xlayer_conditional_tokens_address
                    .parse::<Address>()
                    .context("invalid XLAYER_CONDITIONAL_TOKENS_ADDRESS")?,
                conditional_tokens_abi()?,
                client,
            ),
        })
    }

    async fn buy_outcome(
        &self,
        condition_id: &str,
        outcome_index: i32,
        usdc_amount: U256,
    ) -> Result<String> {
        self.ensure_usdc_balance(usdc_amount).await?;
        self.ensure_usdc_allowance(self.exchange.address(), usdc_amount)
            .await?;
        self.send_and_confirm(self.exchange.method::<_, U256>(
            "buyOutcome",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index as u64),
                usdc_amount,
            ),
        )?)
        .await
    }

    async fn sell_outcome(
        &self,
        condition_id: &str,
        outcome_index: i32,
        token_amount: U256,
    ) -> Result<String> {
        self.ensure_ctf_approval(self.exchange.address()).await?;
        self.send_and_confirm(self.exchange.method::<_, U256>(
            "sellOutcome",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index as u64),
                token_amount,
            ),
        )?)
        .await
    }

    async fn split_position(&self, condition_id: &str, collateral_amount: U256) -> Result<String> {
        self.ensure_usdc_balance(collateral_amount).await?;
        self.ensure_usdc_allowance(self.conditional_tokens.address(), collateral_amount)
            .await?;
        self.send_and_confirm(self.conditional_tokens.method::<_, ()>(
            "splitPosition",
            (
                self.usdc.address(),
                [0_u8; 32],
                parse_bytes32(condition_id)?,
                binary_partition(),
                collateral_amount,
            ),
        )?)
        .await
    }

    async fn merge_positions(&self, condition_id: &str, pair_token_amount: U256) -> Result<String> {
        self.send_and_confirm(self.conditional_tokens.method::<_, ()>(
            "mergePositions",
            (
                self.usdc.address(),
                [0_u8; 32],
                parse_bytes32(condition_id)?,
                binary_partition(),
                pair_token_amount,
            ),
        )?)
        .await
    }

    async fn ensure_usdc_balance(&self, minimum_balance: U256) -> Result<()> {
        let balance = self
            .usdc
            .method::<_, U256>("balanceOf", self.wallet_address)?
            .call()
            .await
            .context("failed to query USDC balance")?;
        if balance >= minimum_balance {
            return Ok(());
        }

        Err(anyhow!(
            "managed EOA wallet has insufficient USDC balance: needs {} USDC but only has {} USDC",
            format_units(minimum_balance, 6).unwrap_or_else(|_| minimum_balance.to_string()),
            format_units(balance, 6).unwrap_or_else(|_| balance.to_string()),
        ))
    }

    async fn ensure_usdc_allowance(&self, target: Address, minimum_allowance: U256) -> Result<()> {
        let allowance = self
            .usdc
            .method::<_, U256>("allowance", (self.wallet_address, target))?
            .call()
            .await
            .context("failed to query USDC allowance")?;
        if allowance >= minimum_allowance {
            return Ok(());
        }

        self.send_and_confirm(
            self.usdc
                .method::<_, bool>("approve", (target, U256::MAX))?,
        )
        .await?;
        Ok(())
    }

    async fn ensure_ctf_approval(&self, operator: Address) -> Result<()> {
        let approval_query = self
            .conditional_tokens
            .method::<_, bool>("isApprovedForAll", (self.wallet_address, operator))?;
        let approved = match approval_query.call().await {
            Ok(approved) => approved,
            Err(error) if conditional_tokens_approval_query_reverted(&error) => false,
            Err(error) => {
                return Err(error).context("failed to query ConditionalTokens.isApprovedForAll");
            }
        };
        if approved {
            return Ok(());
        }

        self.send_and_confirm(
            self.conditional_tokens
                .method::<_, ()>("setApprovalForAll", (operator, true))?,
        )
        .await?;
        Ok(())
    }

    async fn send_and_confirm<D: ethers_core::abi::Detokenize>(
        &self,
        call: ethers_contract::builders::ContractCall<EoaMiddleware, D>,
    ) -> Result<String> {
        let pending_tx = call.send().await.context("failed to submit transaction")?;
        let tx_hash = format!("{:#x}", pending_tx.tx_hash());
        let receipt = pending_tx
            .await
            .context("failed while awaiting transaction receipt")?
            .ok_or_else(|| anyhow!("transaction dropped from mempool"))?;

        if receipt.status != Some(U64::from(1_u64)) {
            return Err(anyhow!("transaction reverted: {tx_hash}"));
        }

        Ok(tx_hash)
    }
}

fn binary_partition() -> Vec<U256> {
    vec![U256::from(1_u64), U256::from(2_u64)]
}
