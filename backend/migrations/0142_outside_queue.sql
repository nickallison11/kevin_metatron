-- Messages for people outside metatron wait here for Kevin's Monday email:
-- one email a week per address, listing everyone who wants to meet them.
-- Deleting the contact or the match takes the message out.
CREATE TABLE IF NOT EXISTS outside_queue (
    match_id UUID PRIMARY KEY REFERENCES kevin_matches(id) ON DELETE CASCADE,
    contact_id UUID NOT NULL REFERENCES connector_network_contacts(id) ON DELETE CASCADE,
    email TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Last failed attempt.
    tried_at TIMESTAMPTZ,
    sent_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS outside_queue_email_idx ON outside_queue (email, sent_at);

-- The most recent Monday 09:00 in Vienna, and the next one.
CREATE OR REPLACE FUNCTION last_outside_slot() RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT (date_trunc('week', (now() AT TIME ZONE 'Europe/Vienna') - INTERVAL '9 hours') + INTERVAL '9 hours') AT TIME ZONE 'Europe/Vienna'
$$;
CREATE OR REPLACE FUNCTION next_outside_slot() RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT (date_trunc('week', (now() AT TIME ZONE 'Europe/Vienna') - INTERVAL '9 hours') + INTERVAL '7 days 9 hours') AT TIME ZONE 'Europe/Vienna'
$$;
