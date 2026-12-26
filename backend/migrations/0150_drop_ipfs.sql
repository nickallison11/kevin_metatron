-- metatron no longer uses IPFS (2026-12-26). Decks, logos and icons are in our
-- own encrypted storage, and profile snapshots are no longer made.
ALTER TABLE profiles
    DROP COLUMN IF EXISTS context_cid,
    DROP COLUMN IF EXISTS context_ipfs_url,
    DROP COLUMN IF EXISTS ipfs_visibility;
ALTER TABLE connector_profiles
    DROP COLUMN IF EXISTS ipfs_cid,
    DROP COLUMN IF EXISTS ipfs_updated_at;
