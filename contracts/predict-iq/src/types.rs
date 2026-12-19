use soroban_sdk::{contracttype, Address, BytesN, Map, String, Vec};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MarketStatus {
    Active,
    PendingResolution,
    Disputed,
    Resolved,
    Cancelled,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Market {
    pub id: u64,
    pub creator: Address,
    pub description: String,
    pub options: Vec<String>,
    pub status: MarketStatus,
    pub deadline: u64,
    pub resolution_deadline: u64,
    pub winning_outcome: Option<u32>,
    pub oracle_config: OracleConfig,
    pub total_staked: i128,
    pub payout_mode: PayoutMode, // New: determines push vs pull payouts
    pub tier: MarketTier,
    pub creation_deposit: i128,
    pub parent_id: u64,                 // 0 means no parent (independent market)
    pub parent_outcome_idx: u32,        // Required outcome of parent market
    pub resolved_at: Option<u64>,       // Timestamp when market was resolved (for TTL pruning)
    pub token_address: Address,         // Token used for betting
    pub outcome_stakes: Map<u32, i128>, // Stake per outcome
    pub pending_resolution_timestamp: Option<u64>, // Timestamp when resolution was initiated
    pub dispute_snapshot_ledger: Option<u32>, // Ledger sequence for snapshot voting
    pub dispute_timestamp: Option<u64>, // Timestamp when dispute was filed
    pub winner_counts: Map<u32, u32>,   // Unique bettor count per outcome
    pub total_claimed: i128,            // Total amount claimed by winners
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PayoutMode {
    Push, // Contract distributes to all winners (small markets)
    Pull, // Winners claim individually (large markets)
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MarketTier {
    Basic,
    Pro,
    Institutional,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CreatorReputation {
    None,
    Basic,
    Pro,
    Institutional,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bet {
    pub market_id: u64,
    pub bettor: Address,
    pub outcome: u32,
    pub amount: i128,
    pub fee_paid: i128,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Vote {
    pub market_id: u64,
    pub voter: Address,
    pub outcome: u32,
    pub weight: i128,
}

// Issue #1694: `amount` must always equal the voter's `LockedBalance` for the
// market. Vote revisions reuse the existing lock (transferring only the delta)
// and update this record in place instead of overwriting it with a fresh lock.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LockedTokens {
    pub voter: Address,
    pub market_id: u64,
    pub amount: i128,
    pub unlock_time: u64,
}

// Issue #1697: refundable bond posted by the address that files a dispute.
// The bond is returned if the dispute succeeds (the disputed outcome wins) and
// slashed to the treasury if the dispute fails.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DisputeBond {
    pub disputer: Address,
    pub amount: i128,
    pub filed_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OracleConfig {
    pub oracle_address: Address,
    pub feed_id: String,
    pub min_responses: Option<u32>, // Optimized: None defaults to 1
    pub max_staleness_seconds: u64, // Max age of price data in seconds
    pub max_confidence_bps: u64,    // Max confidence interval as basis points of price
    pub strike_price: Option<i64>,  // Strike price for outcome determination
}

// Gas optimization constants
pub const MAX_PUSH_PAYOUT_WINNERS: u32 = 50; // Threshold for switching to pull mode
pub const MAX_OUTCOMES_PER_MARKET: u32 = 100; // Limit to prevent excessive iteration
pub const MAX_DESCRIPTION_BYTES: u32 = 1024; // Bound ledger entry size/rent
pub const MAX_OPTION_BYTES: u32 = 128; // Bound per-outcome label size
pub const MIN_OUTCOMES_PER_MARKET: u32 = 2;
pub const CANCEL_OUTCOME_INDEX: u32 = u32::MAX; // Sentinel outcome for community cancel votes

// Dispute voting constants
// Issue #1693: votes are only accepted while the dispute voting window is open.
pub const VOTING_PERIOD_SECONDS: u64 = 72 * 60 * 60; // 72 hours
// Issue #1696: cap the per-market voter registry so prune_market_voting_state
// can iterate it in bounded batches.
pub const MAX_DISPUTE_VOTERS: u32 = 500;
// Number of voters processed per prune_market_voting_state invocation.
pub const VOTER_PRUNE_BATCH_SIZE: u32 = 50;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfigKey {
    /// Presence key: settlement token is allowed for new markets.
    AllowedToken(Address),
    /// Number of tokens on the allowlist (0 = allowlist not configured).
    AllowedTokenCount,
    Admin,
    MarketAdmin,
    FeeAdmin,
    GuardianAccount,
    BaseFee,
    CircuitBreakerState,
    CreationDeposit,
    CreationFee,
    ProtocolTreasury,
    GuardianSet,
    PendingUpgrade,
    PendingUpgradePassedAt,
    UpgradeVotes,
    TimelockDuration,
    PendingGuardianRemoval,
    PendingGuardianRemovalPassedAt,
    UpgradeRejectedAt(soroban_sdk::BytesN<32>),
    GovernanceToken,
    MaxPushPayoutWinners,
    DefaultDisputeWindow,
    MinDisputeWindow,
    MaxDisputeWindow,
    CircuitBreakerThreshold,
    PendingAdmin,
    PendingEmergencyPause,
    DisputeBond,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CircuitBreakerState {
    Closed,
    Open,
    HalfOpen,
    Paused, // Emergency pause state - blocks high-risk operations
}

// Governance and Upgrade Types
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Guardian {
    pub address: Address,
    pub voting_power: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingUpgrade {
    pub wasm_hash: soroban_sdk::BytesN<32>,
    pub initiated_at: u64,
    pub votes_for: Vec<Address>,
    pub votes_against: Vec<Address>,
}

// Constants for upgrade governance
pub const TIMELOCK_DURATION: u64 = 48 * 60 * 60; // 48 hours in seconds
pub const TIMELOCK_MIN_SECONDS: u64 = 24 * 60 * 60; // 24 hours minimum
pub const TIMELOCK_MAX_SECONDS: u64 = 7 * 24 * 3600; // 7 days maximum
pub const MAJORITY_THRESHOLD_PERCENT: u32 = 51; // 51% for majority
pub const UPGRADE_COOLDOWN_DURATION: u64 = 7 * 24 * 3600; // 7 days cooldown for rejected upgrades

// Governance stats type for vote counting
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpgradeVoteStats {
    pub votes_for: u32,
    pub votes_against: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingGuardianRemoval {
    pub target_guardian: Address,
    pub initiated_at: u64,
    pub votes_for: Vec<Address>,
    pub votes_against: Vec<Address>,
}

// Issue #1194: a guardian-removal proposal must not be able to sit forever
// while only accumulating "yes" votes — it expires and must be re-initiated.
pub const GUARDIAN_REMOVAL_VOTE_WINDOW: u64 = 7 * 24 * 3600; // 7 days

// TTL Management Constants (in ledgers, ~5 seconds per ledger)
pub const TTL_LOW_THRESHOLD: u32 = 17_280; // ~1 day (86400 seconds / 5)
pub const TTL_HIGH_THRESHOLD: u32 = 518_400; // ~30 days (2592000 seconds / 5)
pub const PRUNE_GRACE_PERIOD: u64 = 2_592_000; // 30 days in seconds

// Bet-specific TTL constants (longer duration for bet lifecycle)
pub const BET_TTL_LOW_THRESHOLD: u32 = 34_560; // ~2 days (172800 seconds / 5)
pub const BET_TTL_HIGH_THRESHOLD: u32 = 1_555_200; // ~180 days (13000000 seconds / 5)

// Governance TTL constants (same values, governance-specific aliases)
pub const GOV_TTL_LOW_THRESHOLD: u32 = TTL_LOW_THRESHOLD;
pub const GOV_TTL_HIGH_THRESHOLD: u32 = TTL_HIGH_THRESHOLD;

// Issue #1697: default refundable dispute bond (in token base units).
pub const DEFAULT_DISPUTE_BOND: i128 = 10_000_000; // 1 token at 7 decimals

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::{testutils::Address as _, Env, IntoVal, TryFromVal, Val};

    fn sample_oracle_config(e: &Env) -> OracleConfig {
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

    fn sample_market(e: &Env) -> Market {
        Market {
            id: 7,
            creator: Address::generate(e),
            description: String::from_str(e, "Will it rain?"),
            options: Vec::from_array(
                e,
                [String::from_str(e, "Yes"), String::from_str(e, "No")],
            ),
            status: MarketStatus::Active,
            deadline: 1_000,
            resolution_deadline: 2_000,
            winning_outcome: None,
            oracle_config: sample_oracle_config(e),
            total_staked: 0,
            payout_mode: PayoutMode::Push,
            tier: MarketTier::Basic,
            creation_deposit: 0,
            parent_id: 0,
            parent_outcome_idx: 0,
            resolved_at: None,
            token_address: Address::generate(e),
            outcome_stakes: Map::new(e),
            pending_resolution_timestamp: None,
            dispute_snapshot_ledger: None,
            dispute_timestamp: None,
            winner_counts: Map::new(e),
            total_claimed: 0,
        }
    }

    /// Round-trips a value through the Soroban `Val` encoding used for
    /// contract storage and cross-contract calls.
    fn round_trip<T>(e: &Env, value: &T) -> T
    where
        T: Clone + IntoVal<Env, Val> + TryFromVal<Env, Val>,
    {
        let val: Val = value.clone().into_val(e);
        T::try_from_val(e, &val).expect("value must decode back")
    }

    #[test]
    fn market_round_trips_through_val() {
        let e = Env::default();
        let market = sample_market(&e);
        assert_eq!(round_trip(&e, &market), market);
    }

    #[test]
    fn market_round_trips_with_populated_maps_and_options() {
        let e = Env::default();
        let mut market = sample_market(&e);
        market.status = MarketStatus::Resolved;
        market.winning_outcome = Some(1);
        market.resolved_at = Some(2_500);
        market.payout_mode = PayoutMode::Pull;
        market.tier = MarketTier::Institutional;
        market.total_staked = 5_000;
        market.total_claimed = 4_000;
        market.outcome_stakes.set(0, 2_000);
        market.outcome_stakes.set(1, 3_000);
        market.winner_counts.set(1, 4);
        market.parent_id = 3;
        market.parent_outcome_idx = 1;
        market.pending_resolution_timestamp = Some(2_100);
        market.dispute_snapshot_ledger = Some(42);
        market.dispute_timestamp = Some(2_200);

        assert_eq!(round_trip(&e, &market), market);
    }

    #[test]
    fn market_status_round_trips_all_variants() {
        let e = Env::default();
        for status in [
            MarketStatus::Active,
            MarketStatus::PendingResolution,
            MarketStatus::Disputed,
            MarketStatus::Resolved,
            MarketStatus::Cancelled,
        ] {
            assert_eq!(round_trip(&e, &status), status);
        }
    }

    #[test]
    fn payout_mode_and_tier_round_trip_all_variants() {
        let e = Env::default();
        for mode in [PayoutMode::Push, PayoutMode::Pull] {
            assert_eq!(round_trip(&e, &mode), mode);
        }
        for tier in [
            MarketTier::Basic,
            MarketTier::Pro,
            MarketTier::Institutional,
        ] {
            assert_eq!(round_trip(&e, &tier), tier);
        }
        for rep in [
            CreatorReputation::None,
            CreatorReputation::Basic,
            CreatorReputation::Pro,
            CreatorReputation::Institutional,
        ] {
            assert_eq!(round_trip(&e, &rep), rep);
        }
    }

    #[test]
    fn oracle_config_round_trips_with_optional_fields() {
        let e = Env::default();
        let cfg = sample_oracle_config(&e);
        assert_eq!(round_trip(&e, &cfg), cfg);

        let mut with_strike = cfg.clone();
        with_strike.min_responses = None;
        with_strike.strike_price = Some(-123_456);
        assert_eq!(round_trip(&e, &with_strike), with_strike);
    }

    #[test]
    fn bet_vote_and_locked_tokens_round_trip() {
        let e = Env::default();
        let bet = Bet {
            market_id: 1,
            bettor: Address::generate(&e),
            outcome: 0,
            amount: 1_000,
            fee_paid: 10,
        };
        assert_eq!(round_trip(&e, &bet), bet);

        let vote = Vote {
            market_id: 1,
            voter: Address::generate(&e),
            outcome: 1,
            weight: 500,
        };
        assert_eq!(round_trip(&e, &vote), vote);

        let locked = LockedTokens {
            voter: Address::generate(&e),
            market_id: 1,
            amount: 500,
            unlock_time: 9_999,
        };
        assert_eq!(round_trip(&e, &locked), locked);

        let bond = DisputeBond {
            disputer: Address::generate(&e),
            amount: DEFAULT_DISPUTE_BOND,
            filed_at: 1_234,
        };
        assert_eq!(round_trip(&e, &bond), bond);
    }

    #[test]
    fn governance_types_round_trip() {
        let e = Env::default();
        let guardian = Guardian {
            address: Address::generate(&e),
            voting_power: 3,
        };
        assert_eq!(round_trip(&e, &guardian), guardian);

        let stats = UpgradeVoteStats {
            votes_for: 2,
            votes_against: 1,
        };
        assert_eq!(round_trip(&e, &stats), stats);

        let pending = PendingUpgrade {
            wasm_hash: BytesN::from_array(&e, &[7u8; 32]),
            initiated_at: 100,
            votes_for: Vec::from_array(&e, [Address::generate(&e)]),
            votes_against: Vec::new(&e),
        };
        assert_eq!(round_trip(&e, &pending), pending);

        let removal = PendingGuardianRemoval {
            target_guardian: Address::generate(&e),
            initiated_at: 200,
            votes_for: Vec::new(&e),
            votes_against: Vec::new(&e),
        };
        assert_eq!(round_trip(&e, &removal), removal);
    }

    #[test]
    fn config_key_and_circuit_breaker_state_round_trip() {
        let e = Env::default();
        for key in [
            ConfigKey::Admin,
            ConfigKey::BaseFee,
            ConfigKey::CircuitBreakerState,
            ConfigKey::DisputeBond,
            ConfigKey::AllowedToken(Address::generate(&e)),
            ConfigKey::UpgradeRejectedAt(BytesN::from_array(&e, &[1u8; 32])),
        ] {
            assert_eq!(round_trip(&e, &key), key);
        }
        for state in [
            CircuitBreakerState::Closed,
            CircuitBreakerState::Open,
            CircuitBreakerState::HalfOpen,
            CircuitBreakerState::Paused,
        ] {
            assert_eq!(round_trip(&e, &state), state);
        }
    }

    #[test]
    fn market_defaults_are_empty_and_unset() {
        let e = Env::default();
        let market = sample_market(&e);

        assert_eq!(market.status, MarketStatus::Active);
        assert_eq!(market.winning_outcome, None);
        assert_eq!(market.resolved_at, None);
        assert_eq!(market.pending_resolution_timestamp, None);
        assert_eq!(market.dispute_snapshot_ledger, None);
        assert_eq!(market.dispute_timestamp, None);
        assert_eq!(market.parent_id, 0);
        assert_eq!(market.parent_outcome_idx, 0);
        assert_eq!(market.total_staked, 0);
        assert_eq!(market.total_claimed, 0);
        assert_eq!(market.creation_deposit, 0);
        assert_eq!(market.outcome_stakes.len(), 0);
        assert_eq!(market.winner_counts.len(), 0);
        assert_eq!(market.payout_mode, PayoutMode::Push);
        assert_eq!(market.tier, MarketTier::Basic);
    }

    #[test]
    fn oracle_config_defaults_are_empty_and_unset() {
        let e = Env::default();
        let cfg = sample_oracle_config(&e);
        assert_eq!(cfg.strike_price, None);
        assert_eq!(cfg.min_responses, Some(1));
    }

    #[test]
    fn outcome_count_validation_bounds() {
        let e = Env::default();
        let too_few = Vec::from_array(&e, [String::from_str(&e, "Yes")]);
        assert!(too_few.len() < MIN_OUTCOMES_PER_MARKET);

        let min_ok = Vec::from_array(
            &e,
            [String::from_str(&e, "Yes"), String::from_str(&e, "No")],
        );
        assert!(min_ok.len() >= MIN_OUTCOMES_PER_MARKET);
        assert!(min_ok.len() <= MAX_OUTCOMES_PER_MARKET);

        let mut too_many = Vec::new(&e);
        for _ in 0..=MAX_OUTCOMES_PER_MARKET {
            too_many.push_back(String::from_str(&e, "opt"));
        }
        assert!(too_many.len() > MAX_OUTCOMES_PER_MARKET);
    }

    #[test]
    fn description_and_option_length_validation_bounds() {
        let e = Env::default();
        let max_desc = String::from_str(&e, &"a".repeat(MAX_DESCRIPTION_BYTES as usize));
        assert_eq!(max_desc.len(), MAX_DESCRIPTION_BYTES);
        assert!(max_desc.len() <= MAX_DESCRIPTION_BYTES);

        let too_long_desc = String::from_str(&e, &"a".repeat(MAX_DESCRIPTION_BYTES as usize + 1));
        assert!(too_long_desc.len() > MAX_DESCRIPTION_BYTES);

        let empty_option = String::from_str(&e, "");
        assert_eq!(empty_option.len(), 0);

        let max_option = String::from_str(&e, &"b".repeat(MAX_OPTION_BYTES as usize));
        assert_eq!(max_option.len(), MAX_OPTION_BYTES);
        assert!(max_option.len() <= MAX_OPTION_BYTES);

        let too_long_option = String::from_str(&e, &"b".repeat(MAX_OPTION_BYTES as usize + 1));
        assert!(too_long_option.len() > MAX_OPTION_BYTES);
    }

    #[test]
    fn cancel_outcome_sentinel_is_out_of_range() {
        assert_eq!(CANCEL_OUTCOME_INDEX, u32::MAX);
        assert!(CANCEL_OUTCOME_INDEX >= MAX_OUTCOMES_PER_MARKET);
    }

    #[test]
    fn ttl_and_governance_constants_are_consistent() {
        assert_eq!(GOV_TTL_LOW_THRESHOLD, TTL_LOW_THRESHOLD);
        assert_eq!(GOV_TTL_HIGH_THRESHOLD, TTL_HIGH_THRESHOLD);
        assert!(TTL_LOW_THRESHOLD < TTL_HIGH_THRESHOLD);
        assert!(BET_TTL_LOW_THRESHOLD < BET_TTL_HIGH_THRESHOLD);
        assert!(TIMELOCK_MIN_SECONDS <= TIMELOCK_DURATION);
        assert!(TIMELOCK_DURATION <= TIMELOCK_MAX_SECONDS);
        assert!(MAJORITY_THRESHOLD_PERCENT > 50);
        assert!(DEFAULT_DISPUTE_BOND > 0);
    }
}
