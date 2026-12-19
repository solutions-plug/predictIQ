use crate::errors::ErrorCode;
use crate::types::{
    ConfigKey, CreatorReputation, Market, MarketStatus, MarketTier, OracleConfig,
    PRUNE_GRACE_PERIOD, TTL_HIGH_THRESHOLD, TTL_LOW_THRESHOLD,
};
use soroban_sdk::{contracttype, token, Address, Env, String, Vec};

#[contracttype]
pub enum DataKey {
    Market(u64),
    MarketCount,
    MarketDisputeWindow(u64),
    CreatorReputation(Address),
    /// Presence key for the status index.
    /// `StatusIndex(market_id, status)` exists iff market `market_id` currently
    /// has `status`.  Querying by status probes these keys instead of loading
    /// every market record (bounded by `MAX_STATUS_PROBE` ids per call).
    StatusIndex(u64, MarketStatus),
}

/// Returns true if the status-index entry for `(market_id, status)` exists.
pub fn has_status_index(e: &Env, market_id: u64, status: &MarketStatus) -> bool {
    e.storage()
        .persistent()
        .has(&DataKey::StatusIndex(market_id, status.clone()))
}

/// Extend the TTL of the status-index entry for `(market_id, status)` if present.
pub fn extend_status_index_ttl(e: &Env, market_id: u64, status: &MarketStatus) {
    let key = DataKey::StatusIndex(market_id, status.clone());
    if e.storage().persistent().has(&key) {
        e.storage()
            .persistent()
            .extend_ttl(&key, TTL_LOW_THRESHOLD, TTL_HIGH_THRESHOLD);
    }
}

/// Write the status-index entry for `market_id` with `new_status`,
/// removing the entry for `old_status` when it differs.
pub fn update_status_index(
    e: &Env,
    market_id: u64,
    old_status: &MarketStatus,
    new_status: &MarketStatus,
) {
    if old_status != new_status {
        e.storage()
            .persistent()
            .remove(&DataKey::StatusIndex(market_id, old_status.clone()));
    }
    let key = DataKey::StatusIndex(market_id, new_status.clone());
    e.storage().persistent().set(&key, &true);
    e.storage()
        .persistent()
        .extend_ttl(&key, TTL_LOW_THRESHOLD, TTL_HIGH_THRESHOLD);
}

/// Issue #1714: true if no allowlist is configured, or `token` is on it.
pub fn is_token_allowed(e: &Env, token: &Address) -> bool {
    let count: u32 = e
        .storage()
        .persistent()
        .get(&ConfigKey::AllowedTokenCount)
        .unwrap_or(0);
    count == 0
        || e.storage()
            .persistent()
            .has(&ConfigKey::AllowedToken(token.clone()))
}

/// Issue #1714: add a settlement token to the allowlist (admin only).
pub fn add_allowed_token(e: &Env, token: Address) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    let key = ConfigKey::AllowedToken(token);
    if !e.storage().persistent().has(&key) {
        e.storage().persistent().set(&key, &true);
        let count: u32 = e
            .storage()
            .persistent()
            .get(&ConfigKey::AllowedTokenCount)
            .unwrap_or(0);
        e.storage()
            .persistent()
            .set(&ConfigKey::AllowedTokenCount, &(count + 1));
    }
    Ok(())
}

/// Issue #1714: remove a settlement token from the allowlist (admin only).
pub fn remove_allowed_token(e: &Env, token: Address) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    let key = ConfigKey::AllowedToken(token);
    if e.storage().persistent().has(&key) {
        e.storage().persistent().remove(&key);
        let count: u32 = e
            .storage()
            .persistent()
            .get(&ConfigKey::AllowedTokenCount)
            .unwrap_or(0);
        e.storage()
            .persistent()
            .set(&ConfigKey::AllowedTokenCount, &count.saturating_sub(1));
    }
    Ok(())
}

/// Issue #1715: validate an oracle config at market creation.
fn validate_oracle_config(e: &Env, cfg: &OracleConfig) -> Result<(), ErrorCode> {
    // Pyth feed ids are 32 bytes, hex-encoded (64 chars), optionally 0x-prefixed.
    let len = cfg.feed_id.len() as usize;
    if len != 64 && len != 66 {
        return Err(ErrorCode::InvalidOracleConfig);
    }
    let mut buf = [0u8; 66];
    cfg.feed_id.copy_into_slice(&mut buf[..len]);
    let hex = if len == 66 {
        if buf[0] != b'0' || (buf[1] != b'x' && buf[1] != b'X') {
            return Err(ErrorCode::InvalidOracleConfig);
        }
        &buf[2..len]
    } else {
        &buf[..len]
    };
    if !hex.iter().all(|c| c.is_ascii_hexdigit()) {
        return Err(ErrorCode::InvalidOracleConfig);
    }
    if cfg.max_staleness_seconds == 0
        || cfg.max_confidence_bps > 10_000
        || cfg.oracle_address == e.current_contract_address()
    {
        return Err(ErrorCode::InvalidOracleConfig);
    }
    if matches!(cfg.min_responses, Some(0)) {
        return Err(ErrorCode::InvalidOracleConfig);
    }
    Ok(())
}

pub fn create_market(
    e: &Env,
    creator: Address,
    description: String,
    options: Vec<String>,
    deadline: u64,
    resolution_deadline: u64,
    oracle_config: OracleConfig,
    tier: MarketTier,
    native_token: Address,
    parent_id: u64,
    parent_outcome_idx: u32,
) -> Result<u64, ErrorCode> {
    create_market_with_dispute_window(
        e,
        creator,
        description,
        options,
        deadline,
        resolution_deadline,
        oracle_config,
        tier,
        native_token,
        parent_id,
        parent_outcome_idx,
        None,
    )
}

pub fn create_market_with_dispute_window(
    e: &Env,
    creator: Address,
    description: String,
    options: Vec<String>,
    deadline: u64,
    resolution_deadline: u64,
    oracle_config: OracleConfig,
    tier: MarketTier,
    native_token: Address,
    parent_id: u64,
    parent_outcome_idx: u32,
    dispute_window_seconds: Option<u64>,
) -> Result<u64, ErrorCode> {
    creator.require_auth();

    // Issue #512: Check circuit breaker - prevent market creation during emergency pause
    crate::modules::circuit_breaker::require_not_paused_for_high_risk(e)?;

    // Issue #510: Validate market deadlines
    let current_time = e.ledger().timestamp();

    // end_time (deadline) must be strictly greater than current ledger time
    if deadline <= current_time {
        return Err(ErrorCode::InvalidTimeRange);
    }

    // end_time (resolution_deadline) must be strictly greater than start_time (deadline)
    if resolution_deadline <= deadline {
        return Err(ErrorCode::InvalidTimeRange);
    }

    // Enforce minimum deadline gap (24 hours = 86400 seconds)
    const MIN_DEADLINE_GAP: u64 = 86400;
    if resolution_deadline - deadline < MIN_DEADLINE_GAP {
        return Err(ErrorCode::InvalidTimeRange);
    }

    // Gas optimization: Limit number of outcomes to prevent excessive iteration
    if options.len() > crate::types::MAX_OUTCOMES_PER_MARKET {
        return Err(ErrorCode::TooManyOutcomes);
    }
    if options.len() < crate::types::MIN_OUTCOMES_PER_MARKET {
        return Err(ErrorCode::InsufficientOutcomes);
    }
    if description.len() > crate::types::MAX_DESCRIPTION_BYTES {
        return Err(ErrorCode::DescriptionTooLong);
    }
    for option in options.iter() {
        if option.len() == 0 || option.len() > crate::types::MAX_OPTION_BYTES {
            return Err(ErrorCode::InvalidOptionLength);
        }
    }

    // Issue #1714: settlement token must be allowlisted (once an allowlist is configured).
    if !is_token_allowed(e, &native_token) {
        return Err(ErrorCode::TokenNotAllowed);
    }

    // Issue #1715: reject bad oracle configs at creation instead of at resolution.
    validate_oracle_config(e, &oracle_config)?;

    // Validate parent market if this is a conditional market
    if parent_id > 0 {
        validate_parent_market(e, parent_id, parent_outcome_idx)?;

        // Issue #069: Conditional market inherits parent constraints.
        // The conditional market's deadline must not exceed the parent's resolution_deadline
        // to ensure the conditional market cannot outlive its parent context.
        let parent_market = get_market(e, parent_id).ok_or(ErrorCode::MarketNotFound)?;
        if deadline > parent_market.resolution_deadline {
            return Err(ErrorCode::DeadlinePassed);
        }
    }

    let reputation = get_creator_reputation(e, &creator);

    // Issue #070: Enforce tier access control — creator reputation must meet or exceed the
    // requested market tier.
    //
    // Tier requirements:
    //   Basic       — any reputation (None, Basic, Pro, Institutional)
    //   Pro         — requires Pro or Institutional reputation
    //   Institutional — requires Institutional reputation
    //
    // Upgrade path: admin calls set_creator_reputation() to elevate a creator's reputation.
    let tier_allowed = match &tier {
        MarketTier::Basic => true,
        MarketTier::Pro => matches!(
            reputation,
            CreatorReputation::Pro | CreatorReputation::Institutional
        ),
        MarketTier::Institutional => matches!(reputation, CreatorReputation::Institutional),
    };
    if !tier_allowed {
        return Err(ErrorCode::InsufficientReputation);
    }

    let creation_deposit = get_creation_deposit(e);
    let creation_fee = get_creation_fee(e);

    // Check if deposit is required based on reputation
    let deposit_required = !matches!(
        reputation,
        CreatorReputation::Pro | CreatorReputation::Institutional
    );

    let token_client = token::Client::new(e, &native_token);
    let balance = token_client.balance(&creator);

    // Calculate total amount needed (deposit + fee)
    let total_required = if deposit_required {
        creation_deposit
    } else {
        0
    } + creation_fee;

    if total_required > 0 && balance < total_required {
        return Err(ErrorCode::InsufficientDeposit);
    }

    // Collect creation fee to protocol treasury
    if creation_fee > 0 {
        let treasury = get_protocol_treasury(e);
        token_client.transfer(&creator, &treasury, &creation_fee);

        // Emit fee collection event, identifying both the token and the actual recipient
        crate::modules::events::emit_fee_collected(e, 0, native_token.clone(), treasury, creation_fee);
    }

    // Lock deposit if required
    if deposit_required && creation_deposit > 0 {
        token_client.transfer(&creator, &e.current_contract_address(), &creation_deposit);
    }

    let mut count: u64 = e
        .storage()
        .instance()
        .get(&DataKey::MarketCount)
        .unwrap_or(0);
    count += 1;

    let num_outcomes = options.len() as u32;
    let dispute_window =
        crate::modules::resolution::resolve_market_dispute_window(e, dispute_window_seconds)?;

    let market = Market {
        id: count,
        creator: creator.clone(),
        description,
        options,
        status: MarketStatus::Active,
        deadline,
        resolution_deadline,
        winning_outcome: None,
        oracle_config,
        total_staked: 0,
        payout_mode: crate::types::PayoutMode::Pull,
        tier,
        creation_deposit: if deposit_required {
            creation_deposit
        } else {
            0
        },
        parent_id,
        parent_outcome_idx,
        resolved_at: None,
        token_address: native_token,
        outcome_stakes: soroban_sdk::Map::new(e),
        pending_resolution_timestamp: None,
        dispute_snapshot_ledger: None,
        dispute_timestamp: None,
        winner_counts: soroban_sdk::Map::new(e),
        total_claimed: 0,
    };

    e.storage()
        .persistent()
        .set(&DataKey::Market(count), &market);
    e.storage()
        .persistent()
        .set(&DataKey::MarketDisputeWindow(count), &dispute_window);

    // Set initial TTL for the market data
    e.storage().persistent().extend_ttl(
        &DataKey::Market(count),
        TTL_LOW_THRESHOLD,
        TTL_HIGH_THRESHOLD,
    );
    e.storage().persistent().extend_ttl(
        &DataKey::MarketDisputeWindow(count),
        TTL_LOW_THRESHOLD,
        TTL_HIGH_THRESHOLD,
    );

    // Maintain status index so get_markets_by_status can probe O(limit) keys.
    e.storage()
        .persistent()
        .set(&DataKey::StatusIndex(count, MarketStatus::Active), &true);

    e.storage().instance().set(&DataKey::MarketCount, &count);

    // Emit standardized MarketCreated event
    // Topics: [MarketCreated, market_id, creator]
    crate::modules::events::emit_market_created(
        e,
        count,
        creator.clone(),
        market.description.clone(),
        num_outcomes,
        deadline,
    );

    Ok(count)
}

/// Validates that a conditional market's parent has resolved to the outcome
/// the conditional market depends on. Used both at market-creation time and
/// again at bet-placement time (bets::place_bet), since a parent's resolution
/// can only be checked, never assumed, once set at creation.
pub fn validate_parent_market(
    e: &Env,
    parent_id: u64,
    parent_outcome_idx: u32,
) -> Result<(), ErrorCode> {
    let parent_market = get_market(e, parent_id).ok_or(ErrorCode::MarketNotFound)?;

    // Parent must be resolved
    if parent_market.status != MarketStatus::Resolved {
        return Err(ErrorCode::ParentMarketNotResolved);
    }

    // Parent must have resolved to the required outcome
    let parent_winning_outcome = parent_market
        .winning_outcome
        .ok_or(ErrorCode::ParentMarketNotResolved)?;
    if parent_winning_outcome != parent_outcome_idx {
        return Err(ErrorCode::ParentMarketInvalidOutcome);
    }

    // Validate parent_outcome_idx is within parent's options range
    if parent_outcome_idx >= parent_market.options.len() {
        return Err(ErrorCode::InvalidOutcome);
    }

    Ok(())
}

/// Returns the amount currently staked on `outcome`.
pub fn get_outcome_stake(market: &Market, outcome: u32) -> i128 {
    market.outcome_stakes.get(outcome).unwrap_or(0)
}

/// Sets the amount staked on `outcome` to `amount`.
pub fn set_outcome_stake(market: &mut Market, outcome: u32, amount: i128) {
    market.outcome_stakes.set(outcome, amount);
}

/// Increments the unique-bettor count for `outcome` by one. Callers are
/// responsible for only invoking this on a bettor's first bet on that
/// outcome (see bets::place_bet), since winner_counts tracks unique
/// bettors per outcome, not total bet transactions.
pub fn increment_outcome_bet_count(market: &mut Market, outcome: u32) {
    let current_count = market.winner_counts.get(outcome).unwrap_or(0);
    market.winner_counts.set(outcome, current_count + 1);
}

pub fn get_market_dispute_window(e: &Env, market_id: u64) -> u64 {
    e.storage()
        .persistent()
        .get(&DataKey::MarketDisputeWindow(market_id))
        .unwrap_or_else(|| crate::modules::resolution::get_default_dispute_window(e))
}

pub fn get_market(e: &Env, id: u64) -> Option<Market> {
    e.storage().persistent().get(&DataKey::Market(id))
}

pub fn update_market(e: &Env, market: Market) {
    // Keep the status index in sync when the market's status changes.
    if let Some(old) = get_market(e, market.id) {
        update_status_index(e, market.id, &old.status, &market.status);
    }
    e.storage()
        .persistent()
        .set(&DataKey::Market(market.id), &market);
}

pub fn set_payout_mode(
    e: &Env,
    market_id: u64,
    mode: crate::types::PayoutMode,
) -> Result<(), ErrorCode> {
    let mut market = get_market(e, market_id).ok_or(ErrorCode::MarketNotFound)?;

    // Only allow changing payout mode before resolution
    if market.status == MarketStatus::Resolved {
        return Err(ErrorCode::MarketNotActive);
    }

    market.payout_mode = mode;
    update_market(e, market);

    Ok(())
}

// Gas-optimized market count for specific outcome
pub fn count_bets_for_outcome(e: &Env, market_id: u64, _outcome: u32) -> u32 {
    // This would need a separate index in production
    // For now, return estimate based on storage patterns
    let key = crate::modules::bets::DataKey::Bet(market_id, e.current_contract_address());
    if e.storage().persistent().has(&key) {
        1
    } else {
        0
    }
}

pub fn get_creator_reputation(e: &Env, creator: &Address) -> CreatorReputation {
    e.storage()
        .persistent()
        .get(&DataKey::CreatorReputation(creator.clone()))
        .unwrap_or(CreatorReputation::None)
}

pub fn set_creator_reputation(
    e: &Env,
    creator: Address,
    reputation: CreatorReputation,
) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    e.storage()
        .persistent()
        .set(&DataKey::CreatorReputation(creator), &reputation);
    Ok(())
}

/// Issue #1683: Upper bound for admin-configurable creation deposit / fee.
/// Guards against absurd values that would make market creation unusable.
pub const MAX_CREATION_AMOUNT: i128 = 1_000_000_000_000_000_000;

pub fn get_creation_deposit(e: &Env) -> i128 {
    e.storage()
        .persistent()
        .get(&ConfigKey::CreationDeposit)
        .unwrap_or(0)
}

pub fn set_creation_deposit(e: &Env, amount: i128) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    // Issue #1683: reject negative amounts (and amounts above the configured
    // upper bound) so a bad admin write cannot brick market creation.
    if amount < 0 || amount > MAX_CREATION_AMOUNT {
        return Err(ErrorCode::InvalidAmount);
    }
    e.storage()
        .persistent()
        .set(&ConfigKey::CreationDeposit, &amount);
    Ok(())
}

/// Issue #507: Get market creation fee (configurable by admin)
pub fn get_creation_fee(e: &Env) -> i128 {
    e.storage()
        .persistent()
        .get(&ConfigKey::CreationFee)
        .unwrap_or(0)
}

/// Issue #507: Set market creation fee (admin only)
pub fn set_creation_fee(e: &Env, amount: i128) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    // Issue #1683: reject negative amounts (and amounts above the configured
    // upper bound) so a bad admin write cannot brick market creation.
    if amount < 0 || amount > MAX_CREATION_AMOUNT {
        return Err(ErrorCode::InvalidAmount);
    }
    e.storage()
        .persistent()
        .set(&ConfigKey::CreationFee, &amount);
    Ok(())
}

/// Issue #507: Get protocol treasury address
pub fn get_protocol_treasury(e: &Env) -> Address {
    e.storage()
        .persistent()
        .get(&ConfigKey::ProtocolTreasury)
        .unwrap_or_else(|| e.current_contract_address())
}

/// Issue #507: Set protocol treasury address (admin only)
pub fn set_protocol_treasury(e: &Env, treasury: Address) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    e.storage()
        .persistent()
        .set(&ConfigKey::ProtocolTreasury, &treasury);
    Ok(())
}

pub fn release_creation_deposit(
    e: &Env,
    market_id: u64,
    native_token: Address,
) -> Result<(), ErrorCode> {
    let mut market = get_market(e, market_id).ok_or(ErrorCode::MarketNotFound)?;

    // Only the market creator may reclaim their own deposit
    market.creator.require_auth();

    // The deposit is reclaimable once the market reaches a terminal state:
    // either it resolved (creator's job is done) or it was cancelled (the
    // market never ran, so the creator should not forfeit the deposit).
    // This is intentionally independent of whether the creator placed a bet.
    if !matches!(
        market.status,
        MarketStatus::Resolved | MarketStatus::Cancelled
    ) {
        return Err(ErrorCode::MarketNotActive);
    }

    let deposit = market.creation_deposit;
    if deposit > 0 {
        // Checks-effects-interactions: zero and persist before transferring so
        // repeat calls cannot re-drain the deposit.
        market.creation_deposit = 0;
        update_market(e, market.clone());

        let token_client = token::Client::new(e, &native_token);
        token_client.transfer(&e.current_contract_address(), &market.creator, &deposit);
    }

    Ok(())
}

/// Bump TTL for market data to prevent state expiration
pub fn bump_market_ttl(e: &Env, market_id: u64) {
    e.storage().persistent().extend_ttl(
        &DataKey::Market(market_id),
        TTL_LOW_THRESHOLD,
        TTL_HIGH_THRESHOLD,
    );
    if let Some(market) = get_market(e, market_id) {
        extend_status_index_ttl(e, market_id, &market.status);
    }
}

/// Maximum number of markets returned per paginated query
pub const MAX_QUERY_LIMIT: u32 = 50;

/// Clamp a caller-supplied limit to [1, MAX_QUERY_LIMIT]
pub fn clamp_limit(limit: u32) -> u32 {
    limit.max(1).min(MAX_QUERY_LIMIT)
}

/// Prune (archive) a market that has been resolved and all prizes claimed
/// Can only be called 30 days after resolution
/// This is permissionless - anyone can prune expired markets
pub fn prune_market(e: &Env, market_id: u64) -> Result<(), ErrorCode> {
    let market = get_market(e, market_id).ok_or(ErrorCode::MarketNotFound)?;

    // Market must be resolved
    if market.status != MarketStatus::Resolved {
        return Err(ErrorCode::MarketNotActive);
    }

    // Check if 30 days have passed since resolution
    let resolved_at = market.resolved_at.ok_or(ErrorCode::MarketNotActive)?;
    let current_time = e.ledger().timestamp();

    if current_time < resolved_at + PRUNE_GRACE_PERIOD {
        return Err(ErrorCode::MarketNotActive);
    }

    // Archive the market ID for off-chain indexers
    crate::modules::event_archive::archive_market(e, market_id);

    // Clear all voting-state storage (votes, tallies, locked tokens/balances,
    // dispute voter registry) so disputed-and-resolved markets don't leave an
    // unbounded storage footprint behind after pruning.
    crate::modules::voting::prune_market_voting_state(e, market_id, market.options.len());

    // Remove status index entry before dropping the market record.
    e.storage()
        .persistent()
        .remove(&DataKey::StatusIndex(market_id, MarketStatus::Resolved));

    // Remove market from persistent storage
    e.storage().persistent().remove(&DataKey::Market(market_id));
    e.storage()
        .persistent()
        .remove(&DataKey::MarketDisputeWindow(market_id));

    // Emit pruning event
    crate::modules::events::emit_market_pruned(e, market_id, current_time);

    Ok(())
}

#[cfg(test)]
mod markets_prune_tests {
    use super::*;
    use crate::modules::voting;
    use crate::types::{LockedTokens, Vote};
    use soroban_sdk::{testutils::Address as _, testutils::Ledger as _, Map};

    /// Builds and stores a disputed-then-resolved market directly (bypassing the
    /// public create/dispute/resolve flow) with a voter's full voting-state
    /// footprint (Vote, VoteTally, LockedTokens, LockedBalance, DisputeVoters).
    fn seed_resolved_market_with_voting_state(e: &Env, market_id: u64, voter: &Address) {
        let market = Market {
            id: market_id,
            creator: Address::generate(e),
            description: String::from_str(e, "test market"),
            options: Vec::from_array(
                e,
                [String::from_str(e, "Yes"), String::from_str(e, "No")],
            ),
            status: MarketStatus::Resolved,
            deadline: 100,
            resolution_deadline: 200,
            winning_outcome: Some(0),
            oracle_config: OracleConfig {
                oracle_address: Address::generate(e),
                feed_id: String::from_str(e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
                min_responses: Some(1),
                max_staleness_seconds: 3600,
                max_confidence_bps: 100,
                strike_price: None,
            },
            total_staked: 0,
            payout_mode: crate::types::PayoutMode::Pull,
            tier: MarketTier::Basic,
            creation_deposit: 0,
            parent_id: 0,
            parent_outcome_idx: 0,
            resolved_at: Some(0),
            token_address: Address::generate(e),
            outcome_stakes: Map::new(e),
            pending_resolution_timestamp: None,
            dispute_snapshot_ledger: None,
            dispute_timestamp: Some(0),
            winner_counts: Map::new(e),
            total_claimed: 0,
        };
        e.storage().persistent().set(&DataKey::Market(market_id), &market);
        e.storage()
            .persistent()
            .set(&DataKey::StatusIndex(market_id, MarketStatus::Resolved), &true);

        // Seed the full voting-state footprint that `prune_market_voting_state`
        // is responsible for clearing.
        let voters = Vec::from_array(e, [voter.clone()]);
        e.storage()
            .persistent()
            .set(&voting::DataKey::DisputeVoters(market_id), &voters);
        e.storage().persistent().set(
            &voting::DataKey::Vote(market_id, voter.clone()),
            &Vote {
                market_id,
                voter: voter.clone(),
                outcome: 0,
                weight: 500,
            },
        );
        e.storage().persistent().set(
            &voting::DataKey::LockedTokens(market_id, voter.clone()),
            &LockedTokens {
                voter: voter.clone(),
                market_id,
                amount: 500,
                unlock_time: 0,
            },
        );
        e.storage()
            .persistent()
            .set(&voting::DataKey::LockedBalance(market_id, voter.clone()), &500i128);
        e.storage()
            .persistent()
            .set(&voting::DataKey::VoteTally(market_id, 0), &500i128);
    }

    #[test]
    fn prune_market_clears_voting_state() {
        let e = Env::default();
        let market_id = 1u64;
        let voter = Address::generate(&e);

        seed_resolved_market_with_voting_state(&e, market_id, &voter);

        // Advance past the prune grace period.
        e.ledger().set_timestamp(PRUNE_GRACE_PERIOD + 1);

        prune_market(&e, market_id).unwrap();

        assert!(!e
            .storage()
            .persistent()
            .has(&voting::DataKey::DisputeVoters(market_id)));
        assert!(!e
            .storage()
            .persistent()
            .has(&voting::DataKey::Vote(market_id, voter.clone())));
        assert!(!e
            .storage()
            .persistent()
            .has(&voting::DataKey::LockedTokens(market_id, voter.clone())));
        assert!(!e
            .storage()
            .persistent()
            .has(&voting::DataKey::LockedBalance(market_id, voter.clone())));
        assert!(!e
            .storage()
            .persistent()
            .has(&voting::DataKey::VoteTally(market_id, 0)));

        // The market record itself is gone too, as before this fix.
        assert!(get_market(&e, market_id).is_none());
    }

    // ---- Issue #1683: creation deposit / fee range validation ----

    fn setup_admin(e: &Env) -> Address {
        let admin = Address::generate(e);
        crate::modules::admin::set_admin(e, &admin).unwrap();
        admin
    }

    #[test]
    fn set_creation_deposit_rejects_negative() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        assert_eq!(
            set_creation_deposit(&e, -1),
            Err(ErrorCode::InvalidAmount)
        );
        assert_eq!(get_creation_deposit(&e), 0);
    }

    #[test]
    fn set_creation_deposit_rejects_above_upper_bound() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        assert_eq!(
            set_creation_deposit(&e, MAX_CREATION_AMOUNT + 1),
            Err(ErrorCode::InvalidAmount)
        );
        assert_eq!(get_creation_deposit(&e), 0);
    }

    #[test]
    fn set_creation_deposit_accepts_valid_amount() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        set_creation_deposit(&e, 500).unwrap();
        assert_eq!(get_creation_deposit(&e), 500);

        // Zero is a valid amount (disables the deposit).
        set_creation_deposit(&e, 0).unwrap();
        assert_eq!(get_creation_deposit(&e), 0);
    }

    #[test]
    fn set_creation_fee_rejects_negative() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        assert_eq!(set_creation_fee(&e, -1), Err(ErrorCode::InvalidAmount));
        assert_eq!(get_creation_fee(&e), 0);
    }

    #[test]
    fn set_creation_fee_rejects_above_upper_bound() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        assert_eq!(
            set_creation_fee(&e, MAX_CREATION_AMOUNT + 1),
            Err(ErrorCode::InvalidAmount)
        );
        assert_eq!(get_creation_fee(&e), 0);
    }

    #[test]
    fn set_creation_fee_accepts_valid_amount() {
        let e = Env::default();
        e.mock_all_auths();
        setup_admin(&e);

        set_creation_fee(&e, 250).unwrap();
        assert_eq!(get_creation_fee(&e), 250);

        set_creation_fee(&e, 0).unwrap();
        assert_eq!(get_creation_fee(&e), 0);
    }
}

/// Issue #2077: creation-validation and state-transition coverage for the
/// markets module.  Cases already exercised end-to-end in `markets_test.rs`
/// (basic creation, single-option rejection, too-many-outcomes) and
/// `markets_conditional_test.rs` (parent validation, tier access control) are
/// intentionally not repeated here.
#[cfg(test)]
mod markets_validation_tests {
    use super::*;
    use crate::modules::admin;
    use soroban_sdk::testutils::{Address as _, Ledger as _};

    fn setup(e: &Env) -> (Address, Address) {
        e.mock_all_auths();
        let admin_addr = Address::generate(e);
        admin::set_admin(e, &admin_addr).unwrap();
        e.storage().persistent().set(
            &ConfigKey::CircuitBreakerState,
            &crate::types::CircuitBreakerState::Closed,
        );
        (admin_addr, Address::generate(e))
    }

    fn oracle_config(e: &Env) -> OracleConfig {
        OracleConfig {
            oracle_address: Address::generate(e),
            feed_id: String::from_str(
                e,
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            ),
            min_responses: Some(1),
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
            strike_price: None,
        }
    }

    fn options(e: &Env) -> Vec<String> {
        Vec::from_array(
            e,
            [String::from_str(e, "Yes"), String::from_str(e, "No")],
        )
    }

    fn create(
        e: &Env,
        creator: &Address,
        token: &Address,
        deadline: u64,
        resolution_deadline: u64,
    ) -> Result<u64, ErrorCode> {
        create_market(
            e,
            creator.clone(),
            String::from_str(e, "Market"),
            options(e),
            deadline,
            resolution_deadline,
            oracle_config(e),
            MarketTier::Basic,
            token.clone(),
            0,
            0,
        )
    }

    fn market_count(e: &Env) -> u64 {
        e.storage().instance().get(&DataKey::MarketCount).unwrap_or(0)
    }

    // ---- creation validation ----

    #[test]
    fn create_market_rejects_deadline_in_the_past() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);
        e.ledger().set_timestamp(1_000);

        assert_eq!(
            create(&e, &creator, &token, 1_000, 200_000),
            Err(ErrorCode::InvalidTimeRange)
        );
        assert_eq!(market_count(&e), 0);
        assert!(get_market(&e, 1).is_none());
    }

    #[test]
    fn create_market_rejects_resolution_deadline_before_deadline() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        assert_eq!(
            create(&e, &creator, &token, 2_000, 1_500),
            Err(ErrorCode::InvalidTimeRange)
        );
        assert_eq!(market_count(&e), 0);
    }

    #[test]
    fn create_market_rejects_deadline_gap_below_minimum() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        // 24h minimum gap; one second short must be rejected.
        assert_eq!(
            create(&e, &creator, &token, 1_000, 1_000 + 86_399),
            Err(ErrorCode::InvalidTimeRange)
        );
        assert_eq!(market_count(&e), 0);
    }

    #[test]
    fn create_market_rejects_empty_option_label() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        let bad_options = Vec::from_array(
            &e,
            [String::from_str(&e, "Yes"), String::from_str(&e, "")],
        );
        assert_eq!(
            create_market(
                &e,
                creator,
                String::from_str(&e, "Market"),
                bad_options,
                1_000,
                200_000,
                oracle_config(&e),
                MarketTier::Basic,
                token,
                0,
                0,
            ),
            Err(ErrorCode::InvalidOptionLength)
        );
        assert_eq!(market_count(&e), 0);
    }

    #[test]
    fn create_market_rejects_oversized_description() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        let long = String::from_str(&e, &"a".repeat(crate::types::MAX_DESCRIPTION_BYTES as usize + 1));
        assert_eq!(
            create_market(
                &e,
                creator,
                long,
                options(&e),
                1_000,
                200_000,
                oracle_config(&e),
                MarketTier::Basic,
                token,
                0,
                0,
            ),
            Err(ErrorCode::DescriptionTooLong)
        );
        assert_eq!(market_count(&e), 0);
    }

    #[test]
    fn create_market_rejects_invalid_oracle_config() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        let mut cfg = oracle_config(&e);
        cfg.feed_id = String::from_str(&e, "not-a-feed-id");
        assert_eq!(
            create_market(
                &e,
                creator,
                String::from_str(&e, "Market"),
                options(&e),
                1_000,
                200_000,
                cfg,
                MarketTier::Basic,
                token,
                0,
                0,
            ),
            Err(ErrorCode::InvalidOracleConfig)
        );
        assert_eq!(market_count(&e), 0);
    }

    #[test]
    fn create_market_rejects_non_allowlisted_token() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let allowed = Address::generate(&e);
        let blocked = Address::generate(&e);
        add_allowed_token(&e, allowed.clone()).unwrap();

        assert_eq!(
            create(&e, &creator, &blocked, 1_000, 200_000),
            Err(ErrorCode::TokenNotAllowed)
        );
        assert_eq!(market_count(&e), 0);

        // The allowlisted token still succeeds and leaves exactly one market.
        assert_eq!(create(&e, &creator, &allowed, 1_000, 200_000), Ok(1));
        assert_eq!(market_count(&e), 1);
    }

    // ---- state transitions ----

    #[test]
    fn market_transitions_active_to_pending_to_resolved() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        let id = create(&e, &creator, &token, 1_000, 200_000).unwrap();
        let market = get_market(&e, id).unwrap();
        assert_eq!(market.status, MarketStatus::Active);
        assert!(has_status_index(&e, id, &MarketStatus::Active));

        // Active -> PendingResolution
        let mut market = market;
        market.status = MarketStatus::PendingResolution;
        market.winning_outcome = Some(0);
        market.pending_resolution_timestamp = Some(1_000);
        update_market(&e, market);

        assert_eq!(
            get_market(&e, id).unwrap().status,
            MarketStatus::PendingResolution
        );
        assert!(!has_status_index(&e, id, &MarketStatus::Active));
        assert!(has_status_index(&e, id, &MarketStatus::PendingResolution));

        // PendingResolution -> Resolved
        let mut market = get_market(&e, id).unwrap();
        market.status = MarketStatus::Resolved;
        market.resolved_at = Some(2_000);
        update_market(&e, market);

        let resolved = get_market(&e, id).unwrap();
        assert_eq!(resolved.status, MarketStatus::Resolved);
        assert_eq!(resolved.winning_outcome, Some(0));
        assert!(!has_status_index(&e, id, &MarketStatus::PendingResolution));
        assert!(has_status_index(&e, id, &MarketStatus::Resolved));
    }

    #[test]
    fn market_transitions_active_to_cancelled() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        let id = create(&e, &creator, &token, 1_000, 200_000).unwrap();

        let mut market = get_market(&e, id).unwrap();
        market.status = MarketStatus::Cancelled;
        update_market(&e, market);

        assert_eq!(get_market(&e, id).unwrap().status, MarketStatus::Cancelled);
        assert!(!has_status_index(&e, id, &MarketStatus::Active));
        assert!(has_status_index(&e, id, &MarketStatus::Cancelled));
    }

    #[test]
    fn rejected_creation_leaves_no_market_state_behind() {
        let e = Env::default();
        let (_, creator) = setup(&e);
        let token = Address::generate(&e);

        // A rejected creation must not bump the counter, write a market record,
        // or create a status-index entry.
        assert!(create(&e, &creator, &token, 1_000, 1_000).is_err());
        assert_eq!(market_count(&e), 0);
        assert!(get_market(&e, 1).is_none());
        assert!(!has_status_index(&e, 1, &MarketStatus::Active));
        assert!(!e
            .storage()
            .persistent()
            .has(&DataKey::MarketDisputeWindow(1)));
    }
}
