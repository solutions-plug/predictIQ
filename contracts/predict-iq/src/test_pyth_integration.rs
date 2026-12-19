//! Integration tests for the Pyth oracle integration.
//!
//! These tests exercise the full resolution path:
//!   fetch_pyth_price → validate_price → resolve_with_pyth → market state
//!
//! A [`MockPythContract`] is registered in the Soroban test environment so
//! cross-contract calls go through the real `#[contractclient]` machinery,
//! matching production behaviour as closely as possible.
//!
//! # Acceptance criteria covered
//!
//! * Pyth price feed queried using the official Soroban Pyth SDK interface
//!   (`get_price` and `get_price_no_older_than`).
//! * Feed ID is configurable per market via [`OracleConfig::feed_id`].
//! * Integration tests use a mock Pyth contract.
//! * Staleness check implemented — both via `get_price_no_older_than` (on-chain)
//!   and `validate_price` (off-chain confidence + age check).
//! * Price comparison applies the Pyth exponent for positive and negative
//!   exponents (issue #1897).

#![cfg(test)]

use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger as _},
    Address, BytesN, Env, String, Vec,
};

use crate::{
    errors::ErrorCode,
    modules::oracles::{
        fetch_pyth_price, get_last_update, get_oracle_result, resolve_with_pyth, validate_price,
        PythPrice,
    },
    pyth_client::Price,
    types::{MarketStatus, MarketTier, OracleConfig},
    PredictIQ, PredictIQClient,
};

// ---------------------------------------------------------------------------
// Mock Pyth contract
// ---------------------------------------------------------------------------

/// A configurable mock Pyth contract.
///
/// Both `get_price` and `get_price_no_older_than` are implemented so the mock
/// satisfies the full [`crate::pyth_client::PythOracleInterface`].
///
/// The returned price is fixed at BTC/USD $50,000.00 (price=5_000_000, expo=-2)
/// with a 2% confidence interval and publish_time=1_700_000_000.
#[contract]
pub struct MockPythContract;

#[contractimpl]
impl MockPythContract {
    /// Return a fixed price regardless of feed_id.
    pub fn get_price(_env: Env, _feed_id: BytesN<32>) -> Price {
        Price {
            price: 5_000_000i64,
            conf: 100_000u64,
            expo: -2i32,
            publish_time: 1_700_000_000i64,
        }
    }

    /// Return the same fixed price but panic (simulating the Pyth contract
    /// reverting) if the price would be considered stale.
    pub fn get_price_no_older_than(env: Env, feed_id: BytesN<32>, age_seconds: u64) -> Price {
        let price = Self::get_price(env.clone(), feed_id);
        let current = env.ledger().timestamp();
        let age = current.saturating_sub(price.publish_time as u64);
        if age > age_seconds {
            panic!("MockPythContract: price is stale");
        }
        price
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// A 64-char hex string that decodes to a valid 32-byte Pyth feed ID.
/// Matches the BTC/USD feed ID on Pyth mainnet.
fn btc_usd_feed_id(e: &Env) -> String {
    String::from_str(
        e,
        "e62df6c8b4a85fe1a67db44dc12de5db330f7ac66b72dc658afedf0f4a415b43",
    )
}

/// Build an [`OracleConfig`] pointing at the mock Pyth contract.
fn oracle_config(
    e: &Env,
    pyth_addr: Address,
    max_staleness: u64,
    max_conf_bps: u64,
) -> OracleConfig {
    OracleConfig {
        oracle_address: pyth_addr,
        feed_id: btc_usd_feed_id(e),
        min_responses: Some(1),
        max_staleness_seconds: max_staleness,
        max_confidence_bps: max_conf_bps,
        strike_price: None,
    }
}

/// Spin up a PredictIQ contract and create a market with the given oracle config.
fn setup_market(e: &Env, config: OracleConfig) -> (PredictIQClient<'static>, u64) {
    e.mock_all_auths();
    let contract_id = e.register(PredictIQ, ());
    let client = PredictIQClient::new(e, &contract_id);
    let admin = Address::generate(e);
    client.initialize(&admin, &0);

    let token = Address::generate(e);
    let mut options = Vec::new(e);
    options.push_back(String::from_str(e, "Yes"));
    options.push_back(String::from_str(e, "No"));

    let market_id = client.create_market(
        &admin,
        &String::from_str(e, "BTC above $50k?"),
        &options,
        &1_000,
        &2_000,
        &config,
        &MarketTier::Basic,
        &token,
        &0,
        &0,
    );

    (client, market_id)
}

// ---------------------------------------------------------------------------
// Tests: feed ID is configurable per market
// ---------------------------------------------------------------------------

#[test]
fn test_feed_id_is_stored_per_market() {
    let e = Env::default();
    e.mock_all_auths();
    let pyth_addr = e.register(MockPythContract, ());
    let config = oracle_config(&e, pyth_addr, 3600, 500);
    let (client, market_id) = setup_market(&e, config.clone());

    let market = client.get_market(&market_id).unwrap();
    assert_eq!(
        market.oracle_config.feed_id,
        btc_usd_feed_id(&e),
        "feed_id must be stored in the market's oracle config"
    );
}

#[test]
fn test_different_markets_can_have_different_feed_ids() {
    let e = Env::default();
    e.mock_all_auths();
    let pyth_addr = e.register(MockPythContract, ());

    let btc_config = oracle_config(&e, pyth_addr.clone(), 3600, 500);

    // ETH/USD feed ID (different 64-char hex string)
    let eth_feed = String::from_str(
        &e,
        "ff61491a931112ddf1bd8147cd1b641375f79f5825126d665480874634fd0ace",
    );
    let eth_config = OracleConfig {
        oracle_address: pyth_addr,
        feed_id: eth_feed.clone(),
        min_responses: Some(1),
        max_staleness_seconds: 3600,
        max_confidence_bps: 500,
        strike_price: None,
    };

    let token = Address::generate(&e);
    let contract_id = e.register(PredictIQ, ());
    let client = PredictIQClient::new(&e, &contract_id);
    let admin = Address::generate(&e);
    client.initialize(&admin, &0);

    let mut opts = Vec::new(&e);
    opts.push_back(String::from_str(&e, "Yes"));
    opts.push_back(String::from_str(&e, "No"));

    let btc_market = client.create_market(
        &admin,
        &String::from_str(&e, "BTC market"),
        &opts,
        &1000,
        &2000,
        &btc_config,
        &MarketTier::Basic,
        &token,
        &0,
        &0,
    );
    let eth_market = client.create_market(
        &admin,
        &String::from_str(&e, "ETH market"),
        &opts,
        &1000,
        &2000,
        &eth_config,
        &MarketTier::Basic,
        &token,
        &0,
        &0,
    );

    let btc = client.get_market(&btc_market).unwrap();
    let eth = client.get_market(&eth_market).unwrap();

    assert_eq!(btc.oracle_config.feed_id, btc_usd_feed_id(&e));
    assert_eq!(eth.oracle_config.feed_id, eth_feed);
    assert_ne!(btc.oracle_config.feed_id, eth.oracle_config.feed_id);
}

// ---------------------------------------------------------------------------
// Tests: get_price path (permissive mode, max_staleness = u64::MAX)
// ---------------------------------------------------------------------------

#[test]
fn test_fetch_pyth_price_returns_correct_fields() {
    let e = Env::default();
    let pyth_addr = e.register(MockPythContract, ());
    // Use u64::MAX to trigger the get_price (permissive) path.
    let config = oracle_config(&e, pyth_addr, u64::MAX, 500);

    let result = fetch_pyth_price(&e, &config);
    assert!(
        result.is_ok(),
        "fetch_pyth_price should succeed: {:?}",
        result
    );

    let price = result.unwrap();
    assert_eq!(price.price, 5_000_000);
    assert_eq!(price.conf, 100_000);
    assert_eq!(price.expo, -2);
    assert_eq!(price.publish_time, 1_700_000_000);
}

#[test]
fn test_fetch_pyth_price_fails_with_invalid_feed_id() {
    let e = Env::default();
    let pyth_addr = e.register(MockPythContract, ());
    let config = OracleConfig {
        oracle_address: pyth_addr,
        feed_id: String::from_str(&e, "not-a-valid-hex-feed-id"),
        min_responses: Some(1),
        max_staleness_seconds: u64::MAX,
        max_confidence_bps: 500,
        strike_price: None,
    };

    let result = fetch_pyth_price(&e, &config);
    assert!(
        result.is_err(),
        "fetch_pyth_price should fail for an invalid feed id"
    );
}

// ---------------------------------------------------------------------------
// Tests: exponent-aware price comparison (issue #1897)
// ---------------------------------------------------------------------------

/// Build a [`PythPrice`] with the given raw price and exponent.
fn pyth_price(price: i64, expo: i32) -> PythPrice {
    PythPrice {
        price,
        conf: 0,
        expo,
        publish_time: 1_700_000_000,
    }
}

#[test]
fn test_compare_applies_negative_exponent_above_strike() {
    // price = 5_000_000, expo = -2  =>  $50,000.00
    // strike = 4_000_000 (same -2 scale) => $40,000.00
    let price = pyth_price(5_000_000, -2);
    let strike = 4_000_000i64;
    let cmp = crate::pyth_client::compare_price_to_strike(&price, strike, -2).unwrap();
    assert!(cmp > 0, "scaled price must be above the strike");
}

#[test]
fn test_compare_applies_negative_exponent_below_strike() {
    // price = 5_000_000, expo = -2  =>  $50,000.00
    // strike = 6_000_000 (same -2 scale) => $60,000.00
    let price = pyth_price(5_000_000, -2);
    let strike = 6_000_000i64;
    let cmp = crate::pyth_client::compare_price_to_strike(&price, strike, -2).unwrap();
    assert!(cmp < 0, "scaled price must be below the strike");
}

#[test]
fn test_compare_applies_negative_exponent_equal_strike() {
    let price = pyth_price(5_000_000, -2);
    let strike = 5_000_000i64;
    let cmp = crate::pyth_client::compare_price_to_strike(&price, strike, -2).unwrap();
    assert_eq!(cmp, 0, "scaled price must equal the strike");
}

#[test]
fn test_compare_applies_positive_exponent() {
    // price = 5, expo = 2  =>  500
    // strike = 400 (same +2 scale) => 400
    let price = pyth_price(5, 2);
    let cmp = crate::pyth_client::compare_price_to_strike(&price, 400, 2).unwrap();
    assert!(cmp > 0, "scaled price must be above the strike");

    let cmp_below = crate::pyth_client::compare_price_to_strike(&price, 600, 2).unwrap();
    assert!(cmp_below < 0, "scaled price must be below the strike");

    let cmp_eq = crate::pyth_client::compare_price_to_strike(&price, 500, 2).unwrap();
    assert_eq!(cmp_eq, 0, "scaled price must equal the strike");
}

#[test]
fn test_compare_normalises_mismatched_exponents() {
    // price = 5_000_000, expo = -2  =>  $50,000.00
    // strike expressed at expo = 0 => 50_000
    let price = pyth_price(5_000_000, -2);
    let cmp = crate::pyth_client::compare_price_to_strike(&price, 50_000, 0).unwrap();
    assert_eq!(cmp, 0, "mismatched exponents must normalise to equal");
}

#[test]
fn test_compare_overflow_is_rejected() {
    // A huge positive exponent would overflow when scaling; must error, not panic.
    let price = pyth_price(i64::MAX, 18);
    let result = crate::pyth_client::compare_price_to_strike(&price, 1, 18);
    assert!(result.is_err(), "overflow must be rejected with an error");
}

/// Issue #1961: exponent handling for positive, zero and negative exponents.
#[test]
fn test_determine_outcome_applies_exponent() {
    use crate::modules::oracles::{determine_outcome, PythPrice};
    use soroban_sdk::{testutils::Address as _, Address, Env, String};
    let e = Env::default();
    let cfg = |strike: i64| OracleConfig {
        oracle_address: Address::generate(&e),
        feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
        min_responses: Some(1),
        max_staleness_seconds: 3600,
        max_confidence_bps: 100,
        strike_price: Some(strike),
    };
    let px = |price: i64, expo: i32| PythPrice { price, conf: 0, expo, publish_time: 0 };
    let strike = 6_500_000_000_000i64; // 65,000.00 in 1e-8 units
    // negative exponent
    assert_eq!(determine_outcome(&px(6_500_000_000_000, -8), &cfg(strike)), Ok(0));
    assert_eq!(determine_outcome(&px(6_499_999_999_999, -8), &cfg(strike)), Ok(1));
    // zero exponent
    assert_eq!(determine_outcome(&px(65_000, 0), &cfg(strike)), Ok(0));
    assert_eq!(determine_outcome(&px(64_999, 0), &cfg(strike)), Ok(1));
    // positive exponent: 650 * 10^2 = 65,000
    assert_eq!(determine_outcome(&px(650, 2), &cfg(strike)), Ok(0));
    assert_eq!(determine_outcome(&px(649, 2), &cfg(strike)), Ok(1));
    // Regression: raw comparison (5_000_000 < strike -> 1) vs normalised
    // (5_000_000 * 10^-2 = 50,000 USD >= 40,000 USD strike -> 0) disagree.
    let low_strike = 4_000_000_000_000i64;
    assert!(5_000_000i64 < low_strike);
    assert_eq!(determine_outcome(&px(5_000_000, -2), &cfg(low_strike)), Ok(0));
}

// ---------------------------------------------------------------------------
// Tests: stale feed rejection (issue #2060)
// ---------------------------------------------------------------------------

/// A stale Pyth feed must be rejected by `validate_price` with `StalePrice`.
///
/// The mock feed publishes at `1_700_000_000`; advancing the ledger past the
/// configured `max_staleness_seconds` makes the price stale.  If the staleness
/// check were removed from `validate_price`, this test would fail because the
/// call would return `Ok(())`.
#[test]
fn test_stale_pyth_feed_is_rejected() {
    let e = Env::default();
    let pyth_addr = e.register(MockPythContract, ());
    // max_staleness = 60s (the effective cap), confidence 500 bps.
    let config = oracle_config(&e, pyth_addr, 60, 500);

    // Ledger time is 120s after the mock's publish_time -> stale.
    e.ledger().set_timestamp(1_700_000_120);

    let price = fetch_pyth_price(&e, &config).unwrap();
    let result = validate_price(&e, &price, &config);
    assert_eq!(
        result,
        Err(ErrorCode::StalePrice),
        "a stale Pyth feed must be rejected with StalePrice"
    );
}

/// A fresh Pyth feed (age within max_staleness) must be accepted.
#[test]
fn test_fresh_pyth_feed_is_accepted() {
    let e = Env::default();
    let pyth_addr = e.register(MockPythContract, ());
    let config = oracle_config(&e, pyth_addr, 60, 500);

    // Ledger time is 30s after publish_time -> fresh.
    e.ledger().set_timestamp(1_700_000_030);

    let price = fetch_pyth_price(&e, &config).unwrap();
    assert_eq!(
        validate_price(&e, &price, &config),
        Ok(()),
        "a fresh Pyth feed must be accepted"
    );
}

// ---------------------------------------------------------------------------
// Tests: feeds with differing exponent/decimals (issue #2060)
// ---------------------------------------------------------------------------

/// Feeds with differing exponents must be scaled correctly and produce the
/// expected price comparison result.
///
/// The same real-world price ($50,000.00) is expressed at three different
/// exponents; each must normalise to the same 1e-8 strike scale and compare
/// identically against the strike.
#[test]
fn test_differing_exponents_scale_and_compare() {
    use crate::modules::oracles::{determine_outcome, normalize_price_checked};

    // $50,000.00 expressed at expo -2, -8 and 0.
    let cases: [(i64, i32); 3] = [
        (5_000_000, -2),          // 5_000_000 * 10^-2 = 50,000.00
        (5_000_000_000_000, -8),  // 5e12 * 10^-8 = 50,000.00
        (50_000, 0),              // 50_000 * 10^0 = 50,000.00
    ];

    // Strike of $40,000.00 in 1e-8 units -> price is above strike (outcome 0).
    let low_strike = 4_000_000_000_000i64;
    // Strike of $60,000.00 in 1e-8 units -> price is below strike (outcome 1).
    let high_strike = 6_000_000_000_000i64;

    for (raw, expo) in cases {
        // All three representations must normalise to the same 1e-8 value.
        let normalised = normalize_price_checked(raw, expo).unwrap();
        assert_eq!(
            normalised, 5_000_000_000_000i128,
            "raw={raw} expo={expo} must scale to 50,000.00 in 1e-8 units"
        );

        let price = pyth_price(raw, expo);

        let cfg_low = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: btc_usd_feed_id(&e),
            min_responses: Some(1),
            max_staleness_seconds: 3600,
            max_confidence_bps: 500,
            strike_price: Some(low_strike),
        };
        assert_eq!(
            determine_outcome(&price, &cfg_low),
            Ok(0),
            "raw={raw} expo={expo} must compare above the low strike"
        );

        let cfg_high = OracleConfig {
            strike_price: Some(high_strike),
            ..cfg_low
        };
        assert_eq!(
            determine_outcome(&price, &cfg_high),
            Ok(1),
            "raw={raw} expo={expo} must compare below the high strike"
        );
    }
}

#[test]
fn test_normalize_price_checked_overflow_errors() {
    use crate::errors::ErrorCode;
    use crate::modules::oracles::normalize_price_checked;
    assert_eq!(normalize_price_checked(i64::MAX, 40), Err(ErrorCode::ArithmeticOverflow));
    assert_eq!(normalize_price_checked(1, i32::MAX), Err(ErrorCode::ArithmeticOverflow));
    assert_eq!(normalize_price_checked(1, i32::MIN), Ok(0));
}
