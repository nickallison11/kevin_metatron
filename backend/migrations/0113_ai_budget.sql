-- AI budget per paid account (2026-12-11): Basic and Pro may spend at most
-- half of what their payment netted (after tax and Stripe's fee) on AI.
-- net_usd is that net amount in USD; NULL for older invoices, which fall back
-- to an estimate from `amount`.
ALTER TABLE subscription_invoices
    ADD COLUMN IF NOT EXISTS net_usd NUMERIC(10,4),
    ADD COLUMN IF NOT EXISTS stripe_fee NUMERIC(10,2),
    ADD COLUMN IF NOT EXISTS tax NUMERIC(10,2);

-- Start of the budget month in which the user was last told their AI
-- allowance ran out, so Kevin says it once per month.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS ai_budget_notified_for TIMESTAMPTZ;
