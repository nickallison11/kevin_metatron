-- Kevin Spend Console (2026-12-15): provider balances, warning limits and
-- credit top-ups read from forwarded receipts. Nick only edits warn_at.

CREATE TABLE IF NOT EXISTS spend_providers (
    provider        TEXT PRIMARY KEY,           -- claude | gemini | monid | elevenlabs
    warn_at         NUMERIC(12,2) NOT NULL,     -- dollars, or percent left for elevenlabs
    monthly_limit   NUMERIC(12,2),              -- Anthropic / AI Studio monthly cap (dollars)
    anchor_balance  NUMERIC(12,4),              -- known credit balance at anchor_at
    anchor_at       TIMESTAMPTZ,
    balance         NUMERIC(14,4),              -- last computed: dollars, or characters left
    total           NUMERIC(14,4),              -- elevenlabs: characters in the plan
    month_spend     NUMERIC(14,4),
    resets_at       TIMESTAMPTZ,
    plan            TEXT,
    checked_at      TIMESTAMPTZ,
    last_error      TEXT,
    low             BOOLEAN NOT NULL DEFAULT FALSE,
    low_alert_at    TIMESTAMPTZ,
    limit_alert_month TEXT
);

-- Starting points Nick read off the consoles on 2026-12-15.
INSERT INTO spend_providers (provider, warn_at, monthly_limit, anchor_balance, anchor_at) VALUES
    ('claude', 5, 40, 19.23, '2026-12-15 19:35:00+00'),
    ('gemini', 5, 20, 12.51, '2026-12-15 18:21:00+00'),
    ('monid', 2, NULL, NULL, NULL),
    ('elevenlabs', 20, NULL, NULL, NULL)
ON CONFLICT (provider) DO NOTHING;

CREATE TABLE IF NOT EXISTS spend_topups (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider    TEXT NOT NULL,
    amount_usd  NUMERIC(12,4) NOT NULL,
    message_id  TEXT UNIQUE,
    subject     TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
