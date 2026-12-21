use crate::errors::ErrorCode;
use crate::types::{
    ConfigKey, Guardian, PendingUpgrade, GUARDIAN_REMOVAL_VOTE_WINDOW, MAJORITY_THRESHOLD_PERCENT,
    TIMELOCK_DURATION, TIMELOCK_MAX_SECONDS, TIMELOCK_MIN_SECONDS, TTL_HIGH_THRESHOLD,
    TTL_LOW_THRESHOLD, UPGRADE_COOLDOWN_DURATION,
};
use soroban_sdk::{Address, BytesN, Env, Vec};

/// Extend TTL for a governance key so it never expires during long inactivity.
/// Called after every write to a governance storage slot.
fn bump_gov_ttl(e: &Env, key: &ConfigKey) {
    e.storage()
        .persistent()
        .extend_ttl(key, TTL_LOW_THRESHOLD, TTL_HIGH_THRESHOLD);
}

pub const MAX_GUARDIAN_VOTING_POWER: u32 = 1_000_000;

fn validate_power(g: &Guardian) -> Result<(), ErrorCode> {
    if g.voting_power == 0 || g.voting_power > MAX_GUARDIAN_VOTING_POWER {
        return Err(ErrorCode::InvalidVotingPower);
    }
    Ok(())
}

/// Rejects duplicates, zero/oversized power, and overflowing total power.
pub fn validate_guardian_set(guardians: &Vec<Guardian>) -> Result<(), ErrorCode> {
    let mut total: u32 = 0;
    for (i, g) in guardians.iter().enumerate() {
        validate_power(&g)?;
        for j in 0..i {
            if guardians.get(j as u32).unwrap().address == g.address {
                return Err(ErrorCode::DuplicateGuardian);
            }
        }
        total = total
            .checked_add(g.voting_power)
            .ok_or(ErrorCode::ArithmeticOverflow)?;
    }
    Ok(())
}

/// Initialize the GuardianSet with a list of guardians and their voting power.
/// Only callable by admin during contract initialization.
pub fn initialize_guardians(e: &Env, guardians: Vec<Guardian>) -> Result<(), ErrorCode> {
    if e.storage().persistent().has(&ConfigKey::GuardianSet) {
        return Err(ErrorCode::AlreadyInitialized);
    }

    if guardians.is_empty() {
        return Err(ErrorCode::NotAuthorized);
    }

    validate_guardian_set(&guardians)?;

    // Issue #19: None of the initial guardians may be the Admin.
    if let Some(admin) = crate::modules::admin::get_admin(e) {
        for g in guardians.iter() {
            if g.address == admin {
                return Err(ErrorCode::NotAuthorized);
            }
        }
    }

    e.storage()
        .persistent()
        .set(&ConfigKey::GuardianSet, &guardians);
    bump_gov_ttl(e, &ConfigKey::GuardianSet);
    Ok(())
}

/// Get the current GuardianSet.
pub fn get_guardians(e: &Env) -> Vec<Guardian> {
    e.storage()
        .persistent()
        .get(&ConfigKey::GuardianSet)
        .unwrap_or_else(|| Vec::new(&e))
}

/// Add a guardian to the set. Only callable by admin.
pub fn add_guardian(e: &Env, guardian: Guardian) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;

    // Issue #19: Admin must not be in the Guardian set — enforces separation of powers.
    if let Some(admin) = crate::modules::admin::get_admin(e) {
        if guardian.address == admin {
            return Err(ErrorCode::NotAuthorized);
        }
    }

    let mut guardians = get_guardians(e);

    // Check if guardian already exists
    for g in guardians.iter() {
        if g.address == guardian.address {
            return Err(ErrorCode::DuplicateGuardian);
        }
    }

    guardians.push_back(guardian);
    validate_guardian_set(&guardians)?;
    e.storage()
        .persistent()
        .set(&ConfigKey::GuardianSet, &guardians);
    bump_gov_ttl(e, &ConfigKey::GuardianSet);
    Ok(())
}

/// Remove a guardian from the set. Requires majority consensus from other guardians.
pub fn remove_guardian(e: &Env, address: Address) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;

    let guardians = get_guardians(e);

    // Check if guardian exists
    let mut found = false;
    for g in guardians.iter() {
        if g.address == address {
            found = true;
            break;
        }
    }

    if !found {
        return Err(ErrorCode::GuardianNotSet);
    }

    // Issue #1700: never silently replace an in-flight removal proposal (which
    // would discard its votes and any passed-at timestamp). Only allow a new
    // proposal once the existing one has expired.
    if let Some(existing) = e
        .storage()
        .persistent()
        .get::<_, crate::types::PendingGuardianRemoval>(&ConfigKey::PendingGuardianRemoval)
    {
        let now = e.ledger().timestamp();
        let expired =
            now.saturating_sub(existing.initiated_at) > GUARDIAN_REMOVAL_VOTE_WINDOW;
        if !expired {
            return Err(ErrorCode::RemovalAlreadyPending);
        }
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemoval);
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemovalPassedAt);
    }

    // Initiate removal proposal
    let pending_removal = crate::types::PendingGuardianRemoval {
        target_guardian: address.clone(),
        initiated_at: e.ledger().timestamp(),
        votes_for: Vec::new(e),
        votes_against: Vec::new(e),
    };

    e.storage()
        .persistent()
        .set(&ConfigKey::PendingGuardianRemoval, &pending_removal);
    e.storage()
        .persistent()
        .remove(&ConfigKey::PendingGuardianRemovalPassedAt);
    bump_gov_ttl(e, &ConfigKey::PendingGuardianRemoval);
    Ok(())
}

/// Vote on a pending guardian removal. Requires majority of other guardians.
pub fn vote_on_guardian_removal(e: &Env, voter: Address, approve: bool) -> Result<(), ErrorCode> {
    voter.require_auth();

    let guardians = get_guardians(e);

    // Verify voter is a guardian
    let mut voter_is_guardian = false;
    for g in guardians.iter() {
        if g.address == voter {
            voter_is_guardian = true;
            break;
        }
    }

    if !voter_is_guardian {
        return Err(ErrorCode::NotAuthorized);
    }

    let mut pending_removal = e
        .storage()
        .persistent()
        .get::<_, crate::types::PendingGuardianRemoval>(&ConfigKey::PendingGuardianRemoval)
        .ok_or(ErrorCode::RemovalNotPending)?;

    // Issue #1194: a stale proposal that nobody resolved must be re-initiated
    // rather than staying open forever, slowly accumulating "yes" votes.
    let now = e.ledger().timestamp();
    if now.saturating_sub(pending_removal.initiated_at) > GUARDIAN_REMOVAL_VOTE_WINDOW {
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemoval);
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemovalPassedAt);
        return Err(ErrorCode::RemovalExpired);
    }

    // Check if voter already voted, either way
    for v in pending_removal.votes_for.iter() {
        if v == voter {
            return Err(ErrorCode::AlreadyVotedOnRemoval);
        }
    }
    for v in pending_removal.votes_against.iter() {
        if v == voter {
            return Err(ErrorCode::AlreadyVotedOnRemoval);
        }
    }

    if approve {
        pending_removal.votes_for.push_back(voter);
    } else {
        pending_removal.votes_against.push_back(voter);
    }

    // Issue #1699: use the same power-weighted majority rule as upgrades,
    // excluding the target guardian from both the yes-power and total power.
    let target = pending_removal.target_guardian.clone();
    let eligible: Vec<Guardian> = {
        let mut v: Vec<Guardian> = Vec::new(e);
        for g in guardians.iter() {
            if g.address != target {
                v.push_back(g);
            }
        }
        v
    };

    if is_power_majority_met(e, &eligible, &pending_removal.votes_for)
        && get_guardian_removal_passed_at(e).is_none()
    {
        set_guardian_removal_passed_at(e);
    }

    // Issue #1194: a majority voting "against" formally kills the proposal
    // rather than leaving it to linger until it either passes or expires.
    if is_power_majority_met(e, &eligible, &pending_removal.votes_against) {
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemoval);
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingGuardianRemovalPassedAt);
        return Ok(());
    }

    e.storage()
        .persistent()
        .set(&ConfigKey::PendingGuardianRemoval, &pending_removal);
    bump_gov_ttl(e, &ConfigKey::PendingGuardianRemoval);

    Ok(())
}

/// Execute a passed guardian removal after the configured governance timelock.
pub fn execute_guardian_removal(e: &Env) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;

    let pending_removal = e
        .storage()
        .persistent()
        .get::<_, crate::types::PendingGuardianRemoval>(&ConfigKey::PendingGuardianRemoval)
        .ok_or(ErrorCode::GuardianNotSet)?;

    let passed_at = get_guardian_removal_passed_at(e).ok_or(ErrorCode::InsufficientVotes)?;
    let current_time = e.ledger().timestamp();
    let elapsed = current_time.saturating_sub(passed_at);
    if elapsed < get_timelock_duration(e) {
        return Err(ErrorCode::TimelockActive);
    }

    let guardians = get_guardians(e);
    let mut found = false;
    let mut new_guardians: Vec<Guardian> = Vec::new(e);
    for g in guardians.iter() {
        if g.address == pending_removal.target_guardian {
            found = true;
        } else {
            new_guardians.push_back(g.clone());
        }
    }

    if !found {
        return Err(ErrorCode::GuardianNotSet);
    }

    e.storage()
        .persistent()
        .set(&ConfigKey::GuardianSet, &new_guardians);
    bump_gov_ttl(e, &ConfigKey::GuardianSet);

    e.storage()
        .persistent()
        .remove(&ConfigKey::PendingGuardianRemoval);
    e.storage()
        .persistent()
        .remove(&ConfigKey::PendingGuardianRemovalPassedAt);

    Ok(())
}

fn get_guardian_removal_passed_at(e: &Env) -> Option<u64> {
    e.storage()
        .persistent()
        .get(&ConfigKey::PendingGuardianRemovalPassedAt)
}

fn set_guardian_removal_passed_at(e: &Env) {
    e.storage().persistent().set(
        &ConfigKey::PendingGuardianRemovalPassedAt,
        &e.ledger().timestamp(),
    );
    bump_gov_ttl(e, &ConfigKey::PendingGuardianRemovalPassedAt);
}

/// Initiate a contract upgrade. Requires admin authorization.
/// Creates a pending upgrade; the timelock starts when majority approval is reached.
pub fn initiate_upgrade(e: &Env, wasm_hash: BytesN<32>) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;

    require_no_upgrade_collision(e, &wasm_hash)?;

    // Check if an upgrade is already pending
    if e.storage().persistent().has(&ConfigKey::PendingUpgrade) {
        return Err(ErrorCode::NotAuthorized);
    }

    let current_time = e.ledger().timestamp();
    let empty_votes: Vec<Address> = Vec::new(e);

    let pending_upgrade = PendingUpgrade {
        wasm_hash,
        initiated_at: current_time,
        votes_for: empty_votes.clone(),
        votes_against: empty_votes,
    };

    e.storage()
        .persistent()
        .set(&ConfigKey::PendingUpgrade, &pending_upgrade);
    e.storage()
        .persistent()
        .remove(&ConfigKey::PendingUpgradePassedAt);
    bump_gov_ttl(e, &ConfigKey::PendingUpgrade);

    let admin = crate::modules::admin::get_admin(e).unwrap_or(e.current_contract_address());
    crate::modules::events::emit_upgrade_initiated(e, admin, wasm_hash);

    Ok(())
}

fn require_no_upgrade_collision(e: &Env, wasm_hash: &BytesN<32>) -> Result<(), ErrorCode> {
    if let Some(pending_upgrade) = get_pending_upgrade(e) {
        if pending_upgrade.wasm_hash == *wasm_hash {
            return Err(ErrorCode::UpgradeAlreadyPending);
        }
    }

    if let Some(rejected_at) = get_upgrade_rejected_at(e, wasm_hash) {
        let current_time = e.ledger().timestamp();
        let elapsed = current_time.saturating_sub(rejected_at);
        if elapsed <= UPGRADE_COOLDOWN_DURATION {
            return Err(ErrorCode::UpgradeHashInCooldown);
        }
    }

    Ok(())
}

fn get_upgrade_rejected_at(e: &Env, wasm_hash: &BytesN<32>) -> Option<u64> {
    e.storage()
        .persistent()
        .get(&ConfigKey::UpgradeRejectedAt(wasm_hash.clone()))
}

fn set_upgrade_rejected_at(e: &Env, wasm_hash: &BytesN<32>) {
    e.storage().persistent().set(
        &ConfigKey::UpgradeRejectedAt(wasm_hash.clone()),
        &e.ledger().timestamp(),
    );
}

fn clear_upgrade_rejected_at(e: &Env, wasm_hash: &BytesN<32>) {
    e.storage()
        .persistent()
        .remove(&ConfigKey::UpgradeRejectedAt(wasm_hash.clone()));
}

/// Get the currently pending upgrade, if any.
pub fn get_pending_upgrade(e: &Env) -> Option<PendingUpgrade> {
    e.storage().persistent().get(&ConfigKey::PendingUpgrade)
}

/// Vote on the pending upgrade. Guardian must authenticate.
/// Returns true if vote was recorded (not already voted).
pub fn vote_for_upgrade(e: &Env, voter: Address, vote_for: bool) -> Result<bool, ErrorCode> {
    voter.require_auth();

    // Verify voter is a guardian
    let guardians = get_guardians(e);
    let mut is_guardian = false;
    for g in guardians.iter() {
        if g.address == voter {
            is_guardian = true;
            break;
        }
    }

    if !is_guardian {
        return Err(ErrorCode::NotAuthorized);
    }

    // Get pending upgrade
    let mut pending_upgrade = get_pending_upgrade(e).ok_or(ErrorCode::UpgradeNotInitiated)?;

    // Check if voter has already voted
    for v in pending_upgrade.votes_for.iter() {
        if v == voter {
            return Err(ErrorCode::AlreadyVotedOnUpgrade);
        }
    }
    for v in pending_upgrade.votes_against.iter() {
        if v == voter {
            return Err(ErrorCode::AlreadyVotedOnUpgrade);
        }
    }

    // Record vote
    if vote_for {
        pending_upgrade.votes_for.push_back(voter);
    } else {
        pending_upgrade.votes_against.push_back(voter);
    }

    if is_majority_met(e, &pending_upgrade) && get_upgrade_passed_at(e).is_none() {
        set_upgrade_passed_at(e);
    }

    e.storage()
        .persistent()
        .set(&ConfigKey::PendingUpgrade, &pending_upgrade);
    bump_gov_ttl(e, &ConfigKey::PendingUpgrade);

    crate::modules::events::emit_upgrade_voted(e, voter, vote_for);

    Ok(true)
}

/// Issue #13: Get the effective timelock duration (storage override or default constant).
pub fn get_timelock_duration(e: &Env) -> u64 {
    e.storage()
        .persistent()
        .get(&ConfigKey::TimelockDuration)
        .unwrap_or(TIMELOCK_DURATION)
}

/// Issue #13/#690: Allow admin to set a new timelock duration within [24h, 7d].
pub fn set_timelock_duration(e: &Env, seconds: u64) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    if seconds < TIMELOCK_MIN_SECONDS || seconds > TIMELOCK_MAX_SECONDS {
        return Err(ErrorCode::InvalidAmount);
    }
    e.storage()
        .persistent()
        .set(&ConfigKey::TimelockDuration, &seconds);
    bump_gov_ttl(e, &ConfigKey::TimelockDuration);
    Ok(())
}

/// Check if the configurable timelock has passed.
pub fn is_timelock_satisfied(e: &Env) -> Result<bool, ErrorCode> {
    let pending_upgrade = get_pending_upgrade(e).ok_or(ErrorCode::UpgradeNotInitiated)?;
    let timelock_started_at = get_upgrade_passed_at(e).unwrap_or(pending_upgrade.initiated_at);
    let current_time = e.ledger().timestamp();
    let elapsed = current_time.saturating_sub(timelock_started_at);
    Ok(elapsed >= get_timelock_duration(e))
}

/// Issue #1699: shared power-weighted majority rule used by every governance
/// path (upgrades and guardian removal). Sums the `voting_power` of the
/// addresses in `votes` against the total `voting_power` of `eligible` and
/// checks it against `MAJORITY_THRESHOLD_PERCENT`.
fn is_power_majority_met(e: &Env, eligible: &Vec<Guardian>, votes: &Vec<Address>) -> bool {
    let _ = e;

    if eligible.is_empty() {
        return false;
    }

    // Sum total voting power across all eligible guardians using checked
    // arithmetic so a malformed set can never panic on overflow.
    let mut total_power: u32 = 0;
    for i in 0..eligible.len() {
        let Some(next) = total_power.checked_add(eligible.get(i).unwrap().voting_power) else {
            return false;
        };
        total_power = next;
    }

    if total_power == 0 {
        return false;
    }

    // Sum voting power of guardians who voted in favour
    let mut power_for: u32 = 0;
    for i in 0..votes.len() {
        let voter = votes.get(i).unwrap();
        for j in 0..eligible.len() {
            let g = eligible.get(j).unwrap();
            if g.address == voter {
                let Some(next) = power_for.checked_add(g.voting_power) else {
                    return false;
                };
                power_for = next;
                break;
            }
        }
    }

    // Calculate percentage: (power_for / total_power) * 100, widening to u64
    // so the multiplication cannot overflow.
    let percentage = ((power_for as u64) * 100) / (total_power as u64);
    percentage >= MAJORITY_THRESHOLD_PERCENT as u64
}

/// Check if majority vote threshold has been met for the pending upgrade.
fn is_majority_met(e: &Env, pending_upgrade: &PendingUpgrade) -> bool {
    let guardians = get_guardians(e);
    is_power_majority_met(e, &guardians, &pending_upgrade.votes_for)
}

/// Execute the upgrade if timelock is satisfied and majority voted in favor.
/// This directly invokes the Soroban host upgrade function.
pub fn execute_upgrade(e: &Env) -> Result<BytesN<32>, ErrorCode> {
    // Verify timelock has passed
    if !is_timelock_satisfied(e)? {
        return Err(ErrorCode::TimelockActive);
    }

    let pending_upgrade = get_pending_upgrade(e).ok_or(ErrorCode::UpgradeNotInitiated)?;

    // Verify majority vote
    if !is_majority_met(e, &pending_upgrade) {
        set_upgrade_rejected_at(e, &pending_upgrade.wasm_hash);
        e.storage().persistent().remove(&ConfigKey::PendingUpgrade);
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingUpgradePassedAt);
        crate::modules::events::emit_upgrade_rejected(e, pending_upgrade.wasm_hash);
        return Err(ErrorCode::InsufficientVotes);
    }

    let wasm_hash = pending_upgrade.wasm_hash.clone();

    // Clear pending upgrade
    e.storage().persistent().remove(&ConfigKey::PendingUpgrade);
    e.storage()
        .persistent()
        .remove(&ConfigKey::PendingUpgradePassedAt);
    clear_upgrade_rejected_at(e, &wasm_hash);

    let executor = crate::modules::admin::get_admin(e).unwrap_or(e.current_contract_address());
    crate::modules::events::emit_upgrade_executed(e, executor, wasm_hash.clone());

    // Execute host-level contract code upgrade.
    e.deployer().update_current_contract_wasm(wasm_hash.clone());

    Ok(wasm_hash)
}

fn get_upgrade_passed_at(e: &Env) -> Option<u64> {
    e.storage()
        .persistent()
        .get(&ConfigKey::PendingUpgradePassedAt)
}

fn set_upgrade_passed_at(e: &Env) {
    e.storage()
        .persistent()
        .set(&ConfigKey::PendingUpgradePassedAt, &e.ledger().timestamp());
    bump_gov_ttl(e, &ConfigKey::PendingUpgradePassedAt);
}

/// Get vote statistics for the pending upgrade.
pub fn get_upgrade_votes(e: &Env) -> Result<crate::types::UpgradeVoteStats, ErrorCode> {
    let pending_upgrade = get_pending_upgrade(e).ok_or(ErrorCode::UpgradeNotInitiated)?;
    Ok(crate::types::UpgradeVoteStats {
        votes_for: pending_upgrade.votes_for.len() as u32,
        votes_against: pending_upgrade.votes_against.len() as u32,
    })
}

/// Emergency pause triggered by 2/3 Guardian majority (community panic override).
/// Issue #1190: votes are accumulated across calls, like `vote_for_upgrade`,
/// instead of checking a single caller's own voting power against the total.
pub fn emergency_pause(e: &Env, voter: Address) -> Result<(), ErrorCode> {
    voter.require_auth();

    let guardians = get_guardians(e);
    if guardians.is_empty() {
        return Err(ErrorCode::NotAuthorized);
    }

    let mut voter_is_guardian = false;
    for g in guardians.iter() {
        if g.address == voter {
            voter_is_guardian = true;
            break;
        }
    }
    if !voter_is_guardian {
        return Err(ErrorCode::NotAuthorized);
    }

    let mut votes: Vec<Address> = e
        .storage()
        .persistent()
        .get(&ConfigKey::PendingEmergencyPause)
        .unwrap_or_else(|| Vec::new(e));

    for v in votes.iter() {
        if v == voter {
            return Err(ErrorCode::AlreadyVotedOnUpgrade);
        }
    }
    votes.push_back(voter);

    let mut total_power: u32 = 0;
    let mut power_for: u32 = 0;
    for g in guardians.iter() {
        total_power = total_power
            .checked_add(g.voting_power)
            .ok_or(ErrorCode::ArithmeticOverflow)?;
        for v in votes.iter() {
            if v == g.address {
                power_for = power_for
                    .checked_add(g.voting_power)
                    .ok_or(ErrorCode::ArithmeticOverflow)?;
                break;
            }
        }
    }

    // 2/3 majority, computed as an aggregate across all votes cast so far.
    let threshold_met = total_power > 0 && (power_for as u64 * 3) >= (total_power as u64 * 2);

    if threshold_met {
        e.storage()
            .persistent()
            .remove(&ConfigKey::PendingEmergencyPause);
        crate::modules::circuit_breaker::force_pause(e)?;
    } else {
        e.storage()
            .persistent()
            .set(&ConfigKey::PendingEmergencyPause, &votes);
        bump_gov_ttl(e, &ConfigKey::PendingEmergencyPause);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::admin::set_admin;
    use crate::modules::circuit_breaker;
    use crate::types::CircuitBreakerState;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::BytesN;

    fn setup() -> (Env, Address) {
        let e = Env::default();
        e.mock_all_auths();
        let contract_id = e.register_contract(None, crate::PredictIQ);
        (e, contract_id)
    }

    fn guardian(e: &Env, power: u32) -> Guardian {
        Guardian {
            address: Address::generate(e),
            voting_power: power,
        }
    }

    fn wasm_hash(e: &Env, seed: u8) -> BytesN<32> {
        BytesN::from_array(e, &[seed; 32])
    }

    #[test]
    fn test_quorum_met_and_not_met() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let g1 = guardian(&e, 60);
            let g2 = guardian(&e, 40);
            let eligible = Vec::from_array(&e, [g1.clone(), g2.clone()]);

            // 60 / 100 = 60% >= 51% -> met
            let votes_for = Vec::from_array(&e, [g1.address.clone()]);
            assert!(is_power_majority_met(&e, &eligible, &votes_for));

            // 40 / 100 = 40% < 51% -> not met
            let votes_against = Vec::from_array(&e, [g2.address.clone()]);
            assert!(!is_power_majority_met(&e, &eligible, &votes_against));

            // No votes -> not met
            let empty: Vec<Address> = Vec::new(&e);
            assert!(!is_power_majority_met(&e, &eligible, &empty));
        });
    }

    #[test]
    fn test_voting_power_accumulates_across_voters() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let g1 = guardian(&e, 30);
            let g2 = guardian(&e, 30);
            let g3 = guardian(&e, 40);
            let eligible = Vec::from_array(&e, [g1.clone(), g2.clone(), g3.clone()]);

            // Single voter below threshold
            let one = Vec::from_array(&e, [g1.address.clone()]);
            assert!(!is_power_majority_met(&e, &eligible, &one));

            // Two voters accumulate to 60 / 100 -> met
            let two = Vec::from_array(&e, [g1.address.clone(), g2.address.clone()]);
            assert!(is_power_majority_met(&e, &eligible, &two));
        });
    }

    #[test]
    fn test_proposal_state_after_voting_window_closes() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let admin = Address::generate(&e);
            set_admin(&e, admin.clone());

            let g1 = guardian(&e, 60);
            let g2 = guardian(&e, 40);
            let guardians = Vec::from_array(&e, [g1.clone(), g2.clone()]);
            initialize_guardians(&e, guardians).unwrap();

            // Initiate removal of g2 and approve with g1 (60% of eligible power).
            initiate_guardian_removal(&e, g2.address.clone()).unwrap();
            vote_on_guardian_removal(&e, g1.address.clone(), true).unwrap();
            assert!(get_guardian_removal_passed_at(&e).is_some());

            // Advance ledger time past the voting window.
            e.ledger()
                .set_timestamp(e.ledger().timestamp() + GUARDIAN_REMOVAL_VOTE_WINDOW + 1);

            // A late vote is rejected and the stale proposal is cleared.
            let late = vote_on_guardian_removal(&e, g1.address.clone(), true);
            assert_eq!(late, Err(ErrorCode::RemovalExpired));
            assert!(e
                .storage()
                .persistent()
                .get::<_, crate::types::PendingGuardianRemoval>(
                    &ConfigKey::PendingGuardianRemoval
                )
                .is_none());
            assert!(get_guardian_removal_passed_at(&e).is_none());
        });
    }

    #[test]
    fn test_upgrade_proposal_state_after_voting_closes() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let admin = Address::generate(&e);
            set_admin(&e, admin.clone());

            let g1 = guardian(&e, 60);
            let g2 = guardian(&e, 40);
            let guardians = Vec::from_array(&e, [g1.clone(), g2.clone()]);
            initialize_guardians(&e, guardians).unwrap();

            let hash = wasm_hash(&e, 7);
            initiate_upgrade(&e, hash.clone()).unwrap();
            vote_for_upgrade(&e, g1.address.clone(), true).unwrap();

            // Majority reached: timelock starts at the vote timestamp.
            assert!(get_upgrade_passed_at(&e).is_some());
            assert!(!is_timelock_satisfied(&e).unwrap());

            // Advance past the timelock; the proposal is now executable.
            e.ledger()
                .set_timestamp(e.ledger().timestamp() + get_timelock_duration(&e));
            assert!(is_timelock_satisfied(&e).unwrap());

            // Vote stats reflect the recorded votes.
            let stats = get_upgrade_votes(&e).unwrap();
            assert_eq!(stats.votes_for, 1);
            assert_eq!(stats.votes_against, 0);
        });
    }

    #[test]
    fn test_emergency_pause_accumulates_guardian_power() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let g1 = guardian(&e, 40);
            let g2 = guardian(&e, 30);
            let g3 = guardian(&e, 30);
            let guardians = Vec::from_array(&e, [g1.clone(), g2.clone(), g3.clone()]);
            initialize_guardians(&e, guardians).unwrap();

            // 40 / 100 < 2/3 -> not paused yet.
            emergency_pause(&e, g1.address.clone()).unwrap();
            assert_eq!(circuit_breaker::get_state(&e), CircuitBreakerState::Closed);

            // 70 / 100 >= 2/3 -> paused.
            emergency_pause(&e, g2.address.clone()).unwrap();
            assert_eq!(circuit_breaker::get_state(&e), CircuitBreakerState::Paused);
        });
    }

    #[test]
    fn test_validate_guardian_set_rejects_duplicate_addresses() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let addr = Address::generate(&e);
            let g1 = Guardian {
                address: addr.clone(),
                voting_power: 10,
            };
            let g2 = Guardian {
                address: addr,
                voting_power: 20,
            };
            let guardians = Vec::from_array(&e, [g1, g2]);
            assert_eq!(
                validate_guardian_set(&guardians),
                Err(ErrorCode::DuplicateGuardian)
            );
        });
    }

    #[test]
    fn test_validate_guardian_set_rejects_zero_voting_power() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let g1 = guardian(&e, 10);
            let g2 = guardian(&e, 0);
            let guardians = Vec::from_array(&e, [g1, g2]);
            assert_eq!(
                validate_guardian_set(&guardians),
                Err(ErrorCode::InvalidVotingPower)
            );
        });
    }

    #[test]
    fn test_validate_guardian_set_rejects_overflowing_total_power() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            // Each entry is individually valid, but the sum exceeds u32::MAX.
            let g1 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            let g2 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            let g3 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            let g4 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            let g5 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            let guardians = Vec::from_array(&e, [g1, g2, g3, g4, g5]);
            assert_eq!(
                validate_guardian_set(&guardians),
                Err(ErrorCode::ArithmeticOverflow)
            );
        });
    }

    #[test]
    fn test_initialize_guardians_rejects_duplicates_and_zero_power() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let addr = Address::generate(&e);
            let dup = Vec::from_array(
                &e,
                [
                    Guardian {
                        address: addr.clone(),
                        voting_power: 10,
                    },
                    Guardian {
                        address: addr,
                        voting_power: 10,
                    },
                ],
            );
            assert_eq!(
                initialize_guardians(&e, dup),
                Err(ErrorCode::DuplicateGuardian)
            );

            let zero = Vec::from_array(&e, [guardian(&e, 0)]);
            assert_eq!(
                initialize_guardians(&e, zero),
                Err(ErrorCode::InvalidVotingPower)
            );
        });
    }

    #[test]
    fn test_add_guardian_rejects_zero_power_and_overflow() {
        let (e, contract_id) = setup();
        e.as_contract(&contract_id, || {
            let admin = Address::generate(&e);
            set_admin(&e, admin);

            let g1 = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
            initialize_guardians(&e, Vec::from_array(&e, [g1.clone()])).unwrap();

            // Zero power is rejected.
            let zero = guardian(&e, 0);
            assert_eq!(
                add_guardian(&e, zero),
                Err(ErrorCode::InvalidVotingPower)
            );

            // Adding valid guardians until the total overflows u32 returns a
            // typed error instead of panicking.
            let mut overflowed = false;
            for _ in 0..5 {
                let g = guardian(&e, MAX_GUARDIAN_VOTING_POWER);
                match add_guardian(&e, g) {
                    Ok(()) => {}
                    Err(ErrorCode::ArithmeticOverflow) => {
                        overflowed = true;
                        break;
                    }
                    Err(other) => panic!("unexpected error: {:?}", other),
                }
            }
            assert!(overflowed, "expected ArithmeticOverflow from add_guardian");
        });
    }
}
