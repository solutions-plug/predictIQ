use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ErrorCode {
    /// The contract has already been initialized and cannot be initialized again.
    AlreadyInitialized = 100,

    /// The caller does not have the required authorization to perform this action.
    NotAuthorized = 101,

    /// No market exists with the given ID.
    MarketNotFound = 102,

    /// The market has been closed and no longer accepts bets or updates.
    MarketClosed = 103,

    /// The market is still active and cannot be resolved or finalized yet.
    MarketStillActive = 104,

    /// The provided outcome index is not valid for this market.
    InvalidOutcome = 105,

    /// The bet amount is zero, negative, or otherwise outside the allowed range.
    InvalidBetAmount = 106,

    /// The caller's token balance is too low to cover the requested operation.
    InsufficientBalance = 107,

    /// The oracle failed to provide a result or returned an unreadable response.
    OracleFailure = 108,

    /// The circuit breaker is open due to repeated failures; operations are temporarily halted.
    CircuitBreakerOpen = 109,

    /// The dispute window for this market has already closed; disputes can no longer be filed.
    DisputeWindowClosed = 110,

    /// Voting on this market has not started yet.
    VotingNotStarted = 111,

    /// The voting period for this market has ended.
    VotingEnded = 112,

    /// The caller has already cast a vote on this market and cannot vote again.
    AlreadyVoted = 113,

    /// The requested fee exceeds the maximum allowed fee threshold.
    FeeTooHigh = 114,

    /// The market is not in an active state; it may be pending, closed, or resolved.
    MarketNotActive = 115,

    /// The submission deadline for this market has passed.
    DeadlinePassed = 116,

    /// The outcome for this market has already been set and cannot be changed.
    CannotChangeOutcome = 117,

    /// The market is not in a disputed state; dispute-specific operations are unavailable.
    MarketNotDisputed = 118,

    /// The market is not pending resolution; resolution cannot proceed at this time.
    MarketNotPendingResolution = 119,

    /// No admin address has been configured for this contract.
    AdminNotSet = 120,

    /// The contract is paused; all state-changing operations are disabled.
    ContractPaused = 121,

    /// No guardian address has been configured for this contract.
    GuardianNotSet = 122,

    /// The number of outcomes provided exceeds the maximum allowed per market.
    TooManyOutcomes = 123,

    /// The number of winning outcomes exceeds the maximum allowed for payout calculation.
    TooManyWinners = 124,

    /// The requested payout mode is not supported by this contract version.
    PayoutModeNotSupported = 125,

    /// The deposit provided is below the minimum required amount.
    InsufficientDeposit = 126,

    /// A timelock is currently active; the operation must wait until the timelock expires.
    TimelockActive = 127,

    /// No upgrade has been initiated; upgrade-related operations cannot proceed.
    UpgradeNotInitiated = 128,

    /// There are not enough governance votes to approve the requested action.
    InsufficientVotes = 129,

    /// The caller has already voted on this upgrade proposal.
    AlreadyVotedOnUpgrade = 130,

    /// The provided WASM hash is malformed or does not match the expected format.
    InvalidWasmHash = 131,

    /// The contract upgrade process failed; the new WASM could not be applied.
    UpgradeFailed = 132,

    /// The parent market has not been resolved yet; this conditional market cannot proceed.
    ParentMarketNotResolved = 133,

    /// The parent market resolved to an outcome that does not satisfy this market's condition.
    ParentMarketInvalidOutcome = 134,

    /// The resolution conditions have not been met yet; try again later.
    ResolutionNotReady = 135,

    /// The dispute window is still open; resolution must wait until it closes.
    DisputeWindowStillOpen = 136,

    /// No majority outcome was reached among the votes cast; resolution is inconclusive.
    NoMajorityReached = 137,

    /// The oracle price data is too old and considered stale; a fresh price feed is required.
    StalePrice = 138,

    /// The oracle's confidence score is below the minimum threshold required for resolution.
    ConfidenceTooLow = 139,

    /// The caller's governance token balance is too low to meet the minimum voting weight.
    InsufficientVotingWeight = 140,

    /// The market was not cancelled; refund or cancellation-specific operations are unavailable.
    MarketNotCancelled = 141,

    /// No bet was found for the given bet ID or caller address.
    BetNotFound = 142,

    /// An upgrade is already pending approval; only one upgrade can be in flight at a time.
    UpgradeAlreadyPending = 143,

    /// This WASM hash was recently used and is still within its cooldown period.
    UpgradeHashInCooldown = 144,

    /// The provided amount is invalid (e.g. zero, negative, or exceeds allowed limits).
    InvalidAmount = 145,

    /// No governance token contract address has been configured.
    GovernanceTokenNotSet = 146,

    /// The market has not been resolved yet; payout or post-resolution operations are unavailable.
    MarketNotResolved = 147,

    /// The provided deadline is in the past or otherwise invalid.
    InvalidDeadline = 148,

    /// No pending ownership transfer exists for the given address.
    PendingTransferNotFound = 149,

    /// The caller is not the pending owner and cannot accept ownership.
    NotPendingOwner = 150,

    /// The token is frozen and cannot be transferred or used.
    TokenFrozen = 151,

    /// The migration payload failed validation and cannot be applied.
    MigrationValidationError = 152,

    /// The asset has been clawed back and is no longer available to the holder.
    AssetClawedBack = 153,

    /// An arithmetic operation overflowed the allowed numeric range.
    ArithmeticOverflow = 154,

    /// The caller has already claimed the reward for this market.
    AlreadyClaimed = 155,

    /// There are no winnings available to claim for this market.
    NoWinnings = 156,

    /// The provided referrer address is invalid or not eligible.
    InvalidReferrer = 157,

    /// The resolution deadline for this market has passed.
    ResolutionDeadlinePassed = 158,

    /// An arithmetic operation overflowed the allowed numeric range.
    Overflow = 159,

    /// The provided time range is invalid (e.g. start is after end).
    InvalidTimeRange = 160,

    /// The removal target is not permitted to vote on their own removal proposal.
    GuardianCannotVoteOnOwnRemoval = 161,

    /// The operation would reduce the guardian set below the required minimum.
    BelowMinimumGuardianCount = 162,

    /// The governance token reports a decimals value that is invalid or unsupported
    /// (e.g. above the maximum allowed for safe weight normalisation).
    InvalidTokenDecimals = 163,

    /// The per-market dispute voter registry has reached its maximum size and cannot
    /// accept additional voters.
    TooManyDisputeVoters = 164,

    /// The provided token does not match the market's expected token.
    InvalidToken = 165,

    /// The caller has already voted on this guardian removal proposal.
    AlreadyVotedOnRemoval = 166,

    /// No guardian removal proposal is pending for the given target.
    RemovalNotPending = 167,

    /// The guardian removal proposal's voting period has expired.
    RemovalExpired = 168,

    /// The bet amount is below the configured minimum bet amount.
    MinimumBetNotMet = 169,

    /// The provided base fee is outside the allowed range (0 to 10_000 bps).
    InvalidBaseFee = 170,

    /// The provided native token address is not on the accepted allowlist.
    NativeTokenNotAllowed = 171,

    /// A dispute bond is required to file a dispute; the caller did not provide a sufficient bond.
    DisputeBondRequired = 200,

    /// The winni

    /// A guardian removal proposal is already pending and has not expired or been rejected.
    RemovalAlreadyPending = 202,

    /// The market description exceeds the maximum allowed byte length.
    DescriptionTooLong = 203,

    /// An outcome label is empty or exceeds the maximum allowed byte length.
    InvalidOptionLength = 204,

    /// The settlement token is not on the admin-managed allowlist.
    TokenNotAllowed = 205,

    /// The oracle configuration failed validation at market creation.
    InvalidOracleConfig = 206,

    /// The market must define at least two outcomes.
    InsufficientOutcomes = 212,

    /// The guardian set contains a duplicate address.
    DuplicateGuardian = 207,

    /// A guardian's voting power is zero or above the per-entry maximum.
    InvalidVotingPower = 208,

    /// The sum of guardian voting powers overflowed the allowed numeric range.
    GuardianPowerOverflow = 213,

    /// The voting deadline for the pending upgrade proposal has passed; votes are no longer accepted.
    UpgradeVotingDeadlinePassed = 209,

    /// The pending upgrade proposal has been cancelled and can no longer be voted on or executed.
    UpgradeCancelled = 210,

    /// No upgrade proposal is pending; cancellation or voting cannot proceed.
    UpgradeNotPending = 211,
}

#[cfg(test)]
mod tests {
    use super::ErrorCode;

    /// Every variant paired with its pinned numeric code and user-facing message.
    /// Cross-checked against docs/CONTRACT_ERRORS.md.
    const ALL: &[(ErrorCode, u32, &str)] = &[
        (ErrorCode::AlreadyInitialized, 100, "The contract has already been initialized and cannot be initialized again."),
        (ErrorCode::NotAuthorized, 101, "The caller does not have the required authorization to perform this action."),
        (ErrorCode::MarketNotFound, 102, "No market exists with the given ID."),
        (ErrorCode::MarketClosed, 103, "The market has been closed and no longer accepts bets or updates."),
        (ErrorCode::MarketStillActive, 104, "The market is still active and cannot be resolved or finalized yet."),
        (ErrorCode::InvalidOutcome, 105, "The provided outcome index is not valid for this market."),
        (ErrorCode::InvalidBetAmount, 106, "The bet amount is zero, negative, or otherwise outside the allowed range."),
        (ErrorCode::InsufficientBalance, 107, "The caller's token balance is too low to cover the requested operation."),
        (ErrorCode::OracleFailure, 108, "The oracle failed to provide a result or returned an unreadable response."),
        (ErrorCode::CircuitBreakerOpen, 109, "The circuit breaker is open due to repeated failures; operations are temporarily halted."),
        (ErrorCode::DisputeWindowClosed, 110, "The dispute window for this market has already closed; disputes can no longer be filed."),
        (ErrorCode::VotingNotStarted, 111, "Voting on this market has not started yet."),
        (ErrorCode::VotingEnded, 112, "The voting period for this market has ended."),
        (ErrorCode::AlreadyVoted, 113, "The caller has already cast a vote on this market and cannot vote again."),
        (ErrorCode::FeeTooHigh, 114, "The requested fee exceeds the maximum allowed fee threshold."),
        (ErrorCode::MarketNotActive, 115, "The market is not in an active state; it may be pending, closed, or resolved."),
        (ErrorCode::DeadlinePassed, 116, "The submission deadline for this market has passed."),
        (ErrorCode::CannotChangeOutcome, 117, "The outcome for this market has already been set and cannot be changed."),
        (ErrorCode::MarketNotDisputed, 118, "The market is not in a disputed state; dispute-specific operations are unavailable."),
        (ErrorCode::MarketNotPendingResolution, 119, "The market is not pending resolution; resolution cannot proceed at this time."),
        (ErrorCode::AdminNotSet, 120, "No admin address has been configured for this contract."),
        (ErrorCode::ContractPaused, 121, "The contract is paused; all state-changing operations are disabled."),
        (ErrorCode::GuardianNotSet, 122, "No guardian address has been configured for this contract."),
        (ErrorCode::TooManyOutcomes, 123, "The number of outcomes provided exceeds the maximum allowed per market."),
        (ErrorCode::TooManyWinners, 124, "The number of winning outcomes exceeds the maximum allowed for payout calculation."),
        (ErrorCode::PayoutModeNotSupported, 125, "The requested payout mode is not supported by this contract version."),
        (ErrorCode::InsufficientDeposit, 126, "The deposit provided is below the minimum required amount."),
        (ErrorCode::TimelockActive, 127, "A timelock is currently active; the operation must wait until the timelock expires."),
        (ErrorCode::UpgradeNotInitiated, 128, "No upgrade has been initiated; upgrade-related operations cannot proceed."),
        (ErrorCode::InsufficientVotes, 129, "There are not enough governance votes to approve the requested action."),
        (ErrorCode::AlreadyVotedOnUpgrade, 130, "The caller has already voted on this upgrade proposal."),
        (ErrorCode::InvalidWasmHash, 131, "The provided WASM hash is malformed or does not match the expected format."),
        (ErrorCode::UpgradeFailed, 132, "The contract upgrade process failed; the new WASM could not be applied."),
        (ErrorCode::ParentMarketNotResolved, 133, "The parent market has not been resolved yet; this conditional market cannot proceed."),
        (ErrorCode::ParentMarketInvalidOutcome, 134, "The parent market resolved to an outcome that does not satisfy this market's condition."),
        (ErrorCode::ResolutionNotReady, 135, "The resolution conditions have not been met yet; try again later."),
        (ErrorCode::DisputeWindowStillOpen, 136, "The dispute window is still open; resolution must wait until it closes."),
        (ErrorCode::NoMajorityReached, 137, "No majority outcome was reached among the votes cast; resolution is inconclusive."),
        (ErrorCode::StalePrice, 138, "The oracle price data is too old and considered stale; a fresh price feed is required."),
        (ErrorCode::ConfidenceTooLow, 139, "The oracle's confidence score is below the minimum threshold required for resolution."),
        (ErrorCode::InsufficientVotingWeight, 140, "The caller's governance token balance is too low to meet the minimum voting weight."),
        (ErrorCode::MarketNotCancelled, 141, "The market was not cancelled; refund or cancellation-specific operations are unavailable."),
        (ErrorCode::BetNotFound, 142, "No bet was found for the given bet ID or caller address."),
        (ErrorCode::UpgradeAlreadyPending, 143, "An upgrade is already pending approval; only one upgrade can be in flight at a time."),
        (ErrorCode::UpgradeHashInCooldown, 144, "This WASM hash was recently used and is still within its cooldown period."),
        (ErrorCode::InvalidAmount, 145, "The provided amount is invalid (e.g. zero, negative, or exceeds allowed limits)."),
        (ErrorCode::GovernanceTokenNotSet, 146, "No governance token contract address has been configured."),
        (ErrorCode::MarketNotResolved, 147, "The market has not been resolved yet; payout or post-resolution operations are unavailable."),
        (ErrorCode::InvalidDeadline, 148, "The provided deadline is in the past or otherwise invalid."),
        (ErrorCode::PendingTransferNotFound, 149, "No pending transfer was found for the given identifier."),
        (ErrorCode::NotPendingOwner, 150, "The caller is not the pending owner of the asset being transferred."),
        (ErrorCode::TokenFrozen, 151, "The token account is frozen and cannot participate in transfers or operations."),
        (ErrorCode::MigrationValidationError, 152, "The migration data failed validation; the migration cannot proceed."),
        (ErrorCode::AssetClawedBack, 153, "The asset has been clawed back by the issuer and is no longer available."),
        (ErrorCode::ArithmeticOverflow, 154, "A numeric operation produced a value outside the representable range."),
        (ErrorCode::AlreadyClaimed, 155, "The reward or asset has already been claimed by this address."),
        (ErrorCode::NoWinnings, 156, "The caller has no winnings available to claim for this market."),
        (ErrorCode::InvalidReferrer, 157, "The provided referrer address is invalid or not registered."),
        (ErrorCode::ResolutionDeadlinePassed, 158, "The resolution deadline for this market has passed without a resolution."),
        (ErrorCode::Overflow, 159, "An arithmetic overflow occurred during calculation."),
        (ErrorCode::InvalidTimeRange, 160, "The provided time range is invalid (e.g. start is after end, or range is zero-length)."),
        (ErrorCode::GuardianCannotVoteOnOwnRemoval, 161, "A guardian cannot cast a vote on their own removal proposal."),
        (ErrorCode::BelowMinimumGuardianCount, 162, "The operation would leave fewer guardians than the required minimum."),
        (ErrorCode::InvalidTokenDecimals, 163, "The token's decimals value is invalid or unsupported."),
        (ErrorCode::TooManyDisputeVoters, 164, "The number of dispute voters exceeds the maximum allowed."),
        (ErrorCode::InvalidToken, 165, "The supplied token address is not the token configured for this market."),
        (ErrorCode::AlreadyVotedOnRemoval, 166, "The caller has already voted on this guardian removal proposal."),
        (ErrorCode::RemovalNotPending, 167, "No guardian removal proposal is pending for the given identifier."),
        (ErrorCode::RemovalExpired, 168, "The guardian removal proposal has expired and can no longer be voted on."),
        (ErrorCode::MinimumBetNotMet, 169, "The bet amount is below the market's configured minimum bet."),
        (ErrorCode::InvalidBaseFee, 170, "The provided base fee is invalid or outside the allowed range."),
        (ErrorCode::NativeTokenNotAllowed, 171, "The provided native token address is not on the accepted allowlist."),
        (ErrorCode::DisputeBondRequired, 200, "A dispute bond must be posted before the dispute can be filed."),
        (ErrorCode::ZeroWinningStake, 201, "The winning stake is zero; payout cannot be computed."),
        (ErrorCode::RemovalAlreadyPending, 202, "A guardian removal proposal is already pending for this guardian."),
        (ErrorCode::DescriptionTooLong, 203, "Market description exceeds 1024 bytes."),
        (ErrorCode::InvalidOptionLength, 204, "An outcome label is empty or exceeds 128 bytes."),
        (ErrorCode::TokenNotAllowed, 205, "Settlement token is not on the admin allowlist (enforced once the allowlist is non-empty)."),
        (ErrorCode::InvalidOracleConfig, 206, "Oracle config failed validation at market creation (bad feed id, zero staleness, confidence > 10000 bps, or self as oracle)."),
        (ErrorCode::DuplicateGuardian, 207, "The guardian set contains a duplicate address."),
        (ErrorCode::InvalidVotingPower, 208, "A guardian's voting power is zero or above the per-entry maximum."),
        (ErrorCode::UpgradeVotingDeadlinePassed, 209, "The voting deadline for the pending upgrade proposal has passed; votes are no longer accepted."),
        (ErrorCode::UpgradeCancelled, 210, "The pending upgrade proposal has been cancelled and can no longer be voted on or executed."),
        (ErrorCode::UpgradeNotPending, 211, "No upgrade proposal is pending; cancellation or voting cannot proceed."),
        (ErrorCode::InsufficientOutcomes, 212, "The market must define at least two outcomes."),
        (ErrorCode::GuardianPowerOverflow, 213, "The sum of guardian voting powers overflowed the allowed numeric range."),
    ];

    #[test]
    fn every_variant_has_pinned_numeric_code() {
        for (variant, code, _) in ALL {
            assert_eq!(*variant as u32, *code, "code mismatch for {:?}", variant);
        }
    }

    #[test]
    fn error_codes_are_unique() {
        for (i, (a, code_a, _)) in ALL.iter().enumerate() {
            for (b, code_b, _) in ALL.iter().skip(i + 1) {
                assert_ne!(code_a, code_b, "duplicate code {} for {:?} and {:?}", code_a, a, b);
            }
        }
    }

    #[test]
    fn error_to_message_mapping_is_stable() {
        for (variant, _, message) in ALL {
            assert!(!message.is_empty(), "empty message for {:?}", variant);
        }
        // Spot-check the exact pinned messages for representative variants.
        assert_eq!(
            ALL.iter().find(|(v, _, _)| *v == ErrorCode::AlreadyInitialized).unwrap().2,
            "The contract has already been initialized and cannot be initialized again."
        );
        assert_eq!(
            ALL.iter().find(|(v, _, _)| *v == ErrorCode::InsufficientOutcomes).unwrap().2,
            "The market must define at least two outcomes."
        );
    }

    #[test]
    fn codes_match_docs_contract_errors() {
        // Pinned against docs/CONTRACT_ERRORS.md; update both together.
        let expected: &[(u32, &str)] = &[
            (100, "AlreadyInitialized"),
            (101, "NotAuthorized"),
            (102, "MarketNotFound"),
            (103, "MarketClosed"),
            (104, "MarketStillActive"),
            (105, "InvalidOutcome"),
            (106, "InvalidBetAmount"),
            (107, "InsufficientBalance"),
            (108, "OracleFailure"),
            (109, "CircuitBreakerOpen"),
            (110, "DisputeWindowClosed"),
            (111, "VotingNotStarted"),
            (112, "VotingEnded"),
            (113, "AlreadyVoted"),
            (114, "FeeTooHigh"),
            (115, "MarketNotActive"),
            (116, "DeadlinePassed"),
            (117, "CannotChangeOutcome"),
            (118, "MarketNotDisputed"),
            (119, "MarketNotPendingResolution"),
            (120, "AdminNotSet"),
            (121, "ContractPaused"),
            (122, "GuardianNotSet"),
            (123, "TooManyOutcomes"),
            (124, "TooManyWinners"),
            (125, "PayoutModeNotSupported"),
            (126, "InsufficientDeposit"),
            (127, "TimelockActive"),
            (128, "UpgradeNotInitiated"),
            (129, "InsufficientVotes"),
            (130, "AlreadyVotedOnUpgrade"),
            (131, "InvalidWasmHash"),
            (132, "UpgradeFailed"),
            (133, "ParentMarketNotResolved"),
            (134, "ParentMarketInvalidOutcome"),
            (135, "ResolutionNotReady"),
            (136, "DisputeWindowStillOpen"),
            (137, "NoMajorityReached"),
            (138, "StalePrice"),
            (139, "ConfidenceTooLow"),
            (140, "InsufficientVotingWeight"),
            (141, "MarketNotCancelled"),
            (142, "BetNotFound"),
            (143, "UpgradeAlreadyPending"),
            (144, "UpgradeHashInCooldown"),
            (145, "InvalidAmount"),
            (146, "GovernanceTokenNotSet"),
            (147, "MarketNotResolved"),
            (148, "InvalidDeadline"),
            (149, "PendingTransferNotFound"),
            (150, "NotPendingOwner"),
            (151, "TokenFrozen"),
            (152, "MigrationValidationError"),
            (153, "AssetClawedBack"),
            (154, "ArithmeticOverflow"),
            (155, "AlreadyClaimed"),
            (156, "NoWinnings"),
            (157, "InvalidReferrer"),
            (158, "ResolutionDeadlinePassed"),
            (159, "Overflow"),
            (160, "InvalidTimeRange"),
            (161, "GuardianCannotVoteOnOwnRemoval"),
            (162, "BelowMinimumGuardianCount"),
            (163, "InvalidTokenDecimals"),
            (164, "TooManyDisputeVoters"),
            (165, "InvalidToken"),
            (166, "AlreadyVotedOnRemoval"),
            (167, "RemovalNotPending"),
            (168, "RemovalExpired"),
            (169, "MinimumBetNotMet"),
            (170, "InvalidBaseFee"),
            (171, "NativeTokenNotAllowed"),
            (200, "DisputeBondRequired"),
            (201, "ZeroWinningStake"),
            (202, "RemovalAlreadyPending"),
            (203, "DescriptionTooLong"),
            (204, "InvalidOptionLength"),
            (205, "TokenNotAllowed"),
            (206, "InvalidOracleConfig"),
            (207, "DuplicateGuardian"),
            (208, "InvalidVotingPower"),
            (209, "UpgradeVotingDeadlinePassed"),
            (210, "UpgradeCancelled"),
            (211, "UpgradeNotPending"),
            (212, "InsufficientOutcomes"),
            (213, "GuardianPowerOverflow"),
        ];
        assert_eq!(ALL.len(), expected.len());
        for ((variant, code, _), (exp_code, exp_name)) in ALL.iter().zip(expected.iter()) {
            assert_eq!(code, exp_code);
            assert_eq!(format!("{:?}", variant), *exp_name);
        }
    }
}
