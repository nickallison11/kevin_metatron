-- Which of the investor's own criteria each match meets (criteria.rs): shown
-- instead of a fit percentage. NULL until the match is scored again.
ALTER TABLE kevin_matches ADD COLUMN IF NOT EXISTS criteria JSONB;
