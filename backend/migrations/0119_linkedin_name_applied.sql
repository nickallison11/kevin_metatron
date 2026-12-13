-- The LinkedIn company name is copied to the profile once; later edits stay.
ALTER TABLE linkedin_enrichment ADD COLUMN IF NOT EXISTS name_applied_at TIMESTAMPTZ;
