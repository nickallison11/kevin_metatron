-- Optional square icon for cards when the main logo is wide (a wordmark).
-- Cards use icon_url when set, else logo_url; page headers always use logo_url.
ALTER TABLE users ADD COLUMN IF NOT EXISTS icon_url TEXT;
