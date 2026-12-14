-- One link per intro emailed to someone outside metatron: the buttons in
-- the email open it, and it can claim the profile.
CREATE TABLE IF NOT EXISTS outside_intro_links (
    token text PRIMARY KEY,
    match_id uuid NOT NULL REFERENCES kevin_matches(id) ON DELETE CASCADE,
    contact_id uuid NOT NULL REFERENCES connector_network_contacts(id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    claimed_by uuid REFERENCES users(id) ON DELETE SET NULL
);
CREATE INDEX IF NOT EXISTS outside_intro_links_match_idx ON outside_intro_links (match_id);
