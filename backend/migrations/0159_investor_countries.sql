-- Every country an investor is based in, as 2-letter codes, main one first.
-- `country` stays as the main one (always equal to countries[1]).
ALTER TABLE investor_profiles ADD COLUMN IF NOT EXISTS countries TEXT[] NOT NULL DEFAULT '{}';
UPDATE investor_profiles SET countries = ARRAY[TRIM(country)]
 WHERE NULLIF(TRIM(country), '') IS NOT NULL AND countries = '{}';
