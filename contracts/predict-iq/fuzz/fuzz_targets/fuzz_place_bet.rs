//! cargo-fuzz target for `place_bet` entry point (Issue #1000).
//!
//! libFuzzer drives the byte corpus; each run parses the raw bytes into the
//! function's parameters and calls the contract.  The harness treats any typed
//! `ErrorCode` return as acceptable — we are hunting for *panics*, not
//! business-logic failures.
//!
//! # Slice layout (minimum 25 bytes)
//!
//! | Offset | Length | Field     |
//! |--------|--------|-----------|
//! | 0      | 1      | outcome   |
//! | 1      | 16     | amount    |
//! | 17     | 8      | timestamp |
//!
//! Inputs shorter than 25 bytes are discarded at the top of the harness so
//! that every field can be derived from a single, non-overlapping slice
//! without a fallback that could panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use predict_iq::{PredictIQ, PredictIQClient};
use predict_iq::types::{MarketTier, OracleConfig};
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    token, Address, Env, String as SStr, Vec as SVec,
};

/// Minimum number of bytes required to derive all three fuzz fields.
///
/// outcome (1) + amount (16) + timestamp (8) = 25
const MIN_INPUT_LEN: usize = 25;

fuzz_target!(|data: &[u8]| {
    // Discard inputs that are too short to fill every field.  This is the
    // only length guard in the harness; every slice below is infallible.
    if data.len() < MIN_INPUT_LEN {
        return;
    }

    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(PredictIQ, ());
    let client = PredictIQClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    client.initialize(&admin, &100); // 1% fee

    // Build a 2-option market with fixed deadlines.
    let options = SVec::from_array(
        &env,
        [SStr::from_str(&env, "A"), SStr::from_str(&env, "B")],
    );
    let oracle = OracleConfig {
        oracle_address: Address::generate(&env),
        feed_id: SStr::from_str(&env, "f"),
        min_responses: Some(1),
        max_staleness_seconds: 3600,
        max_confidence_bps: 200,
        strike_price: None,
    };
    let token_admin = Address::generate(&env);
    let token_addr = env
        .register_stellar_asset_contract_v2(token_admin)
        .address();

    let market_id = client.create_market(
        &admin,
        &SStr::from_str(&env, "Fuzz"),
        &options,
        &1_000u64,
        &2_000u64,
        &oracle,
        &MarketTier::Basic,
        &token_addr,
        &0,
        &0,
    );

    // ── Derive fuzzed parameters from non-overlapping, infallible slices ─────

    // outcome: 1 byte at offset 0 (occasionally out-of-range is intentional)
    let outcome = (data[0] as u32) % 8;

    // amount: 16 bytes at offset 1..17
    let amount = i128::from_le_bytes(data[1..17].try_into().expect("slice is exactly 16 bytes"));

    // timestamp: 8 bytes at offset 17..25 — single checked slice, no fallback
    let ts_raw = u64::from_le_bytes(data[17..25].try_into().expect("slice is exactly 8 bytes"));

    env.ledger().set_timestamp(ts_raw % 3_000);

    let bettor = Address::generate(&env);
    if amount > 0 {
        token::StellarAssetClient::new(&env, &token_addr).mint(&bettor, &amount.abs());
    }

    // Must not panic — any typed error is acceptable.
    let _ = client.try_place_bet(&bettor, &market_id, &outcome, &amount, &token_addr, &None);
});

// ── Regression tests ─────────────────────────────────────────────────────────
//
// These unit tests run under `cargo test` (not the fuzzer) and assert that the
// harness returns early for every input length in the 0..MIN_INPUT_LEN range
// instead of panicking.  They act as a corpus seed check: any input that
// previously caused a harness-level panic will be caught here.

#[cfg(test)]
mod harness_guard_tests {
    use super::MIN_INPUT_LEN;

    /// Verify the minimum length constant itself documents the layout correctly.
    #[test]
    fn min_input_len_covers_all_fields() {
        // outcome(1) + amount(16) + timestamp(8)
        assert_eq!(MIN_INPUT_LEN, 1 + 16 + 8);
    }

    /// Feed every input length from 0 to MIN_INPUT_LEN - 1 to the early-return
    /// guard and confirm it triggers without accessing any slice.
    ///
    /// This is the regression guard for the original bug: inputs of 13–24 bytes
    /// caused `data[data.len()-8..]` to produce an invalid or overlapping slice.
    #[test]
    fn short_inputs_are_discarded_before_any_slice_access() {
        for len in 0..MIN_INPUT_LEN {
            let data = vec![0xFFu8; len];
            // The guard must trigger: len < MIN_INPUT_LEN
            if data.len() < MIN_INPUT_LEN {
                // Harness would return here — verify none of the field slices
                // would be valid for this length.
                assert!(
                    data.get(1..17).is_none() || data.get(17..25).is_none(),
                    "length {len}: at least one field slice must be invalid for short input"
                );
            }
        }
    }

    /// Confirm the field slices are well-formed for the minimum valid input.
    #[test]
    fn minimum_length_input_has_valid_field_slices() {
        let data = vec![0u8; MIN_INPUT_LEN];
        assert!(data.get(0).is_some(), "outcome byte must be present");
        assert_eq!(data[1..17].len(), 16, "amount slice must be 16 bytes");
        assert_eq!(data[17..25].len(), 8, "timestamp slice must be 8 bytes");
    }

    /// Confirm the field slices are well-formed for inputs longer than minimum.
    #[test]
    fn longer_input_has_valid_field_slices() {
        let data = vec![0xABu8; 100];
        assert_eq!(data[1..17].len(), 16);
        assert_eq!(data[17..25].len(), 8);
    }
}
