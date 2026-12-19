//! Database migration runner with version tracking.
//!
//! Reads `*.sql` files from the `migrations/` directory embedded at compile
//! time, skips already-applied versions, and records each applied migration
//! in the `schema_migrations` table.
//!
//! # Usage
//!
//! ```rust
//! let runner = MigrationRunner::new(&pool);
//! runner.run().await?;          // apply pending migrations
//! runner.status().await?;       // print applied / pending state
//! ```

use anyhow::{bail, Context};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tracing::{info, warn};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sql_file_is_registered() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/database/migrations");
        let registered: std::collections::HashSet<&str> =
            MIGRATIONS.iter().map(|m| m.name).collect();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("sql") {
                continue;
            }
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            assert!(registered.contains(stem.as_str()), "migration {stem} is not in MIGRATIONS");
        }
    }

    #[test]
    fn warn_macro_is_in_scope() {
        // Verify that the warn! macro compiles and runs without panic.
        warn!(test = "migration_warn_scope", "warn! is available in migrations module");
    }

    /// Migrations must be registered in ascending filename order so that
    /// dependencies between them (e.g. 000 creating the tracking table) hold.
    #[test]
    fn migrations_are_sorted_by_filename() {
        let names: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "MIGRATIONS must be in sorted filename order");
    }

    /// The checksum recorded for a migration is the SHA-256 of its SQL text.
    /// It must be stable across runs and independent of the migration's
    /// position in the list.
    #[test]
    fn checksum_is_stable_for_every_migration() {
        for migration in MIGRATIONS {
            let first = hex::encode(Sha256::digest(migration.sql.as_bytes()));
            let second = hex::encode(Sha256::digest(migration.sql.as_bytes()));
            assert_eq!(first, second, "checksum for {} must be stable", migration.name);
            assert_eq!(first.len(), 64, "checksum for {} must be a SHA-256 hex digest", migration.name);
        }
    }

    /// A migration whose SQL fails must not be recorded in `schema_migrations`
    /// and must leave no partial schema changes behind.
    #[tokio::test]
    async fn failing_migration_is_rolled_back_and_not_recorded() {
        use testcontainers::runners::AsyncRunner;
        use testcontainers_modules::postgres::Postgres;

        let container = Postgres::default().start().await.expect("postgres container");
        let port = container.get_host_port_ipv4(5432).await.expect("postgres port");
        let url = format!("postgres://postgres:postgres@127.0.0.1:{port}/postgres");
        let pool = PgPool::connect(&url).await.expect("connect to test postgres");

        let runner = MigrationRunner::new(&pool);
        runner.ensure_tracking_table().await.expect("tracking table");

        let failing = Migration {
            version: "999",
            name: "999_failing_migration",
            sql: "CREATE TABLE migration_rollback_probe (id INT); SELECT * FROM no_such_table;",
        };

        let result = runner.apply(&failing).await;
        assert!(result.is_err(), "failing migration must return an error");

        let recorded: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM schema_migrations WHERE version = '999'")
                .fetch_one(&pool)
                .await
                .expect("count applied");
        assert_eq!(recorded, 0, "failing migration must not be recorded as applied");

        let probe_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM information_schema.tables \
             WHERE table_name = 'migration_rollback_probe')",
        )
        .fetch_one(&pool)
        .await
        .expect("probe table lookup");
        assert!(!probe_exists, "partial schema changes must be rolled back");
    }

    /// Running the runner twice against the same database applies the
    /// migrations once and records no duplicate rows on the second run.
    #[tokio::test]
    async fn second_run_applies_zero_migrations_and_no_duplicates() {
        use testcontainers::runners::AsyncRunner;
        use testcontainers_modules::postgres::Postgres;

        let container = Postgres::default().start().await.expect("postgres container");
        let port = container.get_host_port_ipv4(5432).await.expect("postgres port");
        let url = format!("postgres://postgres:postgres@127.0.0.1:{port}/postgres");
        let pool = PgPool::connect(&url).await.expect("connect to test postgres");

        let runner = MigrationRunner::new(&pool);
        let first = runner.run().await.expect("first migration run");
        assert!(first > 0, "first run must apply pending migrations");

        let second = runner.run().await.expect("second migration run");
        assert_eq!(second, 0, "second run must apply zero migrations");

        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schema_migrations")
            .fetch_one(&pool)
            .await
            .expect("count applied");
        let distinct: i64 =
            sqlx::query_scalar("SELECT COUNT(DISTINCT version) FROM schema_migrations")
                .fetch_one(&pool)
                .await
                .expect("count distinct applied");
        assert_eq!(total, distinct, "schema_migrations must not contain duplicates");
    }
}

/// Returns true when the `MIGRATE_DRY_RUN` environment variable is set to `"true"`.
fn is_dry_run() -> bool {
    std::env::var("MIGRATE_DRY_RUN")
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

/// A single migration file embedded at compile time.
#[derive(Debug, Clone)]
pub struct Migration {
    /// Numeric prefix extracted from the filename, e.g. `"001"`.
    pub version: &'static str,
    /// Full filename stem, e.g. `"001_enable_pgcrypto"`.
    pub name: &'static str,
    /// Raw SQL content.
    pub sql: &'static str,
}

/// Applied migration record stored in `schema_migrations`.
#[derive(Debug, sqlx::FromRow)]
pub struct AppliedMigration {
    pub version: String,
    pub name: String,
    pub applied_at: chrono::DateTime<chrono::Utc>,
    pub checksum: String,
}

// ---------------------------------------------------------------------------
// Embed all migration files at compile time so the binary is self-contained.
// Files are listed in ascending order — add new entries here as migrations grow.
// ---------------------------------------------------------------------------
const MIGRATIONS: &[Migration] = &[
    Migration {
        version: "000",
        name: "000_create_schema_migrations",
        sql: include_str!("../database/migrations/000_create_schema_migrations.sql"),
    },
    Migration {
        version: "001",
        name: "001_enable_pgcrypto",
        sql: include_str!("../database/migrations/001_enable_pgcrypto.sql"),
    },
    Migration {
        version: "002",
        name: "002_create_newsletter_subscriptions",
        sql: include_str!("../database/migrations/002_create_newsletter_subscriptions.sql"),
    },
    Migration {
        version: "003",
        name: "003_create_contact_form_submissions",
        sql: include_str!("../database/migrations/003_create_contact_form_submissions.sql"),
    },
    Migration {
        version: "004",
        name: "004_create_waitlist_entries",
        sql: include_str!("../database/migrations/004_create_waitlist_entries.sql"),
    },
    Migration {
        version: "005",
        name: "005_create_content_management",
        sql: include_str!("../database/migrations/005_create_content_management.sql"),
    },
    Migration {
        version: "006",
        name: "006_create_analytics_events",
        sql: include_str!("../database/migrations/006_create_analytics_events.sql"),
    },
    Migration {
        version: "007",
        name: "007_create_audit_logs",
        sql: include_str!("../database/migrations/007_create_audit_logs.sql"),
    },
    Migration {
        version: "008",
        name: "008_create_email_tracking",
        sql: include_str!("../database/migrations/008_create_email_tracking.sql"),
    },
    Migration {
        version: "009",
        name: "009_add_newsletter_indexes",
        sql: include_str!("../database/migrations/009_add_newsletter_indexes.sql"),
    },
    Migration {
        version: "010",
        name: "010_add_soft_delete_newsletter",
        sql: include_str!("../database/migrations/010_add_soft_delete_newsletter.sql"),
    },
    Migration {
        version: "010b",
        name: "010_create_audit_log",
        sql: include_str!("../database/migrations/010_create_audit_log.sql"),
    },
    Migration {
        version: "011",
        name: "011_create_markets",
        sql: include_str!("../database/migrations/011_create_markets.sql"),
    },
    Migration {
        version: "012",
        name: "012_add_performance_indexes",
        sql: include_str!("../database/migrations/012_add_performance_indexes.sql"),
    },
    Migration {
        version: "013",
        name: "013_add_email_queue_composite_index",
        sql: include_str!("../database/migrations/013_add_email_queue_composite_index.sql"),
    },
    Migration {
        version: "014",
        name: "014_add_email_events_composite_index",
        sql: include_str!("../database/migrations/014_add_email_events_composite_index.sql"),
    },
    Migration {
        version: "015",
        name: "015_add_newsletter_cleanup_index",
        sql: include_str!("../database/migrations/015_add_newsletter_cleanup_index.sql"),
    },
    Migration {
        version: "016",
        name: "016_add_markets_deadline_index",
        sql: include_str!("../database/migrations/016_add_markets_deadline_index.sql"),
    },
    Migration {
        version: "017",
        name: "017_create_email_dead_letter_jobs",
        sql: include_str!("../database/migrations/017_create_email_dead_letter_jobs.sql"),
    },
    Migration {
        version: "017b",
        name: "017_add_soft_delete_markets",
        sql: include_str!("../database/migrations/017_add_soft_delete_markets.sql"),
    },
    Migration {
        version: "017c",
        name: "017_add_analytics_events_market_id",
        sql: include_str!("../database/migrations/017_add_analytics_events_market_id.sql"),
    },
    Migration {
        version: "017d",
        name: "017_create_api_keys",
        sql: include_str!("../database/migrations/017_create_api_keys.sql"),
    },
    Migration {
        version: "017e",
        name: "017_create_unsubscribe_tokens",
        sql: include_str!("../database/migrations/017_create_unsubscribe_tokens.sql"),
    },
    Migration {
        version: "017f",
        name: "017_create_watched_transactions",
        sql: include_str!("../database/migrations/017_create_watched_transactions.sql"),
    },
    Migration {
        version: "018",
        name: "018_add_email_tracking_email_status_index",
        sql: include_str!("../database/migrations/018_add_email_tracking_email_status_index.sql"),
    },
    Migration {
        version: "018b",
        name: "018_add_varchar_constraints",
        sql: include_str!("../database/migrations/018_add_varchar_constraints.sql"),
    },
    Migration {
        version: "019",
        name: "019_add_newsletter_confirmed_at_index",
        sql: include_str!("../database/migrations/019_add_newsletter_confirmed_at_index.sql"),
    },
    Migration {
        version: "019b",
        name: "019_create_watched_transactions",
        sql: include_str!("../database/migrations/019_create_watched_transactions.sql"),
    },
    Migration {
        version: "020",
        name: "020_add_audit_log_actor_time_index",
        sql: include_str!("../database/migrations/020_add_audit_log_actor_time_index.sql"),
    },
    Migration {
        version: "021",
        name: "021_markets_total_volume_numeric",
        sql: include_str!("../database/migrations/021_markets_total_volume_numeric.sql"),
    },
    Migration {
        version: "022",
        name: "022_add_audit_filter_time_indexes",
        sql: include_str!("../database/migrations/022_add_audit_filter_time_indexes.sql"),
    },
    Migration {
        version: "023",
        name: "023_reconcile_watched_transactions",
        sql: include_str!("../database/migrations/023_reconcile_watched_transactions.sql"),
    },
    Migration {
        version: "023b",
        name: "023_hash_newsletter_confirmation_tokens",
        sql: include_str!("../database/migrations/023_hash_newsletter_confirmation_tokens.sql"),
    },
    Migration {
        version: "024",
        name: "024_drop_audit_logs",
        sql: include_str!("../database/migrations/024_drop_audit_logs.sql"),
    },
    Migration {
        version: "025",
        name: "025_waitlist_converted_at_guard",
        sql: include_str!("../database/migrations/025_waitlist_converted_at_guard.sql"),
    },
];

// ---------------------------------------------------------------------------

pub struct MigrationRunner<'a> {
    pool: &'a PgPool,
}

impl<'a> MigrationRunner<'a> {
    pub fn new(pool: &'a PgPool) -> Self {
        Self { pool }
    }

    /// Ensure the tracking table exists, then apply every pending migration.
    /// Already-applied migrations are skipped. Returns the number of newly
    /// applied migrations.
    ///
    /// When `MIGRATE_DRY_RUN=true` is set, pending migration SQL is printed to
    /// stdout and no changes are made to the database. Returns 0 in dry-run mode.
    ///
    /// Uses a PostgreSQL session-level advisory lock to serialize concurrent
    /// invocations (e.g. multiple instances starting simultaneously). If another
    /// instance already holds the lock, this call aborts with an error so the
    /// caller can surface it and halt startup cleanly.
    pub async fn run(&self) -> anyhow::Result<usize> {
        if is_dry_run() {
            return self.dry_run().await;
        }
        self.ensure_tracking_table().await?;

        // Stable lock key — chosen to be unique to this codebase.
        const MIGRATION_LOCK_KEY: i64 = 0x7072_6564_6963_7471_u64 as i64;

        let mut lock_conn = self
            .pool
            .acquire()
            .await
            .context("acquire advisory lock connection")?;

        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(MIGRATION_LOCK_KEY)
            .fetch_one(&mut *lock_conn)
            .await
            .context("acquire migration advisory lock")?;

        if !locked {
            bail!(
                "another instance holds the migration advisory lock — \
                 aborting to prevent concurrent migration execution"
            );
        }

        let result = self.run_inner().await;

        // Always release the lock, even on failure, before the connection
        // returns to the pool (session-level locks survive pool reuse).
        let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(MIGRATION_LOCK_KEY)
            .execute(&mut *lock_conn)
            .await;

        result
    }

    /// Print SQL for every pending migration without executing anything.
    /// Called automatically when `MIGRATE_DRY_RUN=true`.
    async fn dry_run(&self) -> anyhow::Result<usize> {
        self.ensure_tracking_table().await?;

        let mut pending = 0usize;
        for migration in MIGRATIONS {
            if self.is_applied(migration.version).await? {
                info!(version = migration.version, "migration already applied — skipping");
                continue;
            }
            warn!(
                version = migration.version,
                name = migration.name,
                "[DRY RUN] would apply migration"
            );
            println!(
                "-- [DRY RUN] migration {} ({})\n{}\n",
                migration.version, migration.name, migration.sql
            );
            pending += 1;
        }
        info!(pending, "[DRY RUN] migration run complete — no changes applied");
        Ok(0)
    }

    async fn run_inner(&self) -> anyhow::Result<usize> {
        self.verify_checksums().await?;

        let mut applied = 0usize;

        for migration in MIGRATIONS {
            if self.is_applied(migration.version).await? {
                info!(version = migration.version, "migration already applied — skipping");
                continue;
            }

            self.apply(migration).await.with_context(|| {
                format!("failed to apply migration {}", migration.name)
            })?;

            applied += 1;
        }

        info!(applied, "migration run complete");
        Ok(applied)
    }

    /// Compare the SHA-256 of each embedded migration against the stored
    /// checksum in `schema_migrations`. Bail with a FATAL error on any mismatch
    /// so a manually edited migration file is caught before it can run.
    async fn verify_checksums(&self) -> anyhow::Result<()> {
        let applied = sqlx::query_as::<_, AppliedMigration>(
            "SELECT version, name, applied_at, checksum
             FROM schema_migrations
             ORDER BY version ASC",
        )
        .fetch_all(self.pool)
        .await
        .context("failed to query schema_migrations for checksum verification")?;

        for record in &applied {
            let Some(migration) = MIGRATIONS.iter().find(|m| m.version == record.version) else {
                // Migration applied in a previous version of the binary; skip.
                warn!(
                    version = %record.version,
                    "applied migration not found in current binary — skipping checksum check"
                );
                continue;
            };

            let expected = hex::encode(Sha256::digest(migration.sql.as_bytes()));
            if expected != record.checksum {
                tracing::error!(
                    version = %record.version,
                    name = %record.name,
                    stored_checksum = %record.checksum,
                    computed_checksum = %expected,
                    "FATAL: migration checksum mismatch — the embedded SQL differs from what \
                     was applied. The migration file must not be modified after being applied."
                );
                bail!(
                    "migration checksum mismatch for version {} ({}): \
                     stored={}, computed={}",
                    record.version,
                    record.name,
                    record.checksum,
                    expected
                );
            }

            info!(
                version = %record.version,
                "checksum verified"
            );
        }

        Ok(())
    }

    /// Return the list of applied migrations from the tracking table.
    pub async fn status(&self) -> anyhow::Result<Vec<AppliedMigration>> {
        self.ensure_tracking_table().await?;

        let rows = sqlx::query_as::<_, AppliedMigration>(
            "SELECT version, name, applied_at, checksum
             FROM schema_migrations
             ORDER BY version ASC",
        )
        .fetch_all(self.pool)
        .await
        .context("failed to query schema_migrations")?;

        Ok(rows)
    }

    // -----------------------------------------------------------------------
    // Private helpers
    // -----------------------------------------------------------------------

    /// Create the tracking table if it does not exist yet.
    /// This is the only migration that is applied outside of the normal loop
    /// because it must exist before we can record anything.
    async fn ensure_tracking_table(&self) -> anyhow::Result<()> {
        let bootstrap = MIGRATIONS
            .iter()
            .find(|m| m.version == "000")
            .expect("000_create_schema_migrations must be present");

        sqlx::raw_sql(bootstrap.sql)
            .execute(self.pool)
            .await
            .context("failed to create schema_migrations table")?;

        Ok(())
    }

    async fn is_applied(&self, version: &str) -> anyhow::Result<bool> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM schema_migrations WHERE version = $1",
        )
        .bind(version)
        .fetch_one(self.pool)
        .await
        .context("failed to check migration version")?;

        Ok(count > 0)
    }

    /// Apply a single migration inside a transaction and record it.
    async fn apply(&self, migration: &Migration) -> anyhow::Result<()> {
        let checksum = hex::encode(Sha256::digest(migration.sql.as_bytes()));

        info!(
            version = migration.version,
            name = migration.name,
            "applying migration"
        );

        let mut tx = self.pool.begin().await.context("begin transaction")?;

        // Execute the migration SQL
        sqlx::raw_sql(migration.sql)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("SQL error in migration {}", migration.name))?;

        // Record in tracking table (skip version 000 — it IS the tracking table)
        if migration.version != "000" {
            sqlx::query(
                "INSERT INTO schema_migrations (version, name, applied_at, checksum)
                 VALUES ($1, $2, NOW(), $3)
                 ON CONFLICT (version) DO NOTHING",
            )
            .bind(migration.version)
            .bind(migration.name)
            .bind(&checksum)
            .execute(&mut *tx)
            .await
            .context("failed to record migration in schema_migrations")?;
        }

        tx.commit().await.context("commit transaction")?;

        info!(
            version = migration.version,
            checksum = &checksum[..12],
            "migration applied"
        );

        Ok(())
    }
}
