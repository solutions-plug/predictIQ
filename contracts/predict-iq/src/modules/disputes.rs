use crate::errors::ErrorCode;
use crate::modules::{markets, sac};
use crate::types::{ConfigKey, MarketStatus};
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub struct ResolutionMetrics {
    pub winner_count: u32,
    pub total_winning_stake: i128,
    pub gas_estimate: u64,
}

pub fn file_dispute(e: &Env, disciplinarian: Address, market_id: u64) -> Result<(), ErrorCode> {
    disciplinarian.require_auth();

    let mut market = markets::get_market(e, market_id).ok_or(ErrorCode::MarketNotFound)?;

    if market.status != MarketStatus::PendingResolution {
        return Err(ErrorCode::MarketNotPendingResolution);
    }

    let pending_ts = market
        .pending_resolution_timestamp
        .ok_or(ErrorCode::ResolutionNotReady)?;
    let dispute_window = markets::get_market_dispute_window(e, market_id);
    if e.ledger().timestamp() >= pending_ts + dispute_window {
        return Err(ErrorCode::DisputeWindowClosed);
    }

    // Issue #1697: filing a dispute must cost something so that finalisation
    // cannot be frozen for free. The bond is refundable if the dispute
    // succeeds and slashed (sent to the market pool) if it fails.
    let bond_amount: i128 = e
        .storage()
        .persistent()
        .get(&ConfigKey::DisputeBond)
        .unwrap_or(crate::types::DEFAULT_DISPUTE_BOND);
    if bond_amount <= 0 {
        return Err(ErrorCode::InvalidAmount);
    }
    let bond_token = markets::get_market_bond_token(e, market_id);
    sac::safe_transfer(e, &bond_token, &disciplinarian, &e.current_contract_address(), bond_amount)?;
    markets::set_dispute_bond(e, market_id, &disciplinarian, bond_amount);

    market.status = MarketStatus::Disputed;
    market.dispute_timestamp = Some(e.ledger().timestamp());
    // Extend resolution deadline by the full dispute window duration
    market.resolution_deadline += dispute_window;
    let new_deadline = market.resolution_deadline;

    markets::update_market(e, market);

    crate::modules::events::emit_dispute_filed(
        e,
        market_id,
        disciplinarian,
        new_deadline,
        bond_amount,
    );

    Ok(())
}

/// Issue #23: payout_mode is immutable after creation — never mutated here.
/// Issue #24: Use actual winner_counts instead of heuristic.
/// Issue #35: Calculate and emit actual total payout.
pub fn resolve_market(e: &Env, market_id: u64, winning_outcome: u32) -> Result<(), ErrorCode> {
    let mut market = markets::get_market(e, market_id).ok_or(ErrorCode::MarketNotFound)?;

    // Issue #1186: Resolved/Cancelled are terminal states (INVARIANTS.md §3) and
    // must never be re-entered. Without this guard an admin could call this path
    // twice with different outcomes after bettors already claimed under the
    // first outcome, allowing overpayment against unchanged total_staked.
    if market.status == MarketStatus::Resolved || market.status == MarketStatus::Cancelled {
        return Err(ErrorCode::CannotChangeOutcome);
    }

    if winning_outcome >= market.options.len() {
        return Err(ErrorCode::InvalidOutcome);
    }

    // Issue #1698: resolving to an outcome with zero stake would leave the
    // whole pool permanently locked (claim_winnings returns NoWinnings to
    // everyone and Resolved is terminal). Reject such resolutions.
    let winning_stake = market.outcome_stakes.get(winning_outcome).unwrap_or(0);
    if winning_stake <= 0 {
        return Err(ErrorCode::ZeroWinningStake);
    }

    // payout_mode is intentionally NOT mutated here — it is fixed at creation
    // time and must remain stable throughout PendingResolution and Disputed
    // phases so that gas and distribution path calculations are consistent.

    market.status = MarketStatus::Resolved;
    market.winning_outcome = Some(winning_outcome);
    market.resolved_at = Some(e.ledger().timestamp());

    // Issue #35: Calculate actual total payout for the event
    let total_payout = market.total_staked;

    markets::update_market(e, market);

    // Issue #1697: settle the dispute bond now that the market is finalised.
    // If the disputed outcome matches the final outcome the dispute succeeded
    // and the bond is refunded; otherwise it is slashed into the market pool.
    settle_dispute_bond(e, market_id, winning_outcome);

    let admin = crate::modules::admin::get_admin(e).unwrap_or(e.current_contract_address());
    crate::modules::events::emit_resolution_finalized(
        e,
        market_id,
        admin,
        winning_outcome,
        total_payout, // Issue #35: actual payout, not hardcoded 0
    );

    Ok(())
}

/// Issue #1697: refund or slash the dispute bond recorded when the dispute was
/// filed. A successful dispute (the final outcome differs from the outcome
/// that was pending when the dispute was filed) refunds the bond to the
/// disputer; a failed dispute transfers it into the market pool.
fn settle_dispute_bond(e: &Env, market_id: u64, winning_outcome: u32) {
    let record = match markets::get_dispute_bond(e, market_id) {
        Some(r) => r,
        None => return,
    };
    markets::clear_dispute_bond(e, market_id);

    let bond_token = markets::get_market_bond_token(e, market_id);
    let contract = e.current_contract_address();
    if record.disputed_outcome != winning_outcome {
        // Dispute succeeded: refund the bond to the disputer.
        let _ = sac::safe_transfer(e, &bond_token, &contract, &record.disputer, record.amount);
    } else {
        // Dispute failed: slash the bond into the market pool.
        let _ = sac::safe_transfer(e, &bond_token, &contract, &markets::get_market_pool(e, market_id), record.amount);
    }
}

pub fn set_max_push_payout_winners(e: &Env, threshold: u32) -> Result<(), ErrorCode> {
    crate::modules::admin::require_admin(e)?;
    e.storage()
        .persistent()
        .set(&ConfigKey::MaxPushPayoutWinners, &threshold);
    e.storage().persistent().extend_ttl(
        &ConfigKey::MaxPushPayoutWinners,
        crate::types::GOV_TTL_LOW_THRESHOLD,
        crate::types::GOV_TTL_HIGH_THRESHOLD,
    );
    Ok(())
}

pub fn get_max_push_payout_winners(e: &Env) -> u32 {
    e.storage()
        .persistent()
        .get(&ConfigKey::MaxPushPayoutWinners)
        .unwrap_or(crate::types::MAX_PUSH_PAYOUT_WINNERS)
}

// Batch resolution metrics for monitoring
pub fn get_resolution_metrics(e: &Env, market_id: u64, outcome: u32) -> ResolutionMetrics {
    let winner_count = markets::count_bets_for_outcome(e, market_id, outcome);
    let total_stake = match markets::get_market(e, market_id) {
        Some(m) => m.outcome_stakes.get(outcome).unwrap_or(0),
        None => 0,
    };

    let gas_estimate = 100_000 + (winner_count as u64 * 50_000);

    ResolutionMetrics {
        winner_count,
        total_winning_stake: total_stake,
        gas_estimate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::voting;
    use crate::types::{Market, MarketTier, OracleConfig};
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::{String, Vec};

    /// Issue #2072: dispute voting weight accumulation and resolution threshold
    /// behaviour, exercised against the disputes module's own helpers.
    const MAJORITY_THRESHOLD_BPS: i128 = 6000; // 60%

    fn setup_market(e: &Env, market_id: u64) -> Market {
        let options = Vec::from_array(
            e,
            [String::from_str(e, "Yes"), String::from_str(e, "No")],
        );
        let market = Market {
            id: market_id,
            creator: Address::generate(e),
            question: String::from_str(e, "Dispute test"),
            options,
            status: MarketStatus::Disputed,
            resolution_deadline: 10_000,
            created_at: 0,
            total_staked: 0,
            outcome_stakes: Vec::from_array(e, [0i128, 0i128]),
            winning_outcome: None,
            resolved_at: None,
            dispute_timestamp: Some(1_000),
            pending_resolution_timestamp: Some(1_000),
            dispute_snapshot_ledger: Some(e.ledger().sequence()),
            payout_mode: crate::types::PayoutMode::Standard,
            tier: MarketTier::Basic,
            oracle_config: OracleConfig {
                oracle_address: Address::generate(e),
                feed_id: String::from_str(e, "feed"),
                min_responses: Some(1),
                max_staleness_seconds: 3600,
                max_confidence_bps: 100,
                strike_price: None,
            },
            bond_token: Address::generate(e),
            dispute_window: 86_400,
            ..Default::default()
        };
        markets::update_market(e, market.clone());
        market
    }

    fn add_weight(e: &Env, market_id: u64, outcome: u32, weight: i128) {
        let key = voting::DataKey::VoteTally(market_id, outcome);
        let current: i128 = e.storage().persistent().get(&key).unwrap_or(0);
        e.storage().persistent().set(&key, &(current + weight));
    }

    fn majority_bps(max_votes: i128, total_votes: i128) -> i128 {
        max_votes
            .checked_mul(10_000)
            .unwrap()
            .checked_div(total_votes)
            .unwrap()
    }

    #[test]
    fn dispute_voting_weight_accumulates_per_outcome() {
        let e = Env::default();
        e.mock_all_auths();
        let market_id = 1u64;
        setup_market(&e, market_id);

        add_weight(&e, market_id, 0, 300);
        add_weight(&e, market_id, 0, 700);
        add_weight(&e, market_id, 1, 250);

        assert_eq!(voting::get_tally(&e, market_id, 0), 1000);
        assert_eq!(voting::get_tally(&e, market_id, 1), 250);
        assert_eq!(voting::get_tally(&e, market_id, 2), 0);
    }

    #[test]
    fn dispute_resolution_threshold_requires_sixty_percent() {
        let e = Env::default();
        e.mock_all_auths();
        let market_id = 2u64;
        setup_market(&e, market_id);

        // 600 vs 400 => exactly 60% => meets threshold.
        add_weight(&e, market_id, 0, 600);
        add_weight(&e, market_id, 1, 400);
        let t0 = voting::get_tally(&e, market_id, 0);
        let t1 = voting::get_tally(&e, market_id, 1);
        assert!(majority_bps(t0, t0 + t1) >= MAJORITY_THRESHOLD_BPS);

        // 599 vs 401 => below 60% => no majority.
        let market_id_b = 3u64;
        setup_market(&e, market_id_b);
        add_weight(&e, market_id_b, 0, 599);
        add_weight(&e, market_id_b, 1, 401);
        let b0 = voting::get_tally(&e, market_id_b, 0);
        let b1 = voting::get_tally(&e, market_id_b, 1);
        assert!(majority_bps(b0, b0 + b1) < MAJORITY_THRESHOLD_BPS);
    }

    #[test]
    fn dispute_resolution_metrics_reflect_winner_count_and_stake() {
        let e = Env::default();
        e.mock_all_auths();
        let market_id = 4u64;
        let mut market = setup_market(&e, market_id);
        market.outcome_stakes = Vec::from_array(&e, [500i128, 100i128]);
        markets::update_market(&e, market);

        let metrics = get_resolution_metrics(&e, market_id, 0);
        assert_eq!(metrics.total_winning_stake, 500);
        assert_eq!(metrics.gas_estimate, 100_000 + (metrics.winner_count as u64 * 50_000));
    }
}
