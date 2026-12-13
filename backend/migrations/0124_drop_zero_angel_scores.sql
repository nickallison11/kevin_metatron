-- A 0 Angel Score only ever meant "nothing to judge" (no pitch or deck); it
-- read as a terrible score. Those startups now show "Not scored yet".
DELETE FROM angel_scores WHERE score = 0;
