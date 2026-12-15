-- Whether each contact's email can get mail: ok, invalid (malformed),
-- no_mail (the domain takes no mail) or bounced. Checked every 30 days.
ALTER TABLE connector_network_contacts
    ADD COLUMN IF NOT EXISTS email_status text,
    ADD COLUMN IF NOT EXISTS email_checked_at timestamptz;
