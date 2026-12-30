-- The new Angel Score rates 15 fixed questions (Nick, 2026-12-30). Four of
-- them had no place in the pitch yet.
ALTER TABLE pitches
    ADD COLUMN why_now TEXT,
    ADD COLUMN progress TEXT,
    ADD COLUMN competitors TEXT,
    ADD COLUMN team_background TEXT;

-- What the startup said on each question, how strong Kevin found it (0-4, the
-- average of several readings) and the points that gives.
CREATE TABLE angel_ratings (
    founder_user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    method INTEGER NOT NULL,
    stage TEXT NOT NULL,
    answers JSONB NOT NULL,
    areas JSONB NOT NULL,
    answered INTEGER NOT NULL,
    links INTEGER NOT NULL,
    -- NULL: too few answers for a score.
    score INTEGER,
    generated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
