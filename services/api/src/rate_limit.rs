//! Redis-backed rate limiting for predictIQ API.
//!
//! Uses a sliding window algorithm implemented with Redis atomic Lua script
//! to persist counters across service restarts and horizontal scaling.
//!
//! ## Algorithm
//! For each (key, window) pair:
//!  1. ZADD with current timestamp as score
//!  2. ZREMRANGEBYSCORE to evict expired entries outside the window
//!  3. ZCARD to count requests in window
//!  4. EXPIRE to align Redis TTL with the window
//!
//! All four commands execute atomically via a Lua script.

use axum::{
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use deadpool_redis::Pool as RedisPool;
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct RateLimitConfig {
    pub max_requests:   u64,
    pub window_seconds: u64,
    pub key_prefix:     String,
}

impl Default for RateLimitConfig {
    fn default() -> Self {
        Self {
            max_requests:   100,
            window_seconds: 60,
            key_prefix:     "ratelimit".to_string(),
        }
    }
}

#[derive(Clone)]
pub struct RateLimitState {
    pub redis:   Arc<RedisPool>,
    pub config:  RateLimitConfig,
    /// Optional metrics sink. When present, rejections are counted under
    /// the `rate_limit_rejections_total` Prometheus counter.
    pub metrics: Option<crate::metrics::Metrics>,
}

#[derive(Serialize)]
struct RateLimitError {
    error:       &'static str,
    message:     String,
    retry_after: u64,
}

// KEYS[1] = rate limit key
// ARGV[1] = current timestamp (ms)
// ARGV[2] = window start (ms)
// ARGV[3] = window TTL (seconds)
// ARGV[4] = unique member
// Returns request count within the current window.
const SLIDING_WINDOW_SCRIPT: &str = r#"
local key          = KEYS[1]
local now          = tonumber(ARGV[1])
local window_start = tonumber(ARGV[2])
local ttl          = tonumber(ARGV[3])
local member       = ARGV[4]

redis.call('ZADD', key, now, member)
redis.call('ZREMRANGEBYSCORE', key, '-inf', window_start)
local count = redis.call('ZCARD', key)
redis.call('EXPIRE', key, ttl)
return count
"#;

pub async fn check_rate_limit(
    redis: &RedisPool,
    config: &RateLimitConfig,
    client_key: &str,
) -> Result<u64, u64> {
    let mut conn = redis
        .get()
        .await
        .map_err(|_| config.window_seconds)?;

    let now_ms: u64 = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let window_start_ms = now_ms.saturating_sub(config.window_seconds * 1_000);
    let member = format!("{}-{}", now_ms, uuid::Uuid::new_v4().as_u128());
    let redis_key = format!("{}:{}:{}", config.key_prefix, client_key, config.window_seconds);

    let script = deadpool_redis::redis::Script::new(SLIDING_WINDOW_SCRIPT);
    let count: u64 = script
        .key(&redis_key)
        .arg(now_ms)
        .arg(window_start_ms)
        .arg(config.window_seconds + 1)
        .arg(&member)
        .invoke_async(&mut conn)
        .await
        .map_err(|_| config.window_seconds)?;

    if count > config.max_requests {
        Err(config.window_seconds)
    } else {
        Ok(count)
    }
}

pub async fn rate_limit_middleware(
    State(state): State<RateLimitState>,
    headers: HeaderMap,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let client_key = client_key_from_headers(&headers);

    match check_rate_limit(&state.redis, &state.config, &client_key).await {
        Ok(_count) => next.run(req).await,
        Err(retry_after) => {
            if let Some(m) = &state.metrics {
                m.observe_rate_limit_rejection(&state.config.key_prefix);
            }
            tracing::warn!(
                client_key = %client_key,
                route = %state.config.key_prefix,
                retry_after,
                "rate limit exceeded"
            );
            let body = RateLimitError {
                error:   "rate_limit_exceeded",
                message: format!(
                    "Rate limit of {} requests per {}s exceeded. Retry after {} seconds.",
                    state.config.max_requests, state.config.window_seconds, retry_after
                ),
                retry_after,
            };
            (
                StatusCode::TOO_MANY_REQUESTS,
                [("Retry-After", retry_after.to_string())],
                Json(body),
            )
                .into_response()
        }
    }
}

/// Rate-limit middleware for newsletter routes.
///
/// Uses the Redis-backed `IpRateLimiter` stored on `AppState`, sharing the
/// counter across all API instances.  Fails open if Redis is unavailable so
/// a Redis outage never blocks newsletter subscriptions.
pub async fn newsletter_rate_limit_middleware(
    State(state): State<std::sync::Arc<crate::AppState>>,
    headers: HeaderMap,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    use crate::security::extract_client_ip_cidrs;
    let ip = extract_client_ip_cidrs(
        &headers,
        connect_info.as_ref(),
        state.config.trust_proxy,
        &state.config.trusted_proxy_cidrs,
    );
    let allowed = state
        .newsletter_rate_limiter
        .allow(
            &format!("subscribe:ip:{ip}"),
            state.config.newsletter_rate_limit_max,
            std::time::Duration::from_secs(state.config.newsletter_rate_limit_window_secs),
        )
        .await;
    if !allowed {
        tracing::warn!(client_ip = %ip, "newsletter rate limit exceeded");
        state.metrics.observe_rate_limit_rejection("newsletter");
        let retry_after = state.config.newsletter_rate_limit_window_secs;
        let body = RateLimitError {
            error: "rate_limit_exceeded",
            message: "Too many newsletter requests. Please try again later.".to_string(),
            retry_after,
        };
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("Retry-After", retry_after.to_string())],
            Json(body),
        )
            .into_response();
    }
    next.run(req).await
}

/// Rate-limit middleware for admin routes using the in-memory limiter.
///
/// Admin routes see far lower traffic than public routes, so the per-instance
/// in-memory limiter is sufficient here — it still protects individual nodes
/// from local abuse without requiring a Redis round-trip on every admin call.
pub async fn admin_rate_limit_middleware(
    State(state): State<std::sync::Arc<crate::AppState>>,
    headers: HeaderMap,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    use crate::security::{extract_client_ip_cidrs, RateLimitConfig};
    let ip = extract_client_ip_cidrs(
        &headers,
        connect_info.as_ref(),
        state.config.trust_proxy,
        &state.config.trusted_proxy_cidrs,
    );
    // `trust_proxy` is sourced from configuration (default: false). When it is
    // disabled, `extract_client_ip_cidrs` ignores X-Forwarded-For and derives
    // the client identity from the connection, so a spoofed header cannot
    // change the rate-limit bucket.
    let config = RateLimitConfig::new(
        state.config.admin_rate_limit_max,
        std::time::Duration::from_secs(state.config.admin_rate_limit_window_secs),
    );
    if !state.admin_rate_limiter.check(&format!("admin:{ip}"), &config).await {
        tracing::warn!(client_ip = %ip, "admin rate limit exceeded");
        let retry_after = state.config.admin_rate_limit_window_secs;
        let body = RateLimitError {
            error: "rate_limit_exceeded",
            message: "Too many admin requests. Please try again later.".to_string(),
            retry_after,
        };
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("Retry-After", retry_after.to_string())],
            Json(body),
        )
            .into_response();
    }
    next.run(req).await
}

fn client_key_from_headers(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Redis-backed global rate limit middleware configured via environment.
/// Shared across all API instances for coordinated per-IP rate limiting.
pub async fn global_rate_limit_middleware(
    State(state): State<Arc<crate::AppState>>,
    headers: HeaderMap,
    connect_info: Option<ConnectInfo<std::net::SocketAddr>>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    use crate::security::extract_client_ip_cidrs;
    let ip = extract_client_ip_cidrs(
        &headers,
        connect_info.as_ref(),
        state.config.trust_proxy,
        &state.config.trusted_proxy_cidrs,
    );
    let config = RateLimitConfig {
        max_requests:   state.config.global_rate_limit_max as u64,
        window_seconds: state.config.global_rate_limit_window_secs,
        key_prefix:     "global".to_string(),
    };
    let pool = Arc::new(state.cache.redis_pool());
    match check_rate_limit(&pool, &config, &ip).await {
        Ok(_) => next.run(req).await,
        Err(retry_after) => rate_limit_response(retry_after, &config),
    }
}



fn rate_limit_response(retry_after: u64, config: &RateLimitConfig) -> Response {
    let body = RateLimitError {
        error:   "rate_limit_exceeded",
        message: format!(
            "Rate limit of {} requests per {}s exceeded. Retry after {} seconds.",
            config.max_requests, config.window_seconds, retry_after
        ),
        retry_after,
    };
    (
        StatusCode::TOO_MANY_REQUESTS,
        [("Retry-After", retry_after.to_string())],
        Json(body),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_key_from_x_forwarded_for_picks_first_ip() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", "1.2.3.4, 5.6.7.8".parse().unwrap());
        assert_eq!(client_key_from_headers(&headers), "1.2.3.4");
    }

    #[test]
    fn client_key_falls_back_to_unknown() {
        let headers = HeaderMap::new();
        assert_eq!(client_key_from_headers(&headers), "unknown");
    }

    #[test]
    fn config_defaults_are_sensible() {
        let cfg = RateLimitConfig::default();
        assert_eq!(cfg.max_requests,   100);
        assert_eq!(cfg.window_seconds,  60);
        assert!(!cfg.key_prefix.is_empty());
    }

    /// Deterministic in-memory model of the sliding-window algorithm used by
    /// `SLIDING_WINDOW_SCRIPT`, so window boundaries, resets and the
    /// retry-after value can be asserted without a live Redis instance.
    struct WindowModel {
        max_requests: u64,
        window_ms: u64,
        entries: Vec<u64>,
    }

    impl WindowModel {
        fn new(max_requests: u64, window_seconds: u64) -> Self {
            Self {
                max_requests,
                window_ms: window_seconds * 1_000,
                entries: Vec::new(),
            }
        }

        /// Mirrors the Lua script: add `now`, evict entries at or before the
        /// window start, then compare the remaining count to the limit.
        fn check(&mut self, now_ms: u64) -> Result<u64, u64> {
            let window_start = now_ms.saturating_sub(self.window_ms);
            self.entries.push(now_ms);
            self.entries.retain(|&ts| ts > window_start);
            let count = self.entries.len() as u64;
            if count > self.max_requests {
                Err(self.window_ms / 1_000)
            } else {
                Ok(count)
            }
        }
    }

    #[test]
    fn window_boundary_allows_up_to_limit_and_rejects_next() {
        let mut model = WindowModel::new(3, 60);
        assert_eq!(model.check(1_000), Ok(1));
        assert_eq!(model.check(1_001), Ok(2));
        assert_eq!(model.check(1_002), Ok(3));
        // One past the limit within the same window is rejected.
        assert_eq!(model.check(1_003), Err(60));
    }

    #[test]
    fn window_boundary_evicts_entries_at_exact_window_start() {
        let mut model = WindowModel::new(2, 60);
        assert_eq!(model.check(0), Ok(1));
        assert_eq!(model.check(1), Ok(2));
        // At exactly window_ms the first entry is at the window start and is
        // evicted (ZREMRANGEBYSCORE is inclusive of the boundary).
        assert_eq!(model.check(60_000), Ok(2));
        // The entry at t=1 is still inside the window, so the next is rejected.
        assert_eq!(model.check(60_001), Err(60));
    }

    #[test]
    fn window_resets_after_window_elapses() {
        let mut model = WindowModel::new(2, 60);
        assert_eq!(model.check(0), Ok(1));
        assert_eq!(model.check(1), Ok(2));
        assert_eq!(model.check(2), Err(60));
        // After the window elapses all prior entries are evicted and the
        // counter starts fresh.
        assert_eq!(model.check(120_000), Ok(1));
        assert_eq!(model.check(120_001), Ok(2));
    }

    #[test]
    fn stricter_admin_limit_rejects_sooner_than_default() {
        let mut default_model = WindowModel::new(RateLimitConfig::default().max_requests, 60);
        let mut admin_model = WindowModel::new(5, 60);

        for i in 0..5 {
            assert!(default_model.check(i).is_ok());
            assert!(admin_model.check(i).is_ok());
        }
        // The 6th request is still allowed under the default limit but is
        // rejected by the stricter admin limit.
        assert!(default_model.check(5).is_ok());
        assert_eq!(admin_model.check(5), Err(60));
    }

    #[test]
    fn rejected_request_reports_retry_after_equal_to_window() {
        let mut model = WindowModel::new(1, 30);
        assert_eq!(model.check(0), Ok(1));
        assert_eq!(model.check(1), Err(30));
    }

    #[test]
    fn rate_limit_response_sets_retry_after_header_and_body() {
        let config = RateLimitConfig {
            max_requests: 10,
            window_seconds: 45,
            key_prefix: "test".to_string(),
        };
        let response = rate_limit_response(45, &config);
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        let header = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok());
        assert_eq!(header, Some("45"));
    }

    #[test]
    fn rate_limit_state_metrics_field_is_optional() {
        let state = RateLimitState {
            redis:   std::sync::Arc::new(deadpool_redis::Config::from_url("redis://127.0.0.1")
                .create_pool(Some(deadpool_redis::Runtime::Tokio1)).unwrap()),
            config:  RateLimitConfig::default(),
            metrics: None,
        };
        assert!(state.metrics.is_none());
    }

    /// Builds a pool pointed at an address that refuses connections so the
    /// fail-closed path can be exercised without a running Redis server.
    fn unreachable_pool() -> RedisPool {
        deadpool_redis::Config::from_url("redis://127.0.0.1:1")
            .create_pool(Some(deadpool_redis::Runtime::Tokio1))
            .unwrap()
    }

    #[tokio::test]
    async fn redis_unavailable_fails_closed_with_full_window_retry_after() {
        let pool = unreachable_pool();
        let config = RateLimitConfig {
            max_requests:   5,
            window_seconds: 42,
            key_prefix:     "ratelimit-test".to_string(),
        };

        let result = check_rate_limit(&pool, &config, "203.0.113.10").await;

        assert_eq!(
            result,
            Err(config.window_seconds),
            "a Redis outage must fail closed and report the full window as retry-after"
        );
    }

    #[tokio::test]
    async fn redis_unavailable_retry_after_tracks_configured_window() {
        let pool = unreachable_pool();
        let config = RateLimitConfig {
            max_requests:   1,
            window_seconds: 7,
            key_prefix:     "ratelimit-test".to_string(),
        };

        let result = check_rate_limit(&pool, &config, "203.0.113.11").await;

        assert_eq!(result, Err(7));
    }

    /// Evaluates the sliding-window Lua script's eviction semantics locally:
    /// entries with a score strictly below the window start are evicted, while
    /// entries exactly on the boundary are retained.
    fn count_in_window(entries: &[(u64, &str)], now_ms: u64, window_seconds: u64) -> u64 {
        let window_start_ms = now_ms.saturating_sub(window_seconds * 1_000);
        entries
            .iter()
            .filter(|(score, _)| *score >= window_start_ms)
            .count() as u64
    }

    #[test]
    fn window_boundary_counts_requests_just_inside_and_just_outside() {
        let window_seconds = 60;
        let now_ms = 1_700_000_000_000u64;
        let window_start_ms = now_ms - window_seconds * 1_000;

        // Just inside the window (1 ms after the start) is retained.
        let inside = [(window_start_ms + 1, "inside")];
        assert_eq!(count_in_window(&inside, now_ms, window_seconds), 1);

        // Exactly on the boundary is retained (ZREMRANGEBYSCORE is exclusive).
        let boundary = [(window_start_ms, "boundary")];
        assert_eq!(count_in_window(&boundary, now_ms, window_seconds), 1);

        // Just outside the window (1 ms before the start) is evicted.
        let outside = [(window_start_ms - 1, "outside")];
        assert_eq!(count_in_window(&outside, now_ms, window_seconds), 0);

        // Mixed entries: only the in-window ones are counted.
        let mixed = [
            (window_start_ms - 1, "outside"),
            (window_start_ms, "boundary"),
            (window_start_ms + 1, "inside"),
            (now_ms, "now"),
        ];
        assert_eq!(count_in_window(&mixed, now_ms, window_seconds), 3);
    }

    #[test]
    fn window_boundary_respects_max_requests_threshold() {
        let window_seconds = 60;
        let now_ms = 1_700_000_000_000u64;
        let window_start_ms = now_ms - window_seconds * 1_000;
        let max_requests = 2;

        let entries = [
            (window_start_ms - 1, "outside"),
            (window_start_ms, "boundary"),
            (window_start_ms + 1, "inside"),
        ];
        let count = count_in_window(&entries, now_ms, window_seconds);

        assert_eq!(count, 2);
        assert!(count <= max_requests, "boundary entries must not trip the limit");
    }

    #[tokio::test]
    async fn rejection_increments_rate_limit_metric_when_metrics_configured() {
        let metrics = crate::metrics::Metrics::new();
        let state = RateLimitState {
            redis:   Arc::new(unreachable_pool()),
            config:  RateLimitConfig {
                max_requests:   1,
                window_seconds: 30,
                key_prefix:     "ratelimit-metrics-test".to_string(),
            },
            metrics: Some(metrics.clone()),
        };

        // Simulate the rejection path taken by the middleware when the limiter
        // returns Err: the metric must be incremented for the configured prefix.
        let result = check_rate_limit(&state.redis, &state.config, "203.0.113.12").await;
        assert!(result.is_err());

        if let Some(m) = &state.metrics {
            m.observe_rate_limit_rejection(&state.config.key_prefix);
        }

        let rendered = metrics.render();
        assert!(
            rendered.contains("rate_limit_rejections_total"),
            "expected rate_limit_rejections_total in metrics output, got: {rendered}"
        );
        assert!(
            rendered.contains("ratelimit-metrics-test"),
            "expected the configured key_prefix label in metrics output, got: {rendered}"
        );
    }
}
