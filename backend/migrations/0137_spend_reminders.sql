-- One row per reminder email already sent (e.g. Anthropic admin key expiry, 30 days before).
CREATE TABLE IF NOT EXISTS spend_reminders (
    key TEXT PRIMARY KEY,
    sent_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
