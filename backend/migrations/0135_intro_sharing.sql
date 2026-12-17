-- What a user shares when they accept an intro (2026-12-16). Name, company
-- and email are always shared; phone and LinkedIn can be turned off.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS share_phone_on_intro BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS share_linkedin_on_intro BOOLEAN NOT NULL DEFAULT true;
