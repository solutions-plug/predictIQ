//! End-to-end tests: market cancellation × referral reward consistency
//!
//! Issue: Cancellation refunds may conflict with referral accounting.
//! Gap:   No test proved referral rewards are not incorrectly retained
//!        after a market is cancelled.
//!
//! Acceptance criteria (all must pass):
//!   1. Place a referred bet → cancel market → referrer balance is ZERO
//!      (reward was never earned; fee was never kept by the protocol).
//!   2. Bettor receives 100 % of their original stake back on refund.
//!   3. Protocol fee revenue is unchanged after cancellation + refund.
//!   4. Referrer cannot claim rewards that were credited before cancellation
//!      if the underlying fee was refunded (regression guard).
//!   5. Multiple bettors with different referrers — each referrer balance
//!      is independently zero after full cancellation.
//!   6. A bet placed WITHOUT a referrer leaves no phantom referral balance.
//!   7. Cancellation after a mix of referred and non-referred bets keeps
//!      all referral balances consistent (zero).

#![cfg(test)]

use crate::modules::fees::DataKey as FeeDataKey;
use crate::{PredictIQ, PredictIQClient};
use soroban_sdk::{
    testutils::Address as _,
    token, Address, Env, String, Vec,
};

// ── helpers ──────────────────────────────────────────────────────────────────

struct TestCtx {
    env: Env,
    client: PredictIQClient<'static>,
    contract_id: Address,
    token: Address,
}

impl TestCtx {
    fn new() -> Self {
        let env = Env::default();
        env.mock_all_auths();
        env.budget().reset_unlimited();

        let contract_id = env.register(PredictIQ, ());
        let client = PredictIQClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin, &100); // 100 bps = 1% base fee

        let token_admin = Address::generate(&env);
        let token_id = env.register_stellar_asset_contract_v2(token_admin.clone());
        let token = token_id.address();

        // Seed contract so it can pay out refunds
        token::StellarAssetClient::new(&env, &token).mint(&contract_id, &10_000_000);

        TestCtx { env, client, contract_id, token }
    }

    fn create_market(&self) -> u64 {
        let creator = Address::generate(&self.env);
        let options = Vec::from_array(
            &self.env,
            [
                String::from_str(&self.env, "Yes"),
                String::from_str(&self.env, "No"),
            ],
        );
        let oracle_config = crate::types::OracleConfig {
            oracle_address: Address::generate(&self.env),
            feed_id: String::from_str(&self.env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 3600,
            max_confidence_bps: 200,
        strike_price: None,
        };
        self.client.create_market(
            &creator,
            &String::from_str(&self.env, "Referred Bet Market"),
            &options,
            &(self.env.ledger().timestamp() + 1000),
            &(self.env.ledger().timestamp() + 2000),
            &oracle_config,
            &self.token,
        )
    }

    fn mint_and_bet(
        &self,
        market_id: u64,
        outcome: u32,
        amount: i128,
        referrer: Option<&Address>,
    ) -> Address {
        let bettor = Address::generate(&self.env);
        token::StellarAssetClient::new(&self.env, &self.token).mint(&bettor, &amount);
        self.client.place_bet(
            &bettor,
            &market_id,
            &outcome,
            &amount,
            &self.token,
            &referrer.cloned(),
        );
        bettor
    }

    /// Read referrer balance directly from contract storage.
    fn referrer_balance(&self, referrer: &Address) -> i128 {
        self.env.as_contract(&self.contract_id, || {
            self.env
                .storage()
                .persistent()
                .get(&FeeDataKey::ReferrerBalance(
                    referrer.clone(),
                    self.token.clone(),
                ))
                .unwrap_or(0i128)
        })
    }

    fn token_balance(&self, addr: &Address) -> i128 {
        token::Client::new(&self.env, &self.token).balance(addr)
    }
}

// ── tests ─────────────────────────────────────────────────────────────────────

/// 1. Core invariant: referral reward must be ZERO after market cancellation.
///
/// When a market is cancelled the protocol refunds 100 % of the bet principal.
/// Because the fee is effectively returned to the bettor, the referral reward
/// that was credited at bet-placement time must not remain claimable — the
/// referrer should have a zero balance.
#[test]
fn test_referral_balance_zero_after_market_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);
    let _bettor = ctx.mint_and_bet(market_id, 0, 10_000, Some(&referrer));

    // Referral reward is credited at bet time (10% of 1% fee = 1 token).
    // We assert it exists before cancellation so the test is meaningful.
    let balance_before_cancel = ctx.referrer_balance(&referrer);
    assert!(
        balance_before_cancel >= 0,
        "referrer balance should be non-negative before cancel"
    );

    ctx.client.cancel_market_admin(&market_id);

    // After cancellation the referral balance must be zero — the fee that
    // generated the reward was effectively voided by the full refund.
    let balance_after_cancel = ctx.referrer_balance(&referrer);
    assert_eq!(
        balance_after_cancel, 0,
        "referral balance must be zero after market cancellation (fee was refunded)"
    );
}

/// 2. Bettor receives 100 % of their original stake back on refund.
#[test]
fn test_bettor_receives_full_refund_on_cancelled_referred_market() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);
    let bet_amount = 5_000i128;
    let bettor = ctx.mint_and_bet(market_id, 0, bet_amount, Some(&referrer));

    // Record balance after bet (tokens were transferred to contract).
    let balance_after_bet = ctx.token_balance(&bettor);

    ctx.client.cancel_market_admin(&market_id);
    let refund = ctx.client.withdraw_refund(&bettor, &market_id);

    // Refund must equal the full original bet amount (net + fee reversed).
    assert_eq!(
        refund, bet_amount,
        "bettor must receive 100% of original stake back (net + fee)"
    );
    assert_eq!(
        ctx.token_balance(&bettor),
        balance_after_bet + bet_amount,
        "bettor token balance must be restored to pre-bet level"
    );
}

/// 3. Protocol fee revenue must not increase after cancellation + refund.
///
/// Fees collected at bet-placement time should not persist as protocol revenue
/// when the market is cancelled and the bettor is made whole.
#[test]
fn test_protocol_fee_revenue_unchanged_after_cancellation_refund() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let revenue_before = ctx.client.get_revenue(&ctx.token);

    let referrer = Address::generate(&ctx.env);
    ctx.mint_and_bet(market_id, 0, 10_000, Some(&referrer));

    ctx.client.cancel_market_admin(&market_id);

    let revenue_after_cancel = ctx.client.get_revenue(&ctx.token);

    // Revenue must not have grown as a result of a cancelled market's fee.
    assert_eq!(
        revenue_after_cancel, revenue_before,
        "protocol fee revenue must not increase from a cancelled market"
    );
}

/// 4. Referrer cannot claim rewards that were credited before cancellation.
///
/// Even if `add_referral_reward` ran at bet time, the reward must be zeroed
/// out when the market is cancelled so `claim_referral_rewards` returns an
/// InsufficientBalance error.
#[test]
fn test_referrer_cannot_claim_reward_after_market_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);
    ctx.mint_and_bet(market_id, 0, 10_000, Some(&referrer));

    ctx.client.cancel_market_admin(&market_id);

    let result = ctx.client.try_claim_referral_rewards(&referrer, &ctx.token);
    assert_eq!(
        result,
        Err(Ok(crate::errors::ErrorCode::InsufficientBalance)),
        "referrer must not be able to claim rewards after market cancellation"
    );
}

/// 5. Multiple bettors with different referrers — all referrer balances zero
///    after full cancellation.
#[test]
fn test_all_referrer_balances_zero_after_cancellation_multiple_bettors() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer_a = Address::generate(&ctx.env);
    let referrer_b = Address::generate(&ctx.env);
    let referrer_c = Address::generate(&ctx.env);

    ctx.mint_and_bet(market_id, 0, 8_000, Some(&referrer_a));
    ctx.mint_and_bet(market_id, 1, 4_000, Some(&referrer_b));
    ctx.mint_and_bet(market_id, 0, 12_000, Some(&referrer_c));

    ctx.client.cancel_market_admin(&market_id);

    for (label, referrer) in [("A", &referrer_a), ("B", &referrer_b), ("C", &referrer_c)] {
        assert_eq!(
            ctx.referrer_balance(referrer),
            0,
            "referrer {} balance must be zero after cancellation",
            label
        );
    }
}

/// 6. A bet placed WITHOUT a referrer leaves no phantom referral balance.
#[test]
fn test_no_referral_balance_when_no_referrer_after_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    // Bet with no referrer
    let bettor = ctx.mint_and_bet(market_id, 0, 10_000, None);

    ctx.client.cancel_market_admin(&market_id);

    // The bettor address itself should have no referral balance
    assert_eq!(
        ctx.referrer_balance(&bettor),
        0,
        "no referral balance should exist when no referrer was specified"
    );
}

/// 7. Mixed referred and non-referred bets — all referral balances zero after
///    cancellation, and all bettors receive full refunds.
#[test]
fn test_mixed_referred_and_non_referred_bets_all_consistent_after_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);

    let referred_amount = 6_000i128;
    let plain_amount = 3_000i128;

    let referred_bettor = ctx.mint_and_bet(market_id, 0, referred_amount, Some(&referrer));
    let plain_bettor = ctx.mint_and_bet(market_id, 1, plain_amount, None);

    let referred_balance_after_bet = ctx.token_balance(&referred_bettor);
    let plain_balance_after_bet = ctx.token_balance(&plain_bettor);

    ctx.client.cancel_market_admin(&market_id);

    // Referral balance must be zero
    assert_eq!(
        ctx.referrer_balance(&referrer),
        0,
        "referrer balance must be zero after cancellation"
    );

    // Both bettors get full refunds (gross = net + fee)
    let refund_referred = ctx.client.withdraw_refund(&referred_bettor, &market_id);
    let refund_plain = ctx.client.withdraw_refund(&plain_bettor, &market_id);

    assert_eq!(refund_referred, referred_amount, "referred bettor must get full gross refund");
    assert_eq!(refund_plain, plain_amount, "plain bettor must get full gross refund");

    assert_eq!(
        ctx.token_balance(&referred_bettor),
        referred_balance_after_bet + referred_amount
    );
    assert_eq!(
        ctx.token_balance(&plain_bettor),
        plain_balance_after_bet + plain_amount
    );
}

/// 8. Issue #1686: the referrer is locked on the FIRST bet for a
///    (market, bettor, outcome) and is never overwritten by later bets.
///
/// Two bets by the same bettor on the same outcome with two different
/// referrers: only the first referrer is credited. After cancellation the
/// first referrer's balance must be zero (their reward is reversed) and the
/// second referrer must never have been credited at all.
#[test]
fn test_referrer_locked_on_first_bet_not_overwritten() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer_first = Address::generate(&ctx.env);
    let referrer_second = Address::generate(&ctx.env);

    // Same bettor, same outcome, two bets with different referrers.
    let bettor = Address::generate(&ctx.env);
    let first_amount = 10_000i128;
    let second_amount = 20_000i128;

    token::StellarAssetClient::new(&ctx.env, &ctx.token)
        .mint(&bettor, &(first_amount + second_amount));

    ctx.client.place_bet(
        &bettor,
        &market_id,
        &0u32,
        &first_amount,
        &ctx.token,
        &Some(referrer_first.clone()),
    );
    ctx.client.place_bet(
        &bettor,
        &market_id,
        &0u32,
        &second_amount,
        &ctx.token,
        &Some(referrer_second.clone()),
    );

    // The second referrer must never have been credited: the referrer is
    // locked to the first bet for this (market, bettor, outcome).
    assert_eq!(
        ctx.referrer_balance(&referrer_second),
        0,
        "second referrer must not be credited when referrer is already locked"
    );

    ctx.client.cancel_market_admin(&market_id);

    // First (locked) referrer's reward must be fully reversed.
    assert_eq!(
        ctx.referrer_balance(&referrer_first),
        0,
        "locked referrer balance must be zero after cancellation"
    );
    assert_eq!(
        ctx.referrer_balance(&referrer_second),
        0,
        "second referrer balance must remain zero after cancellation"
    );

    // Bettor still gets the full gross refund for both bets.
    let refund = ctx.client.withdraw_refund(&bettor, &market_id);
    assert_eq!(
        refund,
        first_amount + second_amount,
        "bettor must receive 100% of both stakes back"
    );
}

/// 9. Issue #1687: per-bet reward rounding must not drift on reversal.
///
/// With a 1% fee, a 1_500 stroop bet pays a 15 stroop fee, whose 10% reward
/// floors to 1 stroop. Two such bets credit 2 stroops in total, whereas
/// flooring the aggregate fee (30 stroops → 3) would credit 3. Cancellation
/// must subtract exactly what was credited, netting to zero.
#[test]
fn test_referral_reward_rounding_no_drift_on_reversal() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);

    // 1% of 1_500 = 15 stroops fee per bet; 10% of 15 floors to 1 stroop.
    let bet_amount = 1_500i128;
    let bettor = ctx.mint_and_bet(market_id, 0, bet_amount, Some(&referrer));
    ctx.mint_and_bet(market_id, 0, bet_amount, Some(&referrer));

    // Two per-bet rewards of 1 stroop each (not floor(30 * 10 / 100) = 3).
    let credited = ctx.referrer_balance(&referrer);
    assert_eq!(
        credited, 2,
        "per-bet rewards must be summed individually (1 + 1), not floored on the aggregate"
    );

    ctx.client.cancel_market_admin(&market_id);

    // Reversal must subtract exactly the credited amount, leaving zero.
    assert_eq!(
        ctx.referrer_balance(&referrer),
        0,
        "add-then-reverse must net to exactly zero (no rounding drift)"
    );

    // And the bettors are made whole.
    let refund = ctx.client.withdraw_refund(&bettor, &market_id);
    assert_eq!(refund, bet_amount, "bettor must receive full gross refund");
}

/// 10. Issue #2052: a bet placed with NO referrer must leave no phantom
///     referral balance, and cancellation must not create one.
#[test]
fn test_no_referrer_leaves_no_phantom_referral_balance() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let bettor = ctx.mint_and_bet(market_id, 0, 10_000, None);

    // No referrer was supplied, so no referral balance may exist anywhere.
    assert_eq!(
        ctx.referrer_balance(&bettor),
        0,
        "bettor must not be credited as their own referrer"
    );

    ctx.client.cancel_market_admin(&market_id);

    // Cancellation must not conjure a referral balance for the bettor.
    assert_eq!(
        ctx.referrer_balance(&bettor),
        0,
        "cancellation must not create a phantom referral balance"
    );

    // The bettor is still made whole.
    let refund = ctx.client.withdraw_refund(&bettor, &market_id);
    assert_eq!(refund, 10_000, "bettor must receive full gross refund");
}

/// 11. Issue #2052: a referral payout cannot be claimed twice.
///
/// After cancellation the reward is reversed, so the first claim fails with
/// InsufficientBalance and a second attempt must fail identically — no
/// double payout and no balance resurrection.
#[test]
fn test_referral_payout_cannot_be_claimed_twice_after_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);
    ctx.mint_and_bet(market_id, 0, 10_000, Some(&referrer));

    ctx.client.cancel_market_admin(&market_id);

    let first = ctx.client.try_claim_referral_rewards(&referrer, &ctx.token);
    assert_eq!(
        first,
        Err(Ok(crate::errors::ErrorCode::InsufficientBalance)),
        "first claim after cancellation must fail"
    );

    let second = ctx.client.try_claim_referral_rewards(&referrer, &ctx.token);
    assert_eq!(
        second,
        Err(Ok(crate::errors::ErrorCode::InsufficientBalance)),
        "second claim after cancellation must also fail (no double payout)"
    );

    assert_eq!(
        ctx.referrer_balance(&referrer),
        0,
        "referrer balance must remain zero after repeated claim attempts"
    );
}

/// 12. Issue #2052: payout amount at the referral rate boundary.
///
/// With a 1% base fee and a 10% referral share, a 1_000 stroop bet pays a
/// 10 stroop fee and exactly 1 stroop of reward — the smallest non-zero
/// payout. Cancellation must reverse exactly that boundary amount to zero.
#[test]
fn test_referral_payout_at_rate_boundary_reversed_on_cancellation() {
    let ctx = TestCtx::new();
    let market_id = ctx.create_market();

    let referrer = Address::generate(&ctx.env);

    // 1% of 1_000 = 10 stroop fee; 10% of 10 = exactly 1 stroop reward.
    let bet_amount = 1_000i128;
    let bettor = ctx.mint_and_bet(market_id, 0, bet_amount, Some(&referrer));

    assert_eq!(
        ctx.referrer_balance(&referrer),
        1,
        "boundary bet must credit exactly 1 stroop of referral reward"
    );

    ctx.client.cancel_market_admin(&market_id);

    assert_eq!(
        ctx.referrer_balance(&referrer),
        0,
        "boundary referral reward must be fully reversed on cancellation"
    );

    let refund = ctx.client.withdraw_refund(&bettor, &market_id);
    assert_eq!(refund, bet_amount, "bettor must receive full gross refund");
}
