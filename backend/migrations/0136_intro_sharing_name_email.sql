-- Name and email can be turned off too (2026-12-17). Email or phone always
-- stays on, so an accepted intro carries a way to reach the person.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS share_name_on_intro BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS share_email_on_intro BOOLEAN NOT NULL DEFAULT true;
ALTER TABLE users DROP CONSTRAINT IF EXISTS users_intro_contact_shared;
ALTER TABLE users ADD CONSTRAINT users_intro_contact_shared CHECK (share_email_on_intro OR share_phone_on_intro);
