use crate::modules::{governance, markets};
use crate::types::{Guardian, Market, MarketStatus};
use soroban_sdk::{Env, Vec};

/// Hard cap on the number of records returned by any single paginated query.
/// Callers supplying a larger `limit` are silently clamped to this value.
/// This bounds per-call gas and memory consumption regardless of dataset size.
pub const MAX_PAGE_LIMIT: u32 = 100;

/// Paginated retrieval of markets.
///
/// Returns a segment of all markets created, regardless of status.
pub fn get_markets(e: &Env, offset: u32, limit: u32) -> Vec<Market> {
    let limit = limit.min(MAX_PAGE_LIMIT);
    let count: u64 = e
        .storage()
        .instance()
        .get(&markets::DataKey::MarketCount)
        .unwrap_or(0);

    let mut markets_vec = Vec::new(e);
    let start = (offset as u64).min(count);
    let end = (start + limit as u64).min(count);

    for i in (start + 1)..=(end) {
        if let Some(market) = markets::get_market(e, i) {
            markets_vec.push_back(market);
        }
    }

    markets_vec
}

/// Maximum number of market ids probed by a single `get_markets_by_status` call.
pub const MAX_STATUS_PROBE: u64 = 1000;

/// Paginated retrieval of markets by status.
///
/// Issue #406: Uses the status index to avoid a full reverse scan.
/// Instead of iterating all markets, we probe the index keys for the requested
/// status bucket and load only matching market records.
///
/// Complexity: one index probe per market id, newest first, until `limit`
/// matches are found. A rare status may need to walk many ids, so at most
/// [`MAX_STATUS_PROBE`] ids are probed per call; pages stop there even if
/// fewer than `limit` markets matched.
///
/// # Arguments
/// * `status` - The status to filter by (e.g., Active, Resolved)
/// * `offset` - Starting element in the filtered list
/// * `limit` - Maximum number of markets to return; clamped to [`MAX_PAGE_LIMIT`]
pub fn get_markets_by_status(
    e: &Env,
    status: MarketStatus,
    offset: u32,
    limit: u32,
) -> Vec<Market> {
    let limit = limit.min(MAX_PAGE_LIMIT);
    let count: u64 = e
        .storage()
        .instance()
        .get(&markets::DataKey::MarketCount)
        .unwrap_or(0);

    let mut markets_vec = Vec::new(e);
    let mut found_count: u32 = 0;
    let mut skipped_count: u32 = 0;

    // Issue #406: Probe the status index for each market ID.
    // Only load the full market record when the index key is present.
    // This avoids deserializing every market just to check its status field.
    let lowest = count.saturating_sub(MAX_STATUS_PROBE) + 1;
    for i in (lowest..=count).rev() {
        if markets::has_status_index(e, i, &status) {
            if skipped_count < offset {
                skipped_count += 1;
            } else if let Some(market) = markets::get_market(e, i) {
                markets_vec.push_back(market);
                found_count += 1;
                if found_count >= limit {
                    break;
                }
            }
        }
    }

    markets_vec
}

/// Paginated retrieval of guardians.
pub fn get_guardians_paginated(e: &Env, offset: u32, limit: u32) -> Vec<Guardian> {
    let limit = limit.min(MAX_PAGE_LIMIT);
    let all_guardians = governance::get_guardians(e);
    let mut segment = Vec::new(e);

    let start = offset.min(all_guardians.len());
    let end = (start + limit).min(all_guardians.len());

    for i in start..end {
        if let Some(g) = all_guardians.get(i) {
            segment.push_back(g);
        }
    }

    segment
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{MarketTier, OracleConfig};
    use crate::{PredictIQ, PredictIQClient};
    use soroban_sdk::{testutils::Address as _, Address, Env, String, Vec as SdkVec};

    fn setup() -> (Env, PredictIQClient<'static>, Address, Address) {
        let e = Env::default();
        e.mock_all_auths();
        let contract_id = e.register_contract(None, PredictIQ);
        let client = PredictIQClient::new(&e, &contract_id);
        let admin = Address::generate(&e);
        let creator = Address::generate(&e);
        client.initialize(&admin, &0);
        (e, client, admin, creator)
    }

    fn make_market(e: &Env, client: &PredictIQClient, creator: &Address) -> u64 {
        let options =
            SdkVec::from_array(e, [String::from_str(e, "Yes"), String::from_str(e, "No")]);
        let token = Address::generate(e);
        let oracle_cfg = OracleConfig {
            oracle_address: Address::generate(e),
            feed_id: String::from_str(e, "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            min_responses: None,
            max_staleness_seconds: 3600,
            max_confidence_bps: 100,
            strike_price: None,
        };
        client.create_market(
            creator,
            &String::from_str(e, "M"),
            &options,
            &1000,
            &2000,
            &oracle_cfg,
            &MarketTier::Basic,
            &token,
            &0,
            &0,
        )
    }

    #[test]
    fn test_limit_clamped_to_max() {
        let (e, client, _, creator) = setup();
        // Create MAX_PAGE_LIMIT + 10 markets
        for _ in 0..(MAX_PAGE_LIMIT + 10) {
            make_market(&e, &client, &creator);
        }
        // Requesting more than MAX_PAGE_LIMIT should return at most MAX_PAGE_LIMIT
        let result = client.get_markets(&0, &(MAX_PAGE_LIMIT + 50));
        assert_eq!(result.len(), MAX_PAGE_LIMIT);
    }

    #[test]
    fn test_status_limit_clamped_to_max() {
        let (e, client, _, creator) = setup();
        for _ in 0..(MAX_PAGE_LIMIT + 10) {
            make_market(&e, &client, &creator);
        }
        let result =
            client.get_markets_by_status(&MarketStatus::Active, &0, &(MAX_PAGE_LIMIT + 50));
        assert_eq!(result.len(), MAX_PAGE_LIMIT);
    }

    #[test]
    fn test_limit_zero_returns_empty() {
        let (e, client, _, creator) = setup();
        make_market(&e, &client, &creator);
        let result = client.get_markets(&0, &0);
        assert_eq!(result.len(), 0);
    }

    #[test]
    fn test_get_markets_entrypoint_returns_created() {
        let (e, client, _, creator) = setup();
        let id = make_market(&e, &client, &creator);
        let result = client.get_markets(&0, &MAX_PAGE_LIMIT);
        assert_eq!(result.len(), 1);
        assert_eq!(result.get(0).unwrap().id, id);
    }

    #[test]
    fn test_get_markets_by_status_entrypoint_filters() {
        let (e, client, _, creator) = setup();
        make_market(&e, &client, &creator);
        let active = client.get_markets_by_status(&MarketStatus::Active, &0, &MAX_PAGE_LIMIT);
        assert_eq!(active.len(), 1);
        let resolved = client.get_markets_by_status(&MarketStatus::Resolved, &0, &MAX_PAGE_LIMIT);
        assert_eq!(resolved.len(), 0);
    }

    #[test]
    fn test_empty_store_queries_return_empty_without_error() {
        let (e, client, _, _) = setup();

        let markets = client.get_markets(&0, &MAX_PAGE_LIMIT);
        assert_eq!(markets.len(), 0);

        let by_status =
            client.get_markets_by_status(&MarketStatus::Active, &0, &MAX_PAGE_LIMIT);
        assert_eq!(by_status.len(), 0);

        let guardians = client.get_guardians_paginated(&0, &MAX_PAGE_LIMIT);
        assert_eq!(guardians.len(), 0);

        // Out-of-range offsets on an empty store must also be safe.
        assert_eq!(client.get_markets(&10, &MAX_PAGE_LIMIT).len(), 0);
        assert_eq!(
            client
                .get_markets_by_status(&MarketStatus::Active, &10, &MAX_PAGE_LIMIT)
                .len(),
            0
        );
        assert_eq!(client.get_guardians_paginated(&10, &MAX_PAGE_LIMIT).len(), 0);
    }

    #[test]
    fn test_get_markets_pagination_pages_and_ordering() {
        let (e, client, _, creator) = setup();
        let mut ids = Vec::new(&e);
        for _ in 0..5 {
            ids.push_back(make_market(&e, &client, &creator));
        }

        let page1 = client.get_markets(&0, &2);
        assert_eq!(page1.len(), 2);
        assert_eq!(page1.get(0).unwrap().id, ids.get(0).unwrap());
        assert_eq!(page1.get(1).unwrap().id, ids.get(1).unwrap());

        let page2 = client.get_markets(&2, &2);
        assert_eq!(page2.len(), 2);
        assert_eq!(page2.get(0).unwrap().id, ids.get(2).unwrap());
        assert_eq!(page2.get(1).unwrap().id, ids.get(3).unwrap());

        let page3 = client.get_markets(&4, &2);
        assert_eq!(page3.len(), 1);
        assert_eq!(page3.get(0).unwrap().id, ids.get(4).unwrap());

        // Requests beyond the end of the result set return an empty page.
        assert_eq!(client.get_markets(&5, &2).len(), 0);
        assert_eq!(client.get_markets(&100, &2).len(), 0);
        assert_eq!(client.get_markets(&u32::MAX, &2).len(), 0);
    }

    #[test]
    fn test_get_markets_by_status_pagination_newest_first() {
        let (e, client, _, creator) = setup();
        let mut ids = Vec::new(&e);
        for _ in 0..5 {
            ids.push_back(make_market(&e, &client, &creator));
        }

        // Newest first: id 4, 3, 2, 1, 0
        let page1 = client.get_markets_by_status(&MarketStatus::Active, &0, &2);
        assert_eq!(page1.len(), 2);
        assert_eq!(page1.get(0).unwrap().id, ids.get(4).unwrap());
        assert_eq!(page1.get(1).unwrap().id, ids.get(3).unwrap());

        let page2 = client.get_markets_by_status(&MarketStatus::Active, &2, &2);
        assert_eq!(page2.len(), 2);
        assert_eq!(page2.get(0).unwrap().id, ids.get(2).unwrap());
        assert_eq!(page2.get(1).unwrap().id, ids.get(1).unwrap());

        let page3 = client.get_markets_by_status(&MarketStatus::Active, &4, &2);
        assert_eq!(page3.len(), 1);
        assert_eq!(page3.get(0).unwrap().id, ids.get(0).unwrap());

        // Beyond the end of the filtered result set.
        assert_eq!(
            client
                .get_markets_by_status(&MarketStatus::Active, &5, &2)
                .len(),
            0
        );
        assert_eq!(
            client
                .get_markets_by_status(&MarketStatus::Active, &100, &2)
                .len(),
            0
        );
    }

    #[test]
    fn test_guardians_pagination_bounds_and_clamping() {
        let (e, client, _, _) = setup();

        // No guardians registered yet: empty page, no error.
        assert_eq!(client.get_guardians_paginated(&0, &MAX_PAGE_LIMIT).len(), 0);
        assert_eq!(client.get_guardians_paginated(&5, &MAX_PAGE_LIMIT).len(), 0);

        // Limit 0 returns an empty page.
        assert_eq!(client.get_guardians_paginated(&0, &0).len(), 0);

        // Limit above MAX_PAGE_LIMIT is clamped (still empty, but must not error).
        assert_eq!(
            client
                .get_guardians_paginated(&0, &(MAX_PAGE_LIMIT + 50))
                .len(),
            0
        );
    }

    #[test]
    fn test_limit_zero_returns_empty_for_all_queries() {
        let (e, client, _, creator) = setup();
        for _ in 0..3 {
            make_market(&e, &client, &creator);
        }

        assert_eq!(client.get_markets(&0, &0).len(), 0);
        assert_eq!(
            client
                .get_markets_by_status(&MarketStatus::Active, &0, &0)
                .len(),
            0
        );
        assert_eq!(client.get_guardians_paginated(&0, &0).len(), 0);
    }

    #[test]
    fn test_status_limit_clamped_with_offset() {
        let (e, client, _, creator) = setup();
        for _ in 0..(MAX_PAGE_LIMIT + 10) {
            make_market(&e, &client, &creator);
        }

        // Offset past the end returns empty even with a huge limit.
        assert_eq!(
            client
                .get_markets_by_status(
                    &MarketStatus::Active,
                    &(MAX_PAGE_LIMIT + 10),
                    &(MAX_PAGE_LIMIT + 50)
                )
                .len(),
            0
        );

        // Offset within range still clamps the page size.
        let result = client.get_markets_by_status(
            &MarketStatus::Active,
            &5,
            &(MAX_PAGE_LIMIT + 50),
        );
        assert_eq!(result.len(), MAX_PAGE_LIMIT);
    }
}
