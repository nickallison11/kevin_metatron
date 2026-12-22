-- One conversation with Kevin across channels (2026-12-22): alerts he sends
-- first are saved next to the chat, and each message knows where it went.
-- channel is NULL for older messages and for alerts no messaging app carried.
ALTER TABLE kevin_chat_turns
    ADD COLUMN IF NOT EXISTS channel TEXT CHECK (channel IN ('app', 'whatsapp', 'telegram')),
    ADD COLUMN IF NOT EXISTS kind TEXT NOT NULL DEFAULT 'chat' CHECK (kind IN ('chat', 'alert'));
