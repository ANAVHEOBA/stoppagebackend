use anyhow::{Context, Result, anyhow};
use ethers_contract::Contract;
use ethers_core::types::{Address, U64, U256};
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
    abi::{conditional_tokens_abi, erc20_abi, liquidity_manager_write_abi},
    write_support::{
        conditional_tokens_approval_query_reverted, market_maker_role, parse_address, parse_bytes32,
    },
};

const LIQUIDITY_GAS_BUFFER_UNITS: u64 = 700_000;

type EoaMiddleware = SignerMiddleware<Provider<Http>, LocalWallet>;

pub struct LiquidityTxResult {
    pub tx_hash: String,
}

pub async fn deposit_inventory(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    yes_amount: U256,
    no_amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .deposit_inventory(condition_id, yes_amount, no_amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn deposit_collateral(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .deposit_collateral(condition_id, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn split_multi_outcome(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .split_multi_outcome(condition_id, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn split_add_multi_outcome(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .split_add_multi_outcome(condition_id, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn deposit_outcome_inventory(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: u32,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .deposit_outcome_inventory(condition_id, outcome_index, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn add_outcome_liquidity(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: u32,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .add_outcome_liquidity(condition_id, outcome_index, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn remove_outcome_liquidity(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: u32,
    amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .remove_outcome_liquidity(condition_id, outcome_index, amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn withdraw_outcome_inventory(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    outcome_index: u32,
    amount: U256,
    recipient: &str,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .withdraw_outcome_inventory(condition_id, outcome_index, amount, recipient)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn remove_liquidity(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    yes_amount: U256,
    no_amount: U256,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .remove_liquidity(condition_id, yes_amount, no_amount)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn withdraw_inventory(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    yes_amount: U256,
    no_amount: U256,
    recipient: &str,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .withdraw_inventory(condition_id, yes_amount, no_amount, recipient)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

pub async fn withdraw_collateral(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    condition_id: &str,
    amount: U256,
    recipient: &str,
) -> Result<LiquidityTxResult> {
    let tx_hash = WriteContracts::new(env, signer)
        .await?
        .withdraw_collateral(condition_id, amount, recipient)
        .await?;
    Ok(LiquidityTxResult { tx_hash })
}

struct WriteContracts {
    wallet_address: Address,
    liquidity_manager: Contract<EoaMiddleware>,
    usdc: Contract<EoaMiddleware>,
    conditional_tokens: Contract<EoaMiddleware>,
}

impl WriteContracts {
    async fn new(env: &Environment, signer: &ManagedEoaSignerContext) -> Result<Self> {
        ensure_relay_gas_balance(env, signer, LIQUIDITY_GAS_BUFFER_UNITS).await?;

        let client = signer_middleware(env, signer).await?;
        let wallet_address = signer
            .wallet_address
            .parse::<Address>()
            .context("invalid managed EOA wallet address")?;

        Ok(Self {
            wallet_address,
            liquidity_manager: Contract::new(
                env.xlayer_liquidity_manager_address
                    .parse::<Address>()
                    .context("invalid XLAYER_LIQUIDITY_MANAGER_ADDRESS")?,
                liquidity_manager_write_abi()?,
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

    async fn deposit_inventory(
        &self,
        condition_id: &str,
        yes_amount: U256,
        no_amount: U256,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.ensure_ctf_approval(self.liquidity_manager.address())
            .await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "depositInventory",
            (parse_bytes32(condition_id)?, yes_amount, no_amount),
        )?)
        .await
    }

    async fn deposit_collateral(&self, condition_id: &str, amount: U256) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.ensure_usdc_allowance(self.liquidity_manager.address(), amount)
            .await?;
        self.send_and_confirm(
            self.liquidity_manager
                .method::<_, ()>("depositCollateral", (parse_bytes32(condition_id)?, amount))?,
        )
        .await
    }

    async fn split_multi_outcome(&self, condition_id: &str, amount: U256) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.ensure_usdc_allowance(self.liquidity_manager.address(), amount)
            .await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "splitPositionMultiOutcome",
            (parse_bytes32(condition_id)?, amount),
        )?)
        .await
    }

    async fn split_add_multi_outcome(&self, condition_id: &str, amount: U256) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.ensure_usdc_allowance(self.liquidity_manager.address(), amount)
            .await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "splitAndAddLiquidityMultiOutcome",
            (parse_bytes32(condition_id)?, amount),
        )?)
        .await
    }

    async fn deposit_outcome_inventory(
        &self,
        condition_id: &str,
        outcome_index: u32,
        amount: U256,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.ensure_ctf_approval(self.liquidity_manager.address())
            .await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "depositOutcomeInventory",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index),
                amount,
            ),
        )?)
        .await
    }

    async fn add_outcome_liquidity(
        &self,
        condition_id: &str,
        outcome_index: u32,
        amount: U256,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "addOutcomeLiquidity",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index),
                amount,
            ),
        )?)
        .await
    }

    async fn remove_outcome_liquidity(
        &self,
        condition_id: &str,
        outcome_index: u32,
        amount: U256,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "removeOutcomeLiquidity",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index),
                amount,
            ),
        )?)
        .await
    }

    async fn withdraw_outcome_inventory(
        &self,
        condition_id: &str,
        outcome_index: u32,
        amount: U256,
        recipient: &str,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "withdrawOutcomeInventory",
            (
                parse_bytes32(condition_id)?,
                U256::from(outcome_index),
                amount,
                parse_address(recipient)?,
            ),
        )?)
        .await
    }

    async fn remove_liquidity(
        &self,
        condition_id: &str,
        yes_amount: U256,
        no_amount: U256,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "removeLiquidity",
            (parse_bytes32(condition_id)?, yes_amount, no_amount),
        )?)
        .await
    }

    async fn withdraw_inventory(
        &self,
        condition_id: &str,
        yes_amount: U256,
        no_amount: U256,
        recipient: &str,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "withdrawInventory",
            (
                parse_bytes32(condition_id)?,
                yes_amount,
                no_amount,
                parse_address(recipient)?,
            ),
        )?)
        .await
    }

    async fn withdraw_collateral(
        &self,
        condition_id: &str,
        amount: U256,
        recipient: &str,
    ) -> Result<String> {
        self.ensure_market_maker_role().await?;
        self.send_and_confirm(self.liquidity_manager.method::<_, ()>(
            "withdrawCollateral",
            (
                parse_bytes32(condition_id)?,
                amount,
                parse_address(recipient)?,
            ),
        )?)
        .await
    }

    async fn ensure_market_maker_role(&self) -> Result<()> {
        let has_role = self
            .liquidity_manager
            .method::<_, bool>("hasRole", (market_maker_role(), self.wallet_address))?
            .call()
            .await
            .context("failed to query LiquidityManager.hasRole")?;
        if has_role {
            return Ok(());
        }

        Err(anyhow!(
            "managed EOA wallet does not have MARKET_MAKER_ROLE on the liquidity manager"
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
