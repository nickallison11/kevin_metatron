-- What Kevin confirmed about a startup or investor from public pages
-- (company_checks.rs): one row per account or listed contact, shared by
-- everyone who is matched with them.
CREATE TABLE IF NOT EXISTS company_checks (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    contact_id uuid UNIQUE REFERENCES connector_network_contacts(id) ON DELETE CASCADE,
    -- The website that was read.
    website text,
    -- {"checked": [], "claims": [], "not_found": [], "right_company": true}
    result jsonb NOT NULL,
    -- Why the website couldn't be read, when it couldn't.
    problem text,
    checked_at timestamptz,
    attempted_at timestamptz NOT NULL DEFAULT now(),
    CHECK (num_nonnulls(user_id, contact_id) = 1)
);
