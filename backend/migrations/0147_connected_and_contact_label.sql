-- Are these two already connected through an intro, whoever asked? A new
-- intro between them sent both sides everything again (2026-12-24: an
-- investor and a founder connected since July were introduced a second time).
-- 'follow' rows don't count.
CREATE OR REPLACE FUNCTION users_connected(a UUID, b UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM connections
         WHERE connection_type = 'connect' AND accepted_at IS NOT NULL
           AND ((from_user_id = a AND to_user_id = b) OR (from_user_id = b AND to_user_id = a))
    )
$$;

-- What to call a listed investor: their firm, or their own name when the
-- firm only says what they are ("Angel Investor" is 25 different people).
-- Keep in step with contact_label in src/routes/kevin_matches.rs.
CREATE OR REPLACE FUNCTION contact_label(firm TEXT, person TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN COALESCE(TRIM(firm), '') = ''
          OR LOWER(TRIM(firm)) IN ('angel', 'angel investor', 'business angel', 'investor', 'private investor',
                                   'independent investor', 'individual investor', 'independent', 'self-employed', 'n/a', 'none')
        THEN person ELSE firm END
$$;

-- Matches already saved under such a label.
UPDATE kevin_matches km SET display_name = c.name
  FROM connector_network_contacts c
 WHERE c.id = km.contact_id AND c.role = 'investor'
   AND TRIM(COALESCE(c.name, '')) <> ''
   AND contact_label(km.display_name, NULL) IS NULL;
