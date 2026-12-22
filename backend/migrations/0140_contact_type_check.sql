-- Is a contact really an investor or a founder? What enrichment found
-- (2026-12-22). NULL = not checked. type_confirmed = the user said the
-- listed type is right, whatever the check found.
ALTER TABLE connector_network_staging
    ADD COLUMN IF NOT EXISTS type_check TEXT
        CHECK (type_check IN ('investor', 'founder', 'both', 'neither', 'unclear')),
    ADD COLUMN IF NOT EXISTS type_reason TEXT;

ALTER TABLE connector_network_contacts
    ADD COLUMN IF NOT EXISTS type_check TEXT
        CHECK (type_check IN ('investor', 'founder', 'both', 'neither', 'unclear')),
    ADD COLUMN IF NOT EXISTS type_reason TEXT,
    ADD COLUMN IF NOT EXISTS type_confirmed BOOLEAN NOT NULL DEFAULT FALSE;
