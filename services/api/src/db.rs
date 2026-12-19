use redis::aio::ConnectionManager;
use redis::Client;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use std::time::Duration;

use crate::config::Config;

/// Build the Postgres connection pool.
pub async fn build_pg_pool(config: &Config) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(config.database_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.database_url)
        .await
}

/// Build the Postgres connection pool from a [`DbPoolConfig`], applying the
/// configured pool size and timeouts.
///
/// The returned pool is lazy: no connection is opened until the first query,
/// so this never fails on an unreachable database. Use [`connect_pg_pool`] when
/// a startup-time connectivity check is required.
pub fn build_pg_pool_from_config(
    database_url: &str,
    pool_config: &crate::config::DbPoolConfig,
) -> PgPool {
    let mut options = PgPoolOptions::new()
        .min_connections(pool_config.min_connections)
        .max_connections(pool_config.max_connections)
        .acquire_timeout(pool_config.acquire_timeout);

    if let Some(idle_timeout) = pool_config.idle_timeout {
        options = options.idle_timeout(idle_timeout);
    }
    if let Some(max_lifetime) = pool_config.max_lifetime {
        options = options.max_lifetime(max_lifetime);
    }

    options.connect_lazy(database_url)
}

/// Build the pool and verify connectivity, returning a descriptive error that
/// names the connection target when the database is unreachable.
pub async fn connect_pg_pool(
    database_url: &str,
    pool_config: &crate::config::DbPoolConfig,
) -> Result<PgPool, String> {
    let pool = build_pg_pool_from_config(database_url, pool_config);
    pool.acquire().await.map_err(|err| {
        format!(
            "failed to connect to database at {}: {err}",
            redact_database_url(database_url)
        )
    })?;
    Ok(pool)
}

/// Strip credentials from a database URL so it can be safely included in an
/// error message or log line.
pub fn redact_database_url(database_url: &str) -> String {
    match database_url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('@') {
            Some((_credentials, host)) => format!("{scheme}://{host}"),
            None => database_url.to_string(),
        },
        None => database_url.to_string(),
    }
}

/// Build a Redis connection manager.
///
/// The URL may use either the `redis://` or `rediss://` scheme. When the
/// `rediss://` scheme is used the client negotiates TLS, which is required by
/// ElastiCache clusters that enforce in-transit encryption.
pub async fn build_redis_manager(config: &Config) -> Result<ConnectionManager, redis::RedisError> {
    let client = Client::open(config.redis_url.as_str())?;
    ConnectionManager::new(client).await
}

/// Returns true when the configured Redis URL requests TLS (`rediss://`).
pub fn redis_url_uses_tls(redis_url: &str) -> bool {
    redis_url.starts_with("rediss://")
}

#[cfg(test)]
mod tests {
    use super::{
        build_pg_pool_from_config, connect_pg_pool, redact_database_url, redis_url_uses_tls,
    };
    use crate::config::DbPoolConfig;
    use std::time::Duration;

    fn pool_config() -> DbPoolConfig {
        DbPoolConfig {
            min_connections: 1,
            max_connections: 7,
            acquire_timeout: Duration::from_millis(250),
            idle_timeout: Some(Duration::from_secs(120)),
            max_lifetime: Some(Duration::from_secs(600)),
            query_timeout: Duration::from_secs(30),
            statement_timeout_ms: 30_000,
            lock_timeout_ms: 10_000,
        }
    }

    #[test]
    fn detects_rediss_scheme() {
        assert!(redis_url_uses_tls("rediss://cache.example:6379"));
        assert!(!redis_url_uses_tls("redis://cache.example:6379"));
    }

    #[test]
    fn pool_applies_configured_size_and_timeouts() {
        let cfg = pool_config();
        let pool = build_pg_pool_from_config("postgres://user:pw@localhost:5432/predictiq", &cfg);

        assert_eq!(pool.options().get_max_connections(), 7);
        assert_eq!(pool.options().get_min_connections(), 1);
        assert_eq!(pool.options().get_acquire_timeout(), Duration::from_millis(250));
        assert_eq!(pool.options().get_idle_timeout(), Some(Duration::from_secs(120)));
        assert_eq!(pool.options().get_max_lifetime(), Some(Duration::from_secs(600)));
    }

    #[test]
    fn pool_exposes_state_metrics() {
        let pool = build_pg_pool_from_config("postgres://user:pw@localhost:5432/predictiq", &pool_config());

        assert_eq!(pool.size(), 0);
        assert_eq!(pool.num_idle(), 0);
        assert!(!pool.is_closed());
    }

    #[tokio::test]
    async fn unreachable_database_error_names_connection_target() {
        let cfg = DbPoolConfig {
            acquire_timeout: Duration::from_millis(200),
            ..pool_config()
        };
        let url = "postgres://user:secret@127.0.0.1:1/predictiq";

        let err = connect_pg_pool(url, &cfg)
            .await
            .expect_err("connecting to a closed port must fail");

        assert!(err.contains("127.0.0.1:1"), "error was: {err}");
        assert!(!err.contains("secret"), "credentials leaked: {err}");
    }

    #[tokio::test]
    async fn acquisition_times_out_when_pool_is_exhausted() {
        let cfg = DbPoolConfig {
            min_connections: 0,
            max_connections: 1,
            acquire_timeout: Duration::from_millis(150),
            ..pool_config()
        };
        let pool = build_pg_pool_from_config("postgres://user:pw@127.0.0.1:1/predictiq", &cfg);

        // Hold the single connection slot so the next acquire must wait.
        let _held = pool
            .acquire()
            .await
            .expect("first acquire succeeds lazily");

        let started = std::time::Instant::now();
        let err = pool
            .acquire()
            .await
            .expect_err("second acquire must time out");
        let elapsed = started.elapsed();

        assert!(
            matches!(err, sqlx::Error::PoolTimedOut),
            "unexpected error: {err:?}"
        );
        assert!(
            elapsed >= Duration::from_millis(100),
            "returned too fast: {elapsed:?}"
        );
    }

    #[test]
    fn redacts_credentials_from_database_url() {
        assert_eq!(
            redact_database_url("postgres://user:secret@db.internal:5432/predictiq"),
            "postgres://db.internal:5432/predictiq"
        );
        assert_eq!(
            redact_database_url("postgres://db.internal:5432/predictiq"),
            "postgres://db.internal:5432/predictiq"
        );
    }
}
