use std::{
    collections::HashMap,
    future::Future,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use anyhow::Result;
use axum::{
    body::Body,
    http::{StatusCode, header},
    response::Response,
};
use ethers_core::utils::keccak256;
use serde::Serialize;

use crate::module::auth::error::AuthError;

const CACHE_NAMESPACE: &str = "sabibackend";

pub const SHORT_TTL_SECS: u64 = 5;
pub const STANDARD_TTL_SECS: u64 = 30;
pub const LONG_TTL_SECS: u64 = 120;
pub const HOT_FEED_TTL_SECS: u64 = 300;

static LOCAL_RESPONSE_CACHE: OnceLock<Mutex<HashMap<String, LocalCacheEntry>>> = OnceLock::new();

#[derive(Clone)]
pub struct CacheClient;

enum CacheLookup {
    Bypass,
}

enum CacheStore {
    Bypass,
}

struct LocalCacheEntry {
    body: String,
    expires_at: Instant,
}

impl CacheClient {
    pub async fn connect(_redis_url: &str) -> Result<Self> {
        Ok(Self)
    }

    async fn get(&self, key: &str) -> CacheLookup {
        let _ = key;
        CacheLookup::Bypass
    }

    async fn set_with_ttl(&self, key: &str, value: &str, ttl_secs: u64) -> CacheStore {
        let _ = (key, value, ttl_secs);
        CacheStore::Bypass
    }
}

pub fn build_cache_key<T>(scope: &str, input: &T) -> Result<String, AuthError>
where
    T: Serialize,
{
    let payload = serde_json::to_vec(input)
        .map_err(|error| AuthError::internal("cache key serialization failed", error))?;

    Ok(format!(
        "{CACHE_NAMESPACE}:{scope}:{}",
        hex::encode(keccak256(payload))
    ))
}

pub async fn cached_json_response<T, F, Fut>(
    cache: Option<&CacheClient>,
    key: String,
    ttl_secs: u64,
    fetch: F,
) -> Result<Response, AuthError>
where
    T: Serialize,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, AuthError>>,
{
    let mut cache_status = "BYPASS";

    if let Some(cache) = cache {
        match cache.get(&key).await {
            CacheLookup::Bypass => {
                if let Some(body) = local_cache_get(&key) {
                    return Ok(json_response(body, "LOCAL_HIT"));
                }
            }
        }
    } else if let Some(body) = local_cache_get(&key) {
        return Ok(json_response(body, "LOCAL_HIT"));
    } else {
        cache_status = "LOCAL_MISS";
    }

    if cache_status == "BYPASS" {
        if let Some(body) = local_cache_get(&key) {
            return Ok(json_response(body, "LOCAL_HIT"));
        }
    }

    let payload = fetch().await?;
    let body = serde_json::to_string(&payload)
        .map_err(|error| AuthError::internal("json serialization failed", error))?;

    local_cache_set(&key, &body, ttl_secs);

    if let Some(cache) = cache {
        if matches!(
            cache.set_with_ttl(&key, &body, ttl_secs).await,
            CacheStore::Bypass
        ) {
            cache_status = "BYPASS";
        }
    }

    Ok(json_response(body, cache_status))
}

pub async fn store_json<T>(
    cache: Option<&CacheClient>,
    key: String,
    ttl_secs: u64,
    payload: &T,
) -> Result<(), AuthError>
where
    T: Serialize,
{
    let body = serde_json::to_string(payload)
        .map_err(|error| AuthError::internal("json serialization failed", error))?;

    local_cache_set(&key, &body, ttl_secs);

    if let Some(cache) = cache {
        let _ = cache.set_with_ttl(&key, &body, ttl_secs).await;
    }

    Ok(())
}

fn local_cache_get(key: &str) -> Option<String> {
    let cache = LOCAL_RESPONSE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Instant::now();
    let mut cache = cache.lock().expect("local response cache poisoned");

    match cache.get(key) {
        Some(entry) if entry.expires_at > now => Some(entry.body.clone()),
        Some(_) => {
            cache.remove(key);
            None
        }
        None => None,
    }
}

fn local_cache_set(key: &str, body: &str, ttl_secs: u64) {
    let cache = LOCAL_RESPONSE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let expires_at = Instant::now() + Duration::from_secs(ttl_secs);
    let mut cache = cache.lock().expect("local response cache poisoned");

    cache.insert(
        key.to_owned(),
        LocalCacheEntry {
            body: body.to_owned(),
            expires_at,
        },
    );
}

fn json_response(body: String, cache_status: &'static str) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-cache", cache_status)
        .body(Body::from(body))
        .expect("valid cached JSON response")
}
