-- Private deck storage (2026-12-06).
-- Decks are no longer pinned to public IPFS. The file lives in private storage
-- on the server; pitch_deck_url keeps the same {site}/deck/<token> shape, but
-- the token is now a private file id. The founder decides whether the deck is
-- shown in the directory (deck_public, on by default). A hidden deck opens for
-- the founder, admins, investors whose deck request was approved, and anyone
-- the founder already has an accepted intro/connection with.

ALTER TABLE profiles ADD COLUMN IF NOT EXISTS deck_public BOOLEAN NOT NULL DEFAULT TRUE;
ALTER TABLE profiles ADD COLUMN IF NOT EXISTS deck_sha256 TEXT;
ALTER TABLE profiles ADD COLUMN IF NOT EXISTS deck_file_name TEXT;

CREATE TABLE IF NOT EXISTS deck_requests (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    startup_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    requester_user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'declined')),
    message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    decided_at TIMESTAMPTZ,
    UNIQUE (startup_user_id, requester_user_id)
);
CREATE INDEX IF NOT EXISTS deck_requests_startup_idx ON deck_requests (startup_user_id, status);

-- One rule for every place that shows or serves a deck.
CREATE OR REPLACE FUNCTION can_view_deck(viewer UUID, startup UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT
        COALESCE((SELECT deck_public FROM profiles WHERE user_id = startup), TRUE)
        OR viewer = startup
        OR EXISTS (SELECT 1 FROM users WHERE id = viewer AND is_admin = TRUE)
        OR EXISTS (
            SELECT 1 FROM deck_requests
            WHERE startup_user_id = startup AND requester_user_id = viewer AND status = 'approved'
        )
        OR EXISTS (
            SELECT 1 FROM connections
            WHERE status = 'accepted'
              AND ((from_user_id = viewer AND to_user_id = startup)
                OR (from_user_id = startup AND to_user_id = viewer))
        )
$$;
