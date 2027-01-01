-- When a match's criteria were last worked out again because one side changed
-- its details; NULL = with the match itself (generated_at).
ALTER TABLE kevin_matches ADD COLUMN IF NOT EXISTS criteria_at TIMESTAMPTZ;
CREATE INDEX IF NOT EXISTS idx_kevin_matches_matched_user ON kevin_matches (matched_user_id) WHERE matched_user_id IS NOT NULL;
