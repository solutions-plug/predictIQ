//! Tests for the newsletter seed data.
//!
//! These tests load `services/api/database/seeds/01_newsletter_subscriptions.sql`
//! into the test database and assert that the seeded rows satisfy the timestamp
//! invariants defined by `services/api/sql/newsletter_schema.sql`.

use std::path::PathBuf;

use sqlx::{postgres::PgPoolOptions, PgPool, Row};

/// Resolve the path to the newsletter seed file relative to this crate's manifest.
fn seed_file_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("database")
        .join("seeds")
        .join("01_newsletter_subscriptions.sql")
}

/// Resolve the path to the newsletter schema file relative to this crate's manifest.
fn schema_file_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("sql")
        .join("newsletter_schema.sql")
}

/// Connect to the test database using the same environment variable convention
/// as the API integration tests.
async fn test_pool() -> PgPool {
    let database_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set to run the newsletter seed tests");

    PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await
        .expect("failed to connect to the test database")
}

/// Create an isolated schema for the test so that the seed data does not
/// interfere with other tests running against the same database.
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

/// Load the newsletter schema and seed file into the given schema.
async fn load_schema_and_seed(pool: &PgPool, schema: &str) {
    let schema_sql = std::fs::read_to_string(schema_file_path())
        .expect("failed to read newsletter schema file");
    let seed_sql = std::fs::read_to_string(seed_file_path())
        .expect("failed to read newsletter seed file");

    // Run the schema and seed statements with the search_path pointed at the
    // isolated schema so that unqualified table names resolve correctly.
    let mut tx = pool.begin().await.expect("failed to begin transaction");
    sqlx::query(&format!("SET LOCAL search_path TO {schema}"))
        .execute(&mut *tx)
        .await
        .expect("failed to set search_path");

    sqlx::raw_sql(&schema_sql)
        .execute(&mut *tx)
        .await
        .expect("failed to apply newsletter schema");

    sqlx::raw_sql(&seed_sql)
        .execute(&mut *tx)
        .await
        .expect("failed to apply newsletter seed data");

    tx.commit().await.expect("failed to commit schema and seed");
}

#[tokio::test]
async fn newsletter_seed_data_respects_timestamp_invariants() {
    let pool = test_pool().await;
    let schema = "newsletter_seed_test";

    create_isolated_schema(&pool, schema).await;
    load_schema_and_seed(&pool, schema).await;

    let rows = sqlx::query(&format!(
        "SELECT email, confirmed_at, unsubscribed_at, confirmation_token \
         FROM {schema}.newsletter_subscriptions"
    ))
    .fetch_all(&pool)
    .await
    .expect("failed to query seeded newsletter subscriptions");

    assert!(
        !rows.is_empty(),
        "expected the seed file to insert at least one newsletter subscription"
    );

    let mut saw_confirmed = false;
    let mut saw_pending = false;
    let mut saw_unsubscribed = false;

    for row in &rows {
        let email: String = row.get("email");
        let confirmed_at: Option<chrono::DateTime<chrono::Utc>> = row.get("confirmed_at");
        let unsubscribed_at: Option<chrono::DateTime<chrono::Utc>> = row.get("unsubscribed_at");
        let confirmation_token: Option<String> = row.get("confirmation_token");

        // confirmed_at must never precede created_at.
        let created_at: chrono::DateTime<chrono::Utc> = row.get("created_at");
        if let Some(confirmed_at) = confirmed_at {
            assert!(
                confirmed_at >= created_at,
                "seed row {email} has confirmed_at ({confirmed_at}) before created_at ({created_at})"
            );
        }

        // unsubscribed_at must be strictly after confirmed_at when both are set.
        if let Some(unsubscribed_at) = unsubscribed_at {
            let confirmed_at = confirmed_at.unwrap_or_else(|| {
                panic!("seed row {email} has unsubscribed_at but no confirmed_at")
            });
            assert!(
                unsubscribed_at > confirmed_at,
                "seed row {email} has unsubscribed_at ({unsubscribed_at}) not after confirmed_at ({confirmed_at})"
            );
        }

        // Classify the row to verify the expected seed scenarios are present.
        match (confirmed_at, unsubscribed_at) {
            (Some(_), Some(_)) => saw_unsubscribed = true,
            (Some(_), None) => saw_confirmed = true,
            (None, None) => {
                saw_pending = true;
                assert!(
                    confirmation_token
                        .as_deref()
                        .map(|t| !t.is_empty())
                        .unwrap_or(false),
                    "pending seed row {email} must have a non-empty confirmation token"
                );
            }
            (None, Some(_)) => {
                panic!("seed row {email} has unsubscribed_at without confirmed_at")
            }
        }
    }

    assert!(
        saw_confirmed,
        "expected the seed file to include a confirmed subscriber"
    );
    assert!(
        saw_pending,
        "expected the seed file to include a pending subscriber"
    );
    assert!(
        saw_unsubscribed,
        "expected the seed file to include an unsubscribed subscriber"
    );

    // Clean up the isolated schema.
    sqlx::query(&format!("DROP SCHEMA IF EXISTS {schema} CASCADE"))
        .execute(&pool)
        .await
        .expect("failed to drop isolated schema");
}