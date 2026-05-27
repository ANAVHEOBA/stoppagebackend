use anyhow::{Context, Result, anyhow};
use stoppagebackend::{
    config::{db::create_pool, environment::Environment},
    module::auth::crud,
    service::{aa::provision_local_smart_account, jwt::create_session_token},
};
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<()> {
    let user_id = std::env::args().nth(1).ok_or_else(|| {
        anyhow!("usage: cargo run --bin dev_provision_smart_account -- <user_id>")
    })?;
    let user_id = Uuid::parse_str(&user_id).context("invalid user id")?;

    let env = Environment::load()?;
    let db = create_pool(&env).await?;
    let user = crud::get_user_by_id(&db, user_id)
        .await?
        .ok_or_else(|| anyhow!("user not found"))?;
    let wallet = provision_local_smart_account(&env, user.id).await?;
    let linked_wallet = crud::upsert_wallet_account(&db, user.id, &wallet).await?;
    let token = create_session_token(&env, &user).context("failed to create session token")?;

    println!("user_id={}", user.id);
    println!("email={}", user.email.clone().unwrap_or_default());
    println!("wallet_address={}", linked_wallet.wallet_address);
    println!("account_kind={}", linked_wallet.account_kind);
    println!("token={token}");

    Ok(())
}
