-- Rollback for 025_waitlist_converted_at_guard.sql
ALTER TABLE waitlist_entries
    DROP CONSTRAINT IF EXISTS chk_waitlist_converted_at_after_joined;
