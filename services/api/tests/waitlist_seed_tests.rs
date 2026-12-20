//! Tests for the waitlist seed data.
//!
//! These tests load `services/api/database/seeds/02_waitlist_entries.sql`
//! into an isolated test schema and assert that:
//!
//! - `converted_at` is `NULL` or later than `joined_at` for every row.
//! - Every row with `status = 'converted'` carries a non-`NULL` `converted_at`.
//! - The seed is idempotent: running it twice with `ON CONFLICT DO NOTHING`
//!   leaves the row count unchanged.

use std::path::PathBuf;

use sqlx::{postgres::PgPoolOptions, PgPool, Row};

/// Resolve the path to the waitlist seed file relative to this crate's manifest.
fn seed_file_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("database")
        .join("seeds")
        .join("02_waitlist_entries.sql")
}

/// Resolve the path to the minimal waitlist schema used by the isolated test.
fn schema_file_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("sql")
        .join("waitlist_schema.sql")
}

/// Connect to the test database using the same environment variable convention
/// as the other API integration tests.
async fn test_pool() -> PgPool {
    let database_url = std::env::var("TEST_DATABASE_URL")
        .expect("TEST_DATABASE_URL must be set to run the waitlist seed tests");

    PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .expect("failed to connect to the test database")
}

/// Drop and recreate an isolated schema so seed data never leaks between tests.
async fn create_isolated_schema(pool: &PgPool, schema: &str) {
    sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
        .execute(pool)
        .await
        .expect("failed to drop isolated schema");
    sqlx::query(&format!("CREATE SCHEMA {schema}"))
        .execute(pool)
        .await
        .expect("failed to create isolated schema");
}

/// Apply the waitlist schema and seed inside a named schema.
async fn load_schema_and_seed(pool: &PgPool, schema: &str) {
    let schema_sql =
        std::fs::read_to_string(schema_file_path()).expect("failed to read waitlist schema file");
    let seed_sql =
        std::fs::read_to_string(seed_file_path()).expect("failed to read waitlist seed file");

    let mut tx = pool.begin().await.expect("failed to begin transaction");
    sqlx::query(&format!("SET LOCAL search_path TO {schema}"))
        .execute(&mut *tx)
        .await
        .expect("failed to set search_path");

    sqlx::raw_sql(&schema_sql)
        .execute(&mut *tx)
        .await
        .expect("failed to apply waitlist schema");

    sqlx::raw_sql(&seed_sql)
        .execute(&mut *tx)
        .await
        .expect("failed to apply waitlist seed data");

    tx.commit().await.expect("failed to commit schema and seed");
}

/// Assert the core timestamp invariants for every seeded row.
///
/// - `converted_at` is `NULL` or >= `joined_at`.
/// - Rows with `status = 'converted'` have a non-`NULL` `converted_at`.
#[tokio::test]
async fn waitlist_seed_converted_at_is_null_or_after_joined_at() {
    let pool = test_pool().await;
    let schema = "waitlist_seed_test_timestamps";

    create_isolated_schema(&pool, schema).await;
    load_schema_and_seed(&pool, schema).await;

    let rows = sqlx::query(&format!(
        "SELECT email, status, joined_at, converted_at \
         FROM {schema}.waitlist_entries"
    ))
    .fetch_all(&pool)
    .await
    .expect("failed to query seeded waitlist entries");

    assert!(
        !rows.is_empty(),
        "expected the seed file to insert at least one waitlist entry"
    );

    let mut saw_converted = false;

    for row in &rows {
        let email: String = row.get("email");
        let status: String = row.get("status");
        let joined_at: chrono::DateTime<chrono::Utc> = row.get("joined_at");
        let converted_at: Option<chrono::DateTime<chrono::Utc>> = row.get("converted_at");

        // Invariant 1: converted_at is NULL or >= joined_at.
        if let Some(converted_at) = converted_at {
            assert!(
                converted_at >= joined_at,
                "seed row {email} has converted_at ({converted_at}) before joined_at ({joined_at})"
            );
        }

        // Invariant 2: converted rows must carry a non-NULL converted_at.
        if status == "converted" {
            assert!(
                converted_at.is_some(),
                "seed row {email} has status 'converted' but converted_at is NULL"
            );
            saw_converted = true;
        }
    }

    assert!(
        saw_converted,
        "expected the seed file to include at least one 'converted' row"
    );

    // Clean up.
    sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
        .execute(&pool)
        .await
        .expect("failed to drop isolated schema");
}

/// Assert that the seed is idempotent: applying it a second time must not
/// increase the row count (the `ON CONFLICT (email) DO NOTHING` clause).
#[tokio::test]
async fn waitlist_seed_is_idempotent() {
    let pool = test_pool().await;
    let schema = "waitlist_seed_test_idempotent";

    create_isolated_schema(&pool, schema).await;
    load_schema_and_seed(&pool, schema).await;

    let seed_sql =
        std::fs::read_to_string(seed_file_path()).expect("failed to read waitlist seed file");

    // Count rows after first application.
    let (count_after_first,): (i64,) = sqlx::query_as(&format!(
        "SELECT COUNT(*) FROM {schema}.waitlist_entries"
    ))
    .fetch_one(&pool)
    .await
    .expect("failed to count rows after first seed run");

    // Apply seed a second time inside its own transaction.
    let mut tx = pool.begin().await.expect("failed to begin transaction");
    sqlx::query(&format!("SET LOCAL search_path TO {schema}"))
        .execute(&mut *tx)
        .await
        .expect("failed to set search_path");
    sqlx::raw_sql(&seed_sql)
        .execute(&mut *tx)
        .await
        .expect("failed to apply waitlist seed data a second time");
    tx.commit().await.expect("failed to commit second seed run");

    // Count rows after second application.
    let (count_after_second,): (i64,) = sqlx::query_as(&format!(
        "SELECT COUNT(*) FROM {schema}.waitlist_entries"
    ))
    .fetch_one(&pool)
    .await
    .expect("failed to count rows after second seed run");

    assert_eq!(
        count_after_first, count_after_second,
        "seed is not idempotent: row count changed from {count_after_first} \
         to {count_after_second} on second application"
    );

    assert!(
        count_after_first > 0,
        "expected at least one row to be inserted by the seed"
    );

    // Clean up.
    sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
        .execute(&pool)
        .await
        .expect("failed to drop isolated schema");
}
