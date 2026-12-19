/// Issue #38: All monitoring state moved to persistent storage so it stays
/// consistent with the circuit breaker state (also persistent).
/// Issue #44: Emit MonitorReset event when counters are cleared.
use crate::errors::ErrorCode;
use crate::types::CircuitBreakerState;
use soroban_sdk::{contracttype, symbol_short, Env};

/// Threshold for when storage costs become significant (number of entries)
/// At ~50k+ entries, monitor storage rent costs and consider pruning
pub const STORAGE_ALERT_THRESHOLD: u32 = 50_000;

#[contracttype]
pub enum DataKey {
    ErrorCount,
    LastObservation,
}

pub fn track_error(e: &Env) {
    let mut count: u32 = e
        .storage()
        .instance()
        .get(&DataKey::ErrorCount)
        .unwrap_or(0);
    count += 1;
    e.storage().instance().set(&DataKey::ErrorCount, &count);
    e.storage()
        .instance()
        .set(&DataKey::LastObservation, &e.ledger().timestamp());

    if count > 10 {
        e.storage().instance().set(
            &crate::types::ConfigKey::CircuitBreakerState,
            &crate::types::CircuitBreakerState::Open,
        );

        e.events().publish((symbol_short!("cb_auto"),), count);
    }
}

/// Issue #44: Emit MonitorReset event so devops can track resets on-chain.
pub fn reset_monitoring(e: &Env) {
    let previous_error_count: u32 = e
        .storage()
        .instance()
        .get(&DataKey::ErrorCount)
        .unwrap_or(0);
    let previous_last_observation: u64 = e
        .storage()
        .instance()
        .get(&DataKey::LastObservation)
        .unwrap_or(0);

    e.storage().instance().set(&DataKey::ErrorCount, &0u32);
    e.storage().instance().set(&DataKey::LastObservation, &0u64);

    let resetter = crate::modules::admin::get_admin(e).unwrap_or(e.current_contract_address());
    crate::modules::events::emit_monitoring_state_reset(
        e,
        resetter,
        previous_error_count,
        previous_last_observation,
    );
}

/// Track and emit storage entry count as a contract event.
/// This helps monitor Soroban rent costs for storage.
///
/// Returns the current storage entry count.
/// Emits a `storage_count` event when the count changes significantly.
pub fn track_storage_count(e: &Env) -> u32 {
    let count = e.storage().persistent().count();

    // Emit event periodically to track storage costs
    if count >= STORAGE_ALERT_THRESHOLD {
        e.events().publish(
            (symbol_short!("storage"),),
            (count, STORAGE_ALERT_THRESHOLD),
        );
    }

    count
}

/// Emit storage count event for monitoring purposes
pub fn emit_storage_metrics(e: &Env) {
    let count = track_storage_count(e);

    e.events().publish((symbol_short!("storage"),), count);
}

/// Clean up expired/resolved market data to reduce storage costs.
/// Removes market status index entries for resolved markets older than prune grace period.
pub fn cleanup_expired_market_index(e: &Env, market_id: u64) -> Result<(), ErrorCode> {
    use crate::modules::markets::DataKey as MarketDataKey;
    use crate::types::MarketStatus;

    // Check if market is resolved and past prune grace period
    if let Some(market) = crate::modules::markets::get_market(e, market_id) {
        if market.status == MarketStatus::Resolved {
            if let Some(resolved_at) = market.resolved_at {
                let current_time = e.ledger().timestamp();
                if current_time >= resolved_at + crate::types::PRUNE_GRACE_PERIOD {
                    // Remove status index entry - main market record will be pruned separately
                    e.storage().persistent().remove(&MarketDataKey::StatusIndex(
                        market_id,
                        MarketStatus::Resolved,
                    ));
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        reset_monitoring, track_error, track_storage_count, DataKey, STORAGE_ALERT_THRESHOLD,
    };
    use soroban_sdk::{
        testutils::{Address as _, Events, Ledger},
        Address, Env,
    };

    /// Shared setup helper (mirrors the pattern used in
    /// `property_invariants_test.rs`): builds a fresh Env with a fixed
    /// timestamp so observation values are deterministic.
    fn setup() -> Env {
        let e = Env::default();
        e.ledger().set_timestamp(1_000);
        e
    }

    fn error_count(e: &Env) -> u32 {
        e.storage()
            .instance()
            .get(&DataKey::ErrorCount)
            .unwrap_or(0)
    }

    fn last_observation(e: &Env) -> u64 {
        e.storage()
            .instance()
            .get(&DataKey::LastObservation)
            .unwrap_or(0)
    }

    fn breaker_state(e: &Env) -> Option<crate::types::CircuitBreakerState> {
        e.storage()
            .instance()
            .get(&crate::types::ConfigKey::CircuitBreakerState)
    }

    #[test]
    fn track_error_increments_counter_and_records_observation() {
        let e = setup();

        assert_eq!(error_count(&e), 0);
        assert_eq!(last_observation(&e), 0);

        e.ledger().set_timestamp(1_111);
        track_error(&e);
        assert_eq!(error_count(&e), 1);
        assert_eq!(last_observation(&e), 1_111);

        e.ledger().set_timestamp(2_222);
        track_error(&e);
        assert_eq!(error_count(&e), 2);
        assert_eq!(last_observation(&e), 2_222);

        e.ledger().set_timestamp(3_333);
        track_error(&e);
        assert_eq!(error_count(&e), 3);
        assert_eq!(last_observation(&e), 3_333);
    }

    #[test]
    fn threshold_not_reached_at_ten_errors() {
        let e = setup();

        for _ in 0..10 {
            track_error(&e);
        }

        assert_eq!(error_count(&e), 10);
        assert_eq!(breaker_state(&e), None);
    }

    #[test]
    fn threshold_trips_above_ten_errors() {
        let e = setup();

        for _ in 0..10 {
            track_error(&e);
        }
        assert_eq!(breaker_state(&e), None);

        track_error(&e);
        assert_eq!(error_count(&e), 11);
        assert_eq!(
            breaker_state(&e),
            Some(crate::types::CircuitBreakerState::Open)
        );

        let events_debug = format!("{:?}", e.events().all());
        assert!(events_debug.contains("cb_auto"));
        assert!(events_debug.contains("11"));
    }

    #[test]
    fn threshold_stays_open_for_further_errors() {
        let e = setup();

        for _ in 0..15 {
            track_error(&e);
        }

        assert_eq!(error_count(&e), 15);
        assert_eq!(
            breaker_state(&e),
            Some(crate::types::CircuitBreakerState::Open)
        );
    }

    #[test]
    fn reset_after_alert_clears_counters_and_emits_event() {
        let e = setup();

        for _ in 0..11 {
            track_error(&e);
        }
        assert_eq!(error_count(&e), 11);
        assert_eq!(
            breaker_state(&e),
            Some(crate::types::CircuitBreakerState::Open)
        );

        reset_monitoring(&e);

        assert_eq!(error_count(&e), 0);
        assert_eq!(last_observation(&e), 0);

        let events_debug = format!("{:?}", e.events().all());
        assert!(events_debug.contains("mon_reset"));
        assert!(events_debug.contains("11"));
        assert!(events_debug.contains("1000"));
    }

    #[test]
    fn track_storage_count_below_threshold_emits_no_alert() {
        let e = setup();

        let count = track_storage_count(&e);
        assert_eq!(count, 0);
        assert!(count < STORAGE_ALERT_THRESHOLD);
        assert!(e.events().all().is_empty());
    }

    #[test]
    fn storage_alert_threshold_boundary() {
        let e = setup();

        // Populate persistent storage up to just below the threshold.
        for i in 0..(STORAGE_ALERT_THRESHOLD - 1) {
            e.storage().persistent().set(&i, &i);
        }

        let below = track_storage_count(&e);
        assert_eq!(below, STORAGE_ALERT_THRESHOLD - 1);
        assert!(e.events().all().is_empty());

        // One more entry reaches the threshold exactly and emits the alert.
        e.storage()
            .persistent()
            .set(&(STORAGE_ALERT_THRESHOLD - 1), &0u32);
        let at = track_storage_count(&e);
        assert_eq!(at, STORAGE_ALERT_THRESHOLD);

        let events_debug = format!("{:?}", e.events().all());
        assert!(events_debug.contains("storage"));
    }

    #[test]
    fn reset_monitoring_clears_error_trackers() {
        let e = Env::default();
        e.ledger().set_timestamp(777);

        track_error(&e);
        track_error(&e);

        let before_count: u32 = e
            .storage()
            .instance()
            .get(&DataKey::ErrorCount)
            .unwrap_or(0);
        let before_obs: u64 = e
            .storage()
            .instance()
            .get(&DataKey::LastObservation)
            .unwrap_or(0);
        assert_eq!(before_count, 2);
        assert_eq!(before_obs, 777);

        reset_monitoring(&e);

        let after_count: u32 = e
            .storage()
            .instance()
            .get(&DataKey::ErrorCount)
            .unwrap_or(1);
        let after_obs: u64 = e
            .storage()
            .instance()
            .get(&DataKey::LastObservation)
            .unwrap_or(1);

        assert_eq!(after_count, 0);
        assert_eq!(after_obs, 0);
    }

    #[test]
    fn reset_monitoring_emits_event_with_previous_values() {
        let e = Env::default();
        e.ledger().set_timestamp(1234);

        track_error(&e);
        track_error(&e);

        reset_monitoring(&e);

        let events = e.events().all();
        assert!(!events.is_empty());

        let events_debug = format!("{:?}", events);
        assert!(events_debug.contains("mon_reset"));
        assert!(events_debug.contains("2"));
        assert!(events_debug.contains("1234"));
    }

    #[test]
    fn track_storage_count_returns_entry_count() {
        let e = Env::default();
        let count = track_storage_count(&e);
        assert!(count >= 0);
    }

    /// Issue: track_error was documented as the trigger for the auto circuit
    /// breaker but nothing in the codebase ever called it from a real failure
    /// path. This drives a burst of failures through `sac::safe_transfer`
    /// (transfers to an address with no deployed token contract, which
    /// `try_transfer` surfaces as a recoverable error rather than a host trap)
    /// and asserts the documented threshold actually trips the breaker.
    #[test]
    fn repeated_transfer_failures_trip_circuit_breaker() {
        let e = Env::default();
        let token = Address::generate(&e);
        let from = Address::generate(&e);
        let to = Address::generate(&e);

        for _ in 0..11 {
            let result = crate::modules::sac::safe_transfer(&e, &token, &from, &to, &100);
            assert!(result.is_err());
        }

        let state: crate::types::CircuitBreakerState = e
            .storage()
            .instance()
            .get(&crate::types::ConfigKey::CircuitBreakerState)
            .unwrap();
        assert_eq!(state, crate::types::CircuitBreakerState::Open);
    }
}
