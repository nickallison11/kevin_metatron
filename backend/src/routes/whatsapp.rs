use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::state::AppState;

use super::kevin::{kevin_reply_for_linked_user, KevinReplyError, UserForTelegram};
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

async fn webhook_post(
    State(state): State<Arc<AppState>>,
    Json(body): Json<Value>,
) -> StatusCode {
    if let Err(e) = process_whatsapp_webhook(&state, body).await {
        tracing::error!("whatsapp webhook: {e}");
    }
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

                let msg_type = msg.get("type").and_then(|t| t.as_str());

                let is_voice = msg_type == Some("audio");
                let text_opt: Option<String> = if msg_type == Some("text") {
                    msg.get("text")
                        .and_then(|t| t.get("body"))
                        .and_then(|b| b.as_str())
                        .map(|s| s.to_string())
                } else if msg_type == Some("document") {
                    if let Some(mid) = &msg_id {
                        if let Err(e) = mark_read_and_typing(state, mid).await {
                            tracing::warn!("whatsapp mark_read_and_typing: {e}");
                        }
                    }
                    let doc = msg.get("document");
                    let media_id = doc.and_then(|d| d.get("id")).and_then(|v| v.as_str());
                    let name = doc
                        .and_then(|d| d.get("filename"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("deck")
                        .to_string();
                    if let Some(mid) = media_id {
                        let reply = whatsapp_deck(state, &from_id, mid, &name).await;
                        let _ = send_whatsapp_text(state, &from_id, &reply).await;
                    }
                    continue;
                } else if msg_type == Some("audio") {
                    let media_id = msg
                        .get("audio")
                        .and_then(|a| a.get("id"))
                        .and_then(|id| id.as_str());
                    match media_id {
                        Some(mid) => {
                            let bytes = download_whatsapp_media(state, mid).await?;
                            Some(transcribe_whisper(state, &bytes).await?)
                        }
                        None => None,
                    }
                } else {
                    continue;
                };

                let Some(text) = text_opt else {
                    continue;
                };
                if text.trim().is_empty() {
                    continue;
                }

                if let Some(mid) = &msg_id {
                    if let Err(e) = mark_read_and_typing(state, mid).await {
                        tracing::warn!("whatsapp mark_read_and_typing: {e}");
                    }
                }

                let _ = handle_whatsapp_message(state, &from_id, text, is_voice).await;
            }
        }
    }
    Ok(())
}

/// A document sent on WhatsApp by a linked founder becomes their deck.
async fn whatsapp_deck(state: &Arc<AppState>, from_wa_id: &str, media_id: &str, name: &str) -> String {
    let norm = normalize_digits(from_wa_id);
    let uid: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM users WHERE regexp_replace(COALESCE(whatsapp_number, ''), '[^0-9]', '', 'g') = $1",
    )
    .bind(&norm)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some(uid) = uid else {
        return "Sign up at kevin.metatron.id first, then send me your deck here.".into();
    };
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
    let meta_url = format!("https://graph.facebook.com/v18.0/{}", media_id);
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

async fn transcribe_whisper(state: &AppState, audio_bytes: &[u8]) -> Result<String, String> {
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
    Ok(Some(onboarding::messaging_welcome(&role)))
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
        return send_whatsapp_text(state, from_wa_id, &onboarding::messaging_welcome(&role)).await;
    }

    let (user_id, role, tier) = (user.id, user.role.clone(), user.subscription_tier.clone());
    let user_text = text.clone();
    match kevin_reply_for_linked_user(state, user, text).await {
        Ok(reply) => {
            if is_voice
                && crate::voice::should_reply_with_voice(state, user_id, &role, &tier, &user_text, &reply).await
            {
                let sent = match crate::voice::tts_ogg(state, &reply).await {
                    Ok(audio) => crate::voice::send_whatsapp_voice(state, from_wa_id, audio).await,
                    Err(e) => Err(e),
                };
                match sent {
                    Ok(()) => return Ok(()),
                    Err(e) => tracing::warn!("whatsapp voice reply failed, sending text: {e}"),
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

    let url = format!("https://graph.facebook.com/v18.0/{}/messages", phone_id);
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

async fn send_whatsapp_text(state: &AppState, to: &str, body: &str) -> Result<(), String> {
    let token = state
        .whatsapp_access_token
        .as_deref()
        .ok_or_else(|| "WHATSAPP_ACCESS_TOKEN not set".to_string())?;
    let phone_id = state
        .whatsapp_phone_number_id
        .as_deref()
        .ok_or_else(|| "WHATSAPP_PHONE_NUMBER_ID not set".to_string())?;

    let url = format!("https://graph.facebook.com/v18.0/{}/messages", phone_id);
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
