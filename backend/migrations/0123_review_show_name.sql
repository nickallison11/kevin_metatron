-- Startup reviews: the reviewer chooses whether their name shows, and only
-- platform accounts' reviews count (reviewer-only and public reviews are no
-- longer taken or shown; their rows are kept).
ALTER TABLE startup_ratings ADD COLUMN IF NOT EXISTS show_name boolean NOT NULL DEFAULT true;

CREATE OR REPLACE VIEW startup_community_scores AS
SELECT
    startup_user_id,
    COUNT(*) AS rating_count,
    ROUND((SUM(overall_stars * weight) / NULLIF(SUM(weight), 0))::numeric, 2) AS community_score,
    ROUND(AVG(team_score)::numeric, 2) AS avg_team_score,
    ROUND(AVG(market_score)::numeric, 2) AS avg_market_score,
    ROUND(AVG(traction_score)::numeric, 2) AS avg_traction_score,
    ROUND(AVG(product_score)::numeric, 2) AS avg_product_score
FROM startup_ratings
WHERE is_flagged = FALSE
  AND tier = 'platform'
GROUP BY startup_user_id;
