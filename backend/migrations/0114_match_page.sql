-- Match page (2026-12-12): Kevin links a match to a simple page where the
-- person can ask for the intro or pass, without signing in.

-- "In short" + Kevin's notes about a person or company, made once per
-- profile version and shown on every match page about them.
CREATE TABLE IF NOT EXISTS profile_notes (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    in_short TEXT NOT NULL,
    notes JSONB NOT NULL DEFAULT '[]'::jsonb,
    made_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- The match's owner passed on it (from the match page): it leaves their list.
ALTER TABLE kevin_matches ADD COLUMN IF NOT EXISTS owner_passed_at TIMESTAMPTZ;
