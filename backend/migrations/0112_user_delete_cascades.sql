-- Deleting an account failed for any founder with a pitch (found 2026-12-08):
-- pitches.created_by and several older tables referenced users with NO ACTION,
-- so DELETE FROM users hit a foreign-key error, both for self-service delete
-- and for admins. A user's own rows now go with them; shared records keep
-- existing with the reference cleared.

-- The user's own data: delete with the account.
ALTER TABLE pitches DROP CONSTRAINT pitches_created_by_fkey,
  ADD CONSTRAINT pitches_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE investor_profiles DROP CONSTRAINT investor_profiles_user_id_fkey,
  ADD CONSTRAINT investor_profiles_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE startup_profiles DROP CONSTRAINT startup_profiles_user_id_fkey,
  ADD CONSTRAINT startup_profiles_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE kyc_profiles DROP CONSTRAINT kyc_profiles_user_id_fkey,
  ADD CONSTRAINT kyc_profiles_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE intermediary_profiles DROP CONSTRAINT intermediary_profiles_user_id_fkey,
  ADD CONSTRAINT intermediary_profiles_user_id_fkey FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE funding_pools DROP CONSTRAINT funding_pools_created_by_fkey,
  ADD CONSTRAINT funding_pools_created_by_fkey FOREIGN KEY (created_by) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE pool_memberships DROP CONSTRAINT pool_memberships_investor_user_id_fkey,
  ADD CONSTRAINT pool_memberships_investor_user_id_fkey FOREIGN KEY (investor_user_id) REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE investment_commitments DROP CONSTRAINT investment_commitments_investor_user_id_fkey,
  ADD CONSTRAINT investment_commitments_investor_user_id_fkey FOREIGN KEY (investor_user_id) REFERENCES users(id) ON DELETE CASCADE;

-- Shared records: keep them, clear the link to the deleted user or pitch.
ALTER TABLE introductions DROP CONSTRAINT introductions_broker_user_id_fkey,
  ADD CONSTRAINT introductions_broker_user_id_fkey FOREIGN KEY (broker_user_id) REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE pool_pitch_eligibility DROP CONSTRAINT pool_pitch_eligibility_decided_by_fkey,
  ADD CONSTRAINT pool_pitch_eligibility_decided_by_fkey FOREIGN KEY (decided_by) REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE startup_ratings DROP CONSTRAINT startup_ratings_moderated_by_fkey,
  ADD CONSTRAINT startup_ratings_moderated_by_fkey FOREIGN KEY (moderated_by) REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE investment_commitments DROP CONSTRAINT investment_commitments_pitch_id_fkey,
  ADD CONSTRAINT investment_commitments_pitch_id_fkey FOREIGN KEY (pitch_id) REFERENCES pitches(id) ON DELETE SET NULL;
