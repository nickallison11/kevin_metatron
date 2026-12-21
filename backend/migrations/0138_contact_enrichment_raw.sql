-- Raw answers from paid enrichment providers (Data Legion via Monid), kept so
-- no person or company is paid for twice. Keyed by the normalised LinkedIn
-- link or domain; reused for every account while fresh.
CREATE TABLE IF NOT EXISTS contact_enrichment_raw (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    lookup_key TEXT NOT NULL,
    provider TEXT NOT NULL,
    endpoint TEXT NOT NULL,
    -- The provider's `output`; {"matches": []} when nothing was found.
    output JSONB NOT NULL,
    paid_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_contact_enrichment_raw_key
    ON contact_enrichment_raw (lookup_key, created_at DESC);
