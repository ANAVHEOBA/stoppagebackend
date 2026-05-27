use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use ethers_core::{
    types::{Address, H256, TransactionRequest, U64, U256},
    utils::format_units,
};
use ethers_middleware::SignerMiddleware;
use ethers_providers::{Http, Middleware, Provider};
use ethers_signers::{LocalWallet, Signer};

use crate::{
    config::environment::Environment,
    service::{crypto::decrypt_private_key, liquidity::wallet::ManagedEoaSignerContext, rpc},
};

const DEFAULT_GAS_MULTIPLIER: u64 = 2;

pub fn local_wallet(env: &Environment, signer: &ManagedEoaSignerContext) -> Result<LocalWallet> {
    let private_key = decrypt_private_key(
        env,
        &signer.owner_encrypted_private_key,
        &signer.owner_encryption_nonce,
    )
    .context("failed to decrypt managed EOA private key")?;
    let wallet = format!("0x{}", hex::encode(private_key))
        .parse::<LocalWallet>()
        .context("invalid decrypted managed EOA private key")?
        .with_chain_id(env.xlayer_chain_id as u64);
    let expected_address = signer
        .wallet_address
        .parse::<Address>()
        .context("invalid managed EOA wallet address")?;

    if wallet.address() != expected_address {
        return Err(anyhow!(
            "managed EOA key does not match linked wallet address"
        ));
    }

    Ok(wallet)
}

pub async fn signer_middleware(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
) -> Result<Arc<SignerMiddleware<Provider<Http>, LocalWallet>>> {
    rpc::xlayer_signer_middleware(env, local_wallet(env, signer)?).await
}

pub fn sign_digest_hex(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    digest: H256,
) -> Result<String> {
    let wallet = local_wallet(env, signer)?;
    wallet
        .sign_hash(digest)
        .context("failed to sign managed EOA digest")
        .map(|signature| signature.to_string())
}

pub async fn ensure_relay_gas_balance(
    env: &Environment,
    signer: &ManagedEoaSignerContext,
    required_gas_units: u64,
) -> Result<Option<String>> {
    let wallet_address = signer
        .wallet_address
        .parse::<Address>()
        .context("invalid managed EOA wallet address")?;
    let provider = rpc::xlayer_provider_arc(env).await?;
    let gas_price = provider
        .get_gas_price()
        .await
        .context("failed to fetch X Layer gas price")?;
    let required_balance = gas_price
        .saturating_mul(U256::from(required_gas_units))
        .saturating_mul(U256::from(DEFAULT_GAS_MULTIPLIER));
    let balance = provider
        .get_balance(wallet_address, None)
        .await
        .context("failed to fetch managed EOA native balance")?;

    if balance >= required_balance {
        return Ok(None);
    }

    let operator_private_key = env
        .xlayer_operator_private_key
        .as_deref()
        .ok_or_else(|| {
            anyhow!(
                "managed EOA wallet has insufficient native OKB for gas and XLAYER_OPERATOR_PRIVATE_KEY is not configured"
            )
        })?;
    let operator_wallet = operator_private_key
        .parse::<LocalWallet>()
        .context("invalid XLAYER_OPERATOR_PRIVATE_KEY")?
        .with_chain_id(env.xlayer_chain_id as u64);
    let operator_client = rpc::xlayer_signer_middleware(env, operator_wallet).await?;
    let operator_balance = operator_client
        .get_balance(operator_client.address(), None)
        .await
        .context("failed to fetch operator native balance")?;
    let top_up_amount = required_balance
        .saturating_mul(U256::from(2_u64))
        .saturating_sub(balance);

    if operator_balance < top_up_amount {
        return Err(anyhow!(
            "operator wallet cannot top up managed EOA gas: needs {} OKB but only has {} OKB",
            format_units(top_up_amount, 18).unwrap_or_else(|_| top_up_amount.to_string()),
            format_units(operator_balance, 18).unwrap_or_else(|_| operator_balance.to_string()),
        ));
    }

    let pending_tx = operator_client
        .send_transaction(
            TransactionRequest::new()
                .to(wallet_address)
                .value(top_up_amount),
            None,
        )
        .await
        .context("failed to submit managed EOA gas top-up transaction")?;
    let tx_hash = format!("{:#x}", pending_tx.tx_hash());
    let receipt = pending_tx
        .await
        .context("failed while awaiting managed EOA gas top-up receipt")?
        .ok_or_else(|| anyhow!("managed EOA gas top-up transaction dropped from mempool"))?;

    if receipt.status != Some(U64::from(1_u64)) {
        return Err(anyhow!("managed EOA gas top-up reverted: {tx_hash}"));
    }

    Ok(Some(tx_hash))
}
