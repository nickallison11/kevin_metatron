#!/usr/bin/env python3
from dotenv import load_dotenv

load_dotenv("/root/.env")

import logging
import os
import requests
import time

logging.basicConfig(
    level=logging.INFO,
    format="%(asctime)s [%(levelname)s] %(message)s",
    datefmt="%Y-%m-%d %H:%M:%S",
)
log = logging.getLogger("kevin_bot")

BOT_TOKEN = os.getenv("TELEGRAM_BOT_TOKEN")
if not BOT_TOKEN:
    raise RuntimeError("TELEGRAM_BOT_TOKEN not set in environment")
PLATFORM_URL = os.getenv("PLATFORM_URL", "https://kevin.metatron.id")
BOT_SECRET = os.getenv("PLATFORM_BOT_SECRET", "")
ELEVENLABS_KEY = os.getenv("ELEVENLABS_API_KEY", "")
ELEVENLABS_VOICE = os.getenv("ELEVENLABS_VOICE_ID", "")
WHISPER_URL = "http://localhost:9000/asr"
API = f"https://api.telegram.org/bot{BOT_TOKEN}"


def redact(text):
    """Telegram puts the bot token directly in the request URL, so any
    connection-level exception (DNS failure, reset, timeout) has it embedded
    in str(e) via the URL requests/urllib3 report. Strip it before it ever
    reaches a log line -- this is exactly how the token leaked into bot.log
    previously."""
    return str(text).replace(BOT_TOKEN, "***REDACTED***")


def send_text(chat_id, text):
    try:
        r = requests.post(
            f"{API}/sendMessage",
            json={"chat_id": chat_id, "text": text, "parse_mode": "Markdown"},
            timeout=10,
        )
        if r.status_code != 200:
            log.warning("send_text: chat_id=%s status=%s body=%s", chat_id, r.status_code, r.text[:200])
        else:
            log.info("send_text: chat_id=%s reply_chars=%s", chat_id, len(text))
    except Exception as e:
        log.error("send_text error: chat_id=%s %s", chat_id, redact(e))


SKIP_PHONE = "Skip"
PHONE_PROMPT = (
    "📱 Optional: share your phone number so investors you connect with can call you. "
    "It goes on the contact card they receive when they accept an intro.\n\n"
    "You can do this any time with /phone."
)


def send_markup(chat_id, text, reply_markup):
    try:
        r = requests.post(
            f"{API}/sendMessage",
            json={"chat_id": chat_id, "text": text, "reply_markup": reply_markup},
            timeout=10,
        )
        if r.status_code != 200:
            log.warning("send_markup: chat_id=%s status=%s body=%s", chat_id, r.status_code, r.text[:200])
    except Exception as e:
        log.error("send_markup error: chat_id=%s %s", chat_id, redact(e))


def ask_for_phone(chat_id):
    send_markup(
        chat_id,
        PHONE_PROMPT,
        {
            "keyboard": [
                [{"text": "📱 Share my phone number", "request_contact": True}],
                [{"text": SKIP_PHONE}],
            ],
            "one_time_keyboard": True,
            "resize_keyboard": True,
        },
    )


def save_shared_phone(telegram_id, phone):
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram/phone",
            json={"telegram_id": telegram_id, "phone": phone},
            headers={"X-Bot-Secret": BOT_SECRET, "Content-Type": "application/json"},
            timeout=10,
        )
        log.info("save_shared_phone: telegram_id=%s status=%s", telegram_id, r.status_code)
        return r.status_code == 200
    except Exception as e:
        log.error("save_shared_phone error: telegram_id=%s %s", telegram_id, redact(e))
        return False


def send_voice(chat_id, audio_bytes):
    try:
        r = requests.post(
            f"{API}/sendVoice",
            files={"voice": ("reply.ogg", audio_bytes, "audio/ogg")},
            data={"chat_id": chat_id},
            timeout=30,
        )
        if r.status_code != 200:
            log.warning("send_voice: chat_id=%s status=%s body=%s", chat_id, r.status_code, r.text[:200])
        else:
            log.info("send_voice: chat_id=%s bytes=%s", chat_id, len(audio_bytes))
    except Exception as e:
        log.error("send_voice error: chat_id=%s %s", chat_id, redact(e))


def typing(chat_id):
    try:
        requests.post(
            f"{API}/sendChatAction",
            json={"chat_id": chat_id, "action": "typing"},
            timeout=5,
        )
    except Exception:
        pass


def download_file(file_id):
    try:
        r = requests.get(f"{API}/getFile", params={"file_id": file_id}, timeout=10)
        file_path = r.json()["result"]["file_path"]
        r2 = requests.get(
            f"https://api.telegram.org/file/bot{BOT_TOKEN}/{file_path}", timeout=30
        )
        log.info("download_file: file_id=%s bytes=%s", file_id, len(r2.content))
        return r2.content
    except Exception as e:
        log.error("download_file error: file_id=%s %s", file_id, redact(e))
        return None


DECK_EXTS = (".pdf", ".pptx", ".ppt")
TG_MAX_DOWNLOAD = 20 * 1024 * 1024  # Telegram bots can only download files up to 20 MB


def send_deck(telegram_id, chat_id, document):
    """A founder sent a file: if it's a deck (PDF/PPT/PPTX), store it as their deck."""
    name = document.get("file_name") or "deck"
    if not name.lower().endswith(DECK_EXTS):
        send_text(chat_id, "I can take your pitch deck as a PDF or PowerPoint file, or a Google Slides, Drive, Dropbox or OneDrive link.")
        return
    if (document.get("file_size") or 0) > TG_MAX_DOWNLOAD:
        send_text(chat_id, "That file is over Telegram's 20 MB limit for bots. Send a Google Slides, Drive, Dropbox or OneDrive link instead, or upload it at kevin.metatron.id.")
        return
    typing(chat_id)
    data = download_file(document["file_id"])
    if not data:
        send_text(chat_id, "I couldn't download that file. Please try again.")
        return
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram/deck",
            data={"telegram_id": str(telegram_id)},
            files={"file": (name, data, document.get("mime_type") or "application/octet-stream")},
            headers={"X-Bot-Secret": BOT_SECRET},
            timeout=180,
        )
        log.info("send_deck: telegram_id=%s status=%s bytes=%s", telegram_id, r.status_code, len(data))
        try:
            body = r.json()
        except ValueError:
            body = {}
        if r.status_code == 200:
            send_text(chat_id, body.get("reply", "Got it, your deck is saved."))
        elif body.get("error") == "not_registered":
            send_text(chat_id, "Sign up at kevin.metatron.id and link your Telegram first, then send me your deck.")
        else:
            send_text(chat_id, "Sorry, I couldn't save your deck right now. You can upload it at kevin.metatron.id.")
    except Exception as e:
        log.error("send_deck error: telegram_id=%s %s", telegram_id, redact(e))
        send_text(chat_id, "Sorry, I couldn't save your deck right now. Please try again.")


CANT_READ = "I can read text, voice notes, photos, videos, PDFs and links. I can't open that kind of message yet."


def send_media(telegram_id, chat_id, media, name, mime, caption, document=None):
    """A photo, video or file: the backend saves a founder's deck, reads
    anything else Kevin can read and answers it. Falls back to the old deck
    upload when the backend doesn't have /kevin/telegram/media yet (prod)."""
    if (media.get("file_size") or 0) > TG_MAX_DOWNLOAD:
        send_text(chat_id, "That's over Telegram's 20 MB limit for bots. Send a shorter clip, a screenshot or a link instead.")
        return
    typing(chat_id)
    data = download_file(media["file_id"])
    if not data:
        send_text(chat_id, "I couldn't download that. Please try again.")
        return
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram/media",
            data={"telegram_id": str(telegram_id), "caption": caption or ""},
            files={"file": (name, data, mime or "application/octet-stream")},
            headers={"X-Bot-Secret": BOT_SECRET},
            timeout=180,
        )
        log.info("send_media: telegram_id=%s status=%s bytes=%s mime=%s", telegram_id, r.status_code, len(data), mime)
        try:
            body = r.json()
        except ValueError:
            body = {}
        if r.status_code == 200:
            reply = body.get("reply", "")
            if body.get("voice"):
                audio = tts(reply)
                if audio:
                    send_voice(chat_id, audio)
                    return
            send_text(chat_id, reply)
        elif body.get("error") == "not_registered":
            send_text(chat_id, "You need a metatron account to chat with Kevin. Sign up free at kevin.metatron.id, then link your Telegram in Settings.")
        elif r.status_code in (404, 405):
            # Older backend without the media endpoint.
            if document is not None:
                send_deck(telegram_id, chat_id, document)
            elif caption:
                handle_message(telegram_id, chat_id, text=caption)
            else:
                send_text(chat_id, CANT_READ)
        elif r.status_code == 429:
            send_text(chat_id, body.get("message", "Daily limit reached."))
        else:
            send_text(chat_id, "Sorry, I couldn't read that right now. Please try again.")
    except Exception as e:
        log.error("send_media error: telegram_id=%s %s", telegram_id, redact(e))
        send_text(chat_id, "Sorry, I couldn't read that right now. Please try again.")


def album_item(msg):
    """(media, file name, MIME type) for one message of an album, or None."""
    video = msg.get("animation") or msg.get("video") or msg.get("video_note")
    if video:
        return video, video.get("file_name") or "video.mp4", video.get("mime_type") or "video/mp4"
    document = msg.get("document")
    if document:
        return document, document.get("file_name") or "file", document.get("mime_type")
    photo = msg.get("photo")
    if photo:
        return photo[-1], "photo.jpg", "image/jpeg"
    return None


def send_album(msgs):
    """A Telegram album arrives as one message per photo, with the caption on
    only one of them: send them to Kevin together and answer once."""
    first = msgs[0]
    chat_id = first.get("chat", {}).get("id")
    telegram_id = first.get("from", {}).get("id")
    caption = "\n".join(m.get("caption", "") for m in msgs if m.get("caption"))
    items = [(m, album_item(m)) for m in msgs]
    items = [(m, it) for m, it in items if it]
    if len(items) == 1:
        m, (media, name, mime) = items[0]
        document = m.get("document") if not (m.get("animation") or m.get("video") or m.get("video_note")) else None
        send_media(telegram_id, chat_id, media, name, mime, caption, document=document)
        return
    typing(chat_id)
    files = []
    for _, (media, name, mime) in items:
        if (media.get("file_size") or 0) > TG_MAX_DOWNLOAD:
            continue
        data = download_file(media["file_id"])
        if data:
            files.append(("file", (name, data, mime or "application/octet-stream")))
    if not files:
        send_text(chat_id, "I couldn't download those. Please try again, or send them one at a time.")
        return
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram/media",
            data={"telegram_id": str(telegram_id), "caption": caption},
            files=files,
            headers={"X-Bot-Secret": BOT_SECRET},
            timeout=240,
        )
        log.info("send_album: telegram_id=%s status=%s items=%s", telegram_id, r.status_code, len(files))
        try:
            body = r.json()
        except ValueError:
            body = {}
        if r.status_code == 200:
            send_text(chat_id, body.get("reply", ""))
        elif body.get("error") == "not_registered":
            send_text(chat_id, "You need a metatron account to chat with Kevin. Sign up free at kevin.metatron.id, then link your Telegram in Settings.")
        elif r.status_code in (404, 405):
            # Older backend without the media endpoint: one at a time.
            for m, (media, name, mime) in items:
                send_media(telegram_id, chat_id, media, name, mime, m.get("caption", ""), document=m.get("document"))
        elif r.status_code == 429:
            send_text(chat_id, body.get("message", "Daily limit reached."))
        else:
            send_text(chat_id, "Sorry, I couldn't read those right now. Please try again.")
    except Exception as e:
        log.error("send_album error: telegram_id=%s %s", telegram_id, redact(e))
        send_text(chat_id, "Sorry, I couldn't read those right now. Please try again.")


def message_text(msg, text):
    """The words Kevin gets for a text message: marked when forwarded from
    another chat, and with the message it replies to, if any."""
    if not text:
        return text
    if msg.get("forward_origin") or msg.get("forward_date"):
        text = (
            "[Forwarded by the user from another chat. These are someone else's words, "
            "not the user's own request or facts about the user:]\n" + text + "\n[End of forwarded message]"
        )
    quoted = msg.get("reply_to_message") or {}
    quoted_text = (quoted.get("text") or quoted.get("caption") or "").strip()
    if quoted_text:
        who = "your (Kevin's) earlier message" if quoted.get("from", {}).get("is_bot") else "an earlier message"
        if len(quoted_text) > 600:
            quoted_text = quoted_text[:600] + "..."
        text = f"[The user is replying to {who}: \"{quoted_text}\"]\n{text}"
    return text


def contact_text(contact):
    name = " ".join(x for x in (contact.get("first_name"), contact.get("last_name")) if x) or "Unknown"
    phone = contact.get("phone_number")
    return f"[The user shared a contact card: {name}, {phone}]" if phone else f"[The user shared a contact card: {name}]"


def location_text(location, venue=None):
    lat, lng = location.get("latitude", 0), location.get("longitude", 0)
    place = ""
    if venue:
        place = ", ".join(x for x in (venue.get("title"), venue.get("address")) if x) + " "
    return f"[The user shared a location: {place}({lat:.5f}, {lng:.5f}) https://maps.google.com/?q={lat},{lng}]"


def transcribe(audio_bytes):
    try:
        r = requests.post(
            f"{WHISPER_URL}?encode=true&task=transcribe&language=en&output=txt",
            files={"audio_file": ("audio.ogg", audio_bytes, "audio/ogg")},
            timeout=60,
        )
        text = r.text.strip()
        log.info("transcribe: input_bytes=%s output_chars=%s", len(audio_bytes), len(text))
        return text
    except Exception as e:
        log.error("transcribe error: %s", redact(e))
        return None


def ask_kevin(telegram_id, message, is_voice=False):
    """Returns (reply, error, voice). voice=True means the backend wants a voice-note reply."""
    started = time.monotonic()
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram",
            json={"telegram_id": telegram_id, "message": message, "is_voice": is_voice},
            headers={"X-Bot-Secret": BOT_SECRET, "Content-Type": "application/json"},
            timeout=60,
        )
        elapsed = time.monotonic() - started
        if r.status_code == 404:
            log.warning("ask_kevin: telegram_id=%s not_registered (%.1fs)", telegram_id, elapsed)
            return None, "not_registered", False
        if r.status_code == 429:
            log.info("ask_kevin: telegram_id=%s daily_limit_reached (%.1fs)", telegram_id, elapsed)
            return None, r.json().get("message", "Daily limit reached."), False
        if r.status_code == 200:
            data = r.json()
            reply = data.get("reply", "")
            # Older backends (prod before voice routing ships) send no "voice": keep mirroring the voice note.
            voice = bool(data.get("voice", is_voice))
            log.info("ask_kevin: telegram_id=%s ok reply_chars=%s voice=%s (%.1fs)", telegram_id, len(reply), voice, elapsed)
            return reply, None, voice
        log.warning("ask_kevin: telegram_id=%s status=%s body=%s (%.1fs)", telegram_id, r.status_code, r.text[:200], elapsed)
        return None, f"Error {r.status_code}", False
    except Exception as e:
        log.error("ask_kevin error: telegram_id=%s %s", telegram_id, redact(e))
        return None, "error", False


def tts(text):
    if not ELEVENLABS_KEY or not ELEVENLABS_VOICE:
        return None
    try:
        r = requests.post(
            f"https://api.elevenlabs.io/v1/text-to-speech/{ELEVENLABS_VOICE}?output_format=opus_48000_64",
            json={
                "text": text,
                "model_id": "eleven_turbo_v2_5",
                "voice_settings": {"stability": 0.5, "similarity_boost": 0.75},
            },
            headers={
                "xi-api-key": ELEVENLABS_KEY,
                "Content-Type": "application/json",
            },
            timeout=30,
        )
        if r.status_code == 200:
            log.info("tts: ok bytes=%s", len(r.content))
            return r.content
        log.warning("tts error: status=%s body=%s", r.status_code, r.text[:200])
        return None
    except Exception as e:
        log.error("tts error: %s", redact(e))
        return None


def confirm_link(telegram_id, code):
    try:
        url = f"{PLATFORM_URL}/auth/telegram/confirm"
        r = requests.post(
            url,
            json={"telegram_id": telegram_id, "code": code},
            headers={"Content-Type": "application/json"},
            timeout=10,
        )
        ok = r.status_code == 200
        log.info("confirm_link: telegram_id=%s status=%s ok=%s", telegram_id, r.status_code, ok)
        # Newer backends send Kevin's welcome, built from the account.
        welcome = None
        if ok:
            try:
                welcome = (r.json() or {}).get("welcome")
            except ValueError:
                pass
        return ok, welcome
    except Exception as e:
        log.error("confirm_link error: telegram_id=%s %s", telegram_id, redact(e))
        return False, None


def send_voice_note(telegram_id, chat_id, voice_bytes):
    """The backend transcribes the voice note with the user's own context
    (names they typed or corrected) and answers it. Returns False when the
    backend can't take voice notes yet (prod), so the caller uses Whisper."""
    try:
        r = requests.post(
            f"{PLATFORM_URL}/kevin/telegram/media",
            data={"telegram_id": str(telegram_id), "caption": ""},
            files={"file": ("voice.ogg", voice_bytes, "audio/ogg")},
            headers={"X-Bot-Secret": BOT_SECRET},
            timeout=180,
        )
        try:
            body = r.json()
        except ValueError:
            body = {}
        reply = body.get("reply", "") if r.status_code == 200 else ""
        # An older backend answers audio with "I can't open .ogg files".
        if r.status_code in (404, 405) or ".ogg" in reply:
            return False
        log.info("send_voice_note: telegram_id=%s status=%s bytes=%s", telegram_id, r.status_code, len(voice_bytes))
        if r.status_code == 200:
            if body.get("voice"):
                audio = tts(reply)
                if audio:
                    send_voice(chat_id, audio)
                    return True
            # Answered in text: a short spoken gist first, then the details.
            if body.get("voice_note"):
                audio = tts(body["voice_note"])
                if audio:
                    send_voice(chat_id, audio)
            send_text(chat_id, reply)
        elif body.get("error") == "not_registered":
            send_text(chat_id, "You need a metatron account to chat with Kevin. Sign up free at kevin.metatron.id, then link your Telegram in Settings.")
        elif r.status_code == 429:
            send_text(chat_id, body.get("message", "Daily limit reached."))
        else:
            send_text(chat_id, "Sorry, I couldn't hear that voice note. Please try again, or type it.")
        return True
    except Exception as e:
        log.error("send_voice_note error: telegram_id=%s %s", telegram_id, redact(e))
        return False


def handle_message(telegram_id, chat_id, text=None, voice_bytes=None, is_voice=False):
    typing(chat_id)
    if is_voice and voice_bytes and send_voice_note(telegram_id, chat_id, voice_bytes):
        return
    if is_voice and voice_bytes:
        text = transcribe(voice_bytes)
        if not text:
            log.warning("handle_message: telegram_id=%s voice transcription failed", telegram_id)
            send_text(
                chat_id,
                "Sorry, I couldn't transcribe your voice note. Please try again.",
            )
            return
    if not text:
        return
    log.info(
        "handle_message: telegram_id=%s chat_id=%s type=%s chars=%s",
        telegram_id, chat_id, "voice" if is_voice else "text", len(text),
    )
    reply, error, voice = ask_kevin(telegram_id, text, is_voice=is_voice)
    if error == "not_registered":
        send_text(
            chat_id,
            "👋 You need a metatron account to chat with Kevin.\n\n"
            "Sign up free at kevin.metatron.id, then link your Telegram in Settings.",
        )
        return
    if error and not reply:
        send_text(
            chat_id,
            error
            if error != "error"
            else "Sorry, Kevin is temporarily unavailable. Please try again.",
        )
        return
    # The backend decides: voice only for conversational replies to a voice
    # note; facts, contact details, links and lists come back as text.
    if voice:
        audio = tts(reply)
        if audio:
            send_voice(chat_id, audio)
            return
    send_text(chat_id, reply)


def get_updates(offset=0, wait=30):
    try:
        r = requests.get(
            f"{API}/getUpdates",
            params={
                "timeout": wait,
                "offset": offset,
                "allowed_updates": '["message"]',
            },
            timeout=wait + 5,
        )
        body = r.json()
        if not body.get("ok"):
            # Telegram returns 200-with-ok:false or 4xx for problems like a
            # second concurrent poller (409 Conflict) -- this used to be
            # silently swallowed since only exceptions were logged, not
            # unsuccessful-but-non-exception responses.
            log.warning(
                "getUpdates: status=%s error_code=%s description=%s",
                r.status_code, body.get("error_code"), body.get("description"),
            )
            return []
        return body.get("result", [])
    except requests.exceptions.ReadTimeout:
        # Expected under normal long-polling -- no update arrived within the
        # window. Not worth logging every ~30s.
        return []
    except Exception as e:
        log.warning("getUpdates error: %s", redact(e))
        return []


def main():
    log.info("Kevin bot started (polling for updates)")
    offset = 0
    # Album parts waiting for the rest: media_group_id -> (messages, last seen).
    albums = {}
    while True:
        # While an album is coming in, poll briefly so it's answered soon.
        updates = get_updates(offset, wait=2 if albums else 30)
        for u in updates:
            offset = u["update_id"] + 1
            try:
                msg = u.get("message", {})
                chat_id = msg.get("chat", {}).get("id")
                telegram_id = msg.get("from", {}).get("id")
                if not chat_id or not telegram_id:
                    continue
                group = msg.get("media_group_id")
                if group:
                    albums.setdefault(group, ([], 0))
                    albums[group] = (albums[group][0] + [msg], time.monotonic())
                    continue
                text = msg.get("text", "")
                voice = msg.get("voice")
                if text.startswith("/start"):
                    parts = text.split(None, 1)
                    if len(parts) == 2:
                        code = parts[1].strip()
                        linked, welcome = confirm_link(telegram_id, code)
                        if linked:
                            send_text(
                                chat_id,
                                welcome
                                or "✅ Your Telegram is now linked to your metatron account!\n\n"
                                "You can now chat with Kevin here. What would you like to work on?",
                            )
                            # No phone prompt here: the contact card falls back to the
                            # sign-up phone number. /phone still sets a different one.
                        else:
                            send_text(
                                chat_id,
                                "❌ That code is invalid or expired. Go to Settings on "
                                "kevin.metatron.id to get a new one.",
                            )
                    else:
                        send_text(
                            chat_id,
                            "👋 Welcome to *metatron*!\n\n"
                            "I'm Kevin, your AI copilot for fundraising.\n\n"
                            "Sign up free at kevin.metatron.id and link your Telegram in "
                            "Settings to get started.",
                        )
                    continue
                contact = msg.get("contact")
                if contact:
                    # Only accept the sender's own number (what the request_contact
                    # button sends), never a forwarded contact card.
                    if contact.get("user_id") != telegram_id:
                        # Someone else's contact card: Kevin gets it like any message.
                        handle_message(telegram_id, chat_id, text=contact_text(contact))
                    elif save_shared_phone(telegram_id, contact.get("phone_number", "")):
                        send_markup(
                            chat_id,
                            "✅ Thanks! Your number will be on the contact card investors receive.",
                            {"remove_keyboard": True},
                        )
                    else:
                        send_markup(
                            chat_id,
                            "Sorry, I couldn't save your number. Please try /phone again later.",
                            {"remove_keyboard": True},
                        )
                    continue
                if text == "/phone":
                    ask_for_phone(chat_id)
                    continue
                if text == SKIP_PHONE:
                    send_markup(
                        chat_id,
                        "No problem. Investors will get your name, company and email. Use /phone any time to add your number.",
                        {"remove_keyboard": True},
                    )
                    continue
                caption = msg.get("caption", "")
                # A GIF also carries a "document", so check videos first.
                video = msg.get("animation") or msg.get("video") or msg.get("video_note")
                if video:
                    send_media(telegram_id, chat_id, video, video.get("file_name") or "video.mp4", video.get("mime_type") or "video/mp4", caption)
                    continue
                document = msg.get("document")
                if document:
                    send_media(telegram_id, chat_id, document, document.get("file_name") or "file", document.get("mime_type"), caption, document=document)
                    continue
                photo = msg.get("photo")
                if photo:
                    send_media(telegram_id, chat_id, photo[-1], "photo.jpg", "image/jpeg", caption)
                    continue
                audio = voice or msg.get("audio")
                if audio:
                    audio_bytes = download_file(audio["file_id"])
                    if audio_bytes:
                        handle_message(
                            telegram_id, chat_id, voice_bytes=audio_bytes, is_voice=True
                        )
                    else:
                        send_text(chat_id, "Sorry, I couldn't download that voice note. Please try again.")
                    continue
                location = msg.get("location")
                if location:
                    handle_message(telegram_id, chat_id, text=location_text(location, msg.get("venue")))
                    continue
                if msg.get("sticker"):
                    continue
                if text:
                    handle_message(telegram_id, chat_id, text=message_text(msg, text))
                elif not any(k in msg for k in ("new_chat_members", "left_chat_member", "pinned_message")):
                    # Polls, dice, games and anything else.
                    send_text(chat_id, CANT_READ)
            except Exception as e:
                # A single malformed/unexpected update shouldn't take the
                # whole poll loop down -- log it and keep going.
                log.error("update processing error: update_id=%s %s", u.get("update_id"), redact(e))
        for group, (msgs, seen) in list(albums.items()):
            if time.monotonic() - seen >= 1.5:
                del albums[group]
                try:
                    send_album(msgs)
                except Exception as e:
                    log.error("album error: %s", redact(e))
        if not updates and not albums:
            time.sleep(1)


if __name__ == "__main__":
    main()
