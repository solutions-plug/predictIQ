-- Minimal waitlist_entries table definition used by the seed tests.
-- Mirrors migration 004_create_waitlist_entries.sql and the guard added in
-- migration 025_waitlist_converted_at_guard.sql.
CREATE TABLE IF NOT EXISTS waitlist_entries (
    id             UUID         PRIMARY KEY DEFAULT gen_random_uuid(),
    email          VARCHAR(255) NOT NULL UNIQUE,
    status         VARCHAR(50)  NOT NULL DEFAULT 'pending',
    source         VARCHAR(100),
    priority_score INTEGER      NOT NULL DEFAULT 0,
    joined_at      TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    converted_at   TIMESTAMPTZ,
    created_at     TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    updated_at     TIMESTAMPTZ  NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_waitlist_converted_at_after_joined
        CHECK (converted_at IS NULL OR converted_at >= joined_at)
);
