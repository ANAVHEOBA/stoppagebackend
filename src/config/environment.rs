use std::{
    env,
    fmt::Display,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    str::FromStr,
};

use anyhow::{Context, Result, anyhow};
use dotenvy::dotenv;
use ethers_core::types::Address;

#[allow(dead_code)]
#[derive(Clone)]
pub struct Environment {
    pub host: IpAddr,
    pub port: u16,
    pub database_url: String,
    pub db_max_connections: u32,
    pub db_acquire_timeout_ms: u64,
    pub redis_url: Option<String>,
    pub cors_allowed_origins: Vec<String>,
    pub google_client_id: String,
    pub google_jwks_url: String,
    pub jwt_secret: String,
    pub jwt_ttl_hours: i64,
    pub admin_wallet_addresses: Vec<String>,
    pub xlayer_rpc_url: String,
    pub xlayer_rpc_urls: Vec<String>,
    pub xlayer_chain_id: i64,
    pub xlayer_conditional_tokens_address: String,
    pub xlayer_usdc_address: String,
    pub xlayer_market_factory_address: String,
    pub xlayer_liquidity_manager_address: String,
    pub xlayer_exchange_address: String,
    pub xlayer_orderbook_exchange_address: String,
    pub xlayer_redemption_address: String,
    pub xlayer_neg_risk_adapter_address: String,
    pub xlayer_pool_manager_address: Option<String>,
    pub xlayer_prediction_price_book_address: Option<String>,
    pub xlayer_outcome_token_vault_address: Option<String>,
    pub xlayer_permit2_address: Option<String>,
    pub xlayer_position_manager_address: Option<String>,
    pub xlayer_swap_router_address: Option<String>,
    pub xlayer_hook_create2_factory_address: Option<String>,
    pub xlayer_prediction_market_hook_address: Option<String>,
    pub xlayer_operator_private_key: Option<String>,
    pub aa_bundler_rpc_url: String,
    pub aa_paymaster_rpc_url: Option<String>,
    pub aa_paymaster_address: Option<String>,
    pub aa_gas_policy_id: Option<String>,
    pub aa_paymaster_signer_private_key: Option<String>,
    pub aa_paymaster_verification_gas_limit: u64,
    pub aa_paymaster_post_op_gas_limit: u64,
    pub aa_entry_point_address: String,
    pub aa_simple_account_factory_address: String,
    pub aa_user_operation_version: String,
    pub aa_user_operation_poll_interval_ms: u64,
    pub aa_user_operation_timeout_ms: u64,
    pub aa_owner_encryption_key: String,
    pub aa_owner_encryption_key_version: i32,
    pub market_price_sync_interval_secs: u64,
    pub market_auto_create_interval_secs: u64,
    pub market_auto_resolution_interval_secs: u64,
    pub market_auto_resolution_actor_user_id: Option<String>,
    pub orderbook_match_interval_secs: u64,
    pub orderbook_match_max_fills_per_market: u32,
    pub filebase_bucket_name: Option<String>,
    pub filebase_s3_endpoint: Option<String>,
    pub filebase_region: Option<String>,
    pub filebase_access_key: Option<String>,
    pub filebase_secret_key: Option<String>,
    pub filebase_gateway_base_url: Option<String>,
    pub filebase_ipfs_rpc_url: Option<String>,
    pub filebase_ipfs_rpc_token: Option<String>,
}

#[derive(Clone)]
pub struct AccountAbstractionConfig {
    pub chain_id: i64,
    pub chain_name: String,
    pub chain_rpc_urls: Vec<String>,
    pub bundler_rpc_url: String,
    pub paymaster_rpc_url: Option<String>,
    pub paymaster_address: Option<String>,
    pub gas_policy_id: Option<String>,
    pub paymaster_signer_private_key: Option<String>,
    pub paymaster_verification_gas_limit: u64,
    pub paymaster_post_op_gas_limit: u64,
    pub entry_point_address: String,
    pub simple_account_factory_address: String,
    pub user_operation_version: String,
    pub user_operation_poll_interval_ms: u64,
    pub user_operation_timeout_ms: u64,
    pub owner_encryption_key: String,
    pub owner_encryption_key_version: i32,
}

impl Environment {
    pub fn load() -> Result<Self> {
        dotenv().ok();

        let xlayer_exchange_address = required_address_env("XLAYER_EXCHANGE_ADDRESS")?;
        let xlayer_rpc_urls = parse_rpc_urls_env()?;
        let xlayer_rpc_url = xlayer_rpc_urls.first().cloned().ok_or_else(|| {
            anyhow!("missing required env var `XLAYER_RPC_URL` or `XLAYER_RPC_URLS`")
        })?;

        Ok(Self {
            host: parse_env("HOST", IpAddr::V4(Ipv4Addr::UNSPECIFIED))?,
            port: parse_env("PORT", 8080)?,
            database_url: required_env("DATABASE_URL")?,
            db_max_connections: parse_env("DB_MAX_CONNECTIONS", 20)?,
            db_acquire_timeout_ms: parse_env("DB_ACQUIRE_TIMEOUT_MS", 10_000)?,
            redis_url: optional_env("REDIS_URL"),
            cors_allowed_origins: parse_cors_allowed_origins()?,
            google_client_id: required_env("GOOGLE_CLIENT_ID")?,
            google_jwks_url: parse_env(
                "GOOGLE_JWKS_URL",
                "https://www.googleapis.com/oauth2/v3/certs".to_owned(),
            )?,
            jwt_secret: required_env("JWT_SECRET")?,
            jwt_ttl_hours: parse_env("JWT_TTL_HOURS", 24)?,
            admin_wallet_addresses: parse_wallet_list_env("ADMIN_WALLET_ADDRESSES")?,
            xlayer_rpc_url,
            xlayer_rpc_urls,
            xlayer_chain_id: parse_env("XLAYER_CHAIN_ID", 1952)?,
            xlayer_conditional_tokens_address: required_address_env(
                "XLAYER_CONDITIONAL_TOKENS_ADDRESS",
            )?,
            xlayer_usdc_address: required_address_env("XLAYER_USDC_ADDRESS")?,
            xlayer_market_factory_address: required_address_env("XLAYER_MARKET_FACTORY_ADDRESS")?,
            xlayer_liquidity_manager_address: required_address_env(
                "XLAYER_LIQUIDITY_MANAGER_ADDRESS",
            )?,
            xlayer_exchange_address: xlayer_exchange_address.clone(),
            xlayer_orderbook_exchange_address: optional_address_env(
                "XLAYER_ORDERBOOK_EXCHANGE_ADDRESS",
            )?
            .unwrap_or(xlayer_exchange_address),
            xlayer_redemption_address: required_address_env("XLAYER_REDEMPTION_ADDRESS")?,
            xlayer_neg_risk_adapter_address: required_address_env(
                "XLAYER_NEG_RISK_ADAPTER_ADDRESS",
            )?,
            xlayer_pool_manager_address: optional_address_env("XLAYER_POOL_MANAGER_ADDRESS")?,
            xlayer_prediction_price_book_address: optional_address_env(
                "XLAYER_PREDICTION_PRICE_BOOK_ADDRESS",
            )?,
            xlayer_outcome_token_vault_address: optional_address_env(
                "XLAYER_OUTCOME_TOKEN_VAULT_ADDRESS",
            )?,
            xlayer_permit2_address: optional_address_env("XLAYER_PERMIT2_ADDRESS")?,
            xlayer_position_manager_address: optional_address_env(
                "XLAYER_POSITION_MANAGER_ADDRESS",
            )?,
            xlayer_swap_router_address: optional_address_env("XLAYER_SWAP_ROUTER_ADDRESS")?,
            xlayer_hook_create2_factory_address: optional_address_env(
                "XLAYER_HOOK_CREATE2_FACTORY_ADDRESS",
            )?,
            xlayer_prediction_market_hook_address: optional_address_env(
                "XLAYER_PREDICTION_MARKET_HOOK_ADDRESS",
            )?,
            xlayer_operator_private_key: optional_env("XLAYER_OPERATOR_PRIVATE_KEY"),
            aa_bundler_rpc_url: required_env("AA_BUNDLER_RPC_URL")?,
            aa_paymaster_rpc_url: optional_env("AA_PAYMASTER_RPC_URL"),
            aa_paymaster_address: optional_address_env("AA_PAYMASTER_ADDRESS")?,
            aa_gas_policy_id: optional_env("AA_GAS_POLICY_ID"),
            aa_paymaster_signer_private_key: optional_env("AA_PAYMASTER_SIGNER_PRIVATE_KEY"),
            aa_paymaster_verification_gas_limit: parse_env(
                "AA_PAYMASTER_VERIFICATION_GAS_LIMIT",
                32_000,
            )?,
            aa_paymaster_post_op_gas_limit: parse_env("AA_PAYMASTER_POST_OP_GAS_LIMIT", 0)?,
            aa_entry_point_address: required_address_env("AA_ENTRY_POINT_ADDRESS")?,
            aa_simple_account_factory_address: required_address_env(
                "AA_SIMPLE_ACCOUNT_FACTORY_ADDRESS",
            )?,
            aa_user_operation_version: parse_env("AA_USER_OPERATION_VERSION", "v0.7".to_owned())?,
            aa_user_operation_poll_interval_ms: parse_env(
                "AA_USER_OPERATION_POLL_INTERVAL_MS",
                1_500,
            )?,
            aa_user_operation_timeout_ms: parse_env("AA_USER_OPERATION_TIMEOUT_MS", 120_000)?,
            aa_owner_encryption_key: required_env("AA_OWNER_ENCRYPTION_KEY")?,
            aa_owner_encryption_key_version: parse_env("AA_OWNER_ENCRYPTION_KEY_VERSION", 1)?,
            market_price_sync_interval_secs: parse_env("MARKET_PRICE_SYNC_INTERVAL_SECS", 900)?,
            market_auto_create_interval_secs: parse_env("MARKET_AUTO_CREATE_INTERVAL_SECS", 30)?,
            market_auto_resolution_interval_secs: parse_env(
                "MARKET_AUTO_RESOLUTION_INTERVAL_SECS",
                30,
            )?,
            market_auto_resolution_actor_user_id: optional_env(
                "MARKET_AUTO_RESOLUTION_ACTOR_USER_ID",
            ),
            orderbook_match_interval_secs: parse_env("ORDERBOOK_MATCH_INTERVAL_SECS", 0)?,
            orderbook_match_max_fills_per_market: parse_env(
                "ORDERBOOK_MATCH_MAX_FILLS_PER_MARKET",
                16,
            )?,
            filebase_bucket_name: optional_env("FILEBASE_BUCKET_NAME"),
            filebase_s3_endpoint: optional_env("FILEBASE_S3_ENDPOINT"),
            filebase_region: optional_env("FILEBASE_REGION"),
            filebase_access_key: optional_env("FILEBASE_ACCESS_KEY"),
            filebase_secret_key: optional_env("FILEBASE_SECRET_KEY"),
            filebase_gateway_base_url: optional_env("FILEBASE_GATEWAY_BASE_URL"),
            filebase_ipfs_rpc_url: optional_env("FILEBASE_IPFS_RPC_URL"),
            filebase_ipfs_rpc_token: optional_env("FILEBASE_IPFS_RPC_TOKEN"),
        })
    }

    pub fn bind_address(&self) -> SocketAddr {
        SocketAddr::from((self.host, self.port))
    }

    pub fn is_admin_wallet(&self, wallet_address: &str) -> bool {
        self.admin_wallet_addresses
            .iter()
            .any(|value| value == wallet_address)
    }

    pub fn account_abstraction_config(&self) -> Result<AccountAbstractionConfig> {
        Ok(AccountAbstractionConfig {
            chain_id: self.xlayer_chain_id,
            chain_name: "X Layer".to_owned(),
            chain_rpc_urls: self.xlayer_rpc_urls.clone(),
            bundler_rpc_url: self.aa_bundler_rpc_url.clone(),
            paymaster_rpc_url: self.aa_paymaster_rpc_url.clone(),
            paymaster_address: self.aa_paymaster_address.clone(),
            gas_policy_id: self.aa_gas_policy_id.clone(),
            paymaster_signer_private_key: self
                .aa_paymaster_signer_private_key
                .clone()
                .or_else(|| self.xlayer_operator_private_key.clone()),
            paymaster_verification_gas_limit: self.aa_paymaster_verification_gas_limit,
            paymaster_post_op_gas_limit: self.aa_paymaster_post_op_gas_limit,
            entry_point_address: self.aa_entry_point_address.clone(),
            simple_account_factory_address: self.aa_simple_account_factory_address.clone(),
            user_operation_version: self.aa_user_operation_version.clone(),
            user_operation_poll_interval_ms: self.aa_user_operation_poll_interval_ms,
            user_operation_timeout_ms: self.aa_user_operation_timeout_ms,
            owner_encryption_key: self.aa_owner_encryption_key.clone(),
            owner_encryption_key_version: self.aa_owner_encryption_key_version,
        })
    }
}

fn required_env(key: &str) -> Result<String> {
    env::var(key).with_context(|| format!("missing required env var `{key}`"))
}

fn optional_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn parse_cors_allowed_origins() -> Result<Vec<String>> {
    if let Some(origins) = optional_env("CORS_ALLOWED_ORIGINS") {
        return Ok(split_csv_values(&origins));
    }

    if let Some(origin) = optional_env("CORS_ALLOWED_ORIGIN") {
        return Ok(vec![origin]);
    }

    Ok(vec![
        "http://localhost:5173".to_owned(),
        "http://localhost:5174".to_owned(),
    ])
}

fn parse_rpc_urls_env() -> Result<Vec<String>> {
    let mut urls = if let Some(raw) = optional_env("XLAYER_RPC_URLS") {
        split_csv_values(&raw)
    } else if let Some(raw) = optional_env("XLAYER_RPC_URL") {
        vec![raw]
    } else {
        Vec::new()
    };

    if urls.is_empty() {
        return Err(anyhow!(
            "missing required env var `XLAYER_RPC_URL` or `XLAYER_RPC_URLS`"
        ));
    }

    for url in &urls {
        let trimmed = url.trim();
        if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
            return Err(anyhow!(
                "invalid XLAYER_RPC_URL/XLAYER_RPC_URLS entry `{trimmed}`: expected http(s) url"
            ));
        }
    }

    urls.dedup();
    Ok(urls)
}

fn parse_env<T>(key: &str, default: T) -> Result<T>
where
    T: FromStr + ToString,
    T::Err: Display,
{
    let raw = env::var(key).unwrap_or_else(|_| default.to_string());

    raw.parse::<T>()
        .map_err(|error| anyhow!("invalid value for env var `{key}`: {error}"))
}

fn split_csv_values(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn parse_wallet_list_env(key: &str) -> Result<Vec<String>> {
    let raw = env::var(key).unwrap_or_default();
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }

    split_csv_values(&raw)
        .into_iter()
        .map(|value| {
            normalize_address(&value)
                .map_err(|error| anyhow!("invalid wallet address in env var `{key}`: {error}"))
        })
        .collect()
}

fn required_address_env(key: &str) -> Result<String> {
    let raw = required_env(key)?;

    normalize_address(&raw).map_err(|error| anyhow!("invalid value for env var `{key}`: {error}"))
}

fn optional_address_env(key: &str) -> Result<Option<String>> {
    optional_env(key)
        .map(|raw| {
            normalize_address(&raw)
                .map_err(|error| anyhow!("invalid value for env var `{key}`: {error}"))
        })
        .transpose()
}

fn normalize_address(raw: &str) -> Result<String> {
    let address: Address = raw
        .parse()
        .map_err(|error| anyhow!("invalid wallet address: {error}"))?;

    Ok(format!("{address:#x}"))
}
