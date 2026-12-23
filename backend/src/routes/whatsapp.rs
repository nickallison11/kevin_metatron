use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::Router;
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

use super::kevin::{kevin_reply_for_linked_user, KevinReplyError, UserForTelegram, Via};
use super::onboarding;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/webhook", get(verify_webhook).post(webhook_post))
}

#[derive(Deserialize)]
pub struct HubVerify {
    #[serde(rename = "hub.mode")]
    pub hub_mode: Option<String>,
    #[serde(rename = "hub.verify_token")]
    pub hub_verify_token: Option<String>,
    #[serde(rename = "hub.challenge")]
    pub hub_challenge: Option<String>,
}

async fn verify_webhook(
    State(state): State<Arc<AppState>>,
    Query(q): Query<HubVerify>,
) -> Result<String, StatusCode> {
    let mode = q.hub_mode.as_deref();
    let token = q.hub_verify_token.as_deref();
    let expected = state.whatsapp_verify_token.as_deref();
    if mode == Some("subscribe")
        && token.is_some()
        && expected.is_some()
        && token == expected
    {
        return Ok(q.hub_challenge.unwrap_or_default());
    }
    Err(StatusCode::FORBIDDEN)
}

/// Meta signs every webhook with the app secret: header
/// `X-Hub-Signature-256: sha256=<hex HMAC-SHA256 of the raw body>`.
/// With WHATSAPP_APP_SECRET set, anything unsigned or wrongly signed is
/// refused, so nobody can post messages "from" a user's number.
fn signature_ok(secret: &str, headers: &axum::http::HeaderMap, raw: &[u8]) -> bool {
    use hmac::{Hmac, Mac};
    let Some(got) = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("sha256="))
        .and_then(|h| hex::decode(h.trim()).ok())
    else {
        return false;
    };
    let Ok(mut mac) = <Hmac<sha2::Sha256> as Mac>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(raw);
    mac.verify_slice(&got).is_ok()
}

fn app_secret() -> Option<&'static str> {
    static SECRET: OnceLock<Option<String>> = OnceLock::new();
    SECRET
        .get_or_init(|| {
            std::env::var("WHATSAPP_APP_SECRET")
                .ok()
                .map(|s| s.trim().trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
        })
        .as_deref()
}

async fn webhook_post(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> StatusCode {
    match app_secret() {
        Some(secret) if !signature_ok(secret, &headers, &raw) => {
            tracing::warn!("whatsapp webhook: missing or bad X-Hub-Signature-256, refused");
            return StatusCode::UNAUTHORIZED;
        }
        Some(_) => {}
        None => tracing::warn!("whatsapp webhook: WHATSAPP_APP_SECRET not set, signature not checked"),
    }
    let body: Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(_) => return StatusCode::BAD_REQUEST,
    };
    // Answer Meta at once: reading a video or a deck can take longer than
    // Meta waits, and a late answer makes it resend the message.
    tokio::spawn(async move {
        if let Err(e) = process_whatsapp_webhook(&state, body).await {
            tracing::error!("whatsapp webhook: {e}");
        }
    });
    StatusCode::OK
}

fn normalize_digits(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit()).collect()
}

async fn process_whatsapp_webhook(state: &Arc<AppState>, body: Value) -> Result<(), String> {
    let Some(entries) = body.get("entry").and_then(|e| e.as_array()) else {
        return Ok(());
    };

    for entry in entries {
        let Some(changes) = entry.get("changes").and_then(|c| c.as_array()) else {
            continue;
        };
        for ch in changes {
            let Some(value) = ch.get("value") else {
                continue;
            };
            if let Some(statuses) = value.get("statuses").and_then(|s| s.as_array()) {
                for st in statuses {
                    let sid = st.get("id").and_then(|x| x.as_str()).unwrap_or("?");
                    let status = st.get("status").and_then(|x| x.as_str()).unwrap_or("?");
                    let recipient = st.get("recipient_id").and_then(|x| x.as_str()).unwrap_or("?");
                    let errors = st.get("errors");
                    tracing::info!("whatsapp status callback: id={sid} status={status} recipient={recipient} errors={errors:?}");
                }
            }

            let Some(messages) = value.get("messages").and_then(|m| m.as_array()) else {
                continue;
            };
            for msg in messages {
                let from = msg
                    .get("from")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string());
                let Some(from_id) = from else { continue };

                let msg_id = msg.get("id").and_then(|x| x.as_str()).map(|s| s.to_string());
                // Meta can deliver the same message twice: answer it once.
                if let Some(mid) = &msg_id {
                    if !first_delivery(mid) {
                        tracing::info!("whatsapp inbound: duplicate delivery skipped");
                        continue;
                    }
                }

                let msg_type = msg.get("type").and_then(|t| t.as_str()).unwrap_or("");
                tracing::info!("whatsapp inbound: type={msg_type}");

                // Emoji reactions get no reply; a sticker is just marked read.
                if msg_type == "reaction" || msg_type == "system" {
                    continue;
                }
                if let Some(mid) = &msg_id {
                    if let Err(e) = mark_read_and_typing(state, mid).await {
                        tracing::warn!("whatsapp mark_read_and_typing: {e}");
                    }
                }
                if msg_type == "sticker" {
                    continue;
                }
                if msg_type == "unsupported" {
                    tracing::info!("whatsapp unsupported: {}", msg["errors"]);
                }
                // A WhatsApp album arrives as one "unsupported" placeholder
                // plus one message per photo, and the caption rides on just
                // one of them. Hold media for a moment and answer it as one.
                if matches!(msg_type, "image" | "video" | "document" | "unsupported")
                    || (msg_type == "text" && burst_pending(&from_id))
                {
                    add_to_burst(state, &from_id, msg.clone());
                    continue;
                }

                let is_voice = msg_type == "audio";
                let text: String = match msg_type {
                    "text" => text_body(msg),
                    "audio" => {
                        let Some(mid) = msg["audio"]["id"].as_str() else { continue };
                        let mime = msg["audio"]["mime_type"].as_str().unwrap_or("audio/ogg");
                        let uid = linked_user(state, &from_id).await.map(|(id, _)| id);
                        let heard = match download_whatsapp_media(state, mid).await {
                            Ok(bytes) => crate::inbound::transcribe_voice(state, uid, &bytes, mime).await,
                            Err(e) => Err(e),
                        };
                        match heard {
                            Ok(t) if !t.trim().is_empty() => t,
                            other => {
                                if let Err(e) = other {
                                    tracing::warn!("whatsapp voice note: {e}");
                                }
                                let _ = send_whatsapp_text(state, &from_id, "Sorry, I couldn't hear that voice note. Please try again, or type it.").await;
                                continue;
                            }
                        }
                    }
                    "location" => {
                        let l = &msg["location"];
                        crate::inbound::location_message(
                            l["name"].as_str().unwrap_or(""),
                            l["address"].as_str().unwrap_or(""),
                            l["latitude"].as_f64().unwrap_or(0.0),
                            l["longitude"].as_f64().unwrap_or(0.0),
                        )
                    }
                    "contacts" => msg["contacts"]
                        .as_array()
                        .map(|cs| cs.iter().map(whatsapp_contact).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default(),
                    // A tapped reply button or list item.
                    "interactive" => {
                        let i = &msg["interactive"];
                        i["button_reply"]["title"]
                            .as_str()
                            .or_else(|| i["list_reply"]["title"].as_str())
                            .unwrap_or("")
                            .to_string()
                    }
                    "button" => msg["button"]["text"].as_str().unwrap_or("").to_string(),
                    _ => {
                        let _ = send_whatsapp_text(state, &from_id, crate::inbound::CANT_READ).await;
                        continue;
                    }
                };
                if text.trim().is_empty() {
                    continue;
                }

                dispatch(state, &from_id, text, is_voice).await;
            }
        }
    }
    Ok(())
}

/// A text message's words, marked when the user forwarded them from
/// another chat (WhatsApp flags forwards in `context`).
fn text_body(msg: &Value) -> String {
    let body = msg["text"]["body"].as_str().unwrap_or("").to_string();
    let ctx = &msg["context"];
    let forwarded = ctx["forwarded"].as_bool().unwrap_or(false) || ctx["frequently_forwarded"].as_bool().unwrap_or(false);
    if forwarded && !body.trim().is_empty() {
        crate::inbound::forwarded_message(&body)
    } else {
        body
    }
}

/// True the first time a WhatsApp message id is seen (recent ids only).
fn first_delivery(msg_id: &str) -> bool {
    static SEEN: OnceLock<Mutex<std::collections::VecDeque<String>>> = OnceLock::new();
    let Ok(mut seen) = SEEN.get_or_init(|| Mutex::new(std::collections::VecDeque::new())).lock() else {
        return true;
    };
    if seen.iter().any(|m| m == msg_id) {
        return false;
    }
    if seen.len() >= 2000 {
        seen.pop_front();
    }
    seen.push_back(msg_id.to_string());
    true
}

/// Who Kevin is answering right now, with what they sent meanwhile.
fn in_progress() -> &'static Mutex<HashMap<String, Vec<(String, bool)>>> {
    static BUSY: OnceLock<Mutex<HashMap<String, Vec<(String, bool)>>>> = OnceLock::new();
    BUSY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Answers one sender's messages one at a time, in order. Messages that
/// arrive while Kevin is still answering are answered together next, in one
/// reply, instead of one reply each racing over the same history.
async fn dispatch(state: &Arc<AppState>, from_id: &str, text: String, is_voice: bool) {
    {
        let Ok(mut busy) = in_progress().lock() else { return };
        if let Some(queue) = busy.get_mut(from_id) {
            queue.push((text, is_voice));
            return;
        }
        busy.insert(from_id.to_string(), Vec::new());
    }
    // If answering fails hard (a panic), free the sender anyway.
    struct Release(String, bool);
    impl Drop for Release {
        fn drop(&mut self) {
            if self.1 {
                if let Ok(mut busy) = in_progress().lock() {
                    busy.remove(&self.0);
                }
            }
        }
    }
    let mut release = Release(from_id.to_string(), true);
    let (mut text, mut is_voice) = (text, is_voice);
    loop {
        if let Err(e) = handle_whatsapp_message(state, from_id, text, is_voice).await {
            tracing::warn!("whatsapp reply: {e}");
        }
        let queued = {
            let Ok(mut busy) = in_progress().lock() else { return };
            let queued = busy.get_mut(from_id).map(std::mem::take).unwrap_or_default();
            if queued.is_empty() {
                busy.remove(from_id);
                release.1 = false;
                return;
            }
            queued
        };
        // Sign-up steps (codes, emails) are answered one by one; a linked
        // user's messages are read together.
        if queued.len() > 1 && linked_user(state, from_id).await.is_some() {
            is_voice = queued.iter().any(|(_, v)| *v);
            text = queued.into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("\n\n");
        } else {
            let mut rest = queued.into_iter();
            let (t, v) = rest.next().unwrap_or_default();
            (text, is_voice) = (t, v);
            if let Ok(mut busy) = in_progress().lock() {
                if let Some(q) = busy.get_mut(from_id) {
                    let newer = std::mem::take(q);
                    q.extend(rest);
                    q.extend(newer);
                }
            }
        }
    }
}

/// How long to wait for the rest of an album before answering.
const BURST_WAIT: Duration = Duration::from_secs(3);

/// Media messages per sender waiting to be answered together, with a
/// counter so only the last message's timer sends the reply.
fn bursts() -> &'static Mutex<HashMap<String, (u64, Vec<Value>)>> {
    static BURSTS: OnceLock<Mutex<HashMap<String, (u64, Vec<Value>)>>> = OnceLock::new();
    BURSTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn burst_pending(from_id: &str) -> bool {
    bursts().lock().map(|b| b.contains_key(from_id)).unwrap_or(false)
}

fn add_to_burst(state: &Arc<AppState>, from_id: &str, msg: Value) {
    let generation = {
        let Ok(mut b) = bursts().lock() else { return };
        let e = b.entry(from_id.to_string()).or_insert((0, Vec::new()));
        e.0 += 1;
        e.1.push(msg);
        e.0
    };
    let state = state.clone();
    let from_id = from_id.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(BURST_WAIT).await;
        let msgs = {
            let Ok(mut b) = bursts().lock() else { return };
            match b.get(&from_id) {
                Some((g, _)) if *g == generation => b.remove(&from_id).map(|(_, m)| m).unwrap_or_default(),
                _ => return,
            }
        };
        answer_burst(&state, &from_id, msgs).await;
    });
}

/// Answers held media (and any text sent with it) as one message.
async fn answer_burst(state: &Arc<AppState>, from_id: &str, msgs: Vec<Value>) {
    let mut bodies: Vec<String> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut labels: Vec<&'static str> = Vec::new();
    let mut unsupported = 0;
    let mut handled = false;
    for msg in &msgs {
        let t = msg["type"].as_str().unwrap_or("");
        match t {
            "unsupported" => unsupported += 1,
            "text" => words.push(text_body(msg)),
            _ => match whatsapp_media(state, from_id, t, &msg[t]).await {
                Some(part) => {
                    if !part.body.is_empty() {
                        bodies.push(part.body);
                    }
                    if let Some(l) = part.label {
                        labels.push(l);
                    }
                    words.push(part.caption);
                }
                None => handled = true,
            },
        }
    }
    words.retain(|w| !w.trim().is_empty());
    let said = words.join("\n");
    if bodies.is_empty() {
        if !said.is_empty() {
            dispatch(state, from_id, said, false).await;
        } else if unsupported > 0 && !handled {
            let _ = send_whatsapp_text(state, from_id, crate::inbound::CANT_READ).await;
        }
        return;
    }
    let text = crate::inbound::album_message(&bodies, &labels, &said);
    dispatch(state, from_id, text, false).await;
}

/// One media message as material for Kevin: what it contains (empty when
/// the user isn't signed up yet) and the caption sent with it.
struct MediaPart {
    body: String,
    caption: String,
    label: Option<&'static str>,
}

/// The account this WhatsApp number is linked to: (id, role).
async fn linked_user(state: &AppState, from_wa_id: &str) -> Option<(Uuid, String)> {
    let norm = normalize_digits(from_wa_id);
    sqlx::query_as(
        "SELECT id, role::text FROM users WHERE regexp_replace(COALESCE(whatsapp_number, ''), '[^0-9]', '', 'g') = $1",
    )
    .bind(&norm)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
}

const DECK_EXTS: [&str; 3] = [".pdf", ".ppt", ".pptx"];

/// A photo, video or file sent on WhatsApp. A founder's deck file is saved
/// as their deck (and answered here); anything Kevin can read becomes text
/// for him to answer. Returns None when the reply has already been sent.
async fn whatsapp_media(state: &Arc<AppState>, from_wa_id: &str, msg_type: &str, media: &Value) -> Option<MediaPart> {
    let caption = media["caption"].as_str().unwrap_or("").to_string();
    let mime = media["mime_type"].as_str().unwrap_or("").to_string();
    let name = media["filename"].as_str().unwrap_or("").to_string();
    let media_id = media["id"].as_str()?;

    let Some((uid, role)) = linked_user(state, from_wa_id).await else {
        // Not signed up yet: only the words matter to the sign-up chat.
        if !caption.trim().is_empty() {
            return Some(MediaPart { body: String::new(), caption, label: None });
        }
        let _ = send_whatsapp_text(state, from_wa_id, "Send me a text message to get started.").await;
        return None;
    };

    if msg_type == "document" {
        let lower = name.to_lowercase();
        let is_deck_file = DECK_EXTS.iter().any(|e| lower.ends_with(e));
        // A founder's PDF is their deck unless the message says it's
        // something else (a term sheet, say).
        let cap = caption.to_lowercase();
        let about_deck = cap.trim().is_empty() || ["deck", "pitch", "slides", "presentation"].iter().any(|k| cap.contains(k));
        if role.eq_ignore_ascii_case("STARTUP") && is_deck_file && (about_deck || !lower.ends_with(".pdf")) {
            let reply = whatsapp_deck(state, uid, media_id, &name).await;
            let _ = send_whatsapp_text(state, from_wa_id, &reply).await;
            return None;
        }
    }

    let kind = crate::inbound::kind_for_mime(&mime).or(match msg_type {
        "image" => Some(crate::inbound::Kind::Photo),
        "video" => Some(crate::inbound::Kind::Video),
        _ => None,
    });
    let Some(kind) = kind else {
        let what = name.rsplit_once('.').map(|(_, e)| format!(".{e} files")).unwrap_or_else(|| "that kind of file".into());
        let msg = format!("I can't open {what} yet. Send it as a PDF or a screenshot and I'll read it.");
        let _ = send_whatsapp_text(state, from_wa_id, &msg).await;
        return None;
    };

    let read = match download_whatsapp_media(state, media_id).await {
        Ok(bytes) if bytes.len() > crate::inbound::MAX_MEDIA_BYTES => Err("too large".to_string()),
        Ok(bytes) => crate::inbound::read_media(state, Some(uid), &bytes, &mime, kind).await,
        Err(e) => Err(e),
    };
    match read {
        Ok(contents) => Some(MediaPart { body: crate::inbound::media_block(kind, &contents), caption, label: Some(kind.label()) }),
        Err(e) => {
            tracing::warn!("whatsapp {msg_type}: {e}");
            if !caption.trim().is_empty() {
                return Some(MediaPart { body: crate::inbound::unread_media_note(kind), caption, label: Some(kind.label()) });
            }
            let reply = if e == "too large" {
                "That's too large for me to read. Send a shorter clip or a screenshot."
            } else {
                "Sorry, I couldn't read that. Please try sending it again."
            };
            let _ = send_whatsapp_text(state, from_wa_id, reply).await;
            None
        }
    }
}

/// A shared WhatsApp contact card as text for Kevin.
fn whatsapp_contact(c: &Value) -> String {
    let name = c["name"]["formatted_name"].as_str().unwrap_or("Unknown").to_string();
    let mut details: Vec<String> = Vec::new();
    for (list, key) in [("phones", "phone"), ("emails", "email"), ("urls", "url")] {
        if let Some(items) = c[list].as_array() {
            details.extend(items.iter().filter_map(|i| i[key].as_str().map(str::to_string)));
        }
    }
    if let Some(org) = c["org"]["company"].as_str() {
        let title = c["org"]["title"].as_str().unwrap_or("");
        details.push(if title.is_empty() { org.to_string() } else { format!("{title} at {org}") });
    }
    crate::inbound::contact_message(&name, &details)
}

/// A deck file sent on WhatsApp by a linked founder.
async fn whatsapp_deck(state: &Arc<AppState>, uid: Uuid, media_id: &str, name: &str) -> String {
    let name = if name.is_empty() { "deck" } else { name };
    match download_whatsapp_media(state, media_id).await {
        Ok(bytes) => crate::routes::deck_intake::intake_file(state, uid, bytes, name).await,
        Err(e) => {
            tracing::warn!("whatsapp deck download: {e}");
            "I couldn't download that file. Please try sending it again.".into()
        }
    }
}

async fn download_whatsapp_media(state: &AppState, media_id: &str) -> Result<Vec<u8>, String> {
    let token = state
        .whatsapp_access_token
        .as_deref()
        .ok_or_else(|| "WHATSAPP_ACCESS_TOKEN not set".to_string())?;
    let meta_url = format!("https://graph.facebook.com/v24.0/{}", media_id);
    let r = state
        .http_client
        .get(&meta_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    let body = r.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "whatsapp media metadata: {} {}",
            status,
            body.chars().take(200).collect::<String>()
        ));
    }
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let media_url = v
        .get("url")
        .and_then(|x| x.as_str())
        .ok_or_else(|| "missing media url".to_string())?;
    // The CDN download step requires the token as an Authorization header --
    // passing it as a query param (as the metadata call above also used to)
    // gets silently rejected, which is why WhatsApp voice notes were failing
    // while Telegram's (a completely different download path) worked fine.
    let r2 = state
        .http_client
        .get(media_url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status2 = r2.status();
    let bytes = r2.bytes().await.map_err(|e| e.to_string())?;
    if !status2.is_success() {
        let preview = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_string();
        return Err(format!("whatsapp media download: {} {}", status2, preview));
    }
    Ok(bytes.to_vec())
}

pub(crate) async fn transcribe_whisper(state: &AppState, audio_bytes: &[u8]) -> Result<String, String> {
    let base = state.whisper_url.trim_end_matches('/');
    let url = format!("{base}/asr?encode=true&task=transcribe&language=en&output=txt");
    let form = Form::new().part(
        "audio_file",
        Part::bytes(audio_bytes.to_vec()).file_name("audio.ogg".to_string()),
    );
    let resp = state
        .http_client
        .post(url)
        .multipart(form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let txt = resp.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "whisper: {} {}",
            status,
            txt.chars().take(200).collect::<String>()
        ));
    }
    Ok(txt.trim().to_string())
}

/// Links this WhatsApp number to the account whose one-time code is in the
/// message (from /auth/whatsapp/link-code). The number comes from WhatsApp,
/// so only the phone's owner can link it. Returns the reply to send, or None
/// when the message has no code in it.
async fn link_by_code(state: &AppState, norm: &str, text: &str) -> Result<Option<String>, String> {
    // Codes are 8 characters; any 8-character word could be one.
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() == 8)
        .map(|w| w.to_ascii_uppercase())
        .collect();
    if words.is_empty() || norm.is_empty() {
        return Ok(None);
    }

    let mut tx = state.db.begin().await.map_err(|e| e.to_string())?;
    let row: Option<(Uuid, Uuid, bool)> = sqlx::query_as(
        "SELECT id, user_id, expires_at > NOW() FROM whatsapp_link_codes
         WHERE code = ANY($1) AND used_at IS NULL
         ORDER BY created_at DESC LIMIT 1 FOR UPDATE",
    )
    .bind(&words)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    let Some((code_id, user_id, fresh)) = row else {
        return Ok(None);
    };
    if !fresh {
        return Ok(Some(format!(
            "That code has expired. Get a new one on metatron and send it again: {}",
            crate::email::frontend_url()
        )));
    }

    // Holding the phone wins: the number moves off any other account
    // (including one that typed it in before codes existed).
    sqlx::query(
        "UPDATE users SET whatsapp_number = NULL
         WHERE regexp_replace(COALESCE(whatsapp_number, ''), '[^0-9]', '', 'g') = $1 AND id <> $2",
    )
    .bind(norm)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    // One messaging channel per account: linking WhatsApp disconnects Telegram.
    let role: String = sqlx::query_scalar(
        "UPDATE users SET whatsapp_number = $1, telegram_id = NULL, shared_phone = NULL,
             channel_connected_at = COALESCE(channel_connected_at, NOW()), updated_at = NOW()
         WHERE id = $2 RETURNING role::text",
    )
    .bind(norm)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;

    sqlx::query("UPDATE whatsapp_link_codes SET used_at = NOW() WHERE id = $1")
        .bind(code_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    // A half-finished WhatsApp sign-up from this number is no longer needed.
    sqlx::query("DELETE FROM messaging_onboarding WHERE channel = 'whatsapp' AND channel_id = $1")
        .bind(norm)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;

    tracing::info!("whatsapp: linked number to user {user_id} by code");
    Ok(Some(onboarding::messaging_welcome(state, user_id, &role).await))
}

async fn handle_whatsapp_message(
    state: &Arc<AppState>,
    from_wa_id: &str,
    text: String,
    is_voice: bool,
) -> Result<(), String> {
    let norm = normalize_digits(from_wa_id);

    if let Some(reply) = link_by_code(state, &norm, &text).await? {
        return send_whatsapp_text(state, from_wa_id, &reply).await;
    }

    let user: Option<UserForTelegram> = sqlx::query_as(
        r#"
        SELECT id, is_pro, is_basic, subscription_tier, role::text,
               custom_ai_provider, custom_ai_api_key, custom_ai_model
        FROM users
        WHERE regexp_replace(COALESCE(whatsapp_number, ''), '[^0-9]', '', 'g') = $1
        "#,
    )
    .bind(&norm)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    let Some(user) = user else {
        let reply = onboarding::handle_messaging_onboarding(state, "whatsapp", &norm, &text)
            .await
            .unwrap_or_else(|e| {
                tracing::error!("whatsapp onboarding error: {e}");
                "Something went wrong. Please try again.".to_string()
            });
        send_whatsapp_text(state, from_wa_id, &reply).await?;
        return Ok(());
    };

    // First message since the number was added at sign-up: welcome them and
    // point them at the dashboard instead of answering the pre-filled hello.
    let first_role: Option<String> = sqlx::query_scalar(
        "UPDATE users SET channel_connected_at = NOW() WHERE id = $1 AND channel_connected_at IS NULL RETURNING role::text",
    )
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    if let Some(role) = first_role {
        return send_whatsapp_text(state, from_wa_id, &onboarding::messaging_welcome(state, user.id, &role).await).await;
    }

    let (user_id, role, tier) = (user.id, user.role.clone(), user.subscription_tier.clone());
    let user_text = text.clone();
    match kevin_reply_for_linked_user(state, user, text, Via::Messaging).await {
        Ok(mut reply) => {
            // Free accounts: 1 voice reply a week, then text (2026-12-16).
            let access = crate::voice::voice_access(state, user_id).await;
            let may_speak = is_voice && access.allowed;
            if is_voice && !may_speak {
                if let Some(note) = crate::voice::voice_limit_note(state, user_id, &role, &tier).await {
                    reply = format!("{reply}\n\n{note}");
                }
            }
            if may_speak
                && crate::voice::should_reply_with_voice(state, user_id, &role, &tier, &user_text, &reply).await
            {
                let sent = match crate::voice::tts_ogg(state, &reply).await {
                    Ok(audio) => crate::voice::send_whatsapp_voice(state, from_wa_id, audio).await,
                    Err(e) => Err(e),
                };
                match sent {
                    Ok(()) => {
                        crate::voice::record_tts(state, user_id, &role, &tier, &reply).await;
                        return Ok(());
                    }
                    Err(e) => tracing::warn!("whatsapp voice reply failed, sending text: {e}"),
                }
            } else if may_speak && access.summary() {
                // The reply goes as text: a short voice note with the gist first
                // (paid plans: Free keeps its weekly voice reply for a real answer).
                if let Some(gist) = crate::voice::spoken_summary(state, user_id, &role, &tier, &reply).await {
                    let sent = match crate::voice::tts_ogg(state, &gist).await {
                        Ok(audio) => crate::voice::send_whatsapp_voice(state, from_wa_id, audio).await,
                        Err(e) => Err(e),
                    };
                    match sent {
                        Ok(()) => crate::voice::record_tts(state, user_id, &role, &tier, &gist).await,
                        Err(e) => tracing::warn!("whatsapp voice gist failed: {e}"),
                    }
                }
            }
            send_whatsapp_text(state, from_wa_id, &reply).await
        }
        Err(KevinReplyError::Limit(msg)) => send_whatsapp_text(state, from_wa_id, &msg).await,
        Err(KevinReplyError::ServiceUnavailable) => {
            send_whatsapp_text(state, from_wa_id, "Kevin is temporarily unavailable.").await
        }
        Err(KevinReplyError::BadGateway(_)) => {
            send_whatsapp_text(state, from_wa_id, "Kevin hit an error. Please try again.").await
        }
        Err(KevinReplyError::Internal) => {
            send_whatsapp_text(state, from_wa_id, "Something went wrong. Please try again.").await
        }
    }
}

async fn mark_read_and_typing(state: &AppState, message_id: &str) -> Result<(), String> {
    let token = state
        .whatsapp_access_token
        .as_deref()
        .ok_or_else(|| "WHATSAPP_ACCESS_TOKEN not set".to_string())?;
    let phone_id = state
        .whatsapp_phone_number_id
        .as_deref()
        .ok_or_else(|| "WHATSAPP_PHONE_NUMBER_ID not set".to_string())?;

    let url = format!("https://graph.facebook.com/v24.0/{}/messages", phone_id);
    let payload = json!({
        "messaging_product": "whatsapp",
        "status": "read",
        "message_id": message_id,
        "typing_indicator": { "type": "text" }
    });

    let r = state
        .http_client
        .post(url)
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !r.status().is_success() {
        let t = r.text().await.unwrap_or_default();
        return Err(format!(
            "whatsapp mark read: {}",
            t.chars().take(300).collect::<String>()
        ));
    }
    Ok(())
}

pub(crate) async fn send_whatsapp_text(state: &AppState, to: &str, body: &str) -> Result<(), String> {
    let token = state
        .whatsapp_access_token
        .as_deref()
        .ok_or_else(|| "WHATSAPP_ACCESS_TOKEN not set".to_string())?;
    let phone_id = state
        .whatsapp_phone_number_id
        .as_deref()
        .ok_or_else(|| "WHATSAPP_PHONE_NUMBER_ID not set".to_string())?;

    let url = format!("https://graph.facebook.com/v24.0/{}/messages", phone_id);
    let payload = json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": to,
        "type": "text",
        "text": { "body": body }
    });

    let r = state
        .http_client
        .post(url)
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !r.status().is_success() {
        let t = r.text().await.unwrap_or_default();
        return Err(format!(
            "whatsapp send: {}",
            t.chars().take(300).collect::<String>()
        ));
    }
    Ok(())
}

/// A business-initiated message outside WhatsApp's 24-hour window must be an
/// approved template. `params` fill the body's {{1}}, {{2}}, ...
pub(crate) async fn send_whatsapp_template(
    state: &AppState,
    to: &str,
    name: &str,
    params: &[String],
) -> Result<(), String> {
    let token = state.whatsapp_access_token.as_deref().ok_or("WHATSAPP_ACCESS_TOKEN not set")?;
    let phone_id = state.whatsapp_phone_number_id.as_deref().ok_or("WHATSAPP_PHONE_NUMBER_ID not set")?;
    let parameters: Vec<Value> = params.iter().map(|p| json!({ "type": "text", "text": p })).collect();
    let payload = json!({
        "messaging_product": "whatsapp",
        "to": to,
        "type": "template",
        "template": {
            "name": name,
            "language": { "code": "en" },
            "components": [{ "type": "body", "parameters": parameters }]
        }
    });
    let r = state
        .http_client
        .post(format!("https://graph.facebook.com/v24.0/{phone_id}/messages"))
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        let t = r.text().await.unwrap_or_default();
        return Err(format!("whatsapp template {name}: {}", t.chars().take(300).collect::<String>()));
    }
    Ok(())
}

#[cfg(test)]
mod signature_tests {
    use hmac::{Hmac, Mac};

    fn sign(secret: &str, body: &[u8]) -> String {
        let mut m = <Hmac<sha2::Sha256> as Mac>::new_from_slice(secret.as_bytes()).unwrap();
        m.update(body);
        format!("sha256={}", hex::encode(m.finalize().into_bytes()))
    }

    #[test]
    fn checks_meta_signature() {
        let body = br#"{"object":"whatsapp_business_account"}"#;
        let mut h = axum::http::HeaderMap::new();
        assert!(!super::signature_ok("s3cret", &h, body), "unsigned");
        h.insert("x-hub-signature-256", sign("s3cret", body).parse().unwrap());
        assert!(super::signature_ok("s3cret", &h, body), "good");
        assert!(!super::signature_ok("other", &h, body), "wrong secret");
        assert!(!super::signature_ok("s3cret", &h, b"{}"), "changed body");
        h.insert("x-hub-signature-256", "sha256=zz".parse().unwrap());
        assert!(!super::signature_ok("s3cret", &h, body), "garbage");
    }
}
