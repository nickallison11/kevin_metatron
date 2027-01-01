-- Deleting a deck used to leave its text behind, where Kevin still read it.
UPDATE profiles SET deck_text = NULL, deck_read_at = NULL
 WHERE NULLIF(TRIM(pitch_deck_url), '') IS NULL AND deck_text IS NOT NULL;
