#![cfg(test)]

use crate::{PredictIQ, PredictIQClient};
use crate::types::{MarketStatus, OracleConfig, MarketTier};
use soroban_sdk::{testutils::Address as _, Address, Env, String, Vec};

#[test]
fn test_paginated_markets() {
    let e = Env::default();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    let creator = Address::generate(&e);
    let native_token = Address::generate(&e);
    
    client.initialize(&admin, &0);

    // Create 10 markets
    for i in 1..=10 {
        let options = Vec::from_array(&e, [String::from_str(&e, "Yes"), String::from_str(&e, "No")]);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
        strike_price: None,
        };
        
        client.create_market(
            &creator,
            &String::from_str(&e, &format!("Market {}", i)),
            &options,
            &(100 + i as u64),
            &(200 + i as u64),
            &oracle_cfg,
            &MarketTier::Basic,
            &native_token,
            &0,
            &0
        );
    }

    // Test Offset/Limit Pagination
    let page1 = client.get_markets(&0, &5);
    assert_eq!(page1.len(), 5);
    assert_eq!(page1.get(0).unwrap().id, 1);
    assert_eq!(page1.get(4).unwrap().id, 5);

    let page2 = client.get_markets(&5, &5);
    assert_eq!(page2.len(), 5);
    assert_eq!(page2.get(0).unwrap().id, 6);
    assert_eq!(page2.get(4).unwrap().id, 10);

    let page3 = client.get_markets(&10, &5);
    assert_eq!(page3.len(), 0);

    // Test Out of Bounds
    let overflow = client.get_markets(&100, &5);
    assert_eq!(overflow.len(), 0);
}

#[test]
fn test_paginated_archived_markets() {
    let e = Env::default();
    e.mock_all_auths();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    let creator = Address::generate(&e);
    let native_token = Address::generate(&e);
    
    client.initialize(&admin, &0);

    // Create and Prune 5 markets
    let mut market_ids = Vec::new(&e);
    for _ in 0..5 {
        let options = Vec::from_array(&e, [String::from_str(&e, "Yes"), String::from_str(&e, "No")]);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
        strike_price: None,
        };
        
        let id = client.create_market(
            &creator,
            &String::from_str(&e, "Archive Test"),
            &options,
            &100,
            &200,
            &oracle_cfg,
            &MarketTier::Basic,
            &native_token,
            &0,
            &0
        );
        market_ids.push_back(id);
    }

    // Manually resolve and prune
    for id in market_ids.iter() {
        client.set_oracle_result(&id, &0, &0);
        client.resolve_market(&id, &0);
        
        // Jump forward in time to allow pruning (grace period is 30 days)
        e.ledger().set_timestamp(e.ledger().timestamp() + 2_592_001);
        client.prune_market(&id);
    }

    let archived_ids = client.get_archived_market_ids(&0, &10);
    assert_eq!(archived_ids.len(), 5);
    assert_eq!(archived_ids.get(0).unwrap(), 1);
    assert_eq!(archived_ids.get(4).unwrap(), 5);
}

#[test]
fn test_status_based_pagination() {
    let e = Env::default();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    let creator = Address::generate(&e);
    let native_token = Address::generate(&e);
    
    client.initialize(&admin, &0);

    // Create 3 active markets
    for _ in 0..3 {
        let options = Vec::from_array(&e, [String::from_str(&e, "A"), String::from_str(&e, "B")]);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
        strike_price: None,
        };
        client.create_market(&creator, &String::from_str(&e, "Active"), &options, &100, &200, &oracle_cfg, &MarketTier::Basic, &native_token, &0, &0);
    }

    let active_page = client.get_markets_by_status(&MarketStatus::Active, &0, &10);
    assert_eq!(active_page.len(), 3);
}

#[test]
fn test_get_guardians_paginated() {
    let e = Env::default();
    e.mock_all_auths();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    client.initialize(&admin, &0);

    // Initialize 10 guardians
    let mut guardians = Vec::new(&e);
    for i in 1..=10 {
        guardians.push_back(crate::types::Guardian {
            address: Address::generate(&e),
            voting_power: i as u32,
        });
    }
    client.initialize_guardians(&guardians);

    // Test Pagination
    let page1 = client.get_guardians_paginated(&0, &4);
    assert_eq!(page1.len(), 4);
    assert_eq!(page1.get(0).unwrap().voting_power, 1);
    assert_eq!(page1.get(3).unwrap().voting_power, 4);

    let page2 = client.get_guardians_paginated(&4, &4);
    assert_eq!(page2.len(), 4);
    assert_eq!(page2.get(0).unwrap().voting_power, 5);
    assert_eq!(page2.get(3).unwrap().voting_power, 8);

    let page3 = client.get_guardians_paginated(&8, &4);
    assert_eq!(page3.len(), 2);
    assert_eq!(page3.get(0).unwrap().voting_power, 9);
    assert_eq!(page3.get(1).unwrap().voting_power, 10);
    
    // Bounds check
    let empty = client.get_guardians_paginated(&20, &5);
    assert_eq!(empty.len(), 0);
}

#[test]
fn test_pagination_edge_cases() {
    let e = Env::default();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    client.initialize(&admin, &0);

    // Limit 0 should return empty
    let page = client.get_markets(&0, &0);
    assert_eq!(page.len(), 0);

    // Offset beyond count
    let page = client.get_markets(&1000, &10);
    assert_eq!(page.len(), 0);

    // Archived markets limit 0
    let archived = client.get_archived_market_ids(&0, &0);
    assert_eq!(archived.len(), 0);
}

#[test]
fn test_pagination_boundaries_first_last_and_empty() {
    let e = Env::default();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    let creator = Address::generate(&e);
    let native_token = Address::generate(&e);

    client.initialize(&admin, &0);

    // Empty dataset: first page, last page and out-of-range all return empty.
    assert_eq!(client.get_markets(&0, &5).len(), 0);
    assert_eq!(client.get_markets(&1, &5).len(), 0);
    assert_eq!(client.get_markets(&u32::MAX, &5).len(), 0);

    // Create 7 markets.
    for i in 1..=7 {
        let options = Vec::from_array(&e, [String::from_str(&e, "Yes"), String::from_str(&e, "No")]);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
            strike_price: None,
        };
        client.create_market(
            &creator,
            &String::from_str(&e, &format!("Boundary {}", i)),
            &options,
            &(100 + i as u64),
            &(200 + i as u64),
            &oracle_cfg,
            &MarketTier::Basic,
            &native_token,
            &0,
            &0,
        );
    }

    // First page.
    let first = client.get_markets(&0, &3);
    assert_eq!(first.len(), 3);
    assert_eq!(first.get(0).unwrap().id, 1);
    assert_eq!(first.get(2).unwrap().id, 3);

    // Last page (partial).
    let last = client.get_markets(&6, &3);
    assert_eq!(last.len(), 1);
    assert_eq!(last.get(0).unwrap().id, 7);

    // Offset exactly at count returns empty, not an error.
    assert_eq!(client.get_markets(&7, &3).len(), 0);

    // Out-of-range page returns empty, not an error.
    assert_eq!(client.get_markets(&100, &3).len(), 0);
    assert_eq!(client.get_markets(&u32::MAX, &3).len(), 0);

    // Limit larger than remaining returns only what exists.
    let tail = client.get_markets(&5, &50);
    assert_eq!(tail.len(), 2);
    assert_eq!(tail.get(0).unwrap().id, 6);
    assert_eq!(tail.get(1).unwrap().id, 7);
}

#[test]
fn test_combined_filter_pagination() {
    let e = Env::default();
    e.mock_all_auths();
    let contract_id = e.register_contract(None, PredictIQ);
    let client = PredictIQClient::new(&e, &contract_id);

    let admin = Address::generate(&e);
    let creator = Address::generate(&e);
    let native_token = Address::generate(&e);

    client.initialize(&admin, &0);

    // Create 6 markets: 4 active, 2 resolved.
    let mut ids = Vec::new(&e);
    for i in 1..=6 {
        let options = Vec::from_array(&e, [String::from_str(&e, "Yes"), String::from_str(&e, "No")]);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(&e),
            feed_id: String::from_str(&e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
            strike_price: None,
        };
        let id = client.create_market(
            &creator,
            &String::from_str(&e, &format!("Filter {}", i)),
            &options,
            &(100 + i as u64),
            &(200 + i as u64),
            &oracle_cfg,
            &MarketTier::Basic,
            &native_token,
            &0,
            &0,
        );
        ids.push_back(id);
    }

    // Resolve markets 2 and 5 so they leave the Active bucket.
    for idx in [1usize, 4usize] {
        let id = ids.get(idx as u32).unwrap();
        client.set_oracle_result(&id, &0, &0);
        client.resolve_market(&id, &0);
    }

    // Combined filter: status = Active + pagination.
    let active_all = client.get_markets_by_status(&MarketStatus::Active, &0, &10);
    assert_eq!(active_all.len(), 4);

    let active_first = client.get_markets_by_status(&MarketStatus::Active, &0, &2);
    assert_eq!(active_first.len(), 2);

    let active_last = client.get_markets_by_status(&MarketStatus::Active, &2, &2);
    assert_eq!(active_last.len(), 2);

    // Out-of-range offset with a status filter returns empty, not an error.
    let active_oob = client.get_markets_by_status(&MarketStatus::Active, &10, &2);
    assert_eq!(active_oob.len(), 0);

    // Combined filter: status = Resolved + pagination.
    let resolved_all = client.get_markets_by_status(&MarketStatus::Resolved, &0, &10);
    assert_eq!(resolved_all.len(), 2);

    let resolved_page = client.get_markets_by_status(&MarketStatus::Resolved, &1, &1);
    assert_eq!(resolved_page.len(), 1);

    let resolved_oob = client.get_markets_by_status(&MarketStatus::Resolved, &5, &1);
    assert_eq!(resolved_oob.len(), 0);
}
