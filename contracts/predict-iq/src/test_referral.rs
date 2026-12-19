#![cfg(test)]
use super::*;
use soroban_sdk::testutils::{Address as _};
use soroban_sdk::{Address, Env, Vec, String, token};

fn setup_test() -> (Env, PredictIQClient<'static>, Address, Address, Address, Address) {
    let env = Env::default();
    env.mock_all_auths();
    
    let admin = Address::generate(&env);
    let contract_id = env.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&env, &contract_id);
    
    let user_a = Address::generate(&env);
    let user_b = Address::generate(&env);
    
    let token_admin = Address::generate(&env);
    let token_id = env.register_stellar_asset_contract_v2(token_admin.clone());
    let token_address = token_id.address();
    
    client.initialize(&admin, &100); // 1% fee (100 basis points)
    
    (env, client, user_a, user_b, token_address, contract_id)
}

#[test]
fn test_referral_reward_calculation() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();
    
    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));
    
    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );
    
    // User B bets 1000 tokens with User A as referrer
    let bet_amount = 1000i128;
    client.place_bet(&user_b, &market_id, &0, &bet_amount, &token_address, &Some(user_a.clone()));
    
    // Fee is 1% of 1000 = 10 tokens
    // Referral reward is 10% of fee = 1 token
    let expected_reward = 1i128;
    
    // Claim referral rewards
    let claimed = client.claim_referral_rewards(&user_a, &token_address);
    assert_eq!(claimed, expected_reward);
}

#[test]
fn test_multiple_referral_claims() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();
    
    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));
    
    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );
    
    // First bet
    client.place_bet(&user_b, &market_id, &0, &1000, &token_address, &Some(user_a.clone()));
    
    // Claim first reward
    let first_claim = client.claim_referral_rewards(&user_a, &token_address);
    assert_eq!(first_claim, 1i128);
    
    // Second bet
    client.place_bet(&user_b, &market_id, &0, &2000, &token_address, &Some(user_a.clone()));
    
    // Claim second reward
    let second_claim = client.claim_referral_rewards(&user_a, &token_address);
    assert_eq!(second_claim, 2i128); // 10% of (1% of 2000) = 2
    
    // Verify market is still active
    let market = client.get_market(&market_id).unwrap();
    assert_eq!(market.status, types::MarketStatus::Active);
}

#[test]
fn test_no_referrer_no_crash() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();
    
    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));
    
    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );
    
    // Bet without referrer
    client.place_bet(&user_b, &market_id, &0, &1000, &token_address, &None);
    
    // Should not crash, market should be active
    let market = client.get_market(&market_id).unwrap();
    assert_eq!(market.status, types::MarketStatus::Active);
}

#[test]
fn test_nonexistent_referrer_no_crash() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();
    
    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));
    
    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );
    
    // Use a random address as referrer
    let random_referrer = Address::generate(&env);
    client.place_bet(&user_b, &market_id, &0, &1000, &token_address, &Some(random_referrer.clone()));
    
    // Should not crash
    let market = client.get_market(&market_id).unwrap();
    assert_eq!(market.status, types::MarketStatus::Active);
    
    // Random referrer should be able to claim their reward
    let claimed = client.claim_referral_rewards(&random_referrer, &token_address);
    assert_eq!(claimed, 1i128);
}

#[test]
fn test_referral_share_bps_constant_is_ten_percent() {
    // Issue #1687: the referral share must come from a single named constant
    // rather than duplicated magic numbers.
    assert_eq!(crate::modules::fees::REFERRAL_SHARE_BPS, 10u32);
}

#[test]
fn test_referral_reward_uses_share_bps_consistently() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();

    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));

    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );

    // Two bets whose per-bet rewards are computed with the same constant.
    let bet_amount = 1000i128;
    let fee_bps = 100i128; // 1% fee configured in setup_test
    let expected_per_bet = bet_amount * fee_bps / 10_000
        * (crate::modules::fees::REFERRAL_SHARE_BPS as i128)
        / 10_000;

    client.place_bet(&user_b, &market_id, &0, &bet_amount, &token_address, &Some(user_a.clone()));
    client.place_bet(&user_b, &market_id, &0, &bet_amount, &token_address, &Some(user_a.clone()));

    // The credited reward is the sum of the per-bet rewards, not a rounded
    // aggregate, so add/reverse cannot drift.
    let claimed = client.claim_referral_rewards(&user_a, &token_address);
    assert_eq!(claimed, expected_per_bet * 2);
}

#[test]
fn test_no_referral_distribution_event_emitted() {
    // Issue #1688: the placeholder `distribute_referral_fees` and its
    // `referral_distribution` event were removed; rewards are pull-based via
    // `claim_referral_rewards`, which must not emit a distribution event.
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();

    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));

    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );

    client.place_bet(&user_b, &market_id, &0, &1000, &token_address, &Some(user_a.clone()));
    let _ = client.claim_referral_rewards(&user_a, &token_address);

    // No `referral_distribution` (or `ref_dist`) event should have been emitted.
    let events = env.events().all();
    for event in events.iter() {
        let topics = event.1;
        for topic in topics.iter() {
            if let Ok(sym) = soroban_sdk::Symbol::try_from_val(&env, &topic) {
                let name = sym.to_string();
                assert_ne!(name, String::from_str(&env, "referral_distribution"));
                assert_ne!(name, String::from_str(&env, "ref_dist"));
            }
        }
    }
}

#[test]
fn test_multi_token_referral_rewards_separation() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();
    
    // Create a second token
    let token_admin2 = Address::generate(&env);
    let token_id2 = env.register_stellar_asset_contract_v2(token_admin2.clone());
    let token_address2 = token_id2.address();
    
    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));
    
    // Create market with first token
    let market_id1 = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market 1"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle.clone(),
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address,
    );
    
    // Create market with second token
    let market_id2 = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market 2"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
        strike_price: None,
        },
        &token_address2,
    );
    
    // User B bets 1000 tokens on market 1 with User A as referrer
    client.place_bet(&user_b, &market_id1, &0, &1000, &token_address, &Some(user_a.clone()));
    
    // User B bets 1000 tokens on market 2 with User A as referrer
    client.place_bet(&user_b, &market_id2, &0, &1000, &token_address2, &Some(user_a.clone()));
    
    // Referral reward for each bet: 10% of 1% of 1000 = 1 token per bet
    // So user_a should have 1 reward in token_address and 1 in token_address2
    
    // Claim rewards for first token
    let claimed1 = client.claim_referral_rewards(&user_a, &token_address);
    assert_eq!(claimed1, 1i128);
    
    // Claim rewards for second token
    let claimed2 = client.claim_referral_rewards(&user_a, &token_address2);
    assert_eq!(claimed2, 1i128);
    
    // Trying to claim again for first token should fail
    let result = client.try_claim_referral_rewards(&user_a, &token_address);
    assert_eq!(result, Err(Ok(crate::errors::ErrorCode::InsufficientBalance)));
    
    // Trying to claim for wrong token should fail
    let result2 = client.try_claim_referral_rewards(&user_a, &token_address); // already claimed
    assert_eq!(result2, Err(Ok(crate::errors::ErrorCode::InsufficientBalance)));
}

#[test]
fn test_self_referral_rejected_and_rewards_unchanged() {
    let (env, client, user_a, user_b, token_address, _contract_id) = setup_test();

    let oracle = Address::generate(&env);
    let mut options = Vec::new(&env);
    options.push_back(String::from_str(&env, "Yes"));
    options.push_back(String::from_str(&env, "No"));

    let market_id = client.create_market(
        &user_a,
        &String::from_str(&env, "Test Market"),
        &options,
        &(env.ledger().timestamp() + 1000),
        &(env.ledger().timestamp() + 2000),
        &types::OracleConfig {
            oracle_address: oracle,
            feed_id: String::from_str(&env, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: 1,
            max_staleness_seconds: 300,
            max_confidence_bps: 200,
            strike_price: None,
        },
        &token_address,
    );

    // Self-referral must be rejected with InvalidReferrer.
    let result = client.try_place_bet(
        &user_b,
        &market_id,
        &0,
        &1000,
        &token_address,
        &Some(user_b.clone()),
    );
    assert_eq!(result, Err(Ok(crate::errors::ErrorCode::InvalidReferrer)));

    // No reward balance was credited to the self-referrer.
    let claim = client.try_claim_referral_rewards(&user_b, &token_address);
    assert_eq!(claim, Err(Ok(crate::errors::ErrorCode::InsufficientBalance)));
}
