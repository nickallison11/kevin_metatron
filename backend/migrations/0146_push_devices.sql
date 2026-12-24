-- Phones that get Kevin's alerts as app notifications (2026-12-24). Tied to
-- the sign-in on that phone, so signing out stops them.
CREATE TABLE IF NOT EXISTS push_devices (
    token TEXT PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    session_id UUID NOT NULL REFERENCES auth_sessions(id) ON DELETE CASCADE,
    platform TEXT NOT NULL CHECK (platform IN ('android', 'ios')),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_push_devices_user_id ON push_devices (user_id);
CREATE INDEX IF NOT EXISTS idx_push_devices_session_id ON push_devices (session_id);
