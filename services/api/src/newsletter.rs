use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use crate::cache::RedisCache;
use crate::metrics::Metrics;

use anyhow::Context;
use rand::RngCore;
use sha2::{Digest, Sha256};
use serde_json::json;
use uuid::Uuid;

use crate::config::Config;

// ── Opaque unsubscribe tokens ────────────────────────────────────────────────
//
// Token format (issue #896)
// ─────────────────────────
// The old scheme encoded the subscriber's email address in the token itself
// (`base64(email) + "." + HMAC(email)`), making the structure guessable and
// allowing an attacker who observes one valid token to enumerate subscribers
// or attempt HMAC-key recovery.
//
// The new scheme:
//  1. Generate 32 cryptographically-random bytes via `rand::OsRng`.
//  2. Hex-encode those bytes to produce a 64-character URL-safe token.
//  3. Store SHA-256(token) in the `unsubscribe_tokens` table alongside the
//     subscriber_id and an expiry timestamp.
//  4. On redemption: hash the incoming token, look up the hash in the DB,
//     verify `expires_at > NOW()` and `used_at IS NULL`, then set `used_at`.
//  5. The raw token is returned to the caller exactly once (to be embedded
//     in the email). Only the hash is persisted; a DB breach exposes no
//     usable tokens.

/// # Rate-limiting policy: fail-closed vs fail-open
///
/// ## Why fail-closed?
///
/// Security-critical rate limiters (newsletter subscribe, admin endpoints)
/// **must** fail-closed: when Redis is unavailable the limiter returns
/// `false` (deny / 429 Too Many Requests) rather than `true` (allow).
///
/// Rationale:
/// - A Redis outage is an abnormal condition. Silently allowing unlimited
///   requests during an outage turns every Redis failure into an open door
///   for newsletter-spam abuse or brute-force attacks on admin endpoints.
/// - The cost of a brief 429 to a legitimate subscriber is far lower than
///   the cost of a spam flood or enumeration attack.
/// - Operators are alerted via the `rate_limiter_redis_errors_total` Prometheus
///   counter, which fires whenever the fail-closed path is taken. A CloudWatch
///   alarm on this metric gives fast visibility into Redis health.
///
/// ## When might fail-open be acceptable?
///
/// Fail-open is only appropriate for non-security-critical limiters where
/// availability is strictly more important than abuse prevention — for example,
/// a public read-only search endpoint where an occasional spike is harmless.
/// It must **never** be used for write endpoints, authentication endpoints,
/// or any path that creates subscriber/user records.
///
/// ## Observability
///
/// Every Redis error increments `rate_limiter_redis_errors_total{limiter="<name>"}`.
/// Alert on `increase(rate_limiter_redis_errors_total[5m]) > 0` to detect
/// Redis degradation before it becomes an outage.
#[derive(Clone)]
pub struct IpRateLimiter {
    pub cache: RedisCache,
    /// Optional Prometheus metrics handle. When `None` errors are only logged.
    pub metrics: Option<Metrics>,
    /// Identifier used in the `limiter` label of `rate_limiter_redis_errors_total`.
    pub name: String,
}

impl IpRateLimiter {
    pub fn new(cache: RedisCache) -> Self {
        Self {
            cache,
            metrics: None,
            name: "newsletter_subscribe".to_string(),
        }
    }

    pub fn with_metrics(cache: RedisCache, metrics: Metrics, name: impl Into<String>) -> Self {
        Self {
            cache,
            metrics: Some(metrics),
            name: name.into(),
        }
    }

    /// Returns `true` if the request is **allowed**, `false` if it should be
    /// rejected with 429 Too Many Requests.
    ///
    /// Uses an atomic Redis Lua script so the counter is consistent across all
    /// instances. **Fails closed** (returns `false`) if Redis is unavailable —
    /// see module-level documentation for the security rationale.
    pub async fn allow(&self, key: &str, max_requests: usize, window: Duration) -> bool {
        let redis_key = format!("newsletter:ratelimit:v1:{key}");
        match self.cache.incr_with_ttl(&redis_key, window).await {
            Ok(count) => count as usize <= max_requests,
            Err(e) => {
                // Increment the Prometheus error counter so operators are alerted.
                if let Some(m) = &self.metrics {
                    m.observe_rate_limiter_redis_error(&self.name);
                }
                tracing::warn!(
                    error = %e,
                    limiter = %self.name,
                    key,
                    "rate limiter Redis error — failing CLOSED (429) to prevent abuse during outage"
                );
                // Fail-closed: deny the request.
                false
            }
        }
    }
}

// ── Per-recipient subscribe throttle (issue #1860) ──────────────────────────
//
// The IP-based limiter in `rate_limit.rs` is defeated by distributed sources,
// so a single address could still be submitted repeatedly and trigger a
// confirmation email each time (inbox bombing + SendGrid quota burn).
//
// We therefore throttle per *normalized recipient address* using the same
// Redis-backed limiter primitive (`IpRateLimiter::allow`, which fails closed).
// When an address is throttled the handler returns the same neutral response
// used for disposable-email rejection, so the endpoint never reveals whether
// the address is subscribed, pending, or simply being throttled.

/// Maximum subscribe requests accepted per recipient within the window.
pub const SUBSCRIBE_PER_RECIPIENT_MAX: usize = 1;

/// Window over which per-recipient subscribe requests are counted.
pub const SUBSCRIBE_PER_RECIPIENT_WINDOW: Duration = Duration::from_secs(15 * 60);

/// Normalize an email address for use as a throttle key.
///
/// Lowercases and trims so `User@Example.com ` and `user@example.com` share a
/// bucket. The result is hashed before being placed in the Redis key so raw
/// addresses never appear in Redis keyspace or logs.
pub fn normalize_recipient(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Build the throttle key for `email` (hashed, so no PII in Redis keys).
pub fn subscribe_throttle_key(email: &str) -> String {
    let normalized = normalize_recipient(email);
    format!(
        "recipient:{}",
        hex::encode(Sha256::digest(normalized.as_bytes()))
    )
}

/// Returns `true` if a subscribe request for `email` is allowed.
///
/// Reuses [`IpRateLimiter`] (Redis-backed, atomic, fail-closed). When the
/// limiter denies the request the caller must return the neutral response and
/// must **not** send a confirmation email.
pub async fn allow_subscribe_for_recipient(limiter: &IpRateLimiter, email: &str) -> bool {
    limiter
        .allow(
            &subscribe_throttle_key(email),
            SUBSCRIBE_PER_RECIPIENT_MAX,
            SUBSCRIBE_PER_RECIPIENT_WINDOW,
        )
        .await
}

/// Raw token length in bytes. 32 bytes = 256 bits of entropy.
const TOKEN_BYTES: usize = 32;

/// Generate a random 256-bit unsubscribe token.
///
/// Returns `(raw_token, token_hash)` where:
/// - `raw_token`  — 64-character lowercase hex string sent to the subscriber.
///                  Store nowhere; embed once in the unsubscribe URL.
/// - `token_hash` — SHA-256 hex of `raw_token`. Persist this in the DB.
pub fn generate_opaque_unsubscribe_token() -> (String, String) {
    let mut bytes = [0u8; TOKEN_BYTES];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let raw = hex::encode(bytes);
    let hash = hex::encode(Sha256::digest(raw.as_bytes()));
    (raw, hash)
}

/// Hash an incoming raw token for database lookup.
///
/// Call this on the token value received from the URL query parameter before
/// querying `unsubscribe_tokens.token_hash`.
pub fn hash_unsubscribe_token(raw_token: &str) -> String {
    hex::encode(Sha256::digest(raw_token.as_bytes()))
}

// ── GDPR verification tokens ─────────────────────────────────────────────────
//
// GDPR export/delete (issue #1101) previously accepted a bare email address
// as proof of ownership, letting anyone who knows or guesses a subscriber's
// email pull or destroy their record. Both endpoints now require a signed,
// short-lived token bound to the target email, obtained via
// `/api/v1/newsletter/gdpr/request-token` and delivered only to that address.
//
// The token is a stateless HMAC-SHA256 signature (reusing the same primitive
// already used to verify SendGrid webhook signatures — see
// `security::signing`) rather than a stored opaque token, so verification
// needs no database round-trip.

/// How long a GDPR verification token remains valid after issuance.
pub const GDPR_TOKEN_TTL_SECS: u64 = 900; // 15 minutes

fn gdpr_token_payload(email: &str, expires_at: u64) -> String {
    format!("gdpr:{email}:{expires_at}")
}

/// Generate a signed, time-limited token proving control of `email`.
///
/// Format: `{expires_at_unix}.{hmac_signature}`. The signature covers both
/// the email and the expiry, so a token can't be replayed against a
/// different address or accepted past its expiry.
pub fn generate_gdpr_verification_token(email: &str, secret: &str) -> String {
    let expires_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        + GDPR_TOKEN_TTL_SECS;
    let signature = crate::security::signing::generate_signature(
        gdpr_token_payload(email, expires_at).as_bytes(),
        secret,
    )
    .unwrap_or_default();
    format!("{expires_at}.{signature}")
}

/// Verify a token produced by [`generate_gdpr_verification_token`] against
/// `email`. Returns `false` for a missing/malformed/expired/mismatched token.
pub fn verify_gdpr_verification_token(token: &str, email: &str, secret: &str) -> bool {
    let Some((expires_at_str, signature)) = token.split_once('.') else {
        return false;
    };
    let Ok(expires_at) = expires_at_str.parse::<u64>() else {
        return false;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if now > expires_at {
        return false;
    }
    crate::security::signing::verify_signature(
        gdpr_token_payload(email, expires_at).as_bytes(),
        signature,
        secret,
    )
}

/// Email a GDPR verification token to `email`.
pub async fn send_gdpr_verification_email(
    config: &Config,
    email: &str,
    token: &str,
) -> anyhow::Result<()> {
    let api_key = config
        .sendgrid_api_key
        .as_deref()
        .context("missing SENDGRID_API_KEY")?;
    let from_email = config.from_email.as_deref().context("missing FROM_EMAIL")?;

    let payload = json!({
        "personalizations": [{ "to": [{ "email": email }] }],
        "from": { "email": from_email },
        "subject": "Verify your data request",
        "content": [{
            "type": "text/plain",
            "value": format!(
                "Use this verification code to confirm your data export or deletion request: {token}\n\nThis code expires in 15 minutes. If you did not request this, you can ignore this email."
            )
        }]
    });

    let response = reqwest::Client::new()
        .post("https://api.sendgrid.com/v3/mail/send")
        .bearer_auth(api_key)
        .json(&payload)
        .send()
        .await
        .context("sendgrid request failed")?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "failed to read SendGrid error response body");
            String::new()
        });
        anyhow::bail!("sendgrid returned {status}: {body}");
    }

    Ok(())
}

/// Result of attempting to redeem an unsubscribe token.
#[derive(Debug, PartialEq)]
pub enum UnsubscribeTokenResult {
    /// Token is valid; `subscriber_id` identifies the subscriber to remove.
    Valid { subscriber_id: uuid::Uuid },
    /// Token has already been used (single-use enforcement).
    AlreadyUsed,
    /// Token not found or has expired.
    InvalidOrExpired,
}

// ---------------------------------------------------------------------------
// OpaqueTokenStore — in-memory mirror of the `unsubscribe_tokens` DB table.
// Used by unit tests; mirrors the DB contract without requiring Postgres.
// ---------------------------------------------------------------------------

struct OpaqueEntry {
    subscriber_id: uuid::Uuid,
    expires_at: Instant,
    used_at: Option<Instant>,
}

/// Minimal in-memory store that replicates the token lifecycle enforced by
/// the `unsubscribe_tokens` table (migration 017).
pub struct OpaqueTokenStore {
    entries: std::collections::HashMap<String, OpaqueEntry>, // key = token_hash
    token_ttl: Duration,
}

impl OpaqueTokenStore {
    pub fn new(token_ttl: Duration) -> Self {
        Self {
            entries: std::collections::HashMap::new(),
            token_ttl,
        }
    }

    /// Insert a pre-hashed token associated with `subscriber_id`.
    pub fn insert(&mut self, token_hash: String, subscriber_id: uuid::Uuid) {
        self.entries.insert(
            token_hash,
            OpaqueEntry {
                subscriber_id,
                expires_at: Instant::now() + self.token_ttl,
                used_at: None,
            },
        );
    }

    /// Attempt to redeem `raw_token`. Hashes it internally before lookup.
    ///
    /// On success marks the entry as used (single-use enforcement) and returns
    /// the subscriber_id. Subsequent calls with the same token return
    /// `AlreadyUsed`.
    pub fn redeem(&mut self, raw_token: &str) -> UnsubscribeTokenResult {
        let hash = hash_unsubscribe_token(raw_token);
        match self.entries.get_mut(&hash) {
            None => UnsubscribeTokenResult::InvalidOrExpired,
            Some(entry) => {
                if Instant::now() > entry.expires_at {
                    return UnsubscribeTokenResult::InvalidOrExpired;
                }
                if entry.used_at.is_some() {
                    return UnsubscribeTokenResult::AlreadyUsed;
                }
                entry.used_at = Some(Instant::now());
                UnsubscribeTokenResult::Valid {
                    subscriber_id: entry.subscriber_id,
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// In-memory token store — models the subscribe/confirm/expiry lifecycle.
// Used by tests; mirrors the DB contract without requiring Postgres.
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
pub enum ConfirmResult {
    Confirmed,
    AlreadyConfirmed,
    InvalidOrExpired,
}

struct PendingEntry {
    /// SHA-256 hex of the raw confirmation token. The raw token is never
    /// persisted — only this hash (issue #1859).
    token_hash: String,
    expires_at: Instant,
}

/// Minimal in-memory store that replicates the token lifecycle enforced by
/// `newsletter_upsert_pending` / `newsletter_confirm_by_token` in `db.rs`.
///
/// Confirmation tokens are stored only as SHA-256 hashes (issue #1859),
/// mirroring the unsubscribe-token path. Lookups hash the incoming raw token
/// before comparing, so a DB read exposes no usable confirmation tokens.
pub struct TokenStore {
    pending: HashMap<String, PendingEntry>,
    confirmed: HashMap<String, bool>,
    pub token_ttl: Duration,
}

impl TokenStore {
    pub fn new(token_ttl: Duration) -> Self {
        Self {
            pending: HashMap::new(),
            confirmed: HashMap::new(),
            token_ttl,
        }
    }

    /// Upsert a pending token for `email`. Resets any prior pending entry.
    ///
    /// The raw `token` is hashed with [`hash_unsubscribe_token`] (the same
    /// SHA-256 helper used for unsubscribe tokens) before storage; only the
    /// hash is retained.
    pub fn subscribe(&mut self, email: &str, token: &str) {
        self.pending.insert(
            email.to_string(),
            PendingEntry {
                token_hash: hash_unsubscribe_token(token),
                expires_at: Instant::now() + self.token_ttl,
            },
        );
    }

    /// Consume the token. Returns the outcome without panicking.
    ///
    /// The incoming raw `token` is hashed before lookup, matching the DB
    /// query on `token_hash`.
    pub fn confirm(&mut self, token: &str) -> ConfirmResult {
        let token_hash = hash_unsubscribe_token(token);
        let email = self
            .pending
            .iter()
            .find(|(_, e)| e.token_hash == token_hash)
            .map(|(email, _)| email.clone());

        let Some(email) = email else {
            if self.confirmed.values().any(|&v| v) {
                return ConfirmResult::AlreadyConfirmed;
            }
            return ConfirmResult::InvalidOrExpired;
        };

        let entry = self.pending.remove(&email).expect("email was found in pending map immediately above");

        if Instant::now() > entry.expires_at {
            return ConfirmResult::InvalidOrExpired;
        }

        self.confirmed.insert(email, true);
        ConfirmResult::Confirmed
    }

    pub fn is_confirmed(&self, email: &str) -> bool {
        self.confirmed.get(email).copied().unwrap_or(false)
    }

    /// Returns the stored (hashed) confirmation token for `email`, if any.
    /// Used by tests to assert the raw token is never persisted.
    pub fn stored_token_hash(&self, email: &str) -> Option<&str> {
        self.pending.get(email).map(|e| e.token_hash.as_str())
    }
}

pub async fn send_confirmation_email(
    config: &Config,
    email: &str,
    token: &str,
) -> anyhow::Result<()> {
    let api_key = config
        .sendgrid_api_key
        .as_deref()
        .context("missing SENDGRID_API_KEY")?;
    let from_email = config.from_email.as_deref().context("missing FROM_EMAIL")?;

    let confirm_url = format!(
        "{}/api/v1/newsletter/confirm?token={token}",
        config.base_url.trim_end_matches('/')
    );

    let payload = json!({
        "personalizations": [{ "to": [{ "email": email }] }],
        "from": { "email": from_email },
        "subject": "Confirm your subscription",
        "content": [{
            "type": "text/html",
            "value": format!(
                "<p>Click <a href=\"{confirm_url}\">here</a> to confirm your newsletter subscription.</p>"
            )
        }]
    });

    let response = reqwest::Client::new()
        .post("https://api.sendgrid.com/v3/mail/send")
        .bearer_auth(api_key)
        .json(&payload)
        .send()
        .await
        .context("sendgrid request failed")?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "failed to read SendGrid error response body");
            String::new()
        });
        anyhow::bail!("sendgrid returned {status}: {body}");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn make_limiter() -> IpRateLimiter {
        use testcontainers::runners::AsyncRunner;
        use testcontainers_modules::redis::Redis;
        let container = Redis::default().start().await.expect("redis container");
        let port = container.get_host_port_ipv4(6379).await.expect("redis port");
        // Leak the container so it lives for the test duration.
        std::mem::forget(container);
        let url = format!("redis://127.0.0.1:{port}");
        let cache = crate::cache::RedisCache::new(&url).await.expect("redis cache");
        IpRateLimiter::new(cache)
    }

    #[tokio::test]
    async fn limiter_blocks_when_max_requests_reached() {
        let limiter = make_limiter().await;
        let key = "203.0.113.1";
        let window = Duration::from_secs(60);

        assert!(limiter.allow(key, 2, window).await);
        assert!(limiter.allow(key, 2, window).await);
        assert!(!limiter.allow(key, 2, window).await);
    }

    // -------------------------------------------------------------------------
    // #1860: per-recipient subscribe throttle tests
    // -------------------------------------------------------------------------

    #[test]
    fn recipient_normalization_is_case_and_whitespace_insensitive() {
        assert_eq!(
            normalize_recipient("  User@Example.COM "),
            "user@example.com"
        );
        assert_eq!(
            subscribe_throttle_key("User@Example.com"),
            subscribe_throttle_key(" user@example.com ")
        );
        assert_ne!(
            subscribe_throttle_key("a@example.com"),
            subscribe_throttle_key("b@example.com")
        );
    }

    #[test]
    fn throttle_key_does_not_contain_raw_address() {
        let key = subscribe_throttle_key("victim@example.com");
        assert!(!key.contains("victim@example.com"));
        assert!(!key.contains("victim"));
    }

    #[tokio::test]
    async fn repeated_subscribe_for_same_recipient_is_throttled() {
        let limiter = make_limiter().await;
        let email = "repeat@example.com";

        // First submission is allowed (one email).
        assert!(allow_subscribe_for_recipient(&limiter, email).await);
        // Subsequent submissions within the window are throttled (no email).
        assert!(!allow_subscribe_for_recipient(&limiter, email).await);
        assert!(!allow_subscribe_for_recipient(&limiter, email).await);
        // Case/whitespace variants share the same bucket.
        assert!(!allow_subscribe_for_recipient(&limiter, "  REPEAT@example.com ").await);
    }

    #[tokio::test]
    async fn different_recipients_are_throttled_independently() {
        let limiter = make_limiter().await;

        assert!(allow_subscribe_for_recipient(&limiter, "one@example.com").await);
        assert!(allow_subscribe_for_recipient(&limiter, "two@example.com").await);
        assert!(!allow_subscribe_for_recipient(&limiter, "one@example.com").await);
        assert!(!allow_subscribe_for_recipient(&limiter, "two@example.com").await);
    }

    #[tokio::test]
    async fn limiter_allows_after_window_expires() {
        let limiter = make_limiter().await;
        let key = "198.51.100.42";
        let window = Duration::from_secs(1);

        assert!(limiter.allow(key, 1, window).await);
        assert!(!limiter.allow(key, 1, window).await);

        tokio::time::sleep(Duration::from_millis(1100)).await;

        assert!(limiter.allow(key, 1, window).await);
    }

    /// When Redis is unreachable the limiter must fail CLOSED (return `false`).
    ///
    /// This test connects to a port with no Redis listener so every Redis
    /// operation times out / errors, then asserts that `allow()` returns
    /// `false` — confirming the fail-closed path and the 429 behaviour.
    #[tokio::test]
    async fn limiter_fails_closed_when_redis_unavailable() {
        // Point at a port that has nothing listening so every Redis call fails.
        let cache = crate::cache::RedisCache::new("redis://127.0.0.1:16399")
            .await
            .expect("cache construction should succeed even with unreachable Redis");

        let metrics = crate::metrics::Metrics::new()
            .expect("metrics init");
        let limiter = IpRateLimiter::with_metrics(
            cache,
            metrics,
            "newsletter_subscribe",
        );

        // Should deny (fail-closed) rather than allow (fail-open)
        let allowed = limiter.allow("203.0.113.99", 100, Duration::from_secs(60)).await;
        assert!(
            !allowed,
            "rate limiter must fail CLOSED (deny) when Redis is unavailable"
        );
    }

    // -------------------------------------------------------------------------
    // #1101: GDPR verification token tests
    // -------------------------------------------------------------------------

    #[test]
    fn gdpr_token_roundtrip_valid() {
        let token = generate_gdpr_verification_token("user@example.com", "test-secret");
        assert!(verify_gdpr_verification_token(
            &token,
            "user@example.com",
            "test-secret"
        ));
    }

    #[test]
    fn gdpr_token_rejects_wrong_email() {
        let token = generate_gdpr_verification_token("user@example.com", "test-secret");
        assert!(!verify_gdpr_verification_token(
            &token,
            "attacker@example.com",
            "test-secret"
        ));
    }

    #[test]
    fn gdpr_token_rejects_wrong_secret() {
        let token = generate_gdpr_verification_token("user@example.com", "test-secret");
        assert!(!verify_gdpr_verification_token(
            &token,
            "user@example.com",
            "wrong-secret"
        ));
    }

    #[test]
    fn gdpr_token_rejects_tampered_expiry() {
        let token = generate_gdpr_verification_token("user@example.com", "test-secret");
        let (_, signature) = token.split_once('.').unwrap();
        // Attacker rewrites the expiry to push it further into the future,
        // reusing the original signature — must not verify.
        let forged = format!("9999999999.{signature}");
        assert!(!verify_gdpr_verification_token(
            &forged,
            "user@example.com",
            "test-secret"
        ));
    }

    #[test]
    fn gdpr_token_rejects_expired_token() {
        let expired = format!(
            "1.{}",
            crate::security::signing::generate_signature(
                gdpr_token_payload("user@example.com", 1).as_bytes(),
                "test-secret"
            )
            .unwrap()
        );
        assert!(!verify_gdpr_verification_token(
            &expired,
            "user@example.com",
            "test-secret"
        ));
    }

    #[test]
    fn gdpr_token_rejects_malformed_token() {
        assert!(!verify_gdpr_verification_token(
            "not-a-valid-token",
            "user@example.com",
            "test-secret"
        ));
        assert!(!verify_gdpr_verification_token(
            "",
            "user@example.com",
            "test-secret"
        ));
    }

    // -------------------------------------------------------------------------
    // #896: Opaque unsubscribe token tests
    // -------------------------------------------------------------------------

    #[test]
    fn opaque_token_generation_produces_unique_tokens() {
        let (raw1, hash1) = generate_opaque_unsubscribe_token();
        let (raw2, hash2) = generate_opaque_unsubscribe_token();

        // Tokens must be 64 hex chars (32 bytes)
        assert_eq!(raw1.len(), 64);
        assert_eq!(raw2.len(), 64);

        // Two consecutive tokens must never be equal (birthday-attack probability ≈ 2^-256)
        assert_ne!(raw1, raw2);
        assert_ne!(hash1, hash2);
    }

    #[test]
    fn opaque_token_hash_is_sha256_of_raw() {
        let (raw, hash) = generate_opaque_unsubscribe_token();
        // Re-hash independently and compare
        let recomputed = hash_unsubscribe_token(&raw);
        assert_eq!(hash, recomputed);
    }

    #[test]
    fn opaque_token_hash_does_not_contain_raw() {
        let (raw, hash) = generate_opaque_unsubscribe_token();
        // The stored hash must not equal or contain the raw token
        assert_ne!(raw, hash);
        assert!(!hash.contains(&raw));
    }

    #[test]
    fn opaque_token_replay_detection_via_in_memory_store() {
        // Models the DB-level single-use enforcement with the in-memory
        // OpaqueTokenStore (see below in this file).
        let mut store = OpaqueTokenStore::new(Duration::from_secs(3600));
        let subscriber_id = uuid::Uuid::new_v4();

        let (raw, hash) = generate_opaque_unsubscribe_token();
        store.insert(hash.clone(), subscriber_id);

        // First use: valid
        assert_eq!(
            store.redeem(&raw),
            UnsubscribeTokenResult::Valid { subscriber_id }
        );
        // Second use: already used
        assert_eq!(store.redeem(&raw), UnsubscribeTokenResult::AlreadyUsed);
    }

    #[test]
    fn opaque_token_expiry_enforced() {
        let mut store = OpaqueTokenStore::new(Duration::from_millis(1));
        let subscriber_id = uuid::Uuid::new_v4();

        let (raw, hash) = generate_opaque_unsubscribe_token();
        store.insert(hash, subscriber_id);

        std::thread::sleep(Duration::from_millis(10));

        assert_eq!(store.redeem(&raw), UnsubscribeTokenResult::InvalidOrExpired);
    }

    #[test]
    fn unknown_opaque_token_rejected() {
        let mut store = OpaqueTokenStore::new(Duration::from_secs(3600));
        let (raw, _) = generate_opaque_unsubscribe_token();
        // Nothing inserted — token is unknown
        assert_eq!(store.redeem(&raw), UnsubscribeTokenResult::InvalidOrExpired);
    }

    // -------------------------------------------------------------------------
    // #291: Newsletter token lifecycle tests
    // -------------------------------------------------------------------------

    fn store() -> TokenStore {
        TokenStore::new(Duration::from_secs(3600))
    }

    #[test]
    fn subscribe_then_confirm_succeeds() {
        let mut s = store();
        s.subscribe("user@example.com", "tok-1");
        assert_eq!(s.confirm("tok-1"), ConfirmResult::Confirmed);
        assert!(s.is_confirmed("user@example.com"));
    }

    // #1859: confirmation tokens must be stored only as hashes.

    #[test]
    fn confirmation_token_stored_as_hash_not_raw() {
        let mut s = store();
        let raw = "tok-raw-1859";
        s.subscribe("user@example.com", raw);

        let stored = s
            .stored_token_hash("user@example.com")
            .expect("pending entry should exist");
        // Stored value must differ from the issued token and not contain it.
        assert_ne!(stored, raw);
        assert!(!stored.contains(raw));
        // Stored value must be the SHA-256 hex of the raw token.
        assert_eq!(stored, hash_unsubscribe_token(raw));
    }

    #[test]
    fn confirmation_succeeds_with_valid_raw_token_after_hashing() {
        let mut s = store();
        let raw = "tok-valid-1859";
        s.subscribe("user@example.com", raw);
        // Raw token still confirms end-to-end even though only the hash is stored.
        assert_eq!(s.confirm(raw), ConfirmResult::Confirmed);
        assert!(s.is_confirmed("user@example.com"));
        // Pending entry is consumed.
        assert!(s.stored_token_hash("user@example.com").is_none());
    }

    #[test]
    fn confirmation_rejects_token_that_matches_stored_hash() {
        let mut s = store();
        let raw = "tok-hash-replay-1859";
        s.subscribe("user@example.com", raw);
        let stored = s
            .stored_token_hash("user@example.com")
            .expect("pending entry should exist")
            .to_string();
        // Presenting the stored hash itself must not confirm (lookup re-hashes).
        assert_eq!(s.confirm(&stored), ConfirmResult::InvalidOrExpired);
        assert!(!s.is_confirmed("user@example.com"));
    }

    #[test]
    fn duplicate_confirm_returns_already_confirmed() {
        let mut s = store();
        s.subscribe("user@example.com", "tok-2");
        assert_eq!(s.confirm("tok-2"), ConfirmResult::Confirmed);
        // Token is consumed; second attempt finds no pending entry.
        assert_eq!(s.confirm("tok-2"), ConfirmResult::AlreadyConfirmed);
    }

    #[test]
    fn expired_token_returns_invalid_or_expired() {
        let mut s = TokenStore::new(Duration::from_millis(1));
        s.subscribe("user@example.com", "tok-3");
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(s.confirm("tok-3"), ConfirmResult::InvalidOrExpired);
        assert!(!s.is_confirmed("user@example.com"));
    }

    #[test]
    fn unknown_token_returns_invalid_or_expired() {
        let mut s = store();
        assert_eq!(s.confirm("no-such-token"), ConfirmResult::InvalidOrExpired);
    }

    #[test]
    fn resubscribe_replaces_pending_token() {
        let mut s = store();
        s.subscribe("user@example.com", "tok-old");
        s.subscribe("user@example.com", "tok-new");
        assert_eq!(s.confirm("tok-old"), ConfirmResult::InvalidOrExpired);
        assert_eq!(s.confirm("tok-new"), ConfirmResult::Confirmed);
    }

    // -------------------------------------------------------------------------
    // #2031: subscribe / confirm / unsubscribe flow coverage
    // -------------------------------------------------------------------------

    #[test]
    fn subscribe_confirm_unsubscribe_happy_path() {
        let mut s = store();
        let (raw, hash) = generate_opaque_unsubscribe_token();

        // Subscribe: only the hash of the confirmation token is persisted.
        s.subscribe("flow@example.com", &raw);
        assert_eq!(s.stored_token_hash("flow@example.com"), Some(hash.as_str()));
        assert!(!s.is_confirmed("flow@example.com"));

        // Confirm with the raw token.
        assert_eq!(s.confirm(&raw), ConfirmResult::Confirmed);
        assert!(s.is_confirmed("flow@example.com"));

        // Unsubscribe with a fresh opaque token.
        let mut tokens = OpaqueTokenStore::new(Duration::from_secs(3600));
        let subscriber_id = uuid::Uuid::new_v4();
        let (unsub_raw, unsub_hash) = generate_opaque_unsubscribe_token();
        tokens.insert(unsub_hash, subscriber_id);
        assert_eq!(
            tokens.redeem(&unsub_raw),
            UnsubscribeTokenResult::Valid { subscriber_id }
        );
    }

    #[test]
    fn confirmation_token_is_never_persisted_in_plaintext() {
        let mut s = store();
        let (raw, hash) = generate_opaque_unsubscribe_token();
        s.subscribe("plain@example.com", &raw);

        let stored = s
            .stored_token_hash("plain@example.com")
            .expect("pending entry should exist");
        assert_ne!(stored, raw);
        assert!(!stored.contains(&raw));
        assert_eq!(stored, hash);
        assert_eq!(stored.len(), 64);
        assert!(stored.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn duplicate_subscription_keeps_single_pending_entry() {
        let mut s = store();
        let (raw1, _) = generate_opaque_unsubscribe_token();
        let (raw2, _) = generate_opaque_unsubscribe_token();

        s.subscribe("dup@example.com", &raw1);
        s.subscribe("dup@example.com", &raw2);

        // Only the most recent token is valid; the earlier one is rejected.
        assert_eq!(s.confirm(&raw1), ConfirmResult::InvalidOrExpired);
        assert_eq!(s.confirm(&raw2), ConfirmResult::Confirmed);
        assert!(s.is_confirmed("dup@example.com"));
    }

    #[test]
    fn invalid_input_tokens_are_rejected() {
        let mut s = store();
        s.subscribe("invalid@example.com", "tok-valid");

        // Empty, whitespace and malformed tokens must not confirm.
        assert_eq!(s.confirm(""), ConfirmResult::InvalidOrExpired);
        assert_eq!(s.confirm("   "), ConfirmResult::InvalidOrExpired);
        assert_eq!(s.confirm("not-a-real-token"), ConfirmResult::InvalidOrExpired);
        assert!(!s.is_confirmed("invalid@example.com"));

        // The genuine token still works afterwards.
        assert_eq!(s.confirm("tok-valid"), ConfirmResult::Confirmed);
    }

    #[test]
    fn reused_confirmation_token_is_rejected() {
        let mut s = store();
        let (raw, _) = generate_opaque_unsubscribe_token();
        s.subscribe("reuse@example.com", &raw);

        assert_eq!(s.confirm(&raw), ConfirmResult::Confirmed);
        // Replaying the same token must not confirm again.
        assert_eq!(s.confirm(&raw), ConfirmResult::AlreadyConfirmed);
    }

    #[test]
    fn expired_confirmation_token_is_rejected() {
        let mut s = TokenStore::new(Duration::from_millis(1));
        let (raw, _) = generate_opaque_unsubscribe_token();
        s.subscribe("expired@example.com", &raw);
        std::thread::sleep(Duration::from_millis(10));

        assert_eq!(s.confirm(&raw), ConfirmResult::InvalidOrExpired);
        assert!(!s.is_confirmed("expired@example.com"));
    }

    #[test]
    fn unknown_confirmation_token_is_rejected() {
        let mut s = store();
        let (raw, _) = generate_opaque_unsubscribe_token();
        assert_eq!(s.confirm(&raw), ConfirmResult::InvalidOrExpired);
        assert!(!s.is_confirmed("nobody@example.com"));
    }

    #[test]
    fn unsubscribe_token_reuse_and_unknown_are_rejected() {
        let mut tokens = OpaqueTokenStore::new(Duration::from_secs(3600));
        let subscriber_id = uuid::Uuid::new_v4();
        let (raw, hash) = generate_opaque_unsubscribe_token();
        tokens.insert(hash, subscriber_id);

        assert_eq!(
            tokens.redeem(&raw),
            UnsubscribeTokenResult::Valid { subscriber_id }
        );
        // Reused token is rejected.
        assert_eq!(tokens.redeem(&raw), UnsubscribeTokenResult::AlreadyUsed);

        // Unknown token is rejected.
        let (unknown, _) = generate_opaque_unsubscribe_token();
        assert_eq!(
            tokens.redeem(&unknown),
            UnsubscribeTokenResult::InvalidOrExpired
        );
    }

    #[test]
    fn unsubscribe_token_expiry_is_enforced() {
        let mut tokens = OpaqueTokenStore::new(Duration::from_millis(1));
        let subscriber_id = uuid::Uuid::new_v4();
        let (raw, hash) = generate_opaque_unsubscribe_token();
        tokens.insert(hash, subscriber_id);
        std::thread::sleep(Duration::from_millis(10));

        assert_eq!(
            tokens.redeem(&raw),
            UnsubscribeTokenResult::InvalidOrExpired
        );
    }

    /// The SQL schema must keep storing only the SHA-256 hex digest of the
    /// confirmation token (never the raw token), matching `TokenStore`.
    #[test]
    fn newsletter_schema_matches_module_expectations() {
        let schema = include_str!("../sql/newsletter_schema.sql");

        // Table and the columns the module relies on.
        assert!(schema.contains("CREATE TABLE IF NOT EXISTS newsletter_subscribers"));
        for column in [
            "email TEXT NOT NULL UNIQUE",
            "source TEXT NOT NULL DEFAULT 'direct'",
            "confirmed BOOLEAN NOT NULL DEFAULT FALSE",
            "confirmation_token TEXT",
            "created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()",
            "confirmed_at TIMESTAMPTZ",
            "unsubscribed_at TIMESTAMPTZ",
        ] {
            assert!(schema.contains(column), "schema missing column: {column}");
        }

        // The CHECK constraint enforces a 64-char lowercase hex digest, i.e.
        // SHA-256 hex — the same shape produced by `hash_unsubscribe_token`.
        assert!(schema.contains("chk_newsletter_confirmation_token_hash"));
        assert!(schema.contains("confirmation_token ~ '^[0-9a-f]{64}$'"));

        // A generated hash satisfies the constraint's shape.
        let (raw, hash) = generate_opaque_unsubscribe_token();
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(hash, raw);
    }
}
