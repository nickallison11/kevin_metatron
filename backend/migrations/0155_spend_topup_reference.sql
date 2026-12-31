-- The payment reference printed in a receipt. Google mails one receipt per
-- billing contact, so one payment can arrive as several emails (2026-12-30).
ALTER TABLE spend_topups ADD COLUMN IF NOT EXISTS reference TEXT;
