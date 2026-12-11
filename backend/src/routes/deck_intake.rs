//! Deck intake on WhatsApp and Telegram (2026-12-06): a founder sends a PDF or
//! PowerPoint file, or a Google Slides / Drive / Dropbox / OneDrive link, and
//! it becomes their deck exactly as a web upload would (private storage,
//! Kevin import on Basic/Pro).

use std::sync::Arc;

use axum::{
    extract::{Multipart, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::json;
use uuid::Uuid;

use crate::deck_store;
use crate::identity::AuthedUser;
use crate::state::AppState;

pub(crate) async fn authed_user_by_id(state: &AppState, id: Uuid) -> Option<AuthedUser> {
    let r: (String, bool, bool, bool, bool, String, bool) = sqlx::query_as(
        "SELECT role::text, is_pro, is_basic, is_admin, is_super_admin, subscription_tier, is_suspended FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()?;
    if r.6 {
        return None;
    }
    Some(AuthedUser {
        id,
        role: r.0,
        is_pro: r.1,
        is_basic: r.2,
        is_admin: r.3,
        is_super_admin: r.4,
        subscription_tier: r.5,
        custom_ai_provider: None,
        custom_ai_api_key: None,
        custom_ai_model: None,
    })
}

const NOT_FOUNDER: &str = "Only founder accounts can add a pitch deck.";

/// Stores a deck file sent on a messaging channel and returns Kevin's reply.
pub(crate) async fn intake_file(state: &Arc<AppState>, user_id: Uuid, bytes: Vec<u8>, file_name: &str) -> String {
    let Some(user) = authed_user_by_id(state, user_id).await else {
        return "Something went wrong. Please try again.".into();
    };
    if !user.role.eq_ignore_ascii_case("STARTUP") {
        return NOT_FOUNDER.into();
    }
    if bytes.len() > deck_store::MAX_DECK_BYTES {
        return "That file is too large. Decks can be up to 50 MB.".into();
    }
    match crate::routes::uploads::store_deck(state, &user, bytes, file_name).await {
        Ok(body) => reply_for(&body),
        Err((_, msg)) => msg,
    }
}

fn reply_for(body: &serde_json::Value) -> String {
    let shown = body.get("deck_public").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut out = String::from("Got it, your deck is saved on metatron.");
    if body.get("extracted").is_some_and(|v| !v.is_null()) {
        out.push_str(" I read it and updated your profile and pitch.");
    } else if let Some(err) = body.get("extraction_error").and_then(|v| v.as_str()) {
        tracing::info!("deck intake extraction error: {err}");
        out.push_str(" I couldn't read it this time; you can ask me to try again from your dashboard.");
    } else if let Some(m) = body.get("read_skipped").and_then(|v| v.as_str()) {
        out.push(' ');
        out.push_str(m);
    }
    if shown {
        out.push_str(" It's shown to investors in the directory; you can hide it in your profile.");
    } else {
        out.push_str(" It's hidden: investors can request to see it.");
    }
    out
}

/// If a founder's message is a deck link, stores it and returns Kevin's reply.
/// Only when the message is just the link or mentions a deck/pitch/slides, so
/// an unrelated shared document isn't taken as the deck.
pub(crate) async fn intake_link(state: &Arc<AppState>, user_id: Uuid, role: &str, text: &str) -> Option<String> {
    if !role.eq_ignore_ascii_case("STARTUP") {
        return None;
    }
    let (link, download) = deck_store::find_deck_link(text)?;
    let rest = text.replace(&link, "");
    let lower = rest.to_lowercase();
    let about_deck = rest.trim().len() < 4 || ["deck", "pitch", "slides", "presentation"].iter().any(|k| lower.contains(k));
    if !about_deck {
        return None;
    }
    let fetched = match crate::net::safe_get(&download, deck_store::MAX_DECK_BYTES, false).await {
        Ok(f) => f,
        Err(_) if deck_store::is_google_link(&link) => return Some(deck_store::google_link_help(&link).into()),
        Err(e) => {
            return Some(format!(
                "I couldn't download that deck ({e}). Make sure the link is shared so anyone with it can view, or send the file here."
            ))
        }
    };
    let b = &fetched.bytes;
    if !(b.starts_with(b"%PDF") || deck_store::is_pptx(b) || b.starts_with(&[0xD0, 0xCF, 0x11, 0xE0])) {
        // Restricted Google files come back as a sign-in page, not a file.
        if deck_store::is_google_link(&link) {
            return Some(deck_store::google_link_help(&link).into());
        }
        return Some(
            "I couldn't open a deck from that link. Make sure it's shared so anyone with the link can view, or send the PDF here."
                .into(),
        );
    }
    let name = if b.starts_with(b"%PDF") { "deck.pdf" } else if deck_store::is_pptx(b) { "deck.pptx" } else { "deck.ppt" };
    Some(intake_file(state, user_id, fetched.bytes, name).await)
}

/// POST /kevin/telegram/deck (bot secret): multipart `telegram_id`, `file`.
pub(crate) async fn telegram_deck(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> (StatusCode, Json<serde_json::Value>) {
    let ok = headers
        .get("x-bot-secret")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| !state.platform_bot_secret.is_empty() && v == state.platform_bot_secret);
    if !ok {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" })));
    }
    let mut tg_id: Option<String> = None;
    let mut file: Option<(Vec<u8>, String)> = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        match field.name() {
            Some("telegram_id") => tg_id = field.text().await.ok(),
            Some("file") => {
                let name = field.file_name().unwrap_or("deck").to_string();
                if let Ok(b) = field.bytes().await {
                    file = Some((b.to_vec(), name));
                }
            }
            _ => {}
        }
    }
    let (Some(tg_id), Some((bytes, name))) = (tg_id, file) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "telegram_id and file required" })));
    };
    let uid: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE telegram_id = $1")
        .bind(tg_id.trim())
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let Some(uid) = uid else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not_registered" })));
    };
    let reply = intake_file(&state, uid, bytes, &name).await;
    (StatusCode::OK, Json(json!({ "reply": reply })))
}
