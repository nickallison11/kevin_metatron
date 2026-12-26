-- People outside metatron hear about a request straight away, but get at most
-- one email in 7 days; what comes in between waits for one email together.
-- Before this everyone waited for Monday, even if nobody had written to them
-- (2026-12-26). After three emails in a row without an answer, Kevin leaves
-- them alone for 90 days.

-- Every email sent. Kept apart from outside_queue, whose rows go when a
-- contact or match is deleted: adding the person again must not reset the
-- limit. Only a hash of the address is kept.
CREATE TABLE IF NOT EXISTS outside_emails (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    address_hash TEXT NOT NULL,
    sent_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    answered_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS outside_emails_address_idx ON outside_emails (address_hash, sent_at DESC);

CREATE OR REPLACE FUNCTION outside_hash(email TEXT) RETURNS TEXT LANGUAGE sql IMMUTABLE AS $$
    SELECT encode(sha256(convert_to(LOWER(TRIM(email)), 'UTF8')), 'hex')
$$;

INSERT INTO outside_emails (address_hash, sent_at, answered_at)
SELECT outside_hash(q.email), q.sent_at, MIN(COALESCE(km.intro_accepted_at, km.intro_passed_at))
  FROM outside_queue q JOIN kevin_matches km ON km.id = q.match_id
 WHERE q.sent_at IS NOT NULL
 GROUP BY 1, 2;

-- When a request to this address can go out: now, or 7 days after the last email.
CREATE OR REPLACE FUNCTION outside_send_at(email TEXT) RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT GREATEST(now(), MAX(e.sent_at) + INTERVAL '7 days') FROM outside_emails e WHERE e.address_hash = outside_hash(email)
$$;

-- Until when Kevin leaves this address alone, or NULL.
CREATE OR REPLACE FUNCTION outside_paused_until(email TEXT) RETURNS TIMESTAMPTZ LANGUAGE sql STABLE AS $$
    SELECT CASE WHEN COUNT(*) = 3 AND COUNT(l.answered_at) = 0 AND MAX(l.sent_at) > now() - INTERVAL '90 days'
                THEN MAX(l.sent_at) + INTERVAL '90 days' END
      FROM (SELECT e.sent_at, e.answered_at FROM outside_emails e
             WHERE e.address_hash = outside_hash(email) ORDER BY e.sent_at DESC LIMIT 3) l
$$;

-- As in 0145, plus the 90-day rest: not suggested meanwhile.
CREATE OR REPLACE FUNCTION contact_unreachable(contact UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT EXISTS (SELECT 1 FROM contact_suppressions s WHERE s.email = LOWER(TRIM(c.email)))
            OR ((c.role = 'founder' OR LOWER(TRIM(u.email)) LIKE '%@metatron.id' OR LOWER(TRIM(u.email)) LIKE '%@metatrondao.io')
                AND (COALESCE(TRIM(c.email), '') = '' OR COALESCE(c.email_status, 'ok') IN ('invalid', 'no_mail', 'bounced')
                     OR outside_paused_until(c.email) IS NOT NULL))
          FROM connector_network_contacts c
          JOIN users u ON u.id = c.connector_user_id
         WHERE c.id = contact
    ), FALSE)
$$;

DROP FUNCTION IF EXISTS next_outside_slot();
DROP FUNCTION IF EXISTS last_outside_slot();
