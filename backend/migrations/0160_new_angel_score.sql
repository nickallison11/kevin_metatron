-- The 15-question Angel Score replaces the old one everywhere (Nick,
-- 2027-01-02). angel_scores stays, unused.

-- What the score was worked out from. The same again needs no new AI call.
ALTER TABLE angel_ratings ADD COLUMN material_hash TEXT;

-- The score as shown: shared accounts count as they are now, not as they were
-- when rated. The founder's LinkedIn 4, up to three others 2 each
-- (angel_method::link_points).
CREATE VIEW startup_scores AS
SELECT founder_user_id, links, score - rated_links + links AS score
  FROM (SELECT r.founder_user_id, r.score, r.links AS rated_links,
               CASE WHEN NULLIF(TRIM(u.linkedin_url), '') IS NOT NULL THEN 4 ELSE 0 END
               + 2 * LEAST(3, num_nonnulls(NULLIF(TRIM(p.website), ''), NULLIF(TRIM(p.company_linkedin_url), ''),
                                           NULLIF(TRIM(p.company_x_url), ''), NULLIF(TRIM(p.company_github_url), ''))) AS links
          FROM angel_ratings r
          JOIN users u ON u.id = r.founder_user_id
          LEFT JOIN profiles p ON p.user_id = r.founder_user_id) s;
