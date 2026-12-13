-- LinkedIn data from a provider (Coresignal for paid accounts, Bright Data for Free).
CREATE TABLE IF NOT EXISTS linkedin_enrichment (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    provider TEXT NOT NULL,
    person_url TEXT,
    company_url TEXT,
    person JSONB,
    company JSONB,
    -- One line for matching and Kevin: headline + past roles.
    summary TEXT,
    fetched_at TIMESTAMPTZ,
    attempted_at TIMESTAMPTZ
);
