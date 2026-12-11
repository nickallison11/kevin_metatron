-- hello@ triage (2026-12-06): Google copies hello@metatron.id mail to
-- hello-triage@mail.metatron.id -> Cloudflare Worker -> backend. Kevin
-- classifies it and drafts a reply; Nick reviews, edits and sends it from a
-- page linked in the notification email. Nick's inbox is never touched.
CREATE TABLE IF NOT EXISTS hello_triage (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    from_addr TEXT NOT NULL,
    from_name TEXT,
    subject TEXT NOT NULL DEFAULT '',
    body_text TEXT NOT NULL DEFAULT '',
    message_id TEXT,
    category TEXT NOT NULL,
    summary TEXT,
    draft TEXT,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'sent', 'dismissed', 'blocked', 'skipped')),
    user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    decided_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS hello_triage_created_idx ON hello_triage (created_at DESC);
-- The same message delivered twice (retries) is triaged once.
CREATE UNIQUE INDEX IF NOT EXISTS hello_triage_message_id_idx ON hello_triage (message_id) WHERE message_id IS NOT NULL;
