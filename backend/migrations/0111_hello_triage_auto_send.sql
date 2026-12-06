-- hello@ triage auto-send (2026-12-06): routine founder/investor/connector
-- enquiries are answered automatically; Nick gets a daily digest of them.
ALTER TABLE hello_triage DROP CONSTRAINT IF EXISTS hello_triage_status_check;
ALTER TABLE hello_triage ADD CONSTRAINT hello_triage_status_check
    CHECK (status IN ('pending', 'sent', 'auto_sent', 'dismissed', 'blocked', 'skipped'));
ALTER TABLE hello_triage ADD COLUMN IF NOT EXISTS digest_sent_at TIMESTAMPTZ;
