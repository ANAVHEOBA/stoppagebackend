use chrono::{DateTime, Utc};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, FromRow)]
pub struct UserWalletAccountRecord {
    pub user_id: Uuid,
    pub wallet_address: String,
    pub chain_id: i64,
    pub account_kind: String,
    pub owner_address: Option<String>,
    pub owner_provider: Option<String>,
    pub owner_ref: Option<String>,
    pub factory_address: Option<String>,
    pub entry_point_address: Option<String>,
    pub owner_encrypted_private_key: Option<String>,
    pub owner_encryption_nonce: Option<String>,
    pub owner_key_version: Option<i32>,
    pub created_at: DateTime<Utc>,
}
