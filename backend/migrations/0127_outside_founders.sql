-- Startups Kevin found on Coresignal for investors (role 'founder'):
-- one row per company, so it is fetched once.
ALTER TABLE connector_network_contacts ADD COLUMN IF NOT EXISTS coresignal_id bigint;
CREATE UNIQUE INDEX IF NOT EXISTS connector_network_contacts_coresignal_id_idx
    ON connector_network_contacts (coresignal_id) WHERE coresignal_id IS NOT NULL;
