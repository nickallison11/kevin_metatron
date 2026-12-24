-- Short match links (2026-12-24): kevin.metatron.id/m/<code> instead of a
-- signed address seven lines long on WhatsApp. One code opens one match for
-- one person, without signing in, until it expires.
CREATE TABLE match_links (
    code       TEXT PRIMARY KEY,
    match_id   UUID NOT NULL REFERENCES kevin_matches(id) ON DELETE CASCADE,
    viewer_id  UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    expires_at TIMESTAMPTZ NOT NULL
);
CREATE INDEX match_links_match_viewer_idx ON match_links (match_id, viewer_id);
CREATE INDEX match_links_viewer_idx ON match_links (viewer_id);
CREATE INDEX match_links_expires_idx ON match_links (expires_at);
