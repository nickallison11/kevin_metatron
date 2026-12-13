-- LinkedIn URL typed at sign-up (optional), copied to users.linkedin_url.
ALTER TABLE signup_pending ADD COLUMN IF NOT EXISTS linkedin_url TEXT;
