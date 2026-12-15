-- Company domains an account has proven it belongs to (for the Verified
-- badge), and codes sent to work addresses to prove it.
CREATE TABLE IF NOT EXISTS verified_domains (
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    domain text NOT NULL,
    method text NOT NULL,
    verified_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, domain)
);

CREATE TABLE IF NOT EXISTS firm_claim_codes (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    contact_id uuid NOT NULL REFERENCES connector_network_contacts(id) ON DELETE CASCADE,
    email text NOT NULL,
    code_hash text NOT NULL,
    attempts int NOT NULL DEFAULT 0,
    expires_at timestamptz NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS firm_claim_codes_user_idx ON firm_claim_codes (user_id, created_at);
CREATE INDEX IF NOT EXISTS firm_claim_codes_contact_idx ON firm_claim_codes (contact_id, created_at);
