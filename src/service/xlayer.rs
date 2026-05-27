use std::{collections::HashMap, future::Future, str::FromStr, time::Duration};

use anyhow::{Context, Result, anyhow};
use ethers_contract::Contract;
use ethers_core::{
    abi::AbiParser,
    types::{Address, H256, U64, U256},
    utils::keccak256,
};
use ethers_middleware::SignerMiddleware;
use ethers_providers::{Http, Provider};
use ethers_signers::{LocalWallet, Signer};
use tokio::{task::JoinSet, time::sleep};

use crate::{config::environment::Environment, service::rpc};

type XLayerMiddleware = SignerMiddleware<Provider<Http>, LocalWallet>;
type XLayerReadProvider = Provider<Http>;

pub struct NegRiskRegistrationTxResult {
    pub tx_hash: String,
}

pub struct PublishEventTxResult {
    pub tx_hash: String,
}

pub struct PublishBinaryMarketTxResult {
    pub tx_hash: String,
    pub condition_id: String,
}

pub struct ContractTxResult {
    pub tx_hash: String,
}

pub struct ProposeResolutionTxResult {
    pub tx_hash: String,
    pub dispute_window_seconds: i64,
}

pub struct SetMarketPricesTxResult {
    pub yes_price_tx_hash: String,
    pub no_price_tx_hash: String,
}

pub struct BootstrapMarketLiquidityTxResult {
    pub yes_price_tx_hash: String,
    pub no_price_tx_hash: String,
    pub split_and_add_liquidity_tx_hash: String,
    pub deposit_collateral_tx_hash: Option<String>,
}

pub struct MarketLiquidityReadResult {
    pub yes_available: String,
    pub no_available: String,
    pub idle_yes_total: String,
    pub idle_no_total: String,
    pub posted_yes_total: String,
    pub posted_no_total: String,
    pub claimable_collateral_total: String,
}

#[derive(Debug, Clone)]
pub struct MarketPricesReadResult {
    pub yes_bps: u32,
    pub no_bps: u32,
}

const OPERATOR_ROLE: &str = "OPERATOR_ROLE";
const ADMIN_ROLE: &str = "ADMIN_ROLE";
const ORACLE_ROLE: &str = "ORACLE_ROLE";
const MARKET_MAKER_ROLE: &str = "MARKET_MAKER_ROLE";
const XLAYER_READ_RATE_LIMIT_RETRY_DELAYS_MS: [u64; 3] = [200, 500, 1_000];
const MAX_CONCURRENT_PRICE_READS: usize = 6;

pub async fn register_neg_risk_event(
    env: &Environment,
    event_id: &str,
    other_market_condition_id: Option<&str>,
) -> Result<NegRiskRegistrationTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let event_id = parse_bytes32(event_id).context("invalid event id")?;
    let other_market = other_market_condition_id
        .map(parse_bytes32)
        .transpose()
        .context("invalid other market condition id")?
        .unwrap_or_default();

    if !contracts.event_exists(event_id).await? {
        return Err(anyhow!("event does not exist on-chain"));
    }

    if contracts.neg_risk_event_registered(event_id).await? {
        return Err(anyhow!("neg risk event already registered on-chain"));
    }

    if other_market != H256::zero()
        && !contracts
            .market_belongs_to_event(other_market, event_id)
            .await?
    {
        return Err(anyhow!(
            "other market is not linked to the target event on-chain"
        ));
    }

    contracts.ensure_operator_role().await?;
    let tx_hash = contracts
        .register_neg_risk_event(event_id, other_market)
        .await?;

    Ok(NegRiskRegistrationTxResult { tx_hash })
}

pub async fn publish_event(
    env: &Environment,
    event_id: &str,
    group_id: &str,
    series_id: &str,
    neg_risk: bool,
) -> Result<PublishEventTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let event_id = parse_bytes32(event_id).context("invalid event id")?;
    let group_id = parse_bytes32(group_id).context("invalid group id")?;
    let series_id = parse_bytes32(series_id).context("invalid series id")?;

    if contracts.event_exists(event_id).await? {
        return Err(anyhow!("event already exists on-chain"));
    }

    contracts.ensure_market_factory_role(OPERATOR_ROLE).await?;
    let tx_hash = contracts
        .create_event(event_id, group_id, series_id, neg_risk)
        .await?;

    Ok(PublishEventTxResult { tx_hash })
}

pub async fn publish_standalone_binary_market(
    env: &Environment,
    event_id: &str,
    group_id: &str,
    series_id: &str,
    neg_risk: bool,
    question_id: &str,
    end_time: u64,
    oracle: &str,
    metadata_hash: &str,
) -> Result<PublishBinaryMarketTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let event_id = parse_bytes32(event_id).context("invalid event id")?;
    let group_id = parse_bytes32(group_id).context("invalid group id")?;
    let series_id = parse_bytes32(series_id).context("invalid series id")?;
    let question_id = parse_bytes32(question_id).context("invalid question id")?;
    let oracle = parse_address(oracle).context("invalid oracle address")?;
    let metadata_hash = parse_bytes32(metadata_hash).context("invalid metadata hash")?;

    if contracts.event_exists(event_id).await? {
        return Err(anyhow!("event already exists on-chain"));
    }

    contracts.ensure_market_factory_role(OPERATOR_ROLE).await?;
    let (tx_hash, condition_id) = contracts
        .create_event_with_binary_markets_and_metadata(
            event_id,
            group_id,
            series_id,
            neg_risk,
            vec![question_id],
            vec![end_time],
            vec![oracle],
            vec![metadata_hash],
        )
        .await?;

    Ok(PublishBinaryMarketTxResult {
        tx_hash,
        condition_id: format!("{condition_id:#x}"),
    })
}

pub async fn publish_standalone_multi_outcome_market(
    env: &Environment,
    question_id: &str,
    end_time: u64,
    oracle: &str,
    outcome_count: usize,
    metadata_hash: &str,
) -> Result<PublishBinaryMarketTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let question_id = parse_bytes32(question_id).context("invalid question id")?;
    let oracle = parse_address(oracle).context("invalid oracle address")?;
    let metadata_hash = parse_bytes32(metadata_hash).context("invalid metadata hash")?;

    contracts.ensure_market_factory_role(OPERATOR_ROLE).await?;
    let (tx_hash, condition_id) = contracts
        .create_multi_outcome_market_with_metadata(
            question_id,
            end_time,
            oracle,
            outcome_count as u64,
            metadata_hash,
        )
        .await?;

    Ok(PublishBinaryMarketTxResult {
        tx_hash,
        condition_id: format!("{condition_id:#x}"),
    })
}

pub async fn publish_event_market(
    env: &Environment,
    event_id: &str,
    question_id: &str,
    end_time: u64,
    oracle: &str,
    metadata_hash: &str,
) -> Result<PublishBinaryMarketTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let event_id = parse_bytes32(event_id).context("invalid event id")?;
    let question_id = parse_bytes32(question_id).context("invalid question id")?;
    let oracle = parse_address(oracle).context("invalid oracle address")?;
    let metadata_hash = parse_bytes32(metadata_hash).context("invalid metadata hash")?;

    if !contracts.event_exists(event_id).await? {
        return Err(anyhow!("event does not exist on-chain"));
    }

    contracts.ensure_market_factory_role(OPERATOR_ROLE).await?;
    let (tx_hash, condition_id) = contracts
        .create_binary_market_for_event_with_metadata(
            event_id,
            question_id,
            end_time,
            oracle,
            metadata_hash,
        )
        .await?;

    Ok(PublishBinaryMarketTxResult {
        tx_hash,
        condition_id: format!("{condition_id:#x}"),
    })
}

pub async fn find_existing_event_binary_market(
    env: &Environment,
    event_id: &str,
    question_id: &str,
) -> Result<Option<String>> {
    let contracts = XLayerContracts::new(env).await?;
    let event_id = parse_bytes32(event_id).context("invalid event id")?;
    let question_id = parse_bytes32(question_id).context("invalid question id")?;

    Ok(contracts
        .find_event_market_by_question(event_id, question_id)
        .await?
        .map(|condition_id| format!("{condition_id:#x}")))
}

pub async fn pause_market(env: &Environment, condition_id: &str) -> Result<ContractTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    contracts.ensure_market_factory_role(ADMIN_ROLE).await?;
    let tx_hash = contracts.pause_market(condition_id).await?;

    Ok(ContractTxResult { tx_hash })
}

pub async fn unpause_market(env: &Environment, condition_id: &str) -> Result<ContractTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    contracts.ensure_market_factory_role(ADMIN_ROLE).await?;
    let tx_hash = contracts.unpause_market(condition_id).await?;

    Ok(ContractTxResult { tx_hash })
}

pub async fn propose_resolution(
    env: &Environment,
    condition_id: &str,
    winning_outcome: u64,
    oracle_address: &str,
) -> Result<ProposeResolutionTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;
    let oracle_address = parse_address(oracle_address).context("invalid oracle address")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    if contracts.signer_address != oracle_address
        && !contracts.has_market_factory_role(ORACLE_ROLE).await?
    {
        return Err(anyhow!(
            "configured XLAYER_OPERATOR_PRIVATE_KEY address does not match the market oracle and does not have ORACLE_ROLE on MarketFactory"
        ));
    }

    let dispute_window_seconds = contracts.resolution_dispute_window().await?;
    let tx_hash = contracts
        .propose_resolution(condition_id, winning_outcome)
        .await?;

    Ok(ProposeResolutionTxResult {
        tx_hash,
        dispute_window_seconds,
    })
}

pub async fn dispute_resolution(env: &Environment, condition_id: &str) -> Result<ContractTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    if !contracts.has_market_factory_role(OPERATOR_ROLE).await?
        && !contracts.has_market_factory_role(ADMIN_ROLE).await?
    {
        return Err(anyhow!(
            "configured XLAYER_OPERATOR_PRIVATE_KEY address does not have OPERATOR_ROLE or ADMIN_ROLE on MarketFactory"
        ));
    }

    let tx_hash = contracts.dispute_resolution(condition_id).await?;
    Ok(ContractTxResult { tx_hash })
}

pub async fn finalize_resolution(
    env: &Environment,
    condition_id: &str,
) -> Result<ContractTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    let tx_hash = contracts.finalize_resolution(condition_id).await?;
    Ok(ContractTxResult { tx_hash })
}

pub async fn emergency_resolve_market(
    env: &Environment,
    condition_id: &str,
    winning_outcome: u64,
) -> Result<ContractTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    contracts.ensure_market_factory_role(ADMIN_ROLE).await?;
    let tx_hash = contracts
        .resolve_market(condition_id, winning_outcome)
        .await?;

    Ok(ContractTxResult { tx_hash })
}

pub async fn set_market_prices(
    env: &Environment,
    condition_id: &str,
    yes_bps: u32,
    no_bps: u32,
) -> Result<SetMarketPricesTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    contracts.ensure_exchange_role(MARKET_MAKER_ROLE).await?;
    let yes_price_tx_hash = contracts.set_price(condition_id, 0_u64, yes_bps).await?;
    let no_price_tx_hash = contracts.set_price(condition_id, 1_u64, no_bps).await?;

    Ok(SetMarketPricesTxResult {
        yes_price_tx_hash,
        no_price_tx_hash,
    })
}

pub async fn bootstrap_market_liquidity(
    env: &Environment,
    condition_id: &str,
    yes_bps: u32,
    no_bps: u32,
    inventory_usdc_amount: &str,
    exit_collateral_usdc_amount: &str,
) -> Result<BootstrapMarketLiquidityTxResult> {
    let contracts = XLayerContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;
    let inventory_amount =
        U256::from_dec_str(inventory_usdc_amount).context("invalid inventory_usdc_amount")?;
    let exit_collateral_amount = U256::from_dec_str(exit_collateral_usdc_amount)
        .context("invalid exit_collateral_usdc_amount")?;

    if !contracts.market_exists(condition_id).await? {
        return Err(anyhow!("market does not exist on-chain"));
    }

    contracts.ensure_exchange_role(MARKET_MAKER_ROLE).await?;
    contracts
        .ensure_liquidity_manager_role(MARKET_MAKER_ROLE)
        .await?;

    let allowance_required = inventory_amount
        .checked_add(exit_collateral_amount)
        .ok_or_else(|| anyhow!("liquidity amounts exceed uint256 range"))?;
    contracts.ensure_usdc_allowance(allowance_required).await?;

    let yes_price_tx_hash = contracts.set_price(condition_id, 0_u64, yes_bps).await?;
    let no_price_tx_hash = contracts.set_price(condition_id, 1_u64, no_bps).await?;
    let split_and_add_liquidity_tx_hash = contracts
        .split_and_add_liquidity(condition_id, inventory_amount)
        .await?;
    let deposit_collateral_tx_hash = if exit_collateral_amount.is_zero() {
        None
    } else {
        Some(
            contracts
                .deposit_collateral(condition_id, exit_collateral_amount)
                .await?,
        )
    };

    Ok(BootstrapMarketLiquidityTxResult {
        yes_price_tx_hash,
        no_price_tx_hash,
        split_and_add_liquidity_tx_hash,
        deposit_collateral_tx_hash,
    })
}

pub async fn get_market_liquidity(
    env: &Environment,
    condition_id: &str,
) -> Result<MarketLiquidityReadResult> {
    let contracts = XLayerReadContracts::new(env).await?;
    let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;
    let exchange = contracts.exchange.clone();
    let yes_available = read_with_rate_limit_retry(
        "failed to query Exchange.getAvailableLiquidity for YES",
        || {
            let exchange = exchange.clone();
            async move {
                exchange
                    .method::<_, U256>("getAvailableLiquidity", (condition_id, U256::zero()))?
                    .call()
                    .await
                    .map_err(Into::into)
            }
        },
    )
    .await?;
    let no_available = read_with_rate_limit_retry(
        "failed to query Exchange.getAvailableLiquidity for NO",
        || {
            let exchange = exchange.clone();
            async move {
                exchange
                    .method::<_, U256>("getAvailableLiquidity", (condition_id, U256::from(1_u64)))?
                    .call()
                    .await
                    .map_err(Into::into)
            }
        },
    )
    .await?;
    let liquidity_manager = contracts.liquidity_manager.clone();
    let (
        idle_yes_total,
        idle_no_total,
        posted_yes_total,
        posted_no_total,
        claimable_collateral_total,
    ) = read_with_rate_limit_retry(
        "failed to query LiquidityManager.getMarketLiquidity",
        || {
            let liquidity_manager = liquidity_manager.clone();
            async move {
                liquidity_manager
                    .method::<_, (U256, U256, U256, U256, U256)>(
                        "getMarketLiquidity",
                        condition_id,
                    )?
                    .call()
                    .await
                    .map_err(Into::into)
            }
        },
    )
    .await?;

    Ok(MarketLiquidityReadResult {
        yes_available: yes_available.to_string(),
        no_available: no_available.to_string(),
        idle_yes_total: idle_yes_total.to_string(),
        idle_no_total: idle_no_total.to_string(),
        posted_yes_total: posted_yes_total.to_string(),
        posted_no_total: posted_no_total.to_string(),
        claimable_collateral_total: claimable_collateral_total.to_string(),
    })
}

pub async fn get_market_prices(
    env: &Environment,
    condition_id: &str,
) -> Result<MarketPricesReadResult> {
    let contracts = XLayerReadContracts::new(env).await?;
    contracts.get_market_prices(condition_id).await
}

pub async fn get_market_prices_batch_best_effort(
    env: &Environment,
    condition_ids: &[String],
) -> Result<HashMap<String, MarketPricesReadResult>> {
    let contracts = XLayerReadContracts::new(env).await?;
    let mut join_set = JoinSet::new();
    let mut next_condition_index = 0_usize;

    while next_condition_index < condition_ids.len() && join_set.len() < MAX_CONCURRENT_PRICE_READS
    {
        let condition_id = condition_ids[next_condition_index].clone();
        next_condition_index += 1;
        let contracts = contracts.clone();
        join_set.spawn(async move {
            let result = contracts.get_market_prices(&condition_id).await;
            (condition_id, result)
        });
    }

    let mut prices_by_condition = HashMap::with_capacity(condition_ids.len());
    while let Some(result) = join_set.join_next().await {
        let (condition_id, price_result) = result.context("market price batch task join failed")?;

        match price_result {
            Ok(prices) => {
                prices_by_condition.insert(condition_id, prices);
            }
            Err(error) => {
                tracing::warn!(
                    %condition_id,
                    error = %error,
                    "skipping current price read for market"
                );
            }
        }

        if next_condition_index < condition_ids.len() {
            let condition_id = condition_ids[next_condition_index].clone();
            next_condition_index += 1;
            let contracts = contracts.clone();
            join_set.spawn(async move {
                let result = contracts.get_market_prices(&condition_id).await;
                (condition_id, result)
            });
        }
    }

    Ok(prices_by_condition)
}

struct XLayerContracts {
    signer_address: Address,
    market_factory: Contract<XLayerMiddleware>,
    neg_risk_adapter: Contract<XLayerMiddleware>,
    exchange: Contract<XLayerMiddleware>,
    liquidity_manager: Contract<XLayerMiddleware>,
    usdc: Contract<XLayerMiddleware>,
}

#[derive(Clone)]
struct XLayerReadContracts {
    exchange: Contract<XLayerReadProvider>,
    liquidity_manager: Contract<XLayerReadProvider>,
}

impl XLayerContracts {
    async fn new(env: &Environment) -> Result<Self> {
        let private_key = env
            .xlayer_operator_private_key
            .as_deref()
            .ok_or_else(|| anyhow!("XLAYER_OPERATOR_PRIVATE_KEY is not configured"))?;

        let wallet = private_key
            .parse::<LocalWallet>()
            .context("invalid XLAYER_OPERATOR_PRIVATE_KEY")?
            .with_chain_id(env.xlayer_chain_id as u64);
        let signer_address = wallet.address();
        let client = rpc::xlayer_signer_middleware(env, wallet).await?;

        let market_factory = Contract::new(
            env.xlayer_market_factory_address
                .parse::<Address>()
                .context("invalid XLAYER_MARKET_FACTORY_ADDRESS")?,
            market_factory_abi()?,
            client.clone(),
        );
        let neg_risk_adapter = Contract::new(
            env.xlayer_neg_risk_adapter_address
                .parse::<Address>()
                .context("invalid XLAYER_NEG_RISK_ADAPTER_ADDRESS")?,
            neg_risk_adapter_abi()?,
            client.clone(),
        );
        let exchange = Contract::new(
            env.xlayer_exchange_address
                .parse::<Address>()
                .context("invalid XLAYER_EXCHANGE_ADDRESS")?,
            exchange_write_abi()?,
            client.clone(),
        );
        let liquidity_manager = Contract::new(
            env.xlayer_liquidity_manager_address
                .parse::<Address>()
                .context("invalid XLAYER_LIQUIDITY_MANAGER_ADDRESS")?,
            liquidity_manager_write_abi()?,
            client.clone(),
        );
        let usdc = Contract::new(
            env.xlayer_usdc_address
                .parse::<Address>()
                .context("invalid XLAYER_USDC_ADDRESS")?,
            erc20_write_abi()?,
            client,
        );

        Ok(Self {
            signer_address,
            market_factory,
            neg_risk_adapter,
            exchange,
            liquidity_manager,
            usdc,
        })
    }

    async fn event_exists(&self, event_id: H256) -> Result<bool> {
        self.market_factory
            .method::<_, bool>("eventExists", event_id)?
            .call()
            .await
            .context("failed to query MarketFactory.eventExists")
    }

    async fn market_exists(&self, condition_id: H256) -> Result<bool> {
        self.market_factory
            .method::<_, bool>("marketExists", condition_id)?
            .call()
            .await
            .context("failed to query MarketFactory.marketExists")
    }

    async fn market_belongs_to_event(&self, condition_id: H256, event_id: H256) -> Result<bool> {
        let linked_event = self
            .market_factory
            .method::<_, H256>("getMarketEvent", condition_id)?
            .call()
            .await
            .context("failed to query MarketFactory.getMarketEvent")?;

        Ok(linked_event == event_id)
    }

    async fn neg_risk_event_registered(&self, event_id: H256) -> Result<bool> {
        let (registered, _, _) = self
            .neg_risk_adapter
            .method::<_, (bool, bool, H256)>("getEventConfig", event_id)?
            .call()
            .await
            .context("failed to query NegRiskAdapter.getEventConfig")?;

        Ok(registered)
    }

    async fn ensure_operator_role(&self) -> Result<()> {
        let operator_role = H256::from(keccak256("OPERATOR_ROLE"));
        let has_role = self
            .neg_risk_adapter
            .method::<_, bool>("hasRole", (operator_role, self.signer_address))?
            .call()
            .await
            .context("failed to query NegRiskAdapter.hasRole")?;

        if !has_role {
            return Err(anyhow!(
                "configured XLAYER_OPERATOR_PRIVATE_KEY address does not have OPERATOR_ROLE on NegRiskAdapter"
            ));
        }

        Ok(())
    }

    async fn ensure_exchange_role(&self, role_name: &str) -> Result<()> {
        if !self.has_contract_role(&self.exchange, role_name).await? {
            return Err(anyhow!(
                "configured XLAYER_OPERATOR_PRIVATE_KEY address does not have {role_name} on Exchange"
            ));
        }

        Ok(())
    }

    async fn ensure_liquidity_manager_role(&self, role_name: &str) -> Result<()> {
        if !self
            .has_contract_role(&self.liquidity_manager, role_name)
            .await?
        {
            return Err(anyhow!(
                "configured XLAYER_OPERATOR_PRIVATE_KEY address does not have {role_name} on LiquidityManager"
            ));
        }

        Ok(())
    }

    async fn ensure_market_factory_role(&self, role_name: &str) -> Result<()> {
        if !self.has_market_factory_role(role_name).await? {
            return Err(anyhow!(
                "configured XLAYER_OPERATOR_PRIVATE_KEY address does not have {role_name} on MarketFactory"
            ));
        }

        Ok(())
    }

    async fn has_market_factory_role(&self, role_name: &str) -> Result<bool> {
        self.has_contract_role(&self.market_factory, role_name)
            .await
            .context("failed to query MarketFactory.hasRole")
    }

    async fn has_contract_role(
        &self,
        contract: &Contract<XLayerMiddleware>,
        role_name: &str,
    ) -> Result<bool> {
        let role = H256::from(keccak256(role_name));
        contract
            .method::<_, bool>("hasRole", (role, self.signer_address))?
            .call()
            .await
            .context("failed to query contract hasRole")
    }

    async fn ensure_usdc_allowance(&self, minimum_allowance: U256) -> Result<()> {
        if minimum_allowance.is_zero() {
            return Ok(());
        }

        let current_allowance = self
            .usdc
            .method::<_, U256>(
                "allowance",
                (self.signer_address, self.liquidity_manager.address()),
            )?
            .call()
            .await
            .context("failed to query USDC allowance")?;

        if current_allowance >= minimum_allowance {
            return Ok(());
        }

        let call = self
            .usdc
            .method::<_, bool>("approve", (self.liquidity_manager.address(), U256::MAX))?;
        submit_with_bool_return(call, "failed to submit USDC.approve transaction").await?;

        Ok(())
    }

    async fn resolution_dispute_window(&self) -> Result<i64> {
        let window = self
            .market_factory
            .method::<_, U256>("resolutionDisputeWindow", ())?
            .call()
            .await
            .context("failed to query MarketFactory.resolutionDisputeWindow")?;

        let window_u64 = window.as_u64();
        i64::try_from(window_u64)
            .map_err(|_| anyhow!("resolution dispute window exceeds i64 range"))
    }

    async fn create_event(
        &self,
        event_id: H256,
        group_id: H256,
        series_id: H256,
        neg_risk: bool,
    ) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("createEvent", (event_id, group_id, series_id, neg_risk))?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.createEvent transaction",
        )
        .await
    }

    async fn create_event_with_binary_markets_and_metadata(
        &self,
        event_id: H256,
        group_id: H256,
        series_id: H256,
        neg_risk: bool,
        question_ids: Vec<H256>,
        end_times: Vec<u64>,
        oracles: Vec<Address>,
        metadata_hashes: Vec<H256>,
    ) -> Result<(String, H256)> {
        let returned_condition_ids = self
            .market_factory
            .method::<_, Vec<H256>>(
                "createEventWithBinaryMarketsAndMetadata",
                (
                    event_id,
                    group_id,
                    series_id,
                    neg_risk,
                    question_ids.clone(),
                    end_times.clone(),
                    oracles.clone(),
                    metadata_hashes.clone(),
                ),
            )?
            .call()
            .await
            .context("failed to simulate MarketFactory.createEventWithBinaryMarketsAndMetadata")?;
        let call = self.market_factory.method::<_, Vec<H256>>(
            "createEventWithBinaryMarketsAndMetadata",
            (
                event_id,
                group_id,
                series_id,
                neg_risk,
                question_ids,
                end_times,
                oracles,
                metadata_hashes,
            ),
        )?;
        let pending_tx = call.send().await.context(
            "failed to submit MarketFactory.createEventWithBinaryMarketsAndMetadata transaction",
        )?;
        let tx_hash = await_successful_tx(pending_tx).await?;
        let condition_id = returned_condition_ids
            .into_iter()
            .next()
            .ok_or_else(|| anyhow!("market factory returned no condition id"))?;

        Ok((tx_hash, condition_id))
    }

    async fn create_binary_market_for_event_with_metadata(
        &self,
        event_id: H256,
        question_id: H256,
        end_time: u64,
        oracle: Address,
        metadata_hash: H256,
    ) -> Result<(String, H256)> {
        let returned_condition_id = self
            .market_factory
            .method::<_, H256>(
                "createBinaryMarketForEventWithMetadata",
                (event_id, question_id, end_time, oracle, metadata_hash),
            )?
            .call()
            .await
            .context("failed to simulate MarketFactory.createBinaryMarketForEventWithMetadata")?;
        let call = self.market_factory.method::<_, H256>(
            "createBinaryMarketForEventWithMetadata",
            (event_id, question_id, end_time, oracle, metadata_hash),
        )?;
        let pending_tx = call.send().await.context(
            "failed to submit MarketFactory.createBinaryMarketForEventWithMetadata transaction",
        )?;
        let tx_hash = await_successful_tx(pending_tx).await?;

        Ok((tx_hash, returned_condition_id))
    }

    async fn create_multi_outcome_market_with_metadata(
        &self,
        question_id: H256,
        end_time: u64,
        oracle: Address,
        outcome_count: u64,
        metadata_hash: H256,
    ) -> Result<(String, H256)> {
        let returned = self
            .market_factory
            .method::<_, (H256, Vec<U256>)>(
                "createMultiOutcomeMarketWithMetadata",
                (question_id, end_time, oracle, outcome_count, metadata_hash),
            )?
            .call()
            .await
            .context("failed to simulate MarketFactory.createMultiOutcomeMarketWithMetadata")?;
        let call = self.market_factory.method::<_, (H256, Vec<U256>)>(
            "createMultiOutcomeMarketWithMetadata",
            (question_id, end_time, oracle, outcome_count, metadata_hash),
        )?;
        let pending_tx = call.send().await.context(
            "failed to submit MarketFactory.createMultiOutcomeMarketWithMetadata transaction",
        )?;
        let tx_hash = await_successful_tx(pending_tx).await?;

        Ok((tx_hash, returned.0))
    }

    async fn pause_market(&self, condition_id: H256) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("pauseMarket", condition_id)?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.pauseMarket transaction",
        )
        .await
    }

    async fn unpause_market(&self, condition_id: H256) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("unpauseMarket", condition_id)?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.unpauseMarket transaction",
        )
        .await
    }

    async fn propose_resolution(&self, condition_id: H256, winning_outcome: u64) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("proposeResolution", (condition_id, winning_outcome))?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.proposeResolution transaction",
        )
        .await
    }

    async fn dispute_resolution(&self, condition_id: H256) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("disputeResolution", condition_id)?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.disputeResolution transaction",
        )
        .await
    }

    async fn finalize_resolution(&self, condition_id: H256) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("finalizeResolution", condition_id)?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.finalizeResolution transaction",
        )
        .await
    }

    async fn resolve_market(&self, condition_id: H256, winning_outcome: u64) -> Result<String> {
        let call = self
            .market_factory
            .method::<_, ()>("resolveMarket", (condition_id, winning_outcome))?;
        submit_without_return(
            call,
            "failed to submit MarketFactory.resolveMarket transaction",
        )
        .await
    }

    async fn set_price(
        &self,
        condition_id: H256,
        outcome_index: u64,
        price_bps: u32,
    ) -> Result<String> {
        let call = self.exchange.method::<_, ()>(
            "setPrice",
            (
                condition_id,
                U256::from(outcome_index),
                U256::from(price_bps),
            ),
        )?;
        submit_without_return(call, "failed to submit Exchange.setPrice transaction").await
    }

    async fn split_and_add_liquidity(
        &self,
        condition_id: H256,
        usdc_amount: U256,
    ) -> Result<String> {
        let call = self
            .liquidity_manager
            .method::<_, ()>("splitAndAddLiquidity", (condition_id, usdc_amount))?;
        submit_without_return(
            call,
            "failed to submit LiquidityManager.splitAndAddLiquidity transaction",
        )
        .await
    }

    async fn deposit_collateral(&self, condition_id: H256, amount: U256) -> Result<String> {
        let call = self
            .liquidity_manager
            .method::<_, ()>("depositCollateral", (condition_id, amount))?;
        submit_without_return(
            call,
            "failed to submit LiquidityManager.depositCollateral transaction",
        )
        .await
    }

    async fn register_neg_risk_event(&self, event_id: H256, other_market: H256) -> Result<String> {
        let call = self
            .neg_risk_adapter
            .method::<_, ()>("registerNegRiskEvent", (event_id, other_market))?;
        let pending_tx = call
            .send()
            .await
            .context("failed to submit NegRiskAdapter.registerNegRiskEvent transaction")?;
        let tx_hash = format!("{:#x}", pending_tx.tx_hash());
        let receipt = pending_tx
            .await
            .context("failed while awaiting neg risk registration receipt")?
            .ok_or_else(|| anyhow!("neg risk registration transaction dropped from mempool"))?;

        if receipt.status != Some(U64::from(1_u64)) {
            return Err(anyhow!(
                "neg risk registration transaction reverted: {tx_hash}"
            ));
        }

        Ok(tx_hash)
    }

    async fn find_event_market_by_question(
        &self,
        event_id: H256,
        question_id: H256,
    ) -> Result<Option<H256>> {
        let condition_ids = self
            .market_factory
            .method::<_, Vec<H256>>("getEventMarkets", event_id)?
            .call()
            .await
            .context("failed to query MarketFactory.getEventMarkets")?;

        for condition_id in condition_ids {
            let (existing_question_id, _, _, _, _, _, _, _) = self
                .market_factory
                .method::<_, (H256, u8, U256, Address, U256, u8, bool, U256)>(
                    "getMarket",
                    condition_id,
                )?
                .call()
                .await
                .with_context(|| {
                    format!("failed to query MarketFactory.getMarket for {condition_id:#x}")
                })?;

            if existing_question_id == question_id {
                return Ok(Some(condition_id));
            }
        }

        Ok(None)
    }
}

impl XLayerReadContracts {
    async fn new(env: &Environment) -> Result<Self> {
        let provider = rpc::xlayer_provider_arc(env).await?;

        let exchange = Contract::new(
            env.xlayer_exchange_address
                .parse::<Address>()
                .context("invalid XLAYER_EXCHANGE_ADDRESS")?,
            exchange_read_abi()?,
            provider.clone(),
        );
        let liquidity_manager = Contract::new(
            env.xlayer_liquidity_manager_address
                .parse::<Address>()
                .context("invalid XLAYER_LIQUIDITY_MANAGER_ADDRESS")?,
            liquidity_manager_read_abi()?,
            provider,
        );

        Ok(Self {
            exchange,
            liquidity_manager,
        })
    }

    async fn get_market_prices(&self, condition_id: &str) -> Result<MarketPricesReadResult> {
        let condition_id = parse_bytes32(condition_id).context("invalid condition id")?;
        let exchange = self.exchange.clone();
        let yes_bps =
            read_with_rate_limit_retry("failed to query Exchange.getPrice for YES", || {
                let exchange = exchange.clone();
                async move {
                    exchange
                        .method::<_, U256>("getPrice", (condition_id, U256::zero()))?
                        .call()
                        .await
                        .map_err(Into::into)
                }
            })
            .await?;
        let no_bps = read_with_rate_limit_retry("failed to query Exchange.getPrice for NO", || {
            let exchange = exchange.clone();
            async move {
                exchange
                    .method::<_, U256>("getPrice", (condition_id, U256::from(1_u64)))?
                    .call()
                    .await
                    .map_err(Into::into)
            }
        })
        .await?;

        Ok(MarketPricesReadResult {
            yes_bps: yes_bps
                .to_string()
                .parse()
                .context("YES price exceeds u32 range")?,
            no_bps: no_bps
                .to_string()
                .parse()
                .context("NO price exceeds u32 range")?,
        })
    }
}

async fn read_with_rate_limit_retry<T, F, Fut>(context: &'static str, mut operation: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    for (attempt, delay_ms) in XLAYER_READ_RATE_LIMIT_RETRY_DELAYS_MS
        .iter()
        .copied()
        .enumerate()
    {
        match operation().await {
            Ok(value) => return Ok(value),
            Err(error) if is_xlayer_rate_limit_error(&error) => {
                tracing::warn!(
                    attempt = attempt + 1,
                    delay_ms,
                    error = %error,
                    context,
                    "X Layer RPC rate limited, retrying read"
                );
                sleep(Duration::from_millis(delay_ms)).await;
            }
            Err(error) => return Err(error.context(context)),
        }
    }

    operation().await.map_err(|error| error.context(context))
}

fn is_xlayer_rate_limit_error(error: &anyhow::Error) -> bool {
    error.to_string().contains("requests limited to 15/sec")
        || error.to_string().contains("code: -32011")
}

fn parse_bytes32(value: &str) -> Result<H256> {
    H256::from_str(value).map_err(|error| anyhow!("invalid bytes32 value: {error}"))
}

fn parse_address(value: &str) -> Result<Address> {
    Address::from_str(value).map_err(|error| anyhow!("invalid address value: {error}"))
}

async fn submit_without_return(
    call: ethers_contract::builders::ContractCall<XLayerMiddleware, ()>,
    submit_context: &'static str,
) -> Result<String> {
    let pending_tx = call.send().await.context(submit_context)?;
    await_successful_tx(pending_tx).await
}

async fn submit_with_bool_return(
    call: ethers_contract::builders::ContractCall<XLayerMiddleware, bool>,
    submit_context: &'static str,
) -> Result<String> {
    let pending_tx = call.send().await.context(submit_context)?;
    await_successful_tx(pending_tx).await
}

async fn await_successful_tx(
    pending_tx: ethers_providers::PendingTransaction<'_, Http>,
) -> Result<String> {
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

fn market_factory_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&[
            "function hasRole(bytes32 role, address account) view returns (bool)",
            "function eventExists(bytes32 eventId) view returns (bool)",
            "function marketExists(bytes32 conditionId) view returns (bool)",
            "function getMarket(bytes32 conditionId) view returns (bytes32 questionId, uint8 marketType, uint256 endTime, address oracle, uint256 outcomeCount, uint8 status, bool resolved, uint256 winningOutcome)",
            "function getMarketEvent(bytes32 conditionId) view returns (bytes32)",
            "function getEventMarkets(bytes32 eventId) view returns (bytes32[])",
            "function resolutionDisputeWindow() view returns (uint256)",
            "function createEvent(bytes32 eventId, bytes32 groupId, bytes32 seriesId, bool negRisk)",
            "function createEventWithBinaryMarkets(bytes32 eventId, bytes32 groupId, bytes32 seriesId, bool negRisk, bytes32[] questionIds, uint256[] endTimes, address[] oracles) returns (bytes32[])",
            "function createEventWithBinaryMarketsAndMetadata(bytes32 eventId, bytes32 groupId, bytes32 seriesId, bool negRisk, bytes32[] questionIds, uint256[] endTimes, address[] oracles, bytes32[] metadataHashes) returns (bytes32[])",
            "function createBinaryMarketForEvent(bytes32 eventId, bytes32 questionId, uint256 endTime, address oracle) returns (bytes32)",
            "function createBinaryMarketForEventWithMetadata(bytes32 eventId, bytes32 questionId, uint256 endTime, address oracle, bytes32 metadataHash) returns (bytes32)",
            "function createMultiOutcomeMarketWithMetadata(bytes32 questionId, uint256 endTime, address oracle, uint256 outcomeCount, bytes32 metadataHash) returns (bytes32, uint256[])",
            "function pauseMarket(bytes32 conditionId)",
            "function unpauseMarket(bytes32 conditionId)",
            "function proposeResolution(bytes32 conditionId, uint256 winningOutcome)",
            "function disputeResolution(bytes32 conditionId)",
            "function finalizeResolution(bytes32 conditionId)",
            "function resolveMarket(bytes32 conditionId, uint256 winningOutcome)",
        ])
        .map_err(Into::into)
}

fn neg_risk_adapter_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default().parse(&[
        "function registerNegRiskEvent(bytes32 eventId, bytes32 otherMarket)",
        "function getEventConfig(bytes32 eventId) view returns (bool registered, bool hasOther, bytes32 otherMarket)",
        "function hasRole(bytes32 role, address account) view returns (bool)",
    ]).map_err(Into::into)
}

fn exchange_write_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&[
            "function hasRole(bytes32 role, address account) view returns (bool)",
            "function setPrice(bytes32 conditionId, uint256 outcomeIndex, uint256 price)",
            "function getAvailableLiquidity(bytes32 conditionId, uint256 outcomeIndex) view returns (uint256)",
        ])
        .map_err(Into::into)
}

fn exchange_read_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&[
            "function getAvailableLiquidity(bytes32 conditionId, uint256 outcomeIndex) view returns (uint256)",
            "function getPrice(bytes32 conditionId, uint256 outcomeIndex) view returns (uint256)",
        ])
        .map_err(Into::into)
}

fn liquidity_manager_write_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&[
            "function hasRole(bytes32 role, address account) view returns (bool)",
            "function splitAndAddLiquidity(bytes32 conditionId, uint256 usdcAmount)",
            "function depositCollateral(bytes32 conditionId, uint256 amount)",
            "function getMarketLiquidity(bytes32 conditionId) view returns (uint256 idleYesTotal, uint256 idleNoTotal, uint256 postedYesTotal, uint256 postedNoTotal, uint256 claimableCollateralTotal)",
        ])
        .map_err(Into::into)
}

fn liquidity_manager_read_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&["function getMarketLiquidity(bytes32 conditionId) view returns (uint256 idleYesTotal, uint256 idleNoTotal, uint256 postedYesTotal, uint256 postedNoTotal, uint256 claimableCollateralTotal)"])
        .map_err(Into::into)
}

fn erc20_write_abi() -> Result<ethers_core::abi::Abi> {
    AbiParser::default()
        .parse(&[
            "function allowance(address owner, address spender) view returns (uint256)",
            "function approve(address spender, uint256 amount) returns (bool)",
        ])
        .map_err(Into::into)
}
