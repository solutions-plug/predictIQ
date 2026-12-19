#[cfg(test)]
mod api_key_auth_tests {
    use predictiq_api::security::ApiKeyAuth;
    use predictiq_api::validation::validate_overlap_days;

    #[test]
    fn test_api_key_auth_verify_valid_key() {
        let auth = ApiKeyAuth::new(vec!["test-key-123".to_string(), "another-key".to_string()]);
        assert!(auth.verify("test-key-123"));
        assert!(auth.verify("another-key"));
    }

    #[test]
    fn test_api_key_auth_verify_invalid_key() {
        let auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        assert!(!auth.verify("wrong-key"));
        assert!(!auth.verify("test-key-12")); // Different length
        assert!(!auth.verify("test-key-1234")); // Different length
        assert!(!auth.verify(""));
    }

    #[test]
    fn test_api_key_auth_verify_empty_keys() {
        let auth = ApiKeyAuth::new(vec![]);
        assert!(!auth.verify("any-key"));
        assert!(!auth.verify(""));
    }

    #[test]
    fn test_api_key_auth_verify_edge_cases() {
        let auth = ApiKeyAuth::new(vec!["".to_string(), "a".to_string()]);
        assert!(auth.verify("")); // Empty string key
        assert!(auth.verify("a")); // Single character key
        assert!(!auth.verify("b")); // Same length but different content
    }

    #[test]
    fn test_api_key_auth_rejects_differing_length_keys() {
        let auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        // Shorter and longer candidates must never match a configured key.
        assert!(!auth.verify("test-key-12"));
        assert!(!auth.verify("test-key-1234"));
        assert!(!auth.verify("t"));
        assert!(!auth.verify("test-key-123-extra-suffix"));
    }

    #[test]
    fn test_api_key_auth_empty_key_never_matches_non_empty_keys() {
        let auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        assert!(!auth.verify(""));
    }

    #[test]
    fn test_api_key_auth_single_char_key_edge_cases() {
        let auth = ApiKeyAuth::new(vec!["a".to_string()]);
        assert!(auth.verify("a"));
        assert!(!auth.verify("b"));
        assert!(!auth.verify("aa"));
        assert!(!auth.verify(""));
    }

    #[test]
    fn test_api_key_auth_revoke_isolation_between_keys() {
        let mut auth = ApiKeyAuth::new(vec![
            "key-one".to_string(),
            "key-two".to_string(),
            "key-three".to_string(),
        ]);
        assert!(auth.revoke("key-two"));

        // Only the revoked key is rejected; siblings remain valid.
        assert!(auth.verify("key-one"));
        assert!(!auth.verify("key-two"));
        assert!(auth.verify("key-three"));
        assert!(auth.is_revoked("key-two"));
        assert!(!auth.is_revoked("key-one"));
        assert!(!auth.is_revoked("key-three"));
    }

    #[test]
    fn test_api_key_auth_revoke_idempotent_does_not_affect_others() {
        let mut auth = ApiKeyAuth::new(vec!["key-one".to_string(), "key-two".to_string()]);
        assert!(auth.revoke("key-one"));
        assert!(auth.revoke("key-one"));
        assert!(auth.revoke("key-one"));

        assert!(!auth.verify("key-one"));
        assert!(auth.verify("key-two"));
        assert!(!auth.is_revoked("key-two"));
    }

    #[test]
    fn test_api_key_auth_revoke_sets_revoked_at() {
        let mut auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        assert!(auth.revoke("test-key-123"));
        assert!(auth.is_revoked("test-key-123"));
    }

    #[test]
    fn test_api_key_auth_revoke_unknown_key() {
        let mut auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        assert!(!auth.revoke("unknown-key"));
        assert!(!auth.is_revoked("unknown-key"));
        assert!(!auth.is_revoked("test-key-123"));
    }

    #[test]
    fn test_api_key_auth_revoke_unknown_key_leaves_set_unchanged() {
        let mut auth = ApiKeyAuth::new(vec![
            "test-key-123".to_string(),
            "another-key".to_string(),
        ]);

        assert!(!auth.revoke("unknown-key"));
        assert!(!auth.is_revoked("unknown-key"));
        assert!(!auth.is_revoked("test-key-123"));
        assert!(!auth.is_revoked("another-key"));

        // The configured set must be untouched: all keys still verify.
        assert!(auth.verify("test-key-123"));
        assert!(auth.verify("another-key"));
    }

    #[test]
    fn test_api_key_auth_revoked_key_rejected_others_verify() {
        let mut auth = ApiKeyAuth::new(vec![
            "test-key-123".to_string(),
            "another-key".to_string(),
            "third-key".to_string(),
        ]);

        assert!(auth.revoke("another-key"));

        assert!(!auth.verify("another-key"));
        assert!(auth.is_revoked("another-key"));
        assert!(!auth.is_revoked("test-key-123"));
        assert!(!auth.is_revoked("third-key"));

        // Other keys in the same set are unaffected.
        assert!(auth.verify("test-key-123"));
        assert!(auth.verify("third-key"));
    }

    #[test]
    fn test_api_key_auth_empty_key_in_configured_set() {
        // Documents current behaviour: an empty string configured as a key is
        // accepted by verify("") alongside the other configured keys.
        let auth = ApiKeyAuth::new(vec!["".to_string(), "a".to_string()]);
        assert!(auth.verify(""));
        assert!(auth.verify("a"));
        assert!(!auth.verify("b"));
        assert!(!auth.verify("aa"));
    }

    #[test]
    fn test_api_key_auth_empty_key_not_accepted_when_not_configured() {
        let auth = ApiKeyAuth::new(vec!["test-key-123".to_string(), "a".to_string()]);
        assert!(!auth.verify(""));
        assert!(auth.verify("test-key-123"));
        assert!(auth.verify("a"));
    }

    #[test]
    fn test_api_key_auth_rejects_revoked_key() {
        let mut auth = ApiKeyAuth::new(vec!["test-key-123".to_string(), "another-key".to_string()]);
        assert!(auth.verify("test-key-123"));

        assert!(auth.revoke("test-key-123"));

        // Revoked key is rejected, other keys still work
        assert!(!auth.verify("test-key-123"));
        assert!(auth.verify("another-key"));
    }

    #[test]
    fn test_api_key_auth_revoke_is_idempotent() {
        let mut auth = ApiKeyAuth::new(vec!["test-key-123".to_string()]);
        assert!(auth.revoke("test-key-123"));
        assert!(auth.revoke("test-key-123"));
        assert!(!auth.verify("test-key-123"));
    }

    #[test]
    fn test_api_key_auth_constant_time_behavior() {
        // Behaviour-based check (no wall-clock timing): keys that share a prefix
        // with a valid key, or differ only in the final character, must be rejected.
        let keys = vec![
            "aaaaaaaaaaaaaaaa".to_string(),
            "baaaaaaaaaaaaaaaa".to_string(),
            "caaaaaaaaaaaaaaaa".to_string(),
            "daaaaaaaaaaaaaaaa".to_string(),
            "target-key-123456".to_string(),
        ];
        let auth = ApiKeyAuth::new(keys);

        // Near-matches differing only in the last character are rejected.
        assert!(!auth.verify("aaaaaaaaaaaaaaab"));
        assert!(!auth.verify("baaaaaaaaaaaaaaab"));
        assert!(!auth.verify("caaaaaaaaaaaaaaab"));
        assert!(!auth.verify("daaaaaaaaaaaaaaab"));
        assert!(!auth.verify("target-key-123457"));

        // Exact match still verifies.
        assert!(auth.verify("target-key-123456"));
    }

    #[test]
    fn test_api_key_auth_rejects_prefix_sharing_keys() {
        let valid = "target-key-123456";
        let auth = ApiKeyAuth::new(vec![valid.to_string()]);

        // Truncated prefix of the valid key must be rejected.
        assert!(!auth.verify("target-key-12345"));
        assert!(!auth.verify("target-key-"));
        assert!(!auth.verify("t"));

        // Valid key plus extra characters must be rejected.
        assert!(!auth.verify("target-key-1234567"));
        assert!(!auth.verify("target-key-123456-extra"));

        // Near-match differing only in the final character must be rejected.
        assert!(!auth.verify("target-key-123457"));

        // The exact key still verifies.
        assert!(auth.verify(valid));
    }

    #[test]
    fn test_rotate_api_key_rollback_on_failure() {
        // A failure partway through rotation must leave the previous key state
        // unchanged: the old key stays valid and no replacement is persisted.
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");

        let result = store.rotate_api_key(old_key, 7, /* fail_after_inserts = */ true);

        assert!(result.is_err(), "rotation should surface the failure");
        assert!(
            store.is_active(old_key),
            "old key must remain active after a failed rotation"
        );
        assert_eq!(
            store.active_key_count(),
            1,
            "failed rotation must not leave a partially written replacement key"
        );
    }

    #[test]
    fn test_rotate_api_key_success_replaces_key() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");

        let new_key = store
            .rotate_api_key(old_key, 7, false)
            .expect("rotation should succeed");

        assert_ne!(new_key, old_key);
        assert!(store.is_active(new_key));
        assert!(!store.is_active(old_key));
    }

    #[test]
    fn test_rotate_api_key_rejects_overlap_days_below_min() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");

        let err = store
            .rotate_api_key(old_key, 0, false)
            .expect_err("overlap_days below the minimum must be rejected");
        assert!(
            err.to_string().contains("overlap_days"),
            "error should clearly mention overlap_days, got: {err}"
        );
        assert!(store.is_active(old_key), "rejected rotation must not mutate state");
    }

    #[test]
    fn test_rotate_api_key_rejects_overlap_days_above_max() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");

        let err = store
            .rotate_api_key(old_key, u32::MAX, false)
            .expect_err("overlap_days above the maximum must be rejected");
        assert!(
            err.to_string().contains("overlap_days"),
            "error should clearly mention overlap_days, got: {err}"
        );
        assert!(store.is_active(old_key), "rejected rotation must not mutate state");
    }

    #[test]
    fn test_rotate_api_key_accepts_overlap_days_in_range() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");

        assert!(validate_overlap_days(OVERLAP_DAYS_MIN).is_ok());
        assert!(validate_overlap_days(OVERLAP_DAYS_MAX).is_ok());
        assert!(validate_overlap_days(OVERLAP_DAYS_MIN + 1).is_ok());

        let new_key = store
            .rotate_api_key(old_key, OVERLAP_DAYS_MAX, false)
            .expect("in-range overlap_days should be accepted");
        assert!(store.is_active(new_key));
    }

    #[test]
    fn test_rotate_api_key_rejects_revoked_key() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");
        assert!(store.revoke(old_key), "revoking a live key should succeed");

        let err = store
            .rotate_api_key(old_key, 7, false)
            .expect_err("rotating a revoked key must be rejected");
        assert!(
            err.to_string().contains("revoked"),
            "error should mention the key is revoked, got: {err}"
        );
        assert!(
            !store.is_active(old_key),
            "a revoked key must stay revoked after a rejected rotation"
        );
        assert_eq!(
            store.active_key_count(),
            0,
            "rejected rotation must not create a replacement key"
        );
    }

    #[test]
    fn test_rotate_api_key_rejects_expired_key() {
        let mut store = MockKeyStore::new();
        let old_key = store.insert_active_key("old-key-material");
        store.expire(old_key);

        let err = store
            .rotate_api_key(old_key, 7, false)
            .expect_err("rotating an expired key must be rejected");
        assert!(
            err.to_string().contains("expired"),
            "error should mention the key is expired, got: {err}"
        );
        assert!(
            !store.is_active(old_key),
            "an expired key must not become active after a rejected rotation"
        );
        assert_eq!(
            store.active_key_count(),
            0,
            "rejected rotation must not create a replacement key"
        );
    }

    #[test]
    fn test_revoke_api_key_twice_is_idempotent() {
        let mut store = MockKeyStore::new();
        let key = store.insert_active_key("old-key-material");

        assert!(store.revoke(key), "first revocation should succeed");
        assert!(!store.revoke(key), "second revocation should report no change");
        assert!(!store.is_active(key), "key must remain revoked");
        assert_eq!(
            store.active_key_count(),
            0,
            "double revocation must not resurrect or duplicate keys"
        );
    }

    #[test]
    fn test_validate_overlap_days_boundaries() {
        assert!(
            validate_overlap_days(OVERLAP_DAYS_MIN - 1).is_err(),
            "one below the minimum must be rejected"
        );
        assert!(
            validate_overlap_days(OVERLAP_DAYS_MIN).is_ok(),
            "the minimum must be accepted"
        );
        assert!(
            validate_overlap_days(OVERLAP_DAYS_MAX).is_ok(),
            "the maximum must be accepted"
        );
        assert!(
            validate_overlap_days(OVERLAP_DAYS_MAX + 1).is_err(),
            "one above the maximum must be rejected"
        );
    }

    #[test]
    fn test_rotate_api_key_generates_distinct_secure_keys() {
        let mut store = MockKeyStore::new();
        let first = store.insert_active_key("first");
        let second = store.insert_active_key("second");

        let a = store.rotate_api_key(first, 7, false).expect("rotation ok");
        let b = store.rotate_api_key(second, 7, false).expect("rotation ok");

        assert_ne!(a, b, "each rotation must produce fresh key material");
        assert!(a.len() >= 32, "generated key should have sufficient entropy");
    }
}
