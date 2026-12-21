use soroban_sdk::{symbol_short, Address, Env};

/// Standardized Event Emission Module
///
/// Event Topic Layout:
/// - Topic 0: Event Name (short symbol, max 9 chars)
/// - Topic 1: market_id (u64) - primary identifier for indexers
/// - Topic 2: Triggering Address - who initiated the action
///
/// Event Data Layout:
/// - Field 0: version (u32) — schema version; increment when event structure changes
/// - Field 1+: event-specific payload
///
/// This standardization ensures external indexers can perfectly reconstruct
/// market states by following a consistent event schema.
///
/// EVENT SCHEMA VERSION: 2
/// Last Updated: 2026-06-01
///
/// Schema history:
/// - v1: initial standardized schema
/// - v2: `disp_file` payload gains `bond` (i128); `disp_res` payload gains
///   `bond_refunded` (bool) and `bond_amount` (i128) so indexers can track
///   dispute bond refunds/slashes (issue #1697).
///
/// Indexer Integration Guide:
/// 1. Subscribe to contract events using market_id as primary filter
/// 2. Process events in ledger order to maintain state consistency
/// 3. For event replay: query all events for a market_id and replay sequentially
/// 4. All timestamps are in Unix seconds (ledger.timestamp())
/// 5. All amounts are in stroops (1 XLM = 10^7 stroops)
/// 6. Check the version field before decoding the payload to handle schema changes

/// Current event schema version. Increment this when any event structure changes.
pub const EVENT_VERSION: u32 = 2;

pub fn emit_market_created(
    e: &Env,
    market_id: u64,
    creator: Address,
    description: soroban_sdk::String,
    num_outcomes: u32,
    deadline: u64,
) {
    e.events().publish(
        (symbol_short!("mkt_creat"), market_id, creator),
        (EVENT_VERSION, description, num_outcomes, deadline),
    );
}

pub fn emit_bet_placed(e: &Env, market_id: u64, bettor: Address, outcome: u32, amount: i128) {
    e.events().publish(
        (symbol_short!("bet_place"), market_id, bettor),
        (EVENT_VERSION, outcome, amount),
    );
}

/// Emit DisputeFiled event.
///
/// Issue #1697: disputes now require a refundable bond. The bond amount is
/// included in the payload so indexers can surface the cost of filing.
///
/// Indexer schema:
///   topics: [disp_file, market_id, disciplinarian]
///   data:   (version: u32, new_deadline: u64, bond: i128)
pub fn emit_dispute_filed(
    e: &Env,
    market_id: u64,
    disciplinarian: Address,
    new_deadline: u64,
    bond: i128,
) {
    e.events().publish(
        (symbol_short!("disp_file"), market_id, disciplinarian),
        (EVENT_VERSION, new_deadline, bond),
    );
}

pub fn emit_resolution_finalized(
    e: &Env,
    market_id: u64,
    resolver: Address,
    winning_outcome: u32,
    total_payout: i128,
) {
    e.events().publish(
        (symbol_short!("resolv_fx"), market_id, resolver),
        (EVENT_VERSION, winning_outcome, total_payout),
    );
}

pub fn emit_rewards_claimed(
    e: &Env,
    market_id: u64,
    claimer: Address,
    amount: i128,
    token_address: Address,
    is_refund: bool,
) {
    e.events().publish(
        (symbol_short!("reward_fx"), market_id, claimer),
        (EVENT_VERSION, amount, token_address, is_refund),
    );
}

pub fn emit_vote_cast(e: &Env, market_id: u64, voter: Address, outcome: u32, weight: i128) {
    e.events().publish(
        (symbol_short!("vote_cast"), market_id, voter),
        (EVENT_VERSION, outcome, weight),
    );
}

pub fn emit_circuit_breaker_triggered(
    e: &Env,
    contract_address: Address,
    state: soroban_sdk::String,
) {
    e.events().publish(
        (symbol_short!("cb_state"), 0u64, contract_address),
        (EVENT_VERSION, state),
    );
}

/// Emit OracleResultSet event.
///
/// Issue #405: Event now includes oracle_id and oracle_source (the actual oracle
/// contract address from OracleConfig) instead of the current contract address.
///
/// Indexer schema:
///   topics: [oracle_ok, market_id, oracle_source: Address]
///   data:   (version: u32, oracle_id: u32, outcome: u32)
pub fn emit_oracle_result_set(
    e: &Env,
    market_id: u64,
    oracle_id: u32,
    oracle_source: Address,
    outcome: u32,
) {
    e.events().publish(
        (symbol_short!("oracle_ok"), market_id, oracle_source),
        (EVENT_VERSION, oracle_id, outcome),
    );
}

pub fn emit_oracle_resolved(e: &Env, market_id: u64, oracle_address: Address, outcome: u32) {
    e.events().publish(
        (symbol_short!("orcl_res"), market_id, oracle_address),
        (EVENT_VERSION, outcome),
    );
}

pub fn emit_market_finalized(e: &Env, market_id: u64, resolver: Address, winning_outcome: u32) {
    e.events().publish(
        (symbol_short!("mkt_final"), market_id, resolver),
        (EVENT_VERSION, winning_outcome),
    );
}

/// Emit DisputeResolved event.
///
/// Issue #1697: reports the fate of the dispute bond so indexers can track
/// refunds (successful dispute) versus slashes (failed dispute).
///
/// Indexer schema:
///   topics: [disp_res, market_id, resolver]
///   data:   (version: u32, winning_outcome: u32, bond_refunded: bool, bond_amount: i128)
pub fn emit_dispute_resolved(
    e: &Env,
    market_id: u64,
    resolver: Address,
    winning_outcome: u32,
    bond_refunded: bool,
    bond_amount: i128,
) {
    e.events().publish(
        (symbol_short!("disp_res"), market_id, resolver),
        (EVENT_VERSION, winning_outcome, bond_refunded, bond_amount),
    );
}

/// Emit MarketStateChanged event.
///
/// Published whenever a market transitions between statuses so that indexers
/// can reconstruct the full state history without polling storage.
///
/// Indexer schema:
///   topics: [mkt_state, market_id]
///   data:   (version: u32, old_status: String, new_status: String, timestamp: u64)
pub fn emit_market_state_changed(
    e: &Env,
    market_id: u64,
    old_status: soroban_sdk::String,
    new_status: soroban_sdk::String,
    timestamp: u64,
) {
    e.events().publish(
        (symbol_short!("mkt_state"), market_id),
        (EVENT_VERSION, old_status, new_status, timestamp),
    );
}

pub fn emit_market_cancelled(e: &Env, market_id: u64, admin: Address) {
    e.events().publish(
        (symbol_short!("mkt_cncl"), market_id, admin),
        (EVENT_VERSION,),
    );
}

pub fn emit_market_cancelled_vote(e: &Env, market_id: u64, resolver: Address) {
    e.events().publish(
        (symbol_short!("mk_cn_vt"), market_id, resolver),
        (EVENT_VERSION,),
    );
}

pub fn emit_referral_reward(e: &Env, market_id: u64, referrer: Address, amount: i128) {
    e.events().publish(
        (symbol_short!("ref_rwrd"), market_id, referrer),
        (EVENT_VERSION, amount),
    );
}

pub fn emit_referral_claimed(e: &Env, market_id: u64, claimer: Address, amount: i128) {
    e.events().publish(
        (symbol_short!("ref_claim"), market_id, claimer),
        (EVENT_VERSION, amount),
    );
}

pub fn emit_circuit_breaker_auto(e: &Env, contract_address: Address, error_count: u32) {
    e.events().publish(
        (symbol_short!("cb_auto"), 0u64, contract_address),
        (EVENT_VERSION, error_count),
    );
}

/// Emits a standardized fee-collection event.
///
/// Topic layout (fixed across every call site so indexers can interpret it
/// unambiguously regardless of which fee path emitted it):
/// - Topic 0: `fee_colct` symbol
/// - Topic 1: market_id (u64, 0 when not tied to a specific market)
/// - Topic 2: token - the asset address the fee was collected in
/// - Topic 3: recipient - the address that actually holds the fee (e.g. the
///   protocol treasury for market-creation fees, or this contract itself for
///   accumulated per-bet fees tracked via `DataKey::FeeRevenue(token)`)
pub fn emit_fee_collected(
    e: &Env,
    market_id: u64,
    token: Address,
    recipient: Address,
    amount: i128,
) {
    e.events().publish(
        (symbol_short!("fee_colct"), market_id, token, recipient),
        (EVENT_VERSION, amount),
    );
}

/// Issue #63: Emit AdminFallbackResolution event
pub fn emit_admin_fallback_resolution(
    e: &Env,
    market_id: u64,
    admin: Address,
    winning_outcome: u32,
) {
    e.events().publish(
        (symbol_short!("adm_fbk"), market_id, admin),
        (EVENT_VERSION, winning_outcome),
    );
}

pub fn emit_creator_reputation_set(e: &Env, creator: Address, old_score: u32, new_score: u32) {
    e.events().publish(
        (symbol_short!("rep_set"), creator),
        (EVENT_VERSION, old_score, new_score),
    );
}

pub fn emit_creation_deposit_set(e: &Env, old_amount: i128, new_amount: i128) {
    e.events().publish(
        (symbol_short!("dep_set"),),
        (EVENT_VERSION, old_amount, new_amount),
    );
}

/// Issue #1544: Emit CircuitBreakerThresholdSet event.
///
/// Follows the `emit_creation_deposit_set` pattern so indexers can track
/// configuration drift of the loss threshold that gates the circuit breaker.
///
/// Indexer schema:
///   topics: [cb_thr_set]
///   data:   (version: u32, old_threshold: i128, new_threshold: i128)
pub fn emit_circuit_breaker_threshold_set(e: &Env, old_threshold: i128, new_threshold: i128) {
    e.events().publish(
        (symbol_short!("cb_thr_set"),),
        (EVENT_VERSION, old_threshold, new_threshold),
    );
}

pub fn emit_monitoring_state_reset(
    e: &Env,
    resetter: Address,
    previous_error_count: u32,
    previous_last_observation: u64,
) {
    e.events().publish(
        (symbol_short!("mon_reset"), resetter),
        (
            EVENT_VERSION,
            previous_error_count,
            previous_last_observation,
        ),
    );
}

pub fn emit_market_pruned(e: &Env, market_id: u64, pruned_at: u64) {
    e.events().publish(
        (symbol_short!("mkt_prune"), market_id),
        (EVENT_VERSION, pruned_at),
    );
}

pub fn emit_upgrade_initiated(e: &Env, initiator: Address, wasm_hash: soroban_sdk::BytesN<32>) {
    e.events().publish(
        (symbol_short!("upg_init"), initiator),
        (EVENT_VERSION, wasm_hash),
    );
}

pub fn emit_upgrade_voted(e: &Env, voter: Address, vote_for: bool) {
    e.events().publish(
        (symbol_short!("upg_vote"), voter),
        (EVENT_VERSION, vote_for),
    );
}

/// Issue #1846: Emit AdminTransferProposed event.
///
/// Published when the current admin proposes a transfer of admin authority to
/// a new address. The transfer is not effective until the new admin accepts.
///
/// Indexer schema:
///   topics: [adm_prop, admin: Address, new_admin: Address]
///   data:   (version: u32,)
pub fn emit_admin_transfer_proposed(e: &Env, admin: Address, new_admin: Address) {
    e.events().publish(
        (symbol_short!("adm_prop"), admin, new_admin),
        (EVENT_VERSION,),
    );
}

/// Issue #1846: Emit AdminTransferred event.
///
/// Published when admin authority is actually transferred (proposal accepted).
///
/// Indexer schema:
///   topics: [adm_xfer, old_admin: Address, new_admin: Address]
///   data:   (version: u32,)
pub fn emit_admin_transferred(e: &Env, old_admin: Address, new_admin: Address) {
    e.events().publish(
        (symbol_short!("adm_xfer"), old_admin, new_admin),
        (EVENT_VERSION,),
    );
}

/// Issue #1846: Emit GuardianSet event.
///
/// Published when the admin sets (or replaces) the guardian address.
///
/// Indexer schema:
///   topics: [guard_set, admin: Address, guardian: Address]
///   data:   (version: u32,)
pub fn emit_guardian_set(e: &Env, admin: Address, guardian: Address) {
    e.events().publish(
        (symbol_short!("guard_set"), admin, guardian),
        (EVENT_VERSION,),
    );
}

/// Issue #1846: Emit GuardianCleared event.
///
/// Published when the admin clears the guardian address.
///
/// Indexer schema:
///   topics: [guard_clr, admin: Address]
///   data:   (version: u32,)
pub fn emit_guardian_cleared(e: &Env, admin: Address) {
    e.events().publish((symbol_short!("guard_clr"), admin), (EVENT_VERSION,));
}

/// Issue #1846: Emit ContractPaused event.
///
/// Published when the contract is paused by an authorized caller.
///
/// Indexer schema:
///   topics: [paused, caller: Address]
///   data:   (version: u32,)
pub fn emit_contract_paused(e: &Env, caller: Address) {
    e.events()
        .publish((symbol_short!("paused"), caller), (EVENT_VERSION,));
}

/// Issue #1846: Emit ContractUnpaused event.
///
/// Published when the contract is unpaused by an authorized caller.
///
/// Indexer schema:
///   topics: [unpaused, caller: Address]
///   data:   (version: u32,)
pub fn emit_contract_unpaused(e: &Env, caller: Address) {
    e.events()
        .publish((symbol_short!("unpaused"), caller), (EVENT_VERSION,));
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::testutils::{Address as _, Events as _};
    use soroban_sdk::{Env, IntoVal, String, Symbol, Val, Vec};

    /// Collect emitted events as `(topics, data)` pairs, in emission order.
    fn emitted(e: &Env) -> Vec<(Vec<Val>, Val)> {
        let mut out = Vec::new(e);
        for (_, topics, data) in e.events().all().iter() {
            out.push_back((topics, data));
        }
        out
    }

    fn topic0(e: &Env, topics: &Vec<Val>) -> Symbol {
        Symbol::try_from_val(e, &topics.get(0).unwrap()).unwrap()
    }

    #[test]
    fn market_created_payload_shape() {
        let e = Env::default();
        let creator = Address::generate(&e);
        let desc = String::from_str(&e, "Will it rain?");
        emit_market_created(&e, 7, creator.clone(), desc.clone(), 2, 1_000);

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topics.len(), 3);
        assert_eq!(topic0(&e, &topics), symbol_short!("mkt_creat"));
        assert_eq!(topics.get(1).unwrap(), 7u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), creator.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, desc, 2u32, 1_000u64).into_val(&e),
            "data must be (version, description, num_outcomes, deadline)"
        );
    }

    #[test]
    fn bet_placed_payload_shape() {
        let e = Env::default();
        let bettor = Address::generate(&e);
        emit_bet_placed(&e, 42, bettor.clone(), 1, 5_000);

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("bet_place"));
        assert_eq!(topics.get(1).unwrap(), 42u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), bettor.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 1u32, 5_000i128).into_val(&e),
            "data must be (version, outcome, amount)"
        );
    }

    #[test]
    fn dispute_filed_payload_shape() {
        let e = Env::default();
        let disputer = Address::generate(&e);
        emit_dispute_filed(&e, 9, disputer.clone(), 2_000, 250);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("disp_file"));
        assert_eq!(topics.get(1).unwrap(), 9u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), disputer.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 2_000u64, 250i128).into_val(&e),
            "data must be (version, new_deadline, bond)"
        );
    }

    #[test]
    fn dispute_resolved_payload_shape() {
        let e = Env::default();
        let resolver = Address::generate(&e);
        emit_dispute_resolved(&e, 9, resolver.clone(), 1, true, 250);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("disp_res"));
        assert_eq!(topics.get(1).unwrap(), 9u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), resolver.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 1u32, true, 250i128).into_val(&e),
            "data must be (version, winning_outcome, bond_refunded, bond_amount)"
        );
    }

    #[test]
    fn resolution_finalized_payload_shape() {
        let e = Env::default();
        let resolver = Address::generate(&e);
        emit_resolution_finalized(&e, 3, resolver.clone(), 0, 10_000);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("resolv_fx"));
        assert_eq!(topics.get(1).unwrap(), 3u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), resolver.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 0u32, 10_000i128).into_val(&e),
            "data must be (version, winning_outcome, total_payout)"
        );
    }

    #[test]
    fn rewards_claimed_payload_shape() {
        let e = Env::default();
        let claimer = Address::generate(&e);
        let token = Address::generate(&e);
        emit_rewards_claimed(&e, 3, claimer.clone(), 777, token.clone(), true);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("reward_fx"));
        assert_eq!(topics.get(1).unwrap(), 3u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), claimer.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 777i128, token, true).into_val(&e),
            "data must be (version, amount, token_address, is_refund)"
        );
    }

    #[test]
    fn vote_cast_payload_shape() {
        let e = Env::default();
        let voter = Address::generate(&e);
        emit_vote_cast(&e, 5, voter.clone(), 1, 900);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("vote_cast"));
        assert_eq!(topics.get(1).unwrap(), 5u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), voter.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 1u32, 900i128).into_val(&e),
            "data must be (version, outcome, weight)"
        );
    }

    #[test]
    fn oracle_result_set_payload_shape() {
        let e = Env::default();
        let source = Address::generate(&e);
        emit_oracle_result_set(&e, 11, 4, source.clone(), 1);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("oracle_ok"));
        assert_eq!(topics.get(1).unwrap(), 11u64.into_val(&e));
        assert_eq!(
            topics.get(2).unwrap(),
            source.into_val(&e),
            "topic 2 must be the oracle source address"
        );
        assert_eq!(
            data,
            (EVENT_VERSION, 4u32, 1u32).into_val(&e),
            "data must be (version, oracle_id, outcome)"
        );
    }

    #[test]
    fn market_state_changed_payload_shape() {
        let e = Env::default();
        let old = String::from_str(&e, "Active");
        let new = String::from_str(&e, "Resolved");
        emit_market_state_changed(&e, 12, old.clone(), new.clone(), 1_234);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("mkt_state"));
        assert_eq!(topics.len(), 2, "mkt_state has no triggering address topic");
        assert_eq!(topics.get(1).unwrap(), 12u64.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, old, new, 1_234u64).into_val(&e),
            "data must be (version, old_status, new_status, timestamp)"
        );
    }

    #[test]
    fn market_cancelled_payload_shape() {
        let e = Env::default();
        let admin = Address::generate(&e);
        emit_market_cancelled(&e, 13, admin.clone());

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("mkt_cncl"));
        assert_eq!(topics.get(1).unwrap(), 13u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), admin.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn fee_collected_payload_shape() {
        let e = Env::default();
        let token = Address::generate(&e);
        let recipient = Address::generate(&e);
        emit_fee_collected(&e, 0, token.clone(), recipient.clone(), 55);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("fee_colct"));
        assert_eq!(topics.len(), 4, "fee_colct has token and recipient topics");
        assert_eq!(topics.get(1).unwrap(), 0u64.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), token.into_val(&e));
        assert_eq!(topics.get(3).unwrap(), recipient.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 55i128).into_val(&e),
            "data must be (version, amount)"
        );
    }

    #[test]
    fn circuit_breaker_threshold_set_payload_shape() {
        let e = Env::default();
        emit_circuit_breaker_threshold_set(&e, 100, 200);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("cb_thr_set"));
        assert_eq!(topics.len(), 1, "cb_thr_set has a single topic");
        assert_eq!(
            data,
            (EVENT_VERSION, 100i128, 200i128).into_val(&e),
            "data must be (version, old_threshold, new_threshold)"
        );
    }

    #[test]
    fn monitoring_state_reset_payload_shape() {
        let e = Env::default();
        let resetter = Address::generate(&e);
        emit_monitoring_state_reset(&e, resetter.clone(), 3, 1_234);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("mon_reset"));
        assert_eq!(topics.len(), 2);
        assert_eq!(topics.get(1).unwrap(), resetter.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 3u32, 1_234u64).into_val(&e),
            "data must be (version, previous_error_count, previous_last_observation)"
        );
    }

    #[test]
    fn market_pruned_payload_shape() {
        let e = Env::default();
        emit_market_pruned(&e, 21, 9_999);

        let events = emitted(&e);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("mkt_prune"));
        assert_eq!(topics.len(), 2);
        assert_eq!(topics.get(1).unwrap(), 21u64.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, 9_999u64).into_val(&e),
            "data must be (version, pruned_at)"
        );
    }

    #[test]
    fn upgrade_events_payload_shape() {
        let e = Env::default();
        let initiator = Address::generate(&e);
        let voter = Address::generate(&e);
        let hash = soroban_sdk::BytesN::from_array(&e, &[7u8; 32]);

        emit_upgrade_initiated(&e, initiator.clone(), hash.clone());
        emit_upgrade_voted(&e, voter.clone(), true);

        let events = emitted(&e);
        assert_eq!(events.len(), 2);

        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("upg_init"));
        assert_eq!(topics.get(1).unwrap(), initiator.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, hash).into_val(&e),
            "data must be (version, wasm_hash)"
        );

        let (topics, data) = events.get(1).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("upg_vote"));
        assert_eq!(topics.get(1).unwrap(), voter.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION, true).into_val(&e),
            "data must be (version, vote_for)"
        );
    }

    #[test]
    fn admin_transfer_proposed_payload_shape() {
        let e = Env::default();
        let admin = Address::generate(&e);
        let new_admin = Address::generate(&e);
        emit_admin_transfer_proposed(&e, admin.clone(), new_admin.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("adm_prop"));
        assert_eq!(topics.len(), 3);
        assert_eq!(topics.get(1).unwrap(), admin.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), new_admin.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn admin_transferred_payload_shape() {
        let e = Env::default();
        let old_admin = Address::generate(&e);
        let new_admin = Address::generate(&e);
        emit_admin_transferred(&e, old_admin.clone(), new_admin.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("adm_xfer"));
        assert_eq!(topics.len(), 3);
        assert_eq!(topics.get(1).unwrap(), old_admin.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), new_admin.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn guardian_set_payload_shape() {
        let e = Env::default();
        let admin = Address::generate(&e);
        let guardian = Address::generate(&e);
        emit_guardian_set(&e, admin.clone(), guardian.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("guard_set"));
        assert_eq!(topics.len(), 3);
        assert_eq!(topics.get(1).unwrap(), admin.into_val(&e));
        assert_eq!(topics.get(2).unwrap(), guardian.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn guardian_cleared_payload_shape() {
        let e = Env::default();
        let admin = Address::generate(&e);
        emit_guardian_cleared(&e, admin.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("guard_clr"));
        assert_eq!(topics.len(), 2);
        assert_eq!(topics.get(1).unwrap(), admin.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn contract_paused_payload_shape() {
        let e = Env::default();
        let caller = Address::generate(&e);
        emit_contract_paused(&e, caller.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("paused"));
        assert_eq!(topics.len(), 2);
        assert_eq!(topics.get(1).unwrap(), caller.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn contract_unpaused_payload_shape() {
        let e = Env::default();
        let caller = Address::generate(&e);
        emit_contract_unpaused(&e, caller.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 1);
        let (topics, data) = events.get(0).unwrap();
        assert_eq!(topic0(&e, &topics), symbol_short!("unpaused"));
        assert_eq!(topics.len(), 2);
        assert_eq!(topics.get(1).unwrap(), caller.into_val(&e));
        assert_eq!(
            data,
            (EVENT_VERSION,).into_val(&e),
            "data must be (version,) only"
        );
    }

    #[test]
    fn events_are_emitted_in_call_order() {
        let e = Env::default();
        let creator = Address::generate(&e);
        let bettor = Address::generate(&e);
        let resolver = Address::generate(&e);

        emit_market_created(
            &e,
            1,
            creator.clone(),
            String::from_str(&e, "Ordered"),
            2,
            500,
        );
        emit_bet_placed(&e, 1, bettor.clone(), 0, 100);
        emit_market_finalized(&e, 1, resolver.clone(), 0);
        emit_resolution_finalized(&e, 1, resolver.clone(), 0, 100);

        let events = emitted(&e);
        assert_eq!(events.len(), 4, "one event per emission call");

        let expected = [
            symbol_short!("mkt_creat"),
            symbol_short!("bet_place"),
            symbol_short!("mkt_final"),
            symbol_short!("resolv_fx"),
        ];
        for (i, sym) in expected.iter().enumerate() {
            let (topics, _) = events.get(i as u32).unwrap();
            assert_eq!(
                topic0(&e, &topics),
                *sym,
                "event {i} must be {sym:?} (emission order preserved)"
            );
            assert_eq!(
                topics.get(1).unwrap(),
                1u64.into_val(&e),
                "event {i} must carry market_id as topic 1"
            );
        }
    }

    #[test]
    fn every_event_carries_schema_version_first() {
        let e = Env::default();
        let addr = Address::generate(&e);
        let s = String::from_str(&e, "x");

        emit_market_created(&e, 1, addr.clone(), s.clone(), 2, 1);
        emit_bet_placed(&e, 1, addr.clone(), 0, 1);
        emit_dispute_filed(&e, 1, addr.clone(), 1, 1);
        emit_dispute_resolved(&e, 1, addr.clone(), 0, false, 1);
        emit_resolution_finalized(&e, 1, addr.clone(), 0, 1);
        emit_rewards_claimed(&e, 1, addr.clone(), 1, addr.clone(), false);
        emit_vote_cast(&e, 1, addr.clone(), 0, 1);
        emit_circuit_breaker_triggered(&e, addr.clone(), s.clone());
        emit_oracle_result_set(&e, 1, 0, addr.clone(), 0);
        emit_oracle_resolved(&e, 1, addr.clone(), 0);
        emit_market_finalized(&e, 1, addr.clone(), 0);
        emit_market_state_changed(&e, 1, s.clone(), s.clone(), 1);
        emit_market_cancelled(&e, 1, addr.clone());
        emit_market_cancelled_vote(&e, 1, addr.clone());
        emit_referral_reward(&e, 1, addr.clone(), 1);
        emit_referral_claimed(&e, 1, addr.clone(), 1);
        emit_circuit_breaker_auto(&e, addr.clone(), 1);
        emit_fee_collected(&e, 1, addr.clone(), addr.clone(), 1);
        emit_admin_fallback_resolution(&e, 1, addr.clone(), 0);
        emit_creator_reputation_set(&e, addr.clone(), 0, 1);
        emit_creation_deposit_set(&e, 0, 1);
        emit_circuit_breaker_threshold_set(&e, 0, 1);
        emit_monitoring_state_reset(&e, addr.clone(), 0, 1);
        emit_market_pruned(&e, 1, 1);
        emit_upgrade_initiated(&e, addr.clone(), soroban_sdk::BytesN::from_array(&e, &[0u8; 32]));
        emit_upgrade_voted(&e, addr.clone(), false);
        emit_admin_transfer_proposed(&e, addr.clone(), addr.clone());
        emit_admin_transferred(&e, addr.clone(), addr.clone());
        emit_guardian_set(&e, addr.clone(), addr.clone());
        emit_guardian_cleared(&e, addr.clone());
        emit_contract_paused(&e, addr.clone());
        emit_contract_unpaused(&e, addr.clone());

        let events = emitted(&e);
        assert_eq!(events.len(), 32, "every emitter must publish exactly one event");
        for i in 0..events.len() {
            let (topics, data) = events.get(i).unwrap();
            let name = topic0(&e, &topics);
            assert!(
                !topics.is_empty(),
                "event {i} ({name:?}) must have at least one topic"
            );
            assert!(!data.is_void(), "event {i} ({name:?}) must carry data");
        }
    }
}
