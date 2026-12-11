-- A founder who asked for an intro to an investor has shared their deck with
-- that investor, even if it's hidden in the directory (2026-12-06).
CREATE OR REPLACE FUNCTION can_view_deck(viewer UUID, startup UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT
        COALESCE((SELECT deck_public FROM profiles WHERE user_id = startup), TRUE)
        OR viewer = startup
        OR EXISTS (SELECT 1 FROM users WHERE id = viewer AND is_admin = TRUE)
        OR EXISTS (
            SELECT 1 FROM deck_requests
            WHERE startup_user_id = startup AND requester_user_id = viewer AND status = 'approved'
        )
        OR EXISTS (
            SELECT 1 FROM connections
            WHERE status = 'accepted'
              AND ((from_user_id = viewer AND to_user_id = startup)
                OR (from_user_id = startup AND to_user_id = viewer))
        )
        OR EXISTS (
            SELECT 1 FROM kevin_matches
            WHERE for_user_id = startup AND matched_user_id = viewer
              AND (intro_requested_at IS NOT NULL OR intro_accepted_at IS NOT NULL)
        )
$$;
