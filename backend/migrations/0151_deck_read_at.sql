-- When Kevin last read the founder's deck. After a deck is replaced,
-- deck_text still holds the old one until the new one has been read.
ALTER TABLE profiles ADD COLUMN IF NOT EXISTS deck_read_at TIMESTAMPTZ;
UPDATE profiles SET deck_read_at = now()
 WHERE NULLIF(TRIM(deck_text), '') IS NOT NULL AND pitch_deck_url IS NOT NULL;
