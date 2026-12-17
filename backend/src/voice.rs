//! Kevin voice replies on WhatsApp and Telegram.
//!
//! Only a voice note can get a voice reply, and only when the exchange is
//! conversational (pitch strategy, talking something through). Anything the
//! user needs to read or copy (their email, scores, contact details, links,
//! lists) is sent as text even if they asked by voice.

use crate::state::AppState;

/// Voice replies a Free account gets a week (Nick, 2026-12-16: a taste; Basic and Pro have no count, the AI budget
/// covers them). Env FREE_VOICE_REPLIES_PER_WEEK.
const FREE_VOICE_PER_WEEK: i64 = 1;

/// Who may hear Kevin: paid plans always (`paid`), Free while this week's
/// voice reply remains (`allowed`).
pub struct VoiceAccess {
    pub paid: bool,
    pub allowed: bool,
}

impl VoiceAccess {
    /// A short spoken summary beside a text reply: paid plans only, so a
    /// Free account's one voice reply a week is a real answer, never a gist.
    pub fn summary(&self) -> bool {
        self.paid
    }
}

pub async fn voice_access(state: &AppState, user_id: uuid::Uuid) -> VoiceAccess {
    let row: Option<(bool, i64)> = sqlx::query_as(
        r#"SELECT COALESCE(u.is_basic, false) OR COALESCE(u.is_pro, false),
                  (SELECT COUNT(*) FROM llm_usage l
                    WHERE l.user_id = u.id AND l.feature = 'tts' AND l.created_at > NOW() - INTERVAL '7 days')
             FROM users u WHERE u.id = $1"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some((paid, used)) = row else { return VoiceAccess { paid: false, allowed: false } };
    let limit = std::env::var("FREE_VOICE_REPLIES_PER_WEEK")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(FREE_VOICE_PER_WEEK);
    // Free gets no voice while the ElevenLabs allowance is below its warning level.
    let saving = !paid && crate::spend_console::is_low(&state.db, "elevenlabs").await;
    VoiceAccess { paid, allowed: free_voice_left(paid, used, limit) && !saving }
}

fn free_voice_left(paid: bool, used_this_week: i64, limit: i64) -> bool {
    paid || used_this_week < limit
}

/// One line under a text reply to a Free user's voice note once this
/// week's voice reply is used, at most once a week and only when people
/// can upgrade.
pub async fn voice_limit_note(state: &AppState, user_id: uuid::Uuid, role: &str, tier: &str) -> Option<&'static str> {
    if !state.payments_enabled {
        return None;
    }
    let shown: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM llm_usage WHERE user_id = $1 AND feature = 'voice_limit_note' AND created_at > NOW() - INTERVAL '7 days'",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(1);
    if shown > 0 {
        return None;
    }
    crate::cost::record_cost(&state.db, Some(user_id), Some(role), Some(tier), "voice_limit_note", "kevin", "note", 0.0).await;
    Some("Free includes 1 voice reply a week. Basic has voice replies without a weekly limit.")
}

/// Longest reply we turn into a voice note; anything longer reads better.
const MAX_VOICE_CHARS: usize = 900;

/// Cheap checks for replies that must stay text.
fn reply_needs_text(reply: &str) -> bool {
    let r = reply.to_lowercase();
    if reply.chars().count() > MAX_VOICE_CHARS {
        return true;
    }
    if r.contains("http") || r.contains("www.") || r.contains(".id/") || r.contains('@') {
        return true;
    }
    // Phone numbers, scores and amounts: lots of digits are hard to take in by ear.
    let digits = reply.chars().filter(|c| c.is_ascii_digit()).count();
    if digits >= 8 {
        return true;
    }
    // Lists: several short lines.
    reply.lines().filter(|l| !l.trim().is_empty()).count() >= 5
}

/// Decide whether Kevin should answer a voice note with a voice note.
/// Fails closed: any error means text.
pub async fn should_reply_with_voice(
    state: &AppState,
    user_id: uuid::Uuid,
    role: &str,
    tier: &str,
    user_message: &str,
    reply: &str,
) -> bool {
    if tts_config().is_none() || reply_needs_text(reply) {
        return false;
    }
    let Some(key) = state.ai_api_key.as_deref() else {
        return false;
    };

    let system = "You decide how an assistant's reply is delivered to a user who sent a voice note. \
Answer TEXT if the user asked for specific facts or reference information they may need to read again or copy: \
details about their own account, profile, plan, scores or breakdowns, matches, names of people or firms, contact details, dates, numbers or steps to follow. \
Answer VOICE if it is conversational: talking through strategy, advice, feedback on a pitch, brainstorming, encouragement or general discussion. \
Reply with exactly one word: TEXT or VOICE.";
    let prompt = format!("User said: {user_message}\n\nAssistant reply: {reply}");

    match crate::ai::complete_chat(
        &state.http_client,
        "gemini",
        key,
        &state.gemini_model,
        system,
        vec![("user".into(), prompt)],
    )
    .await
    {
        Ok((text, usage)) => {
            crate::cost::record_llm_usage(
                &state.db,
                Some(user_id),
                Some(role),
                Some(tier),
                "kevin_voice_mode",
                "gemini",
                &state.gemini_model,
                usage.input_tokens,
                usage.output_tokens,
            )
            .await;
            text.trim().to_uppercase().starts_with("VOICE")
        }
        Err(e) => {
            tracing::warn!("voice mode classifier failed: {e}");
            false
        }
    }
}

/// When the user sent a voice note but the reply goes as text (long, numbers,
/// links), Kevin also sends a short voice note with the gist, so the
/// conversation doesn't feel like it switched channels (2026-12-11).
/// None when voice isn't set up or the summary fails.
pub async fn spoken_summary(
    state: &AppState,
    user_id: uuid::Uuid,
    role: &str,
    tier: &str,
    reply: &str,
) -> Option<String> {
    tts_config()?;
    let key = state.ai_api_key.as_deref()?;
    let system = "You are Kevin, a fundraising assistant, about to send the user a written reply. \
Write what you say in a short voice note sent with it: one or two plain spoken sentences, at most 30 words, \
giving the gist and saying the details are in your message. Speak to the user as 'you'. \
No figures beyond one key number, no lists, no links, no greeting, no markdown. Output only the words to speak.";
    match crate::ai::complete_chat(
        &state.http_client,
        "gemini",
        key,
        &state.gemini_model,
        system,
        vec![("user".into(), format!("Written reply:\n{reply}"))],
    )
    .await
    {
        Ok((text, usage)) => {
            crate::cost::record_llm_usage(
                &state.db,
                Some(user_id),
                Some(role),
                Some(tier),
                "kevin_voice_summary",
                "gemini",
                &state.gemini_model,
                usage.input_tokens,
                usage.output_tokens,
            )
            .await;
            let t = text.trim().trim_matches('"').trim().to_string();
            (!t.is_empty() && t.chars().count() <= 300).then_some(t)
        }
        Err(e) => {
            tracing::warn!("voice summary failed: {e}");
            None
        }
    }
}

/// Records a voice clip's ElevenLabs cost against the user (characters are
/// stored as input tokens; price per character in `cost.rs`), so voice
/// counts towards a paid account's AI budget.
pub async fn record_tts(state: &AppState, user_id: uuid::Uuid, role: &str, tier: &str, text: &str) {
    let chars = text.chars().count() as i32;
    if chars == 0 {
        return;
    }
    crate::cost::record_llm_usage(&state.db, Some(user_id), Some(role), Some(tier), "tts", "elevenlabs", TTS_MODEL, chars, 0).await;
}

const TTS_MODEL: &str = "eleven_turbo_v2_5";

fn tts_config() -> Option<(String, String)> {
    let key = std::env::var("ELEVENLABS_API_KEY").ok().filter(|s| !s.trim().is_empty())?;
    let voice = std::env::var("ELEVENLABS_VOICE_ID").ok().filter(|s| !s.trim().is_empty())?;
    Some((key.trim().to_string(), voice.trim().to_string()))
}

/// Text to speech via ElevenLabs. Returns Ogg/Opus, which WhatsApp shows as a
/// voice note and Telegram accepts for sendVoice.
pub async fn tts_ogg(state: &AppState, text: &str) -> Result<Vec<u8>, String> {
    let (key, voice) = tts_config().ok_or("ElevenLabs not configured")?;
    let url = format!(
        "https://api.elevenlabs.io/v1/text-to-speech/{voice}?output_format=opus_48000_64"
    );
    let r = state
        .http_client
        .post(url)
        .header("xi-api-key", key)
        .json(&serde_json::json!({
            "text": text,
            "model_id": TTS_MODEL,
            "voice_settings": { "stability": 0.5, "similarity_boost": 0.75 }
        }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    let bytes = r.bytes().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        let preview = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_string();
        return Err(format!("elevenlabs: {status} {preview}"));
    }
    if !bytes.starts_with(b"OggS") {
        return Err("elevenlabs: response is not Ogg".into());
    }
    Ok(bytes.to_vec())
}

/// Upload an Ogg/Opus clip and send it as a WhatsApp voice note.
pub async fn send_whatsapp_voice(state: &AppState, to: &str, audio: Vec<u8>) -> Result<(), String> {
    let token = state
        .whatsapp_access_token
        .as_deref()
        .ok_or("WHATSAPP_ACCESS_TOKEN not set")?;
    let phone_id = state
        .whatsapp_phone_number_id
        .as_deref()
        .ok_or("WHATSAPP_PHONE_NUMBER_ID not set")?;

    let part = reqwest::multipart::Part::bytes(audio)
        .file_name("kevin.ogg")
        .mime_str("audio/ogg")
        .map_err(|e| e.to_string())?;
    let form = reqwest::multipart::Form::new()
        .text("messaging_product", "whatsapp")
        .text("type", "audio/ogg")
        .part("file", part);
    let r = state
        .http_client
        .post(format!("https://graph.facebook.com/v18.0/{phone_id}/media"))
        .bearer_auth(token)
        .multipart(form)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = r.status();
    let body: serde_json::Value = r.json().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("whatsapp media upload: {status} {body}"));
    }
    let media_id = body
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("whatsapp media upload: no id")?;

    let r = state
        .http_client
        .post(format!("https://graph.facebook.com/v18.0/{phone_id}/messages"))
        .bearer_auth(token)
        .json(&serde_json::json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to,
            "type": "audio",
            "audio": { "id": media_id }
        }))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        let status = r.status();
        let t = r.text().await.unwrap_or_default();
        return Err(format!("whatsapp voice send: {status} {t}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{free_voice_left, reply_needs_text};

    #[test]
    fn free_voice_taste() {
        assert!(free_voice_left(false, 0, 1));
        assert!(!free_voice_left(false, 1, 1));
        assert!(free_voice_left(true, 40, 1));
    }

    #[test]
    fn factual_replies_stay_text() {
        assert!(reply_needs_text("Your email is jane@example.com"));
        assert!(reply_needs_text("See https://kevin.metatron.id/matches"));
        assert!(reply_needs_text("Call them on +27 82 555 1234"));
        assert!(reply_needs_text("a\nb\nc\nd\ne"));
        assert!(!reply_needs_text(
            "I think your story is strong, but lead with the problem before the product."
        ));
    }
}
