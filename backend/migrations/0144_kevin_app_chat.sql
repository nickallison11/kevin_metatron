-- The app shares one conversation with WhatsApp/Telegram (2026-12-23), but
-- only a message on WhatsApp opens Meta's 24-hour window, so that gets its
-- own time.
ALTER TABLE kevin_messaging_sessions ADD COLUMN IF NOT EXISTS last_messaging_at TIMESTAMPTZ;
UPDATE kevin_messaging_sessions SET last_messaging_at = last_message_at WHERE last_messaging_at IS NULL;
