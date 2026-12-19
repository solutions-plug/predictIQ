use crate::errors::ErrorCode;
use crate::types::{ConfigKey, Guardian};
use soroban_sdk::{contracttype, Address, Env, Vec};

/// Default voting window (in ledgers' seconds) applied to a pending upgrade
/// when no explicit deadline is supplied.
pub const DEFAULT_UPGRADE_VOTING_WINDOW: u64 = 7 * 24 * 60 * 60;

/// Storage key for the currently pending upgrade proposal.
#[contracttype]
#[derive(Clone)]
pub enum MigrationKey {
    PendingUpgrade,
}

/// A pending contract upgrade proposal awaiting votes.
#[contracttype]
#[derive(Clone)]
pub struct PendingUpgrade {
    pub from_version: u32,
    pub to_version: u32,
    pub proposer: Address,
    /// Ledger timestamp after which votes are rejected and the proposal expires.
    pub voting_deadline: u64,
}

/// Propose a pending upgrade, recording a voting deadline derived from the
/// current ledger timestamp plus `voting_window` seconds.
///
/// Any existing pending proposal that has expired is cleared first so that a
/// stale proposal never blocks a new one. A still-live proposal blocks a new
/// proposal with `ErrorCode::UpgradeAlreadyPending`.
pub fn propose_upgrade(
    e: &Env,
    proposer: Address,
    from_version: u32,
    to_version: u32,
    voting_window: u64,
) -> Result<PendingUpgrade, ErrorCode> {
    proposer.require_auth();

    if to_version <= from_version {
        return Err(ErrorCode::NotAuthorized);
    }

    // Clear an expired pending proposal so it does not block this one.
    if let Some(existing) = get_pending_upgrade(e) {
        if e.ledger().timestamp() > existing.voting_deadline {
            clear_pending_upgrade(e);
        } else {
            return Err(ErrorCode::UpgradeAlreadyPending);
        }
    }

    let window = if voting_window == 0 {
        DEFAULT_UPGRADE_VOTING_WINDOW
    } else {
        voting_window
    };

    let pending = PendingUpgrade {
        from_version,
        to_version,
        proposer,
        voting_deadline: e.ledger().timestamp().saturating_add(window),
    };

    e.storage()
        .persistent()
        .set(&MigrationKey::PendingUpgrade, &pending);

    Ok(pending)
}

/// Return the currently pending upgrade proposal, if any.
pub fn get_pending_upgrade(e: &Env) -> Option<PendingUpgrade> {
    e.storage()
        .persistent()
        .get(&MigrationKey::PendingUpgrade)
}

/// Remove any pending upgrade proposal from storage.
fn clear_pending_upgrade(e: &Env) {
    e.storage()
        .persistent()
        .remove(&MigrationKey::PendingUpgrade);
}

/// Record a vote on the pending upgrade.
///
/// Votes cast after the recorded voting deadline are rejected with
/// `ErrorCode::UpgradeVotingExpired`; the expired proposal is cleared so it no
/// longer blocks new proposals. Returns the pending proposal on success.
pub fn vote_on_upgrade(e: &Env, voter: Address) -> Result<PendingUpgrade, ErrorCode> {
    voter.require_auth();

    let pending = get_pending_upgrade(e).ok_or(ErrorCode::NoPendingUpgrade)?;

    if e.ledger().timestamp() > pending.voting_deadline {
        clear_pending_upgrade(e);
        return Err(ErrorCode::UpgradeVotingExpired);
    }

    Ok(pending)
}

/// Cancel the pending upgrade proposal.
///
/// Requires the same authorization as proposing (the caller must authenticate).
/// Clears pending state so a new proposal can be made. Returns
/// `ErrorCode::NoPendingUpgrade` when nothing is pending.
pub fn cancel_pending_upgrade(e: &Env, caller: Address) -> Result<(), ErrorCode> {
    caller.require_auth();

    if get_pending_upgrade(e).is_none() {
        return Err(ErrorCode::NoPendingUpgrade);
    }

    clear_pending_upgrade(e);
    Ok(())
}

/// Storage migration context for tracking version changes
#[contracttype]
#[derive(Clone)]
pub struct MigrationContext {
    pub from_version: u32,
    pub to_version: u32,
}

/// A single recorded migration, keyed by its destination version so that
/// history across multiple migrations remains independently queryable.
#[contracttype]
#[derive(Clone)]
pub struct MigrationLogEntry {
    pub from_version: u32,
    pub to_version: u32,
    pub timestamp: u64,
}

/// Snapshot of the storage this module guarantees to restore on rollback.
/// Scope is intentionally limited to the keys `verify_migration_integrity` checks
/// (`ConfigKey::Admin`, `ConfigKey::GuardianSet`).
#[contracttype]
#[derive(Clone)]
struct MigrationBackup {
    admin: Option<Address>,
    guardian_set: Option<Vec<Guardian>>,
}

/// Execute a storage migration with rollback capability.
///
/// Rollback scope: only `ConfigKey::Admin` and `ConfigKey::GuardianSet` -- the keys
/// `verify_migration_integrity` validates -- are snapshotted before `migration_fn`
/// runs and are genuinely restored to their prior values if `migration_fn` errors or
/// post-migration validation fails. Any other storage mutated by `migration_fn` is
/// NOT automatically reverted; migrations that touch state outside these two keys
/// must be manually reversible or safely re-driveable.
pub fn execute_migration(
    e: &Env,
    from_version: u32,
    to_version: u32,
    migration_fn: impl Fn(&Env) -> Result<(), ErrorCode>,
) -> Result<(), ErrorCode> {
    // Verify version progression
    if to_version <= from_version {
        return Err(ErrorCode::NotAuthorized);
    }

    // Create backup of current state
    backup_storage_state(e, from_version)?;

    // Execute migration
    match migration_fn(e) {
        Ok(_) => {
            // Post-migration validation: check invariants
            if !verify_migration_integrity(e)? {
                // Rollback on validation failure
                restore_storage_state(e, from_version)?;
                return Err(ErrorCode::MigrationValidationError);
            }

            // Record successful migration
            record_migration(e, from_version, to_version)?;

            // Clean up the backup snapshot now that the migration has succeeded.
            // Without this, every successful migration leaks an orphaned
            // `MigrationBackup` entry in persistent storage forever.
            let backup_key = format!("migration:backup:v{}", from_version);
            e.storage().persistent().remove(&backup_key);

            Ok(())
        }
        Err(err) => {
            // Rollback on failure
            restore_storage_state(e, from_version)?;
            Err(err)
        }
    }
}

/// Snapshot the actual pre-migration values of `ConfigKey::Admin` and
/// `ConfigKey::GuardianSet` (the keys `verify_migration_integrity` checks).
fn backup_storage_state(e: &Env, version: u32) -> Result<(), ErrorCode> {
    let backup_key = format!("migration:backup:v{}", version);
    let backup = MigrationBackup {
        admin: e.storage().persistent().get(&ConfigKey::Admin),
        guardian_set: e.storage().persistent().get(&ConfigKey::GuardianSet),
    };

    e.storage().persistent().set(&backup_key, &backup);

    Ok(())
}

/// Restore `ConfigKey::Admin` and `ConfigKey::GuardianSet` to the values captured
/// by `backup_storage_state`, genuinely reverting them rather than just clearing
/// a marker.
fn restore_storage_state(e: &Env, version: u32) -> Result<(), ErrorCode> {
    let backup_key = format!("migration:backup:v{}", version);

    let backup: MigrationBackup = e
        .storage()
        .persistent()
        .get(&backup_key)
        .ok_or(ErrorCode::NotAuthorized)?;

    match backup.admin {
        Some(admin) => e.storage().persistent().set(&ConfigKey::Admin, &admin),
        None => e.storage().persistent().remove(&ConfigKey::Admin),
    }
    match backup.guardian_set {
        Some(guardians) => e
            .storage()
            .persistent()
            .set(&ConfigKey::GuardianSet, &guardians),
        None => e.storage().persistent().remove(&ConfigKey::GuardianSet),
    }

    e.storage().persistent().remove(&backup_key);
    Ok(())
}

/// Record migration completion.
///
/// Each migration is stored under its own per-version key (`migration:log:v{to_version}`)
/// so that history across multiple migrations is preserved and independently
/// queryable, rather than being overwritten by the latest migration.
fn record_migration(e: &Env, from_version: u32, to_version: u32) -> Result<(), ErrorCode> {
    let timestamp = e.ledger().timestamp();

    let entry = MigrationLogEntry {
        from_version,
        to_version,
        timestamp,
    };

    let log_key = format!("migration:log:v{}", to_version);
    e.storage().persistent().set(&log_key, &entry);

    Ok(())
}

/// Query the migration log entry recorded for a specific destination version.
/// Returns `None` if no migration to that version has been recorded.
pub fn get_migration_log(e: &Env, to_version: u32) -> Option<MigrationLogEntry> {
    let log_key = format!("migration:log:v{}", to_version);
    e.storage().persistent().get(&log_key)
}

/// Verify data integrity after migration
/// Post-migration validation function that checks key invariants.
/// Returns Ok(true) if all invariants pass, Ok(false) if validation fails.
pub fn verify_migration_integrity(e: &Env) -> Result<bool, ErrorCode> {
    // Check critical storage keys exist
    let required_keys = vec![ConfigKey::Admin, ConfigKey::GuardianSet];

    for key in required_keys.iter() {
        if !e.storage().persistent().has(key) {
            return Ok(false);
        }
    }

    Ok(true)
}

/// Post-migration validation that checks stake conservation invariant:
/// total_staked should equal sum of all outcome_stakes
pub fn validate_stake_invariant(e: &Env, market_id: u64) -> Result<bool, ErrorCode> {
    let market = match crate::modules::markets::get_market(e, market_id) {
        Some(m) => m,
        None => return Err(ErrorCode::MarketNotFound),
    };

    let total_staked = market.total_staked;
    let mut sum_outcome_stakes: i128 = 0;
    let mut outcome_idx: u32 = 0;

    while outcome_idx < market.outcome_stakes.len() {
        if let Some(stake) = market.outcome_stakes.get(outcome_idx) {
            sum_outcome_stakes = sum_outcome_stakes
                .checked_add(stake)
                .ok_or(ErrorCode::ArithmeticOverflow)?;
        }
        outcome_idx += 1;
    }

    Ok(total_staked == sum_outcome_stakes)
}

/// Validate all markets after migration - ensure stake conservation holds
pub fn validate_all_markets_stake_invariant(e: &Env, market_count: u64) -> Result<bool, ErrorCode> {
    let mut market_id: u64 = 1;
    while market_id <= market_count {
        if crate::modules::markets::get_market(e, market_id).is_some() {
            if !validate_stake_invariant(e, market_id)? {
                return Ok(false);
            }
        }
        market_id += 1;
    }
    Ok(true)
}

/// Reverse a migration to previous version.
///
/// Same rollback scope as `execute_migration`: genuinely restores
/// `ConfigKey::Admin` and `ConfigKey::GuardianSet` from the snapshot taken
/// before the migration ran.
pub fn reverse_migration(e: &Env, from_version: u32, to_version: u32) -> Result<(), ErrorCode> {
    if from_version >= to_version {
        return Err(ErrorCode::NotAuthorized);
    }

    restore_storage_state(e, from_version)?;

    // Clear the per-version migration log entry for this migration only,
    // leaving other versions' history intact.
    let log_key = format!("migration:log:v{}", to_version);
    e.storage().persistent().remove(&log_key);

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_migration_version_validation() {
        // Version progression must be strictly increasing.
        let e = Env::default();
        let result = execute_migration(&e, 2, 1, |_| Ok(()));
        assert_eq!(result, Err(ErrorCode::NotAuthorized));
    }

    /// Seed the storage keys that `verify_migration_integrity` requires so a
    /// migration can complete successfully.
    fn seed_required_state(e: &Env) -> Address {
        let admin = Address::generate(e);
        e.storage().persistent().set(&ConfigKey::Admin, &admin);
        e.storage()
            .persistent()
            .set(&ConfigKey::GuardianSet, &Vec::<Guardian>::new(e));
        admin
    }

    #[test]
    fn test_execute_migration_records_version_and_log() {
        let e = Env::default();
        e.mock_all_auths();
        seed_required_state(&e);
        e.ledger().set_timestamp(1_000);

        let result = execute_migration(&e, 1, 2, |_| Ok(()));
        assert_eq!(result, Ok(()));

        // Stored migration log entry reflects the completed transition.
        let entry = get_migration_log(&e, 2).expect("migration log entry must exist");
        assert_eq!(entry.from_version, 1);
        assert_eq!(entry.to_version, 2);
        assert_eq!(entry.timestamp, 1_000);

        // No log entry exists for the source version.
        assert!(get_migration_log(&e, 1).is_none());

        // Backup snapshot is cleaned up after a successful migration.
        let backup_key = format!("migration:backup:v{}", 1);
        assert!(!e.storage().persistent().has(&backup_key));
    }

    #[test]
    fn test_rerun_completed_migration_is_noop() {
        let e = Env::default();
        e.mock_all_auths();
        seed_required_state(&e);
        e.ledger().set_timestamp(1_000);

        execute_migration(&e, 1, 2, |_| Ok(())).unwrap();
        let first = get_migration_log(&e, 2).expect("first run must record a log entry");
        assert_eq!(first.from_version, 1);
        assert_eq!(first.to_version, 2);
        assert_eq!(first.timestamp, 1_000);

        // Re-running the same completed migration at a later timestamp must not
        // alter the recorded version or log entry.
        e.ledger().set_timestamp(2_000);
        let mut invoked = false;
        let result = execute_migration(&e, 1, 2, |_| {
            invoked = true;
            Ok(())
        });
        assert_eq!(result, Ok(()));
        assert!(invoked);

        let second = get_migration_log(&e, 2).expect("log entry must still exist");
        assert_eq!(second.from_version, 1);
        assert_eq!(second.to_version, 2);
        assert_eq!(second.timestamp, 1_000);
        assert_eq!(second.timestamp, first.timestamp);
    }

    #[test]
    fn test_out_of_order_and_unknown_versions_rejected() {
        let e = Env::default();
        e.mock_all_auths();
        seed_required_state(&e);

        // Backwards transition (2 -> 1) is rejected.
        assert_eq!(
            execute_migration(&e, 2, 1, |_| Ok(())),
            Err(ErrorCode::NotAuthorized)
        );
        // No-op transition (1 -> 1) is rejected.
        assert_eq!(
            execute_migration(&e, 1, 1, |_| Ok(())),
            Err(ErrorCode::NotAuthorized)
        );
        // Zero-to-zero transition is rejected.
        assert_eq!(
            execute_migration(&e, 0, 0, |_| Ok(())),
            Err(ErrorCode::NotAuthorized)
        );

        // None of the rejected transitions recorded a log entry.
        assert!(get_migration_log(&e, 1).is_none());
        assert!(get_migration_log(&e, 0).is_none());

        // A future/unknown version transition is accepted only when strictly
        // increasing, and the stored version reflects the destination.
        assert_eq!(execute_migration(&e, 1, 99, |_| Ok(())), Ok(()));
        let entry = get_migration_log(&e, 99).expect("future version log must exist");
        assert_eq!(entry.from_version, 1);
        assert_eq!(entry.to_version, 99);

        // Reversing with an invalid ordering is rejected.
        assert_eq!(
            reverse_migration(&e, 99, 1),
            Err(ErrorCode::NotAuthorized)
        );
        assert_eq!(
            reverse_migration(&e, 5, 5),
            Err(ErrorCode::NotAuthorized)
        );
    }

    #[test]
    fn test_migration_failure_does_not_record_version() {
        let e = Env::default();
        e.mock_all_auths();
        seed_required_state(&e);

        let result = execute_migration(&e, 1, 2, |_| Err(ErrorCode::NotAuthorized));
        assert_eq!(result, Err(ErrorCode::NotAuthorized));

        // Failed migration must not leave a log entry behind.
        assert!(get_migration_log(&e, 2).is_none());
        // Backup snapshot is cleaned up on rollback.
        let backup_key = format!("migration:backup:v{}", 1);
        assert!(!e.storage().persistent().has(&backup_key));
    }

    #[test]
    fn test_cancel_pending_upgrade() {
        let e = Env::default();
        e.mock_all_auths();

        let proposer = Address::generate(&e);
        let pending = propose_upgrade(&e, proposer.clone(), 1, 2, 100).unwrap();
        assert_eq!(pending.to_version, 2);
        assert!(get_pending_upgrade(&e).is_some());

        cancel_pending_upgrade(&e, proposer.clone()).unwrap();
        assert!(get_pending_upgrade(&e).is_none());

        // Cancelling again fails because nothing is pending.
        assert_eq!(
            cancel_pending_upgrade(&e, proposer),
            Err(ErrorCode::NoPendingUpgrade)
        );
    }

    #[test]
    fn test_propose_after_cancellation() {
        let e = Env::default();
        e.mock_all_auths();

        let proposer = Address::generate(&e);
        propose_upgrade(&e, proposer.clone(), 1, 2, 100).unwrap();
        cancel_pending_upgrade(&e, proposer.clone()).unwrap();

        // A new proposal is accepted after cancellation.
        let pending = propose_upgrade(&e, proposer, 1, 3, 100).unwrap();
        assert_eq!(pending.to_version, 3);
    }

    #[test]
    fn test_live_proposal_blocks_new_one() {
        let e = Env::default();
        e.mock_all_auths();

        let proposer = Address::generate(&e);
        propose_upgrade(&e, proposer.clone(), 1, 2, 100).unwrap();
        assert_eq!(
            propose_upgrade(&e, proposer, 1, 3, 100),
            Err(ErrorCode::UpgradeAlreadyPending)
        );
    }

    #[test]
    fn test_vote_after_deadline_rejected() {
        let e = Env::default();
        e.mock_all_auths();

        let proposer = Address::generate(&e);
        let voter = Address::generate(&e);
        let pending = propose_upgrade(&e, proposer, 1, 2, 100).unwrap();

        // Advance the ledger past the voting deadline.
        e.ledger().set_timestamp(pending.voting_deadline + 1);

        assert_eq!(
            vote_on_upgrade(&e, voter),
            Err(ErrorCode::UpgradeVotingExpired)
        );
        // Expired proposal is cleared.
        assert!(get_pending_upgrade(&e).is_none());
    }

    #[test]
    fn test_propose_after_expiry() {
        let e = Env::default();
        e.mock_all_auths();

        let proposer = Address::generate(&e);
        let pending = propose_upgrade(&e, proposer.clone(), 1, 2, 100).unwrap();

        // Advance past the deadline without voting.
        e.ledger().set_timestamp(pending.voting_deadline + 1);

        // A new proposal is accepted because the expired one is cleared.
        let next = propose_upgrade(&e, proposer, 1, 3, 100).unwrap();
        assert_eq!(next.to_version, 3);
    }

    #[test]
    fn test_migration_rolls_back_on_stake_invariant_violation() {
        use crate::modules::markets::{create_market, get_market};
        use crate::types::{Market, MarketStatus};

        let e = Env::default();
        e.mock_all_auths();

        // Seed a market whose stake accounting is initially consistent.
        let admin = Address::generate(&e);
        e.storage().persistent().set(&ConfigKey::Admin, &admin);
        e.storage()
            .persistent()
            .set(&ConfigKey::GuardianSet, &Vec::<Guardian>::new(&e));

        let market_id = create_market(&e, &admin, 1, 100);

        // Migration intentionally corrupts the market's stake accounting by
        // bumping `total_staked` without touching `outcome_stakes`.
        let result = execute_migration(&e, 1, 2, |env| {
            let mut market: Market = get_market(env, market_id).unwrap();
            market.total_staked += 1;
            env.storage()
                .persistent()
                .set(&crate::types::DataKey::Market(market_id), &market);
            Ok(())
        });

        // The corrupted migration must be rejected and rolled back, not recorded.
        assert_eq!(result, Err(ErrorCode::MigrationValidationError));
        assert!(get_migration_log(&e, 2).is_none());

        // The pre-migration stake accounting must be restored.
        let restored: Market = get_market(&e, market_id).unwrap();
        assert_eq!(restored.total_staked, 100);
        let _ = MarketStatus::Active;
    }
}
