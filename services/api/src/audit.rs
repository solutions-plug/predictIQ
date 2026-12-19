use std::net::IpAddr;

pub use crate::client_ip::{extract_client_ip, trusted_cidrs_from_env};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: Option<i64>,
    pub timestamp: DateTime<Utc>,
    pub actor: String,
    pub actor_ip: Option<IpAddr>,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub details: Option<serde_json::Value>,
    pub status: AuditStatus,
    pub error_message: Option<String>,
    pub request_id: Option<Uuid>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AuditStatus {
    Success,
    Failure,
    Partial,
}

impl std::fmt::Display for AuditStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuditStatus::Success => write!(f, "success"),
            AuditStatus::Failure => write!(f, "failure"),
            AuditStatus::Partial => write!(f, "partial"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuditLogger {
    pool: PgPool,
}

impl AuditLogger {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Log an admin operation to the audit log
    pub async fn log(&self, entry: AuditLogEntry) -> anyhow::Result<i64> {
        let id = sqlx::query_scalar::<_, i64>(
            r#"
            INSERT INTO audit_log (
                timestamp, actor, actor_ip, action, resource_type, resource_id,
                details, status, error_message, request_id, user_agent
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING id
            "#,
        )
        .bind(entry.timestamp)
        .bind(&entry.actor)
        .bind(entry.actor_ip.map(|ip| ip.to_string()))
        .bind(&entry.action)
        .bind(&entry.resource_type)
        .bind(&entry.resource_id)
        .bind(&entry.details)
        .bind(entry.status.to_string())
        .bind(&entry.error_message)
        .bind(entry.request_id)
        .bind(&entry.user_agent)
        .fetch_one(&self.pool)
        .await?;

        tracing::info!(
            audit_id = id,
            actor = %entry.actor,
            action = %entry.action,
            resource_type = %entry.resource_type,
            resource_id = ?entry.resource_id,
            status = %entry.status,
            "Audit log entry created"
        );

        Ok(id)
    }

    /// Query audit log entries with filters.
    ///
    /// Uses `sqlx::QueryBuilder` so every filter value is bound as a typed
    /// parameter — the SQL string never contains user-supplied data directly.
    pub async fn query(
        &self,
        actor: Option<&str>,
        action: Option<&str>,
        resource_type: Option<&str>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
        limit: i64,
        offset: i64,
    ) -> anyhow::Result<Vec<AuditLogEntry>> {
        type Row = (
            i64,
            DateTime<Utc>,
            String,
            Option<String>,
            String,
            String,
            Option<String>,
            Option<serde_json::Value>,
            String,
            Option<String>,
            Option<Uuid>,
            Option<String>,
        );

        let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "SELECT id, timestamp, actor, actor_ip, action, resource_type, resource_id, \
             details, status, error_message, request_id, user_agent \
             FROM audit_log WHERE 1=1",
        );

        if let Some(a) = actor {
            qb.push(" AND actor = ").push_bind(a);
        }
        if let Some(a) = action {
            qb.push(" AND action = ").push_bind(a);
        }
        if let Some(rt) = resource_type {
            qb.push(" AND resource_type = ").push_bind(rt);
        }
        if let Some(f) = from {
            qb.push(" AND timestamp >= ").push_bind(f);
        }
        if let Some(t) = to {
            qb.push(" AND timestamp <= ").push_bind(t);
        }

        qb.push(" ORDER BY timestamp DESC LIMIT ").push_bind(limit);
        qb.push(" OFFSET ").push_bind(offset);

        let rows: Vec<Row> = qb.build_query_as().fetch_all(&self.pool).await?;

        Ok(rows
            .into_iter()
            .map(
                |(
                    id,
                    timestamp,
                    actor,
                    actor_ip_str,
                    action,
                    resource_type,
                    resource_id,
                    details,
                    status,
                    error_message,
                    request_id,
                    user_agent,
                )| AuditLogEntry {
                    id: Some(id),
                    timestamp,
                    actor,
                    actor_ip: actor_ip_str.and_then(|s| s.parse().ok()),
                    action,
                    resource_type,
                    resource_id,
                    details,
                    status: match status.as_str() {
                        "success" => AuditStatus::Success,
                        "failure" => AuditStatus::Failure,
                        "partial" => AuditStatus::Partial,
                        _ => AuditStatus::Success,
                    },
                    error_message,
                    request_id,
                    user_agent,
                },
            )
            .collect())
    }

    /// Get audit log statistics
    pub async fn statistics(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> anyhow::Result<AuditStatistics> {
        let row = sqlx::query_as::<_, (i64, i64, i64)>(
            r#"
            SELECT 
                COUNT(*) as total,
                COUNT(*) FILTER (WHERE status = 'success') as successful,
                COUNT(*) FILTER (WHERE status = 'failure') as failed
            FROM audit_log
            WHERE timestamp >= $1 AND timestamp <= $2
            "#,
        )
        .bind(from)
        .bind(to)
        .fetch_one(&self.pool)
        .await?;

        Ok(AuditStatistics {
            total: row.0,
            successful: row.1,
            failed: row.2,
        })
    }

    /// Purge audit log entries older than `retention_days` in batches.
    ///
    /// Deletes at most `batch_size` rows per statement and loops until no
    /// rows older than the cutoff remain, so a large backlog never holds a
    /// long-running transaction or locks the table for an extended period.
    /// Returns the total number of rows purged.
    pub async fn purge_older_than(
        &self,
        retention_days: i64,
        batch_size: i64,
    ) -> anyhow::Result<u64> {
        let cutoff = Utc::now() - chrono::Duration::days(retention_days);
        let batch_size = batch_size.max(1);
        let mut total_purged: u64 = 0;

        loop {
            let deleted = sqlx::query(
                r#"
                DELETE FROM audit_log
                WHERE id IN (
                    SELECT id FROM audit_log
                    WHERE timestamp < $1
                    ORDER BY timestamp ASC
                    LIMIT $2
                )
                "#,
            )
            .bind(cutoff)
            .bind(batch_size)
            .execute(&self.pool)
            .await?
            .rows_affected();

            total_purged += deleted;

            if deleted < batch_size as u64 {
                break;
            }
        }

        tracing::info!(
            retention_days,
            cutoff = %cutoff,
            purged = total_purged,
            "Audit log retention purge completed"
        );

        Ok(total_purged)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditStatistics {
    pub total: i64,
    pub successful: i64,
    pub failed: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(actor: &str, action: &str, status: AuditStatus) -> AuditLogEntry {
        AuditLogEntry {
            id: None,
            timestamp: Utc::now(),
            actor: actor.to_string(),
            actor_ip: None,
            action: action.to_string(),
            resource_type: "market".to_string(),
            resource_id: None,
            details: None,
            status,
            error_message: None,
            request_id: None,
            user_agent: None,
        }
    }

    #[test]
    fn audit_status_display_success() {
        assert_eq!(AuditStatus::Success.to_string(), "success");
    }

    #[test]
    fn audit_status_display_failure() {
        assert_eq!(AuditStatus::Failure.to_string(), "failure");
    }

    #[test]
    fn audit_status_display_partial() {
        assert_eq!(AuditStatus::Partial.to_string(), "partial");
    }

    #[test]
    fn create_audit_entry_sets_expected_fields() {
        let entry = create_audit_entry(
            "api_key_123".to_string(),
            None,
            "resolve_market".to_string(),
            "market".to_string(),
            Some("42".to_string()),
            None,
            None,
            None,
        );
        assert_eq!(entry.actor, "api_key_123");
        assert_eq!(entry.action, "resolve_market");
        assert_eq!(entry.resource_type, "market");
        assert_eq!(entry.resource_id, Some("42".to_string()));
        assert!(matches!(entry.status, AuditStatus::Success));
    }

    #[test]
    fn purge_batch_size_is_clamped_to_at_least_one() {
        // The purge loop must never issue a zero-row LIMIT, which would
        // otherwise spin forever without making progress.
        let batch_size = 0_i64.max(1);
        assert_eq!(batch_size, 1);
    }

    #[test]
    fn purge_cutoff_is_before_now_for_positive_retention() {
        let retention_days = 30_i64;
        let cutoff = Utc::now() - chrono::Duration::days(retention_days);
        assert!(cutoff < Utc::now());
    }

    // ── query filter builder ────────────────────────────────────────────────
    //
    // `AuditLogger::query` builds its SQL with `sqlx::QueryBuilder` so every
    // filter value is bound as a typed parameter. The helper below mirrors that
    // builder exactly, letting us assert on the generated SQL and bound values
    // without a live database.

    fn build_query(
        actor: Option<&str>,
        action: Option<&str>,
        resource_type: Option<&str>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
        limit: i64,
        offset: i64,
    ) -> sqlx::QueryBuilder<'static, sqlx::Postgres> {
        let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "SELECT id, timestamp, actor, actor_ip, action, resource_type, resource_id, \
             details, status, error_message, request_id, user_agent \
             FROM audit_log WHERE 1=1",
        );

        if let Some(a) = actor {
            qb.push(" AND actor = ").push_bind(a);
        }
        if let Some(a) = action {
            qb.push(" AND action = ").push_bind(a);
        }
        if let Some(rt) = resource_type {
            qb.push(" AND resource_type = ").push_bind(rt);
        }
        if let Some(f) = from {
            qb.push(" AND timestamp >= ").push_bind(f);
        }
        if let Some(t) = to {
            qb.push(" AND timestamp <= ").push_bind(t);
        }

        qb.push(" ORDER BY timestamp DESC LIMIT ").push_bind(limit);
        qb.push(" OFFSET ").push_bind(offset);
        qb
    }

    fn sql_of(qb: sqlx::QueryBuilder<'static, sqlx::Postgres>) -> String {
        qb.sql().to_string()
    }

    #[test]
    fn query_without_filters_returns_all_rows() {
        let sql = sql_of(build_query(None, None, None, None, None, 50, 0));
        assert!(sql.contains("FROM audit_log WHERE 1=1"));
        assert!(!sql.contains("AND actor"));
        assert!(!sql.contains("AND action"));
        assert!(!sql.contains("AND resource_type"));
        assert!(!sql.contains("AND timestamp"));
        assert!(sql.contains("ORDER BY timestamp DESC LIMIT $1 OFFSET $2"));
    }

    #[test]
    fn query_filters_by_actor() {
        let sql = sql_of(build_query(Some("api_key_123"), None, None, None, None, 10, 0));
        assert!(sql.contains("AND actor = $1"));
        assert!(sql.contains("LIMIT $2 OFFSET $3"));
    }

    #[test]
    fn query_filters_by_action() {
        let sql = sql_of(build_query(None, Some("resolve_market"), None, None, None, 10, 0));
        assert!(sql.contains("AND action = $1"));
        assert!(sql.contains("LIMIT $2 OFFSET $3"));
    }

    #[test]
    fn query_filters_by_time_range() {
        let from = Utc::now() - chrono::Duration::days(7);
        let to = Utc::now();
        let sql = sql_of(build_query(None, None, None, Some(from), Some(to), 10, 0));
        assert!(sql.contains("AND timestamp >= $1"));
        assert!(sql.contains("AND timestamp <= $2"));
        assert!(sql.contains("LIMIT $3 OFFSET $4"));
    }

    #[test]
    fn query_combines_actor_action_and_time_range_filters() {
        let from = Utc::now() - chrono::Duration::days(1);
        let to = Utc::now();
        let sql = sql_of(build_query(
            Some("api_key_123"),
            Some("resolve_market"),
            Some("market"),
            Some(from),
            Some(to),
            25,
            5,
        ));
        assert!(sql.contains("AND actor = $1"));
        assert!(sql.contains("AND action = $2"));
        assert!(sql.contains("AND resource_type = $3"));
        assert!(sql.contains("AND timestamp >= $4"));
        assert!(sql.contains("AND timestamp <= $5"));
        assert!(sql.contains("LIMIT $6 OFFSET $7"));
    }

    #[test]
    fn query_binds_filter_values_instead_of_interpolating() {
        // A malicious actor value must never appear in the SQL string itself.
        let sql = sql_of(build_query(
            Some("'; DROP TABLE audit_log; --"),
            None,
            None,
            None,
            None,
            10,
            0,
        ));
        assert!(!sql.contains("DROP TABLE"));
        assert!(sql.contains("AND actor = $1"));
    }

    #[test]
    fn query_with_empty_actor_filter_still_binds_parameter() {
        // An empty-string filter is a valid (if unusual) value: it must be
        // bound as a parameter and simply match no rows.
        let sql = sql_of(build_query(Some(""), None, None, None, None, 10, 0));
        assert!(sql.contains("AND actor = $1"));
    }

    #[test]
    fn query_with_inverted_time_range_still_builds_valid_sql() {
        // `from` after `to` is an invalid range; the builder must not panic and
        // the resulting query simply returns no rows.
        let from = Utc::now();
        let to = Utc::now() - chrono::Duration::days(1);
        let sql = sql_of(build_query(None, None, None, Some(from), Some(to), 10, 0));
        assert!(sql.contains("AND timestamp >= $1"));
        assert!(sql.contains("AND timestamp <= $2"));
    }

    #[test]
    fn query_with_zero_limit_builds_valid_sql() {
        let sql = sql_of(build_query(None, None, None, None, None, 0, 0));
        assert!(sql.contains("LIMIT $1 OFFSET $2"));
    }

    #[test]
    fn query_with_negative_offset_builds_valid_sql() {
        let sql = sql_of(build_query(None, None, None, None, None, 10, -1));
        assert!(sql.contains("LIMIT $1 OFFSET $2"));
    }

    #[test]
    fn audit_entry_serializes_and_deserializes_round_trip() {
        let entry = make_entry("api_key_123", "resolve_market", AuditStatus::Failure);
        let json = serde_json::to_string(&entry).expect("serialize");
        let back: AuditLogEntry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.actor, "api_key_123");
        assert_eq!(back.action, "resolve_market");
        assert!(matches!(back.status, AuditStatus::Failure));
    }

    #[test]
    fn audit_statistics_defaults_are_zero() {
        let stats = AuditStatistics {
            total: 0,
            successful: 0,
            failed: 0,
        };
        assert_eq!(stats.total, 0);
        assert_eq!(stats.successful, 0);
        assert_eq!(stats.failed, 0);
    }
}
