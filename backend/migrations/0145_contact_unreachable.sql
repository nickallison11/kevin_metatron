-- A listed investor or startup Kevin can't introduce: no working email, or
-- they asked not to be contacted. Never suggested, so every match a user
-- sees can be introduced (2026-12-23). Follows the checks in
-- request_intro_for. Other connectors pass intros on themselves, so their
-- contacts don't need an email.
CREATE OR REPLACE FUNCTION contact_unreachable(contact UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT COALESCE((
        SELECT EXISTS (SELECT 1 FROM contact_suppressions s WHERE s.email = LOWER(TRIM(c.email)))
            OR ((c.role = 'founder' OR LOWER(TRIM(u.email)) LIKE '%@metatron.id' OR LOWER(TRIM(u.email)) LIKE '%@metatrondao.io')
                AND (COALESCE(TRIM(c.email), '') = '' OR COALESCE(c.email_status, 'ok') IN ('invalid', 'no_mail', 'bounced')))
          FROM connector_network_contacts c
          JOIN users u ON u.id = c.connector_user_id
         WHERE c.id = contact
    ), FALSE)
$$;
