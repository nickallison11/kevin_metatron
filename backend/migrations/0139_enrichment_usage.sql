-- Contacts enriched per account per month (UTC), for the monthly allowance
-- by plan. Staged contacts are deleted on import, so they can't be counted.
CREATE TABLE IF NOT EXISTS enrichment_usage (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    month DATE NOT NULL,
    used INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, month)
);
