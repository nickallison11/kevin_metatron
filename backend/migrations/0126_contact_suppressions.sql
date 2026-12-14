-- People outside metatron who asked Kevin never to contact them again.
-- Kept so the request is honoured for good (GDPR Art. 21).
CREATE TABLE IF NOT EXISTS contact_suppressions (
    email text PRIMARY KEY,
    created_at timestamptz NOT NULL DEFAULT now()
);
