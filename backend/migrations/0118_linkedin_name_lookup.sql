-- The exact-name company lookup runs once per profile.
ALTER TABLE linkedin_enrichment ADD COLUMN IF NOT EXISTS name_lookup_at TIMESTAMPTZ;
UPDATE linkedin_enrichment SET name_lookup_at = attempted_at WHERE website IS NULL;
