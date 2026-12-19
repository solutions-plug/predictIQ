-- Guard: a waitlist entry cannot be converted before it joined.
-- converted_at is NULL until conversion, otherwise it must be >= joined_at.
ALTER TABLE waitlist_entries
    ADD CONSTRAINT IF NOT EXISTS chk_waitlist_converted_at_after_joined
        CHECK (converted_at IS NULL OR converted_at >= joined_at);
