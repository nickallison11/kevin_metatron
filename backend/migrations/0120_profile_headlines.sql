-- The user's own headline and company tagline; shown instead of LinkedIn's.
ALTER TABLE users ADD COLUMN IF NOT EXISTS headline TEXT;
ALTER TABLE users ADD COLUMN IF NOT EXISTS company_tagline TEXT;
