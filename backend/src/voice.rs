//! Kevin voice replies on WhatsApp and Telegram.
//!
//! Only a voice note can get a voice reply, and only when the exchange is
//! conversational (pitch strategy, talking something through). Anything the
//! user needs to read or copy (their email, scores, contact details, links,
//! lists) is sent as text even if they asked by voice.

use crate::state::AppState;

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
    use super::reply_needs_text;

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
