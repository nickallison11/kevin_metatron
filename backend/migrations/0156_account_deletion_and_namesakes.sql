-- Deleting an account took its spend and its invoices along: the spend totals
-- dropped, and invoices have to be kept (privacy policy, tax law).
DO $$
DECLARE c RECORD;
BEGIN
    FOR c IN
        SELECT con.conname, con.conrelid::regclass AS tbl
          FROM pg_constraint con
          JOIN pg_attribute a ON a.attrelid = con.conrelid AND a.attnum = ANY(con.conkey)
         WHERE con.contype = 'f' AND a.attname = 'user_id' AND con.confrelid = 'users'::regclass
           AND con.conrelid IN ('llm_usage'::regclass, 'subscription_invoices'::regclass)
    LOOP
        EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I', c.tbl, c.conname);
    END LOOP;
END $$;
ALTER TABLE llm_usage ADD CONSTRAINT llm_usage_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL;
ALTER TABLE subscription_invoices ALTER COLUMN user_id DROP NOT NULL;
ALTER TABLE subscription_invoices ADD CONSTRAINT subscription_invoices_user_id_fkey
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE SET NULL;
-- Who the invoice was for, filled in when the account is deleted.
ALTER TABLE subscription_invoices ADD COLUMN IF NOT EXISTS deleted_account_email TEXT;

-- Two people with the same name can both be contacts. The same person added
-- again still lands on their own row: see contact_namesake().
ALTER TABLE connector_network_contacts ADD COLUMN IF NOT EXISTS namesake INTEGER NOT NULL DEFAULT 0;
DROP INDEX IF EXISTS connector_network_contacts_unique_name;
CREATE UNIQUE INDEX connector_network_contacts_unique_name
    ON connector_network_contacts (connector_user_id, role, lower(name), namesake);

-- Gives a contact the number of the saved contact it is (same LinkedIn or
-- email, or nothing that tells them apart), so the unique index sees a
-- duplicate; or the next free number when it is someone else with that name.
CREATE OR REPLACE FUNCTION contact_namesake() RETURNS TRIGGER AS $$
DECLARE
    found INTEGER;
    my_link CONSTANT TEXT := NULLIF(regexp_replace(lower(COALESCE(NEW.linkedin_url, '')), '^https?://(www\.)?|/+$', '', 'g'), '');
    my_mail CONSTANT TEXT := NULLIF(lower(trim(COALESCE(NEW.email, ''))), '');
    my_firm CONSTANT TEXT := NULLIF(lower(trim(COALESCE(NEW.firm_or_company, ''))), '');
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.role = OLD.role AND lower(NEW.name) = lower(OLD.name) THEN
        RETURN NEW;
    END IF;
    SELECT s.namesake INTO found
      FROM (SELECT c.namesake,
                   NULLIF(regexp_replace(lower(COALESCE(c.linkedin_url, '')), '^https?://(www\.)?|/+$', '', 'g'), '') AS link,
                   NULLIF(lower(trim(COALESCE(c.email, ''))), '') AS mail,
                   NULLIF(lower(trim(COALESCE(c.firm_or_company, ''))), '') AS firm
              FROM connector_network_contacts c
             WHERE c.connector_user_id = NEW.connector_user_id AND c.role = NEW.role
               AND lower(c.name) = lower(NEW.name) AND c.id <> NEW.id) s
     WHERE CASE WHEN s.link = my_link OR s.mail = my_mail THEN TRUE
                WHEN s.link <> my_link OR s.mail <> my_mail THEN FALSE
                ELSE s.firm IS NOT DISTINCT FROM my_firm OR s.firm IS NULL OR my_firm IS NULL END
     ORDER BY (s.link = my_link OR s.mail = my_mail) DESC NULLS LAST, s.namesake
     LIMIT 1;
    IF found IS NULL THEN
        SELECT COALESCE(MAX(c.namesake) + 1, 0) INTO found
          FROM connector_network_contacts c
         WHERE c.connector_user_id = NEW.connector_user_id AND c.role = NEW.role
           AND lower(c.name) = lower(NEW.name) AND c.id <> NEW.id;
    END IF;
    NEW.namesake := found;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
CREATE TRIGGER contact_namesake BEFORE INSERT OR UPDATE OF name, role ON connector_network_contacts
    FOR EACH ROW EXECUTE FUNCTION contact_namesake();

-- What others may call an account: company, firm or organisation, else the
-- person's name if they share it. Never the email address.
CREATE OR REPLACE FUNCTION public_name(who UUID) RETURNS TEXT AS $$
    SELECT COALESCE(NULLIF(TRIM(p.company_name), ''), NULLIF(TRIM(ip.firm_name), ''), NULLIF(TRIM(cp.organisation), ''),
                    CASE WHEN u.share_name_on_intro THEN NULLIF(TRIM(COALESCE(u.first_name, '') || ' ' || COALESCE(u.last_name, '')), '') END,
                    'A metatron member')
      FROM users u
      LEFT JOIN profiles p ON p.user_id = u.id AND u.role::text = 'STARTUP'
      LEFT JOIN investor_profiles ip ON ip.user_id = u.id AND u.role::text = 'INVESTOR'
      LEFT JOIN connector_profiles cp ON cp.user_id = u.id
     WHERE u.id = who
$$ LANGUAGE sql STABLE;
