-- Startups Kevin finds on Fundable (via Monid, 2026-12-15; replaced
-- Coresignal): one row per company, so it is paid for once.
ALTER TABLE connector_network_contacts ADD COLUMN IF NOT EXISTS fundable_id uuid;
CREATE UNIQUE INDEX IF NOT EXISTS connector_network_contacts_fundable_id_idx
    ON connector_network_contacts (fundable_id) WHERE fundable_id IS NOT NULL;
