-- The website a company was looked up by, when it had no LinkedIn link.
ALTER TABLE linkedin_enrichment ADD COLUMN IF NOT EXISTS website TEXT;
