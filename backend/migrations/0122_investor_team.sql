-- The investor's investment team, shown on their profile: [{name, role, linkedin}].
ALTER TABLE investor_profiles ADD COLUMN IF NOT EXISTS team_members jsonb;
