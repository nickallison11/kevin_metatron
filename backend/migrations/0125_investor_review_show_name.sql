-- Founders choose whether their review of an investor shows their company
-- name, like investors do for startup reviews. Reviews written before this
-- were promised anonymity, so they stay hidden.
ALTER TABLE investor_ratings ADD COLUMN IF NOT EXISTS show_name boolean NOT NULL DEFAULT false;
