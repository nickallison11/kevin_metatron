//! The one conversation with Kevin, for the iPhone and Android apps
//! (2026-12-23): messages from every channel and the alerts he sent, plus
//! writing to him. The server keeps the history, so the app sends one
//! message, not the whole chat.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::Json;
use axum_extra::headers::{authorization::Bearer, Authorization};
use axum_extra::TypedHeader;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::kevin::{kevin_reply_for_linked_user, KevinReplyError, UserForTelegram, Via};
use crate::identity::require_user;
use crate::state::AppState;

type ApiError = (StatusCode, String);

const MAX_CHARS: usize = 4000;

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    role: String,
    content: String,
    channel: Option<String>,
    kind: String,
    created_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct Message {
    id: Uuid,
    /// "user" or "assistant" (Kevin).
    role: String,
    text: String,
    /// "app", "whatsapp", "telegram", or null when unknown.
    channel: Option<String>,
    /// "chat" or "alert".
    kind: String,
    created_at: String,
}

impl From<Row> for Message {
    fn from(r: Row) -> Self {
        Self {
            id: r.id,
            role: r.role,
            text: r.content,
            channel: r.channel,
            kind: r.kind,
            created_at: r.created_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        }
    }
}

#[derive(Serialize)]
pub struct Page {
    /// Oldest first.
    messages: Vec<Message>,
    /// Older messages exist: ask again with `before` = the first id here.
    has_more: bool,
}

#[derive(Deserialize)]
pub struct ListParams {
    before: Option<Uuid>,
    limit: Option<i64>,
}

pub async fn list(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Query(p): Query<ListParams>,
) -> Result<Json<Page>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    let limit = p.limit.unwrap_or(40).clamp(1, 100);
    // Older web chat saved a question and its answer with the same time: the
    // question goes first.
    let mut rows: Vec<Row> = sqlx::query_as(
        r#"SELECT id, role, content, channel, kind, created_at FROM kevin_chat_turns
            WHERE user_id = $1
              AND ($2::uuid IS NULL OR (created_at, role = 'assistant', id) <
                   (SELECT b.created_at, b.role = 'assistant', b.id FROM kevin_chat_turns b WHERE b.id = $2 AND b.user_id = $1))
            ORDER BY created_at DESC, (role = 'assistant') DESC, id DESC LIMIT $3"#,
    )
    .bind(user.id)
    .bind(p.before)
    .bind(limit + 1)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    rows.reverse();
    Ok(Json(Page { messages: rows.into_iter().map(Into::into).collect(), has_more }))
}

#[derive(Deserialize)]
pub struct SendRequest {
    message: String,
}

/// Returns the saved message and Kevin's reply.
pub async fn send(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<SendRequest>,
) -> Result<Json<Vec<Message>>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    let text = body.message.trim().to_string();
    if text.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Write a message first.".into()));
    }
    if text.chars().count() > MAX_CHARS {
        return Err((StatusCode::BAD_REQUEST, format!("That's too long. Keep it under {MAX_CHARS} characters.")));
    }
    // In its own task: when the phone loses connection the answer is still
    // finished and saved, and the app finds it on the next load.
    tokio::spawn(answer(state, user.id, text))
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Please try again.".to_string()))?
        .map(Json)
}

async fn answer(state: Arc<AppState>, user_id: Uuid, text: String) -> Result<Vec<Message>, ApiError> {
    let user: UserForTelegram = sqlx::query_as(
        r#"SELECT id, is_pro, is_basic, subscription_tier, role::text,
                  custom_ai_provider, custom_ai_api_key, custom_ai_model
             FROM users WHERE id = $1"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(db_error)?;
    let asked_at = Utc::now();
    let reply = kevin_reply_for_linked_user(&state, user, text.clone(), Via::App).await.map_err(|e| match e {
        KevinReplyError::Limit(m) => (StatusCode::TOO_MANY_REQUESTS, m),
        KevinReplyError::ServiceUnavailable | KevinReplyError::BadGateway(_) => {
            (StatusCode::SERVICE_UNAVAILABLE, "Kevin is temporarily unavailable.".to_string())
        }
        KevinReplyError::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Please try again.".to_string()),
    })?;
    let mut rows: Vec<Row> = sqlx::query_as(
        r#"INSERT INTO kevin_chat_turns (user_id, role, content, session_id, channel, created_at)
           SELECT $1, t.role, t.content,
                  (SELECT session_id FROM kevin_messaging_sessions
                    WHERE user_id = $1 AND last_message_at > now() - interval '6 hours'),
                  'app', t.at
             FROM (VALUES ('user', $2::text, $4::timestamptz), ('assistant', $3::text, now())) AS t(role, content, at)
           RETURNING id, role, content, channel, kind, created_at"#,
    )
    .bind(user_id)
    .bind(&text)
    .bind(&reply)
    .bind(asked_at)
    .fetch_all(&state.db)
    .await
    .map_err(db_error)?;
    rows.sort_by_key(|r| r.created_at);
    Ok(rows.into_iter().map(Into::into).collect())
}

fn db_error(e: sqlx::Error) -> ApiError {
    tracing::error!("conversation: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong. Please try again.".into())
}
