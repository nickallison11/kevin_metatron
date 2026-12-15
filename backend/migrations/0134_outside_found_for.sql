-- Which investor's search found a startup outside metatron, for the
-- per-plan monthly limit (Basic 5, Pro 15; 2026-12-15).
ALTER TABLE connector_network_contacts
    ADD COLUMN IF NOT EXISTS found_for uuid REFERENCES users(id) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS connector_network_contacts_found_for_idx
    ON connector_network_contacts (found_for, created_at) WHERE found_for IS NOT NULL;
