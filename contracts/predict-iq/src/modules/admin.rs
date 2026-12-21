use crate::errors::ErrorCode;
use crate::modules::events;
use crate::types::{ConfigKey, GOV_TTL_HIGH_THRESHOLD, GOV_TTL_LOW_THRESHOLD};
use soroban_sdk::{Address, Env};

fn bump_gov_ttl(e: &Env, key: &ConfigKey) {
    e.storage()
        .persistent()
        .extend_ttl(key, GOV_TTL_LOW_THRESHOLD, GOV_TTL_HIGH_THRESHOLD);
}

/// Low-level storage writer for the Admin slot. This does **not** perform any
/// authorization check; callers must verify auth before invoking it.
///
/// Trusted callers:
/// - `accept_admin` — the incoming admin has already called `require_auth()`
///   and matched the pending transfer.
/// - `initialize` (in `lib.rs`) — the incoming admin's `require_auth()` is
///   performed before this is called, so a front-runner cannot install
///   themselves as admin.
///
/// Do not call this from any other path without an explicit auth check.
pub fn set_admin(e: &Env, admin: Address) {
    e.storage().persistent().set(&ConfigKey::Admin, &admin);
    bump_gov_ttl(e, &ConfigKey::Admin);
}

pub fn get_admin(e: &Env) -> Option<Address> {
    e.storage().persistent().get(&ConfigKey::Admin)
}

/// Require master Admin role - reserved for structural changes (upgrades, role assignments)
pub fn require_admin(e: &Env) -> Result<(), ErrorCode> {
    let admin: Address = get_admin(e).ok_or(ErrorCode::NotAuthorized)?;
    admin.require_auth();
    Ok(())
}

/// Separation of powers: the Admin and the Guardian must never be the same
/// address. `governance::initialize_guardians` and `add_guardian` already
/// reject a guardian that equals the current Admin; the admin-transfer path
/// below enforces the symmetric check so a sitting guardian cannot become
/// Admin (and vice versa) through `propose_admin`/`accept_admin`.
fn ensure_not_guardian(e: &Env, candidate: &Address) -> Result<(), ErrorCode> {
    if get_guardian(e).as_ref() == Some(candidate) {
        return Err(ErrorCode::NotAuthorized);
    }
    Ok(())
}

/// Step 1: current admin proposes a new owner. The new owner must call `accept_admin` to complete.
/// Rejects a `new_admin` that is currently in the guardian set (separation of powers).
pub fn propose_admin(e: &Env, new_admin: Address) -> Result<(), ErrorCode> {
    require_admin(e)?;
    ensure_not_guardian(e, &new_admin)?;
    e.storage()
        .persistent()
        .set(&ConfigKey::PendingAdmin, &new_admin);
    bump_gov_ttl(e, &ConfigKey::PendingAdmin);
    let current_admin = get_admin(e).unwrap_or_else(|| new_admin.clone());
    events::emit_admin_transfer_proposed(e, &current_admin, &new_admin);
    Ok(())
}

/// Step 2: the pending admin accepts ownership, completing the transfer.
/// Rejects the transfer if the incoming admin is currently in the guardian set
/// (separation of powers), mirroring the guardian-addition checks in governance.rs.
pub fn accept_admin(e: &Env, caller: Address) -> Result<(), ErrorCode> {
    caller.require_auth();
    let pending: Address = e
        .storage()
        .persistent()
        .get(&ConfigKey::PendingAdmin)
        .ok_or(ErrorCode::PendingTransferNotFound)?;
    if pending != caller {
        return Err(ErrorCode::NotPendingOwner);
    }
    ensure_not_guardian(e, &pending)?;
    let previous_admin = get_admin(e).unwrap_or_else(|| pending.clone());
    set_admin(e, pending.clone());
    e.storage().persistent().remove(&ConfigKey::PendingAdmin);
    events::emit_admin_transferred(e, &previous_admin, &pending);
    Ok(())
}

/// Cancel a pending ownership transfer (current admin only).
pub fn cancel_admin_transfer(e: &Env) -> Result<(), ErrorCode> {
    require_admin(e)?;
    if !e.storage().persistent().has(&ConfigKey::PendingAdmin) {
        return Err(ErrorCode::PendingTransferNotFound);
    }
    e.storage().persistent().remove(&ConfigKey::PendingAdmin);
    Ok(())
}

pub fn set_guardian(e: &Env, guardian: Address) -> Result<(), ErrorCode> {
    require_admin(e)?;
    e.storage()
        .persistent()
        .set(&ConfigKey::GuardianAccount, &guardian);
    bump_gov_ttl(e, &ConfigKey::GuardianAccount);
    events::emit_guardian_set(e, &guardian);
    Ok(())
}

/// Clear the guardian slot (current admin only). Emits a `guardian-cleared`
/// event so indexers can observe the removal of the guardian.
pub fn clear_guardian(e: &Env) -> Result<(), ErrorCode> {
    require_admin(e)?;
    let previous = get_guardian(e).ok_or(ErrorCode::NotAuthorized)?;
    e.storage().persistent().remove(&ConfigKey::GuardianAccount);
    events::emit_guardian_cleared(e, &previous);
    Ok(())
}

pub fn get_guardian(e: &Env) -> Option<Address> {
    e.storage().persistent().get(&ConfigKey::GuardianAccount)
}

pub fn require_guardian(e: &Env) -> Result<(), ErrorCode> {
    let guardian: Address = get_guardian(e).ok_or(ErrorCode::NotAuthorized)?;
    guardian.require_auth();
    Ok(())
}

pub fn set_governance_token(e: &Env, token: Address) -> Result<(), ErrorCode> {
    require_admin(e)?;
    e.storage()
        .instance()
        .set(&ConfigKey::GovernanceToken, &token);
    Ok(())
}

#[cfg(test)]
mod ownership_transfer_tests {
    use super::{
        accept_admin, cancel_admin_transfer, clear_guardian, get_admin, propose_admin, set_admin,
        set_guardian,
    };
    use crate::errors::ErrorCode;
    use soroban_sdk::{testutils::Address as _, Address, Env};

    #[test]
    fn successful_two_step_transfer() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        let new_owner = Address::generate(&e);
        set_admin(&e, owner.clone());

        propose_admin(&e, new_owner.clone()).unwrap();
        accept_admin(&e, new_owner.clone()).unwrap();

        assert_eq!(get_admin(&e), Some(new_owner));
    }

    #[test]
    fn wrong_address_cannot_accept() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        let new_owner = Address::generate(&e);
        let attacker = Address::generate(&e);
        set_admin(&e, owner.clone());

        propose_admin(&e, new_owner.clone()).unwrap();
        let err = accept_admin(&e, attacker).unwrap_err();
        assert_eq!(err, ErrorCode::NotPendingOwner);
        // Original owner unchanged
        assert_eq!(get_admin(&e), Some(owner));
    }

    #[test]
    fn admin_can_cancel_pending_transfer() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        let new_owner = Address::generate(&e);
        set_admin(&e, owner.clone());

        propose_admin(&e, new_owner).unwrap();
        cancel_admin_transfer(&e).unwrap();

        // Accepting after cancellation should fail
        let err = cancel_admin_transfer(&e).unwrap_err();
        assert_eq!(err, ErrorCode::PendingTransferNotFound);
        assert_eq!(get_admin(&e), Some(owner));
    }

    #[test]
    fn accept_without_proposal_fails() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        set_admin(&e, owner);
        let caller = Address::generate(&e);
        let err = accept_admin(&e, caller).unwrap_err();
        assert_eq!(err, ErrorCode::PendingTransferNotFound);
    }

    #[test]
    fn propose_admin_rejects_current_guardian() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        set_admin(&e, owner.clone());

        let guardian = Address::generate(&e);
        set_guardian(&e, guardian.clone()).unwrap();

        // A sitting guardian cannot be proposed as the incoming admin.
        let err = propose_admin(&e, guardian).unwrap_err();
        assert_eq!(err, ErrorCode::NotAuthorized);
        assert_eq!(get_admin(&e), Some(owner));
    }

    #[test]
    fn accept_admin_rejects_current_guardian() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        set_admin(&e, owner.clone());

        let guardian = Address::generate(&e);
        set_guardian(&e, guardian.clone()).unwrap();

        // Simulate a pending transfer that bypassed propose_admin's check
        // (e.g. guardian added after proposal) and confirm accept_admin still
        // enforces the separation-of-powers invariant.
        e.storage()
            .persistent()
            .set(&crate::types::ConfigKey::PendingAdmin, &guardian);

        let err = accept_admin(&e, guardian).unwrap_err();
        assert_eq!(err, ErrorCode::NotAuthorized);
        // Admin unchanged and pending transfer left intact for cancellation.
        assert_eq!(get_admin(&e), Some(owner));
    }

    #[test]
    fn clear_guardian_removes_and_emits() {
        let e = Env::default();
        e.mock_all_auths();
        let owner = Address::generate(&e);
        set_admin(&e, owner);

        let guardian = Address::generate(&e);
        set_guardian(&e, guardian).unwrap();
        clear_guardian(&e).unwrap();

        assert_eq!(super::get_guardian(&e), None);
        // Clearing again fails because no guardian is set.
        let err = clear_guardian(&e).unwrap_err();
        assert_eq!(err, ErrorCode::NotAuthorized);
    }
}

/// Issue #1195: admin::set_fee_admin/get_fee_admin used to write/read
/// ConfigKey::GuardianAccount — the same key set_guardian/get_guardian use —
/// instead of the dedicated ConfigKey::FeeAdmin key that fees::set_fee_admin
/// correctly uses. The landmine functions have been removed; this test
/// confirms the guardian address is never touched by the real fee-admin flow.
#[cfg(test)]
mod fee_admin_guardian_isolation_tests {
    use super::{get_guardian, set_admin, set_guardian};
    use crate::modules::fees;
    use soroban_sdk::{testutils::Address as _, Address, Env};

    #[test]
    fn fee_admin_flow_does_not_affect_guardian_address() {
        let e = Env::default();
        e.mock_all_auths();

        let owner = Address::generate(&e);
        set_admin(&e, owner);

        let guardian = Address::generate(&e);
        set_guardian(&e, guardian.clone()).unwrap();

        let fee_admin = Address::generate(&e);
        fees::set_fee_admin(&e, fee_admin.clone()).unwrap();

        // The guardian address must be unchanged by the fee-admin flow, and
        // the fee-admin and guardian addresses must be independently readable.
        assert_eq!(get_guardian(&e), Some(guardian));
        assert_eq!(fees::get_fee_admin(&e), Some(fee_admin));
    }
}
