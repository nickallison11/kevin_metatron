-- "Ask Kevin to reach out" (2026-12-22): a founder writes to an investor in
-- My Investors, or an investor to a founder in My Founders, through Kevin.
-- One row per contact: the draft until sent_at is set, then the record of
-- what was sent. Rows outlive the contact, so deleting and adding someone
-- again brings back neither the weekly allowance nor a second message.
CREATE TABLE IF NOT EXISTS contact_reach_outs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    contact_id UUID REFERENCES connector_network_contacts(id) ON DELETE SET NULL,
    match_id UUID REFERENCES kevin_matches(id) ON DELETE SET NULL,
    email TEXT NOT NULL,
    message TEXT NOT NULL,
    share_deck BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- The sender said they may contact this person.
    confirmed_at TIMESTAMPTZ,
    sent_at TIMESTAMPTZ
);
CREATE UNIQUE INDEX IF NOT EXISTS contact_reach_outs_contact_idx ON contact_reach_outs (user_id, contact_id) WHERE contact_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS contact_reach_outs_person_idx ON contact_reach_outs (user_id, email) WHERE sent_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS contact_reach_outs_email_idx ON contact_reach_outs (email, sent_at) WHERE sent_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS contact_reach_outs_match_idx ON contact_reach_outs (match_id) WHERE match_id IS NOT NULL;

-- As in 0109, but a founder who reached out without their deck has not
-- shared it until the intro is accepted.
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
        OR EXISTS (
            SELECT 1 FROM kevin_matches km
            WHERE km.for_user_id = startup AND km.matched_user_id = viewer
              AND (km.intro_accepted_at IS NOT NULL
                OR (km.intro_requested_at IS NOT NULL
                    AND NOT EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = km.id AND NOT r.share_deck)))
        )
$$;
