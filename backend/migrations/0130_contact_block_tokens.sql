-- The "Don't contact me again" link in emails to people outside metatron:
-- a random code per address, so the link doesn't carry the email.
CREATE TABLE IF NOT EXISTS contact_block_tokens (
    email text PRIMARY KEY,
    token text NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now()
);
