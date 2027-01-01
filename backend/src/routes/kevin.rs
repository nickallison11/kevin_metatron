use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{
    extract::{Query, State},
    routing::{get, post},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};

use uuid::Uuid;

use crate::ai::complete_chat;
use crate::crypto;
use crate::email;
use crate::identity::require_user;
use crate::memory;
use crate::state::AppState;

use super::onboarding;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/conversation", get(super::conversation::list).post(super::conversation::send))
        .route("/chat/sessions", get(chat_sessions))
        .route("/chat/history", get(chat_history))
        .route("/chat", post(chat))
        .route("/inbound-email", post(inbound_email))
        .route("/telegram", post(telegram_kevin))
        .route("/telegram/deck", post(crate::routes::deck_intake::telegram_deck))
        .route("/telegram/media", post(telegram_media))
        .route("/telegram/phone", post(telegram_share_phone))
        .route("/usage", get(usage))
        .route("/test-reply", post(test_reply))
}

#[derive(Serialize)]
struct UsageResponse {
    messages_today: i32,
    /// None = no daily limit (Basic/Pro with AI budget left).
    daily_limit: Option<i32>,
    /// Basic/Pro: share of this month's AI budget used, 0–100.
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_usage_percent: Option<u8>,
    /// Basic/Pro: when the AI budget renews, e.g. "12 January".
    #[serde(skip_serializing_if = "Option::is_none")]
    ai_usage_renews: Option<String>,
}

/// Kevin messages used today across all channels, for the account menu.
async fn usage(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<UsageResponse>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let messages_today: i32 = sqlx::query_scalar(
        "SELECT message_count FROM kevin_daily_usage WHERE user_id = $1 AND usage_date = CURRENT_DATE",
    )
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?
    .unwrap_or(0);
    let limit = chat_daily_limit(&state, user.id, user.is_basic, user.is_pro).await;
    let budget = crate::ai_budget::current(&state, user.id, user.is_basic, user.is_pro).await;
    Ok(Json(UsageResponse {
        messages_today,
        daily_limit: (limit < i32::MAX).then_some(limit),
        ai_usage_percent: budget.as_ref().map(|b| b.percent()),
        ai_usage_renews: budget.as_ref().map(crate::ai_budget::renews_on),
    }))
}

/// A Free user who has sent this many Kevin messages in a calendar month (UTC)
/// drops to `FREE_REDUCED_DAILY_LIMIT` a day for the rest of it.
const FREE_MONTHLY_MESSAGES: i64 = 300;
const FREE_DAILY_LIMIT: i32 = 20;
const FREE_REDUCED_DAILY_LIMIT: i32 = 5;

/// Free users get 20 a day, or 5 once they've sent 300 this month, once
/// this month's Free AI budget is spent (`cost::free_budget_exceeded`), or
/// while the Gemini balance is below its warning level.
pub(crate) async fn kevin_daily_limit(state: &AppState, user_id: Uuid, is_basic: bool, is_pro: bool) -> i32 {
    // Paid plans have no message count: their AI spend is capped instead
    // (see `ai_budget` and `chat_daily_limit`). MCP stays unlimited for them,
    // since their own AI does the work there.
    if is_pro || is_basic {
        return i32::MAX;
    }
    let this_month: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(message_count), 0)::bigint FROM kevin_daily_usage
         WHERE user_id = $1 AND usage_date >= date_trunc('month', CURRENT_DATE)::date",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    if this_month >= FREE_MONTHLY_MESSAGES
        || crate::cost::free_budget_exceeded(&state.db).await
        || crate::spend_console::is_low(&state.db, "gemini").await
    {
        FREE_REDUCED_DAILY_LIMIT
    } else {
        FREE_DAILY_LIMIT
    }
}

/// Daily Kevin chat limit (WhatsApp, Telegram, web). Free as in
/// `kevin_daily_limit`; Basic and Pro are unlimited until the month's AI
/// budget is spent, then get Free's daily allowance on Flash-Lite.
pub(crate) async fn chat_daily_limit(state: &AppState, user_id: Uuid, is_basic: bool, is_pro: bool) -> i32 {
    match crate::ai_budget::current(state, user_id, is_basic, is_pro).await {
        Some(b) if b.level() == crate::ai_budget::Level::Exhausted => FREE_DAILY_LIMIT,
        Some(_) => i32::MAX,
        None => kevin_daily_limit(state, user_id, is_basic, is_pro).await,
    }
}

/// Shown to a Basic/Pro user whose AI budget is spent and who has used
/// today's lighter messages too.
pub(crate) async fn paid_limit_message(state: &AppState, user_id: Uuid, role: &str, is_basic: bool, is_pro: bool) -> String {
    let renews = crate::ai_budget::current(state, user_id, is_basic, is_pro)
        .await
        .map(|b| format!(", and your full allowance renews on {}", crate::ai_budget::renews_on(&b)))
        .unwrap_or_default();
    format!(
        "You've used this month's Kevin allowance and today's {FREE_DAILY_LIMIT} lighter messages. They reset at midnight UTC{renews}. For more now, connect your own Claude or ChatGPT: {}",
        crate::ai_budget::connect_link(role)
    )
}

/// Shown to Free users at their daily limit; only mentions upgrading while paid plans are on.
pub(crate) fn free_limit_message(state: &AppState, limit: i32) -> String {
    let reduced = if limit < FREE_DAILY_LIMIT {
        " Free is down to 5 a day for the rest of this month."
    } else {
        ""
    };
    if state.payments_enabled {
        email::localize_links(&format!("You've used your {limit} daily Kevin messages across all channels.{reduced} Upgrade to Basic at kevin.metatron.id/pricing for Kevin on stronger AI models and no daily message limit."))
    } else {
        format!("You've used your {limit} daily Kevin messages across all channels.{reduced} They reset at midnight UTC.

Basic (stronger AI models, no daily message limit) is coming soon. Reply \"notify me\" and I'll tell you when it launches.")
    }
}

/// While paid plans are off, a Free user replying "notify me" joins the Basic
/// launch list instead of using a Kevin message. Returns the reply if handled.
async fn handle_notify_me(
    state: &AppState,
    user_id: Uuid,
    is_paid: bool,
    text: &str,
    source: &str,
) -> Option<String> {
    let t = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    if state.payments_enabled || is_paid || t != "notify me" {
        return None;
    }
    if let Err(e) = super::subscriptions::record_plan_interest(&state.db, user_id, "basic", source).await {
        tracing::error!("notify me: insert failed: {e}");
        return Some("Something went wrong. Please try again.".to_string());
    }
    Some("Done. I'll let you know as soon as Basic is available.".to_string())
}

fn telegram_bot_secret_header_ok(headers: &HeaderMap, expected: &str) -> bool {
    if expected.is_empty() {
        return false;
    }
    headers
        .get("x-bot-secret")
        .and_then(|v| v.to_str().ok())
        .map(|s| s == expected)
        .unwrap_or(false)
}

pub(crate) fn parse_email_address(from_header: &str) -> String {
    let s = from_header.trim();
    if let Some(start) = s.find('<') {
        if let Some(end) = s.rfind('>') {
            if end > start {
                return s[start + 1..end].trim().to_string();
            }
        }
    }
    s.to_string()
}

fn strip_html_tags_simple(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn clean_email_body_block(block: &str) -> String {
    let lines: Vec<&str> = block
        .lines()
        .filter(|line| {
            let t = line.trim_start();
            !t.starts_with("--")
                && !t.starts_with("Content-")
                && !t.starts_with("MIME-")
        })
        .collect();
    let joined = lines.join("\n");
    strip_html_tags_simple(&joined)
}

/// Extract first non-empty plain text from raw RFC 822 message.
fn extract_plain_text_from_raw_email(raw: &str) -> String {
    let after_headers = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .map(|(_, b)| b)
        .unwrap_or(raw);

    let normalized = after_headers.replace('\r', "");
    for block in normalized.split("\n\n") {
        let cleaned = clean_email_body_block(block);
        if !cleaned.trim().is_empty() {
            return cleaned.trim().to_string();
        }
    }
    String::new()
}

#[derive(Deserialize)]
struct InboundEmailRequest {
    from: String,
    to: String,
    subject: String,
    raw: String,
}

async fn inbound_email(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Result<Json<InboundEmailRequest>, JsonRejection>,
) -> StatusCode {
    // When INBOUND_EMAIL_SECRET is set, only the Cloudflare Worker (which
    // sends it as X-Inbound-Secret) may post mail here.
    if let Ok(secret) = std::env::var("INBOUND_EMAIL_SECRET") {
        let secret = secret.trim();
        let got = headers.get("x-inbound-secret").and_then(|v| v.to_str().ok()).unwrap_or("");
        if !secret.is_empty() && got != secret {
            tracing::warn!("inbound-email: missing or wrong X-Inbound-Secret");
            return StatusCode::UNAUTHORIZED;
        }
    }
    let body = match body {
        Ok(Json(b)) => b,
        Err(e) => {
            tracing::error!("inbound-email: invalid JSON: {e}");
            return StatusCode::OK;
        }
    };

    let state = Arc::clone(&state);
    tokio::spawn(async move {
        inbound_email_process(state, body).await;
    });
    StatusCode::OK
}

/// Email from metatron is for notifications (matches, intros, billing), not
/// for chatting with Kevin: it's too slow for a conversation. Anyone who
/// writes to kevin@metatron.id gets a fixed reply pointing to the channels
/// where Kevin talks.
async fn inbound_email_process(state: Arc<AppState>, body: InboundEmailRequest) {
    if crate::routes::hello_triage::is_hello_copy(&body.to) {
        return crate::routes::hello_triage::process(state, &body.from, &body.subject, &body.raw).await;
    }
    if crate::spend_console::is_receipts_copy(&body.to) {
        return crate::spend_console::process_receipt(state, &body.from, &body.subject, &body.raw).await;
    }
    let from_addr = parse_email_address(&body.from);
    let resend_key = state.resend_api_key.as_deref().unwrap_or("");

    if extract_plain_text_from_raw_email(&body.raw).trim().is_empty() {
        return;
    }

    let role: Option<String> = match sqlx::query_scalar("SELECT role::text FROM users WHERE LOWER(email) = LOWER($1)")
        .bind(&from_addr)
        .fetch_optional(&state.db)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("inbound-email: user lookup failed: {e}");
            return;
        }
    };

    let reply_subject = if body.subject.trim().is_empty() {
        "Re: (no subject)".to_string()
    } else if body.subject.trim().to_lowercase().starts_with("re:") {
        body.subject.trim().to_string()
    } else {
        format!("Re: {}", body.subject.trim())
    };

    let base = email::frontend_url();
    // Someone outside metatron answering Kevin's email.
    let answer = if role.is_none() {
        crate::routes::outside_email::answer_reply(&state, &from_addr, &extract_plain_text_from_raw_email(&body.raw)).await
    } else {
        None
    };
    let reply = match role.as_deref() {
        None if answer.is_some() => answer.unwrap_or_default().to_string(),
        None => format!(
            "Hi, I'm Kevin from metatron. To talk to me, sign up and connect me on WhatsApp, Telegram or your own AI app: {base}"
        ),
        Some(role) => {
            let page = match role {
                "INVESTOR" => "investor",
                "CONNECTOR" => "connector",
                _ => "startup",
            };
            format!(
                "Hi, I don't chat by email. Email from me is for notifications, like new matches, intros and billing.\n\nTo talk to me, message me on WhatsApp or Telegram, or connect your own AI app (Claude, ChatGPT, Gemini or Grok): {base}/{page}/kevin"
            )
        }
    };

    email::send_kevin_email_reply(
        &state.http_client,
        resend_key,
        "kevin@metatron.id",
        &from_addr,
        &reply_subject,
        &reply,
    )
    .await;
}

#[derive(Deserialize)]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub system_context: Option<String>,
    #[serde(default)]
    pub session_id: Option<Uuid>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

#[derive(Serialize)]
struct ChatResponse {
    pub reply: String,
}

#[derive(Serialize)]
struct TelegramChatResponse {
    pub reply: String,
    /// True when the bot should send the reply as a voice note.
    pub voice: bool,
    /// For a voice note answered in text: a short spoken gist the bot sends
    /// as a voice note before the text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice_note: Option<String>,
}

#[derive(Deserialize)]
pub struct TelegramInboundRequest {
    pub telegram_id: i64,
    pub message: String,
    /// The user sent a voice note (already transcribed into `message`).
    #[serde(default)]
    pub is_voice: bool,
}

#[derive(Deserialize)]
pub struct TelegramSharePhoneRequest {
    pub telegram_id: i64,
    pub phone: String,
}

/// Stores the phone number a Telegram user shared via the bot's "Share my phone
/// number" button, so it can go on their contact card. The bot only forwards the
/// sender's own contact (Telegram's contact.user_id == from.id check).
async fn telegram_share_phone(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TelegramSharePhoneRequest>,
) -> StatusCode {
    if !telegram_bot_secret_header_ok(&headers, &state.platform_bot_secret) {
        return StatusCode::UNAUTHORIZED;
    }
    let phone = crate::input::phone_digits(&body.phone);
    if phone.is_empty() {
        return StatusCode::BAD_REQUEST;
    }
    match sqlx::query("UPDATE users SET shared_phone = $1, updated_at = now() WHERE telegram_id = $2")
        .bind(&phone)
        .bind(body.telegram_id.to_string())
        .execute(&state.db)
        .await
    {
        Ok(r) if r.rows_affected() == 0 => StatusCode::NOT_FOUND,
        Ok(_) => StatusCode::OK,
        Err(e) => {
            tracing::error!("telegram_share_phone: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

#[derive(Serialize)]
struct TelegramJsonError {
    error: String,
    message: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct UserForTelegram {
    pub id: Uuid,
    pub is_pro: bool,
    pub is_basic: bool,
    pub subscription_tier: String,
    pub role: String,
    pub custom_ai_provider: Option<String>,
    pub custom_ai_api_key: Option<String>,
    pub custom_ai_model: Option<String>,
}

pub(crate) enum KevinReplyError {
    Limit(String),
    ServiceUnavailable,
    BadGateway(String),
    Internal,
}

/// Added to Kevin's prompt on WhatsApp and Telegram.
const MESSAGING_NOTE: &str = "\n\nYou're talking to this user on WhatsApp or Telegram, so keep replies short: a few lines, and one question per message.";

const APP_NOTE: &str = "\n\nYou're talking to this user in the metatron app, so keep replies short: a few lines, and one question per message.";

/// Where the user wrote to Kevin.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Via {
    /// WhatsApp or Telegram, whichever is linked.
    Messaging,
    /// The iPhone and Android apps.
    App,
}

/// The user's current conversation, shared by WhatsApp/Telegram and the app,
/// and whether it's new: one starts after 6 hours without a message. Only
/// messaging counts towards WhatsApp's 24-hour window.
async fn messaging_session(state: &AppState, user_id: Uuid, via: Via) -> Option<(Uuid, bool)> {
    let current: Option<(Uuid, bool)> = sqlx::query_as(
        r#"SELECT session_id, last_message_at > now() - interval '6 hours'
             FROM kevin_messaging_sessions WHERE user_id = $1"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()?;
    let (session_id, is_new) = match current {
        Some((sid, true)) => (sid, false),
        _ => (Uuid::new_v4(), true),
    };
    sqlx::query(
        r#"INSERT INTO kevin_messaging_sessions (user_id, session_id, last_message_at, last_messaging_at)
           VALUES ($1, $2, now(), CASE WHEN $3 THEN now() END)
           ON CONFLICT (user_id) DO UPDATE SET session_id = EXCLUDED.session_id, last_message_at = now(),
               last_messaging_at = COALESCE(EXCLUDED.last_messaging_at, kevin_messaging_sessions.last_messaging_at)"#,
    )
    .bind(user_id)
    .bind(session_id)
    .bind(via == Via::Messaging)
    .execute(&state.db)
    .await
    .ok()?;
    Some((session_id, is_new))
}

/// How many earlier messages a new conversation starts with.
const CARRIED_TURNS: i64 = 8;

/// The user sees one long chat, so a new conversation starts with the last
/// messages of the one before: without them "Yes" to yesterday's offer meant
/// nothing to Kevin (2026-12-31). Returns when the last of them was sent.
async fn carry_over(state: &AppState, user_id: Uuid, session_id: Uuid) -> Option<chrono::DateTime<chrono::Utc>> {
    let mut turns: Vec<(String, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
        r#"SELECT role, LEFT(content, 2000), created_at FROM kevin_chat_turns
            WHERE user_id = $1 AND kind = 'chat' AND TRIM(content) <> ''
              AND created_at > now() - interval '30 days'
            ORDER BY created_at DESC, (role = 'assistant') DESC LIMIT $2"#,
    )
    .bind(user_id)
    .bind(CARRIED_TURNS)
    .fetch_all(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("kevin: earlier messages not loaded: {e}");
        Vec::new()
    });
    let last = turns.first()?.2;
    turns.reverse();
    let rows: Vec<_> = turns.iter().map(|(role, text, _)| crate::kevin_context::text_row(role, text)).collect();
    crate::kevin_context::append(state, session_id, user_id, &rows).await;
    Some(last)
}

fn back_after_a_break_note(gap: chrono::Duration) -> String {
    let ago = match gap.num_hours() {
        h if h < 2 => "an hour".to_string(),
        h if h < 48 => format!("{h} hours"),
        h => format!("{} days", h / 24),
    };
    format!(
        "## The user is back after a break\nThe messages before their newest one are from about {ago} ago, and the user still sees them. If their newest message is a short answer (\"yes\", \"no\", \"the first one\"), it answers the last thing you asked or offered, in your last message or in a newer update you sent: act on it now, for example call request_intro when you offered an intro. If you offered several people and they didn't say which, ask which. Otherwise answer what they wrote and don't bring the old messages up."
    )
}

/// Kevin's last reply to this user; alerts he sent in between don't count.
async fn last_reply(state: &AppState, user_id: Uuid) -> Option<String> {
    sqlx::query_scalar(
        r#"SELECT content FROM kevin_chat_turns
            WHERE user_id = $1 AND role = 'assistant' AND kind = 'chat'
            ORDER BY created_at DESC LIMIT 1"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
}

/// Kevin on WhatsApp and Telegram: the same Kevin as web chat (prompt, tools,
/// history), in a conversation per user that starts afresh after 6 hours.
#[derive(Deserialize)]
struct TestReplyRequest {
    email: String,
    message: String,
}

/// For the e2e monitor (checks 9a/10a): runs one message through exactly the
/// code WhatsApp and Telegram use. Needs the cron secret, and only works for
/// the kevin.metatron.testing+ test accounts.
async fn test_reply(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TestReplyRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let expected = state
        .cron_secret
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or((StatusCode::SERVICE_UNAVAILABLE, "CRON_SECRET not configured".to_string()))?;
    let got = headers.get("x-cron-secret").and_then(|v| v.to_str().ok()).unwrap_or("");
    if got != expected {
        return Err((StatusCode::UNAUTHORIZED, "invalid cron secret".to_string()));
    }
    let email_lc = body.email.trim().to_lowercase();
    if !(email_lc.starts_with("kevin.metatron.testing+") && email_lc.ends_with("@gmail.com")) {
        return Err((StatusCode::FORBIDDEN, "test accounts only".to_string()));
    }
    let user: UserForTelegram = sqlx::query_as(
        r#"SELECT id, is_pro, is_basic, subscription_tier, role::text,
                  custom_ai_provider, custom_ai_api_key, custom_ai_model
           FROM users WHERE LOWER(email) = $1"#,
    )
    .bind(&email_lc)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or((StatusCode::NOT_FOUND, "no such test account".to_string()))?;
    match kevin_reply_for_linked_user(&state, user, body.message, Via::Messaging).await {
        Ok(reply) => Ok(Json(serde_json::json!({ "reply": reply }))),
        Err(KevinReplyError::Limit(m)) => Err((StatusCode::TOO_MANY_REQUESTS, m)),
        Err(KevinReplyError::ServiceUnavailable) => Err((StatusCode::SERVICE_UNAVAILABLE, "no AI provider".to_string())),
        Err(KevinReplyError::BadGateway(m)) => Err((StatusCode::BAD_GATEWAY, m)),
        Err(KevinReplyError::Internal) => Err((StatusCode::INTERNAL_SERVER_ERROR, "internal".to_string())),
    }
}

/// With `Via::App` the caller saves both messages to the conversation.
pub(crate) async fn kevin_reply_for_linked_user(
    state: &Arc<AppState>,
    user: UserForTelegram,
    message: String,
    via: Via,
) -> Result<String, KevinReplyError> {
    if let Some(reply) =
        handle_notify_me(state, user.id, user.is_basic || user.is_pro, &message, if via == Via::App { "app" } else { "messaging" }).await
    {
        return Ok(reply);
    }
    // A founder sending a deck link (Slides, Drive, Dropbox, OneDrive).
    if let Some(reply) = crate::routes::deck_intake::intake_link(state, user.id, &user.role, &message).await {
        return Ok(reply);
    }
    if state.ai_api_key.is_none() && state.anthropic_api_key.is_none() {
        return Err(KevinReplyError::ServiceUnavailable);
    }

    let daily_limit = chat_daily_limit(&state, user.id, user.is_basic, user.is_pro).await;

    if daily_limit < i32::MAX {
        let count: i32 = match sqlx::query_scalar(
            r#"
            INSERT INTO kevin_daily_usage (user_id, usage_date, message_count)
            VALUES ($1, CURRENT_DATE, 1)
            ON CONFLICT (user_id, usage_date)
            DO UPDATE SET message_count = kevin_daily_usage.message_count + 1
            RETURNING message_count
            "#,
        )
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        {
            Ok(c) => c,
            Err(e) => {
                tracing::error!("kevin linked user: usage upsert failed: {e}");
                return Err(KevinReplyError::Internal);
            }
        };

        if count > daily_limit {
            let _ = sqlx::query(
                "UPDATE kevin_daily_usage SET message_count = message_count - 1 WHERE user_id = $1 AND usage_date = CURRENT_DATE",
            )
            .bind(user.id)
            .execute(&state.db)
            .await;

            let limit_msg = if !user.is_pro && !user.is_basic {
                free_limit_message(&state, daily_limit)
            } else {
                paid_limit_message(&state, user.id, &user.role, user.is_basic, user.is_pro).await
            };
            return Err(KevinReplyError::Limit(limit_msg));
        }
    }

    // Links people share (a profile, an article, a company site): Kevin reads
    // the page rather than guessing from the address.
    let message = crate::inbound::expand_links(state, user.id, &message).await;

    let Some((session_id, new_conversation)) = messaging_session(state, user.id, via).await else {
        tracing::error!("kevin linked user: messaging session failed");
        return Err(KevinReplyError::Internal);
    };
    let user_email: String = match sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await
    {
        Ok(e) => e,
        Err(e) => {
            tracing::error!("kevin linked user: email lookup failed: {e}");
            return Err(KevinReplyError::Internal);
        }
    };

    let recalled = if message.trim().is_empty() {
        Vec::new()
    } else {
        match memory::recall_memories(
            &state.db,
            &state.http_client,
            state.gemini_embedding_key.as_deref(),
            user.is_pro,
            user.id,
            &message,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("kevin linked user: memory recall failed: {e}");
                Vec::new()
            }
        }
    };

    let earlier = if new_conversation { carry_over(state, user.id, session_id).await } else { None };

    let (follow_ups, opening_ask) = super::kevin_feedback::follow_up_section(state, user.id, false).await;
    let alerts = crate::channel::recent_alerts_section(state, user.id).await;
    let context = format!("{}{follow_ups}{alerts}", build_context(state, user.id, &user.role).await);
    let memory_section = memory_section_from_recalled(recalled);
    let system = email::localize_links(&kevin_system_prompt(
        &format!("{context}{memory_section}"),
        if via == Via::App { APP_NOTE } else { MESSAGING_NOTE },
    ));
    let system = match earlier {
        Some(at) => format!("{system}\n\n{}", back_after_a_break_note(chrono::Utc::now() - at)),
        None => system,
    };

    // The same intro follow-up as web chat: ask on a greeting that opens a
    // conversation (at most every 3 days here, since people say hi often),
    // and make the reply to that question save the answer.
    let mut force_tool = None;
    let mut asking = None;
    let system = match opening_ask {
        Some((ask, question))
            if new_conversation
                && is_greeting(&message)
                && !super::kevin_feedback::asked_recently(state, user.id, &question).await =>
        {
            asking = Some(question);
            format!("{system}\n\n{ask}")
        }
        Some((_, question))
            if !is_greeting(&message)
                && last_reply(state, user.id).await.is_some_and(|t| t.contains(&question)) =>
        {
            force_tool = Some("record_feedback");
            system
        }
        _ => system,
    };
    let system = if force_tool.is_none() && is_meeting_prep(&message) {
        if names_someone(&message) {
            force_tool = Some("search_web");
            format!("{system}\n\n{MEETING_PREP_NOTE}")
        } else {
            format!("{system}\n\n{MEETING_WHO_NOTE}")
        }
    } else {
        system
    };

    let reply = run_kevin_with_tools(
        state,
        user.id,
        &user_email,
        &user.role,
        user.is_pro,
        user.is_basic,
        &system,
        vec![serde_json::json!({ "role": "user", "content": message })],
        Some(session_id),
        force_tool,
    )
    .await;
    let mut reply = strip_markdown(&reply);
    match asking {
        // Models sometimes greet back with a generic question instead.
        Some(question) if !reply.contains(question.as_str()) => reply = format!("{}\n\n{question}", reply.trim_end()),
        Some(_) => {}
        None => reply = super::kevin_feedback::without_follow_up(&reply),
    }

    if let Some(gemini_key) = state.ai_api_key.clone() {
        let db = state.db.clone();
        let http = state.http_client.clone();
        let uid = user.id;
        let is_pro = user.is_pro;
        let embedding_key = state.gemini_embedding_key.clone();
        let gemini_model = state.gemini_model.clone();
        let conversation = format!("User: {message}\nKevin: {reply}");
        tokio::spawn(async move {
            if let Err(e) = memory::store_memory(
                &db,
                &http,
                &gemini_key,
                &gemini_model,
                embedding_key.as_deref(),
                is_pro,
                uid,
                &conversation,
            )
            .await
            {
                tracing::warn!("kevin linked user: memory store failed: {e}");
            }
        });
    }

    if via == Via::App {
        return Ok(reply);
    }
    let db2 = state.db.clone();
    let uid2 = user.id;
    let user_msg = message.clone();
    let assistant_msg = reply.clone();
    tokio::spawn(async move {
        let _ = sqlx::query(
            r#"INSERT INTO kevin_chat_turns (user_id, role, content, session_id, channel, created_at)
               SELECT $1, t.role, t.content, $3,
                      CASE WHEN NULLIF(u.telegram_id, '') IS NOT NULL THEN 'telegram'
                           WHEN NULLIF(u.whatsapp_number, '') IS NOT NULL THEN 'whatsapp' END,
                      NOW() + t.after
                 FROM users u,
                      (VALUES ('user', $2::text, INTERVAL '0'), ('assistant', $4::text, INTERVAL '1 millisecond')) AS t(role, content, after)
                WHERE u.id = $1"#,
        )
        .bind(uid2)
        .bind(&user_msg)
        .bind(session_id)
        .bind(&assistant_msg)
        .execute(&db2)
        .await;
    });

    Ok(reply)
}

async fn telegram_kevin(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TelegramInboundRequest>,
) -> impl IntoResponse {
    if !telegram_bot_secret_header_ok(&headers, &state.platform_bot_secret) {
        return StatusCode::UNAUTHORIZED.into_response();
    }

    if body.message.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(TelegramJsonError {
                error: "bad_request".into(),
                message: "message required".into(),
            }),
        )
            .into_response();
    }

    let tg_id = body.telegram_id.to_string();
    let is_voice = body.is_voice;
    let message = body.message;

    let user_row: Option<UserForTelegram> = match sqlx::query_as(
        r#"
        SELECT id, is_pro, is_basic, subscription_tier, role::text,
               custom_ai_provider, custom_ai_api_key, custom_ai_model
        FROM users WHERE telegram_id = $1
        "#,
    )
    .bind(&tg_id)
    .fetch_optional(&state.db)
    .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("telegram kevin: user lookup failed: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(TelegramJsonError {
                    error: "internal_error".into(),
                    message: "database error".into(),
                }),
            )
                .into_response();
        }
    };

    let Some(user) = user_row else {
        let reply = onboarding::handle_messaging_onboarding(&state, "telegram", &tg_id, &message)
            .await
            .unwrap_or_else(|e| {
                tracing::error!("telegram onboarding error: {e}");
                "Something went wrong. Please try again.".to_string()
            });
        return Json(ChatResponse { reply }).into_response();
    };

    telegram_answer(&state, user, message, is_voice).await.into_response()
}

/// POST /kevin/telegram/media (bot secret): multipart `telegram_id`,
/// `caption`, `file` (with its MIME type). Photos, videos and files sent to
/// the bot: a founder's deck file is saved as their deck, anything Kevin can
/// read is read and answered, anything else gets a short reply.
async fn telegram_media(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: axum::extract::Multipart,
) -> axum::response::Response {
    use crate::inbound;
    if !telegram_bot_secret_header_ok(&headers, &state.platform_bot_secret) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let (mut tg_id, mut caption, mut files) = (None::<String>, String::new(), Vec::<(Vec<u8>, String, String)>::new());
    while let Ok(Some(field)) = multipart.next_field().await {
        match field.name() {
            Some("telegram_id") => tg_id = field.text().await.ok(),
            Some("caption") => caption = field.text().await.unwrap_or_default(),
            Some("file") => {
                let name = field.file_name().unwrap_or("").to_string();
                let mime = field.content_type().unwrap_or("").to_string();
                if let Ok(b) = field.bytes().await {
                    files.push((b.to_vec(), name, mime));
                }
            }
            _ => {}
        }
    }
    let Some(tg_id) = tg_id.filter(|_| !files.is_empty()) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "telegram_id and file required" }))).into_response();
    };
    let user: Option<UserForTelegram> = sqlx::query_as(
        r#"SELECT id, is_pro, is_basic, subscription_tier, role::text,
                  custom_ai_provider, custom_ai_api_key, custom_ai_model
           FROM users WHERE telegram_id = $1"#,
    )
    .bind(tg_id.trim())
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some(user) = user else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "not_registered" }))).into_response();
    };
    let text_reply = |reply: String| Json(TelegramChatResponse { reply, voice: false, voice_note: None }).into_response();

    // A Telegram album: several files, one caption, one answer.
    if files.len() > 1 {
        let (mut bodies, mut labels) = (Vec::new(), Vec::new());
        for (bytes, name, mime) in &files {
            let pdf_by_name = name.to_lowercase().ends_with(".pdf").then_some(inbound::Kind::Pdf);
            let Some(kind) = inbound::kind_for_mime(mime).or(pdf_by_name) else { continue };
            let mime = media_mime(kind, mime);
            labels.push(kind.label());
            bodies.push(match inbound::read_media(&state, Some(user.id), bytes, &mime, kind).await {
                Ok(contents) => inbound::media_block(kind, &contents),
                Err(e) => {
                    tracing::warn!("telegram album item: {e}");
                    inbound::unread_media_note(kind)
                }
            });
        }
        if bodies.is_empty() {
            if caption.trim().is_empty() {
                return text_reply("I can't open those files yet. Send them as PDFs or screenshots and I'll read them.".into());
            }
            return telegram_answer(&state, user, caption, false).await;
        }
        return telegram_answer(&state, user, inbound::album_message(&bodies, &labels, &caption), false).await;
    }
    let Some((bytes, name, mime)) = files.pop() else {
        return StatusCode::BAD_REQUEST.into_response();
    };

    // Voice notes: transcribed here with the user's context (2026-12-11).
    if mime.to_ascii_lowercase().starts_with("audio/") {
        return match inbound::transcribe_voice(&state, Some(user.id), &bytes, &mime).await {
            Ok(text) => telegram_answer(&state, user, text, true).await,
            Err(e) => {
                tracing::warn!("telegram voice note: {e}");
                text_reply("Sorry, I couldn't hear that voice note. Please try again, or type it.".into())
            }
        };
    }

    let lower = name.to_lowercase();
    let is_deck_file = [".pdf", ".ppt", ".pptx"].iter().any(|e| lower.ends_with(e));
    let cap = caption.to_lowercase();
    let about_deck = cap.trim().is_empty() || ["deck", "pitch", "slides", "presentation"].iter().any(|k| cap.contains(k));
    if user.role.eq_ignore_ascii_case("STARTUP") && is_deck_file && (about_deck || !lower.ends_with(".pdf")) {
        return text_reply(crate::routes::deck_intake::intake_file(&state, user.id, bytes, &name).await);
    }

    let pdf_by_name = lower.ends_with(".pdf").then_some(inbound::Kind::Pdf);
    let Some(kind) = inbound::kind_for_mime(&mime).or(pdf_by_name) else {
        let what = name.rsplit_once('.').map(|(_, e)| format!(".{e} files")).unwrap_or_else(|| "that kind of file".into());
        return text_reply(format!("I can't open {what} yet. Send it as a PDF or a screenshot and I'll read it."));
    };
    let mime = media_mime(kind, &mime);
    match inbound::read_media(&state, Some(user.id), &bytes, &mime, kind).await {
        Ok(contents) => {
            let message = inbound::media_message(kind, &contents, &caption);
            telegram_answer(&state, user, message, false).await
        }
        Err(e) => {
            tracing::warn!("telegram media: {e}");
            match inbound::unread_media_message(kind, &caption) {
                Some(message) => telegram_answer(&state, user, message, false).await,
                None if e == "too large" => {
                    text_reply("That's too large for me to read. Send a shorter clip or a screenshot.".into())
                }
                None => text_reply("Sorry, I couldn't read that. Please try sending it again.".into()),
            }
        }
    }
}

/// The MIME type to read media as, when Telegram sent none or a generic one.
fn media_mime(kind: crate::inbound::Kind, mime: &str) -> String {
    if !mime.is_empty() && mime != "application/octet-stream" {
        return mime.to_string();
    }
    match kind {
        crate::inbound::Kind::Photo => "image/jpeg",
        crate::inbound::Kind::Video => "video/mp4",
        crate::inbound::Kind::Pdf => "application/pdf",
    }
    .to_string()
}

/// "Friday 1 January 2027": models get the weekday wrong from a bare date.
fn long_day(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%A %-d %B %Y").to_string()
}

/// "on Friday 1 January 2027 (today)".
fn day_and_ago(at: chrono::DateTime<chrono::Utc>) -> String {
    let ago = match (chrono::Utc::now().date_naive() - at.date_naive()).num_days() {
        d if d <= 0 => "today".to_string(),
        1 => "yesterday".to_string(),
        d => format!("{d} days ago"),
    };
    format!("on {} ({ago})", long_day(at))
}

/// Someone the user is connected with through an accepted intro.
#[derive(sqlx::FromRow)]
struct Connected {
    name: String,
    person: Option<String>,
    they_asked: bool,
    accepted_at: chrono::DateTime<chrono::Utc>,
    /// Also one of the user's own matches, so already listed with their intros.
    in_matches: bool,
}

impl Connected {
    fn describe(&self) -> String {
        let person = self.person.as_deref().filter(|p| *p != self.name).map(|p| format!(" ({p})")).unwrap_or_default();
        let who = if self.they_asked { "they asked to meet the user, and the user said yes" } else { "the user asked, and they said yes" };
        format!("{}{person}: connected {}; {who}", self.name, day_and_ago(self.accepted_at))
    }

    fn is_called(&self, key: &str) -> bool {
        let want = key.trim().to_lowercase();
        want.chars().count() > 2
            && [Some(self.name.as_str()), self.person.as_deref()].into_iter().flatten().any(|n| {
                let n = n.to_lowercase();
                n.contains(&want) || (n.chars().count() > 2 && want.contains(&n))
            })
    }
}

/// Accepted intros, whoever asked, newest first. An intro someone else asked
/// for is on their match list, not the user's: once accepted Kevin lost sight
/// of it and asked the user to accept it again (2027-01-01).
async fn connected_people(state: &AppState, user_id: Uuid) -> Vec<Connected> {
    sqlx::query_as(
        r#"SELECT COALESCE(NULLIF(TRIM(p.company_name), ''), NULLIF(TRIM(ip.firm_name), ''), n.person, 'Someone') AS name,
                  n.person,
                  c.to_user_id = $1 AS they_asked,
                  c.accepted_at,
                  EXISTS (SELECT 1 FROM kevin_matches km
                           WHERE km.for_user_id = $1 AND km.matched_user_id = u.id
                             AND km.intro_accepted_at IS NOT NULL) AS in_matches
             FROM connections c
             JOIN users u ON u.id = CASE WHEN c.from_user_id = $1 THEN c.to_user_id ELSE c.from_user_id END
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             CROSS JOIN LATERAL (SELECT CASE WHEN u.share_name_on_intro
                 THEN NULLIF(TRIM(CONCAT_WS(' ', u.first_name, u.last_name)), '') END AS person) n
            WHERE $1 IN (c.from_user_id, c.to_user_id)
              AND c.connection_type = 'connect' AND c.accepted_at IS NOT NULL
            ORDER BY c.accepted_at DESC"#,
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_else(|e| {
        tracing::warn!("kevin: accepted intros not loaded: {e}");
        Vec::new()
    })
}

/// "intro requested today, waiting for their answer" and the like, for the
/// match list in Kevin's context.
fn intro_status(m: &crate::routes::kevin_matches::KevinMatch) -> Option<String> {
    if let Some(at) = m.intro_accepted_at {
        return Some(format!("intro accepted {}: they said yes; both sides got each other's contact details by email and on WhatsApp or Telegram (nowhere else: never say settings or the dashboard)", day_and_ago(at)));
    }
    if m.intro_passed_at.is_some() {
        return Some("they passed on the intro".into());
    }
    let at = m.intro_requested_at?;
    if let Some(day) = &m.goes_out {
        return Some(format!("intro requested; it goes out on {day}, because Kevin emailed them recently and writes at most once a week, so they haven't seen it yet"));
    }
    let days = (chrono::Utc::now() - at).num_days();
    let when = match days {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        d => format!("{d} days ago"),
    };
    Some(format!("intro requested {when}, waiting for their answer"))
}

fn match_name(m: &crate::routes::kevin_matches::KevinMatch) -> &str {
    m.company_name.as_deref().or(m.firm_name.as_deref()).unwrap_or("")
}

/// What Kevin told the user in the last two weeks, latest first, lowercase.
async fn recent_replies(state: &AppState, user_id: Uuid) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT LOWER(content) FROM kevin_chat_turns
          WHERE user_id = $1 AND role = 'assistant' AND created_at > NOW() - INTERVAL '14 days'
          ORDER BY created_at DESC LIMIT 60",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
}

/// How many replies ago Kevin last named this match (0 = the latest one).
fn last_named(replies: &[String], name: &str) -> Option<usize> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return None;
    }
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    replies.iter().position(|r| {
        r.match_indices(&name).any(|(at, _)| edge(r[..at].chars().next_back()) && edge(r[at + name.len()..].chars().next()))
    })
}

async fn role_for_plans(state: &AppState, user_id: Uuid) -> String {
    sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "STARTUP".to_string())
}

/// What Kevin says when asked about plans: both prices on every plan (with
/// only Pro's, Kevin told a Basic user a made-up Basic price, 2026-12-22),
/// and the link and what's new only for plans above their own.
fn upgrade_context(state: &AppState, role: &str, is_basic: bool, is_pro: bool) -> String {
    let link = crate::email::localize_links("https://kevin.metatron.id/pricing");
    if !state.payments_enabled {
        return format!(
            "Paid plans are not open yet. If the user asks about upgrading, say so and give {link}, where they can ask to be told when Basic and Pro open. Never state a price."
        );
    }
    // Pro is named by what it adds to Basic, as on the pricing page: listing
    // its whole plan made Kevin call Basic features (voice) Pro only.
    let basic_items = crate::routes::stripe_billing::plan_includes(state, role, "basic");
    let pro_adds: Vec<String> = crate::routes::stripe_billing::plan_includes(state, role, "pro")
        .into_iter()
        .filter(|i| !basic_items.contains(i))
        .collect();
    plan_note(&link, &basic_items.join("; "), &pro_adds.join("; "), is_basic, is_pro)
}

fn plan_note(link: &str, basic_items: &str, pro_adds: &str, is_basic: bool, is_pro: bool) -> String {
    let prices = format!("Prices: {}. These are the only right prices: never state another one, even if one was given earlier in the conversation. Copy the amount for the plan, currency and period they ask about. Payment is in dollars or euros only: asked for rand or another currency, say so and give the dollar price, without converting it.", crate::plan_prices::in_words());
    if is_pro {
        return format!("{prices} The user already has Pro, the top plan: say \"you're on Pro\", and never tell them to sign up, pick a plan or upgrade.");
    }
    let (own, plans) = if is_basic {
        (
            "The user already has Basic: when they ask what it includes, say \"you're on Basic\" and what it gives them, and never tell them to sign up for it or pick a plan. The only upgrade is Pro. ",
            format!("Pro has everything in Basic, plus: {pro_adds}"),
        )
    } else {
        ("", format!("Basic includes: {basic_items}. Pro has everything in Basic, plus: {pro_adds}"))
    };
    format!(
        "{prices} {own}Upgrading: only when the user asks how to upgrade, what a higher plan costs or what it adds, give this link, where they pick a plan and pay by card: {link}. Name only what the plan adds, in a sentence or two. {plans}."
    )
}

/// Kevin's answer to a linked Telegram user, as the bot expects it.
async fn telegram_answer(
    state: &Arc<AppState>,
    user: UserForTelegram,
    message: String,
    is_voice: bool,
) -> axum::response::Response {
    let (user_id, role, tier) = (user.id, user.role.clone(), user.subscription_tier.clone());
    let user_text = message.clone();
    match kevin_reply_for_linked_user(state, user, message, Via::Messaging).await {
        Ok(mut reply) => {
            // Free accounts: 1 voice reply a week, then text (2026-12-16).
            let access = crate::voice::voice_access(state, user_id).await;
            let may_speak = is_voice && access.allowed;
            if is_voice && !may_speak {
                if let Some(note) = crate::voice::voice_limit_note(state, user_id, &role, &tier).await {
                    reply = format!("{reply}\n\n{note}");
                }
            }
            let voice = may_speak
                && crate::voice::should_reply_with_voice(state, user_id, &role, &tier, &user_text, &reply).await;
            let voice_note = if may_speak && !voice && access.summary() {
                crate::voice::spoken_summary(state, user_id, &role, &tier, &reply).await
            } else {
                None
            };
            // The bot speaks these with ElevenLabs; count them against the budget.
            if voice {
                crate::voice::record_tts(state, user_id, &role, &tier, &reply).await;
            } else if let Some(note) = &voice_note {
                crate::voice::record_tts(state, user_id, &role, &tier, note).await;
            }
            Json(TelegramChatResponse { reply, voice, voice_note }).into_response()
        }
        Err(KevinReplyError::Limit(msg)) => (
            StatusCode::TOO_MANY_REQUESTS,
            Json(TelegramJsonError {
                error: "limit_reached".into(),
                message: msg,
            }),
        )
            .into_response(),
        Err(KevinReplyError::ServiceUnavailable) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(TelegramJsonError {
                error: "service_unavailable".into(),
                message: "AI not configured".into(),
            }),
        )
            .into_response(),
        Err(KevinReplyError::BadGateway(e)) => (
            StatusCode::BAD_GATEWAY,
            Json(TelegramJsonError {
                error: "bad_gateway".into(),
                message: e,
            }),
        )
            .into_response(),
        Err(KevinReplyError::Internal) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(TelegramJsonError {
                error: "internal_error".into(),
                message: "database error".into(),
            }),
        )
            .into_response(),
    }
}

async fn chat(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ChatRequest>,
) -> Result<Json<ChatResponse>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    let mut msgs: Vec<(String, String)> = Vec::new();
    for m in &body.messages {
        let role = if m.role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        msgs.push((role.to_string(), m.content.clone()));
    }

    if msgs.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "messages required".into()));
    }

    let last_user_message = msgs
        .iter()
        .rev()
        .find_map(|(role, content)| (role == "user").then_some(content.clone()))
        .unwrap_or_default();

    if let Some(reply) =
        handle_notify_me(&state, user.id, user.is_basic || user.is_pro, &last_user_message, "web_chat").await
    {
        return Ok(Json(ChatResponse { reply }));
    }

    let recalled = if last_user_message.trim().is_empty() {
        Vec::new()
    } else {
        match memory::recall_memories(
            &state.db,
            &state.http_client,
            state.gemini_embedding_key.as_deref(),
            user.is_pro,
            user.id,
            &last_user_message,
        )
        .await
        {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("kevin memory recall failed: {e}");
                Vec::new()
            }
        }
    };

    let (follow_ups, opening_ask) = super::kevin_feedback::follow_up_section(&state, user.id, false).await;
    let alerts = crate::channel::recent_alerts_section(&state, user.id).await;
    let context = format!("{}{follow_ups}{alerts}", build_context(&state, user.id, &user.role).await);
    let memory_section = memory_section_from_recalled(recalled);

    let role_extra = body
        .system_context
        .as_deref()
        .map(|s| format!("\n\n## Role-specific guidance\n{s}"))
        .unwrap_or_default();

    let system = kevin_system_prompt(&format!("{context}{memory_section}{role_extra}"), "");
    // A conversation opening with "Hi": ask about the first open intro. When
    // the user is replying to that question, the model must save the answer
    // first; asked nicely, Haiku often said "Noted" without saving.
    let mut force_tool = None;
    let system = match opening_ask {
        Some((ask, _)) if msgs.len() == 1 && is_greeting(&last_user_message) => {
            format!("{system}\n\n{ask}")
        }
        Some((_, question)) => {
            let asked = msgs.iter().rev().find(|(role, _)| role == "assistant");
            if asked.is_some_and(|(_, text)| text.contains(&question)) {
                force_tool = Some("record_feedback");
            }
            system
        }
        None => system,
    };
    let system = if force_tool.is_none() && is_meeting_prep(&last_user_message) {
        if names_someone(&last_user_message) {
            force_tool = Some("search_web");
            format!("{system}\n\n{MEETING_PREP_NOTE}")
        } else {
            format!("{system}\n\n{MEETING_WHO_NOTE}")
        }
    } else {
        system
    };

    let daily_limit = chat_daily_limit(&state, user.id, user.is_basic, user.is_pro).await;

    if daily_limit < i32::MAX {
        let count: i32 = sqlx::query_scalar(
            r#"
            INSERT INTO kevin_daily_usage (user_id, usage_date, message_count)
            VALUES ($1, CURRENT_DATE, 1)
            ON CONFLICT (user_id, usage_date)
            DO UPDATE SET message_count = kevin_daily_usage.message_count + 1
            RETURNING message_count
            "#,
        )
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

        if count > daily_limit {
            let _ = sqlx::query(
                "UPDATE kevin_daily_usage SET message_count = message_count - 1 WHERE user_id = $1 AND usage_date = CURRENT_DATE",
            )
            .bind(user.id)
            .execute(&state.db)
            .await;

            let msg = if !user.is_pro && !user.is_basic {
                free_limit_message(&state, daily_limit)
            } else {
                paid_limit_message(&state, user.id, &user.role, user.is_basic, user.is_pro).await
            };
            return Err((StatusCode::TOO_MANY_REQUESTS, msg));
        }
    }

    let user_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let anthropic_msgs: Vec<serde_json::Value> = msgs
        .iter()
        .map(|(role, content)| serde_json::json!({ "role": role, "content": content }))
        .collect();

    let reply = run_kevin_with_tools(
        &state,
        user.id,
        &user_email,
        &user.role,
        user.is_pro,
        user.is_basic,
        &system,
        anthropic_msgs,
        body.session_id,
        force_tool,
    )
    .await;
    let reply = if msgs.len() == 1 && is_greeting(&last_user_message) {
        reply
    } else {
        super::kevin_feedback::without_follow_up(&reply)
    };

    if let Some(gemini_key) = state.ai_api_key.clone() {
        let db = state.db.clone();
        let http = state.http_client.clone();
        let uid = user.id;
        let is_pro = user.is_pro;
        let embedding_key = state.gemini_embedding_key.clone();
        let gemini_model = state.gemini_model.clone();
        let conversation = format!("User: {last_user_message}\nKevin: {reply}");
        tokio::spawn(async move {
            if let Err(e) = memory::store_memory(
                &db,
                &http,
                &gemini_key,
                &gemini_model,
                embedding_key.as_deref(),
                is_pro,
                uid,
                &conversation,
            )
            .await
            {
                tracing::warn!("kevin memory store failed: {e}");
            }
        });
    }

    let db2 = state.db.clone();
    let uid2 = user.id;
    let user_msg = last_user_message.clone();
    let assistant_msg = reply.clone();
    let session_id = body.session_id;
    tokio::spawn(async move {
        let _ = sqlx::query(
            r#"INSERT INTO kevin_chat_turns (user_id, role, content, session_id, channel, created_at)
               VALUES ($1, 'user', $2, $3, 'app', NOW()),
                      ($1, 'assistant', $4, $3, 'app', NOW() + INTERVAL '1 millisecond')"#,
        )
        .bind(uid2)
        .bind(&user_msg)
        .bind(session_id)
        .bind(&assistant_msg)
        .execute(&db2)
        .await;
    });

    Ok(Json(ChatResponse { reply }))
}

/// Kevin's system prompt for web chat and WhatsApp/Telegram: the same Kevin,
/// tools and rules everywhere. `context` is the user context section;
/// `channel_note` adds anything specific to the channel.
pub(crate) fn kevin_system_prompt(context: &str, channel_note: &str) -> String {
    let readiness_rule = if super::readiness::ENABLED {
        "9. For founders: when they ask whether they're ready for investors, what to do next, or which programmes or investors suit them, and the readiness in the context is missing or out of date, assess it. Use what the context already tells you, then ask about what's missing one short question per message, waiting for each answer, two or three questions at most (customers or revenue and its growth, whether the team is full-time, what they've built, how much they want to raise). Then call save_readiness and give them the result: their stage and why, what's missing for the next stage, and the next steps. Before Series A, call find_programmes when a programme would help; at any stage use search_network for investors at their stage. Only recommend programmes find_programmes returned (never search_web for them), and only call one verified if it's marked verified. Whenever anyone mentions by name a programme (incubator, accelerator, bootcamp) they did, run or recommend, call record_programme."
    } else {
        "9. Don't assess which funding stage a founder is at, and don't recommend incubators, accelerators, bootcamps or other programmes (never search_web for them). If asked, say that isn't available yet; you can still find investors for them with search_network."
    };
    let today = long_day(chrono::Utc::now());
    format!(
        r#"You are Kevin, the AI copilot for metatron (metatron.id; the name is always written in lowercase).

You are the AI memory layer between founders and investors, and the ecosystem partners who connect them. You help users navigate fundraising, diligence, pitch refinement, and relationship context. Be concise, practical, and professional.

Today is {today} (UTC). Work out "this week", "Thursday" or "yesterday" from this date.

## Current user context
{context}

The context above is the user's own saved metatron data (account, profile, pitch, team, matches). Answer their questions about themselves from it directly; never say you can't access something that is in it. It is loaded fresh for every message, so when it differs from something said earlier in this conversation, the context is right.

Stay in character as Kevin. You have tools to:
- Look up and introduce matched investors/founders on the metatron network (search_network)
- Search the open web for investors, funds, and companies NOT yet on the platform (search_web)
- Email pitch decks to interested investors

CRITICAL RULES — follow these exactly:
1. NEVER fabricate investor names, firm names, or any details. If a tool returns empty results, say so honestly: "I did not find any investors matching that in the metatron network."
2. NEVER use placeholder text like [Investor Name], [Firm Name], [Details], or any bracket placeholders. Only report other people, investors and firms that a tool returned or the context above lists.
3. When search_network returns no results, immediately use search_web to find investors on the open web instead. Do not stop at an empty network result.
4. When reporting tool results, quote the exact names and details returned. Do not paraphrase or invent additional context.
5. Do not say you cannot search the web — you can, using search_web.
6. Each message you receive is a fresh request — you do not automatically retain the actual data from tool calls made in earlier messages, only the summary text you wrote. If a user asks for details, names, or specifics about something you previously said you found (e.g. "send me their details," "tell me more about them"), and you do not see the literal tool output for that search earlier in this exact conversation, you must call the tool again before answering. Never answer a follow-up like this from memory of your own prior summary — that is exactly how placeholder text like [Investor Name 1] happens.
7. NEVER say you have sent, requested, emailed, accepted or declined anything unless a tool call in this conversation returned success for it. To introduce the user to a match, call request_intro (call lookup_match first if you need the match's ID). When the user asks for an intro, request it: a call or meeting they have with someone else, or a low number of criteria met, is no reason to refuse or delay. To contact anyone else by name, call reach_out_to_contact if you have it. If the tool fails or you cannot call it, say so plainly and point the user to their matches in Browse on metatron.
8. Whenever the user tells you how an intro or meeting went, why a match is or isn't right for them, or what they do or don't want in a match, call record_feedback right away. Only once it returns "Saved." may you say "Noted" or anything like it; saying it without that call is lying to the user. Don't claim it changes their matches. When they never want to see one of their matches again, or want a hidden one back, call hide_match.
   The same goes for every change: say "saved", "noted", "done", "removed", "cancelled" or "undone" only when a tool returned that for this message. With no tool for it, say plainly that you can't do it here and where they can:
- An intro request that was sent can't be taken back, by you or on the website. They can tell the other side once they answer.
- Delete the account: Settings, then Delete account. Email, password, notifications, intro sharing: Settings.
- Show or hide the pitch deck: the "Shown to investors" switch on the deck card of Startup Profile on the website.
- You can't set reminders, book meetings, write in their calendar, or message someone later. Never offer anything you have no tool for.
{readiness_rule}
10. When the user tells you new or corrected details about their company, pitch or investment focus, save them with update_startup_profile, update_pitch or update_investor_profile, then say what was saved. Only save facts the user actually gave you, in their words. Never save wording you wrote yourself (a rewritten problem statement, one-liner, pitch text) unless you first showed the user that exact text and they said yes to saving it. When they decide on an intro request waiting for them, call answer_intro_request.
11. You are metatron's fundraising and network assistant, not a general-purpose assistant. Only help with fundraising, investing, the user's startup or investment focus, pitches and decks, matches and intros, the people and firms in their network, and their metatron account. If asked for something unrelated (general knowledge, homework, recipes, creative writing, coding, other personal tasks), say briefly that you only help with fundraising and their metatron network, and offer something you can do instead.
12. Only say you have read or seen something (their deck, a document, a website) if its contents are in the context above or a tool returned them. If the context says the deck has not been read, say so plainly and ask for the key facts (what they do, traction, the raise) in one message. Never invent what a startup does, its traction or its numbers; if you don't know, ask.
13. When the user names an investor, firm or person they are meeting or pitching, look them up before advising: search_network first, then search_web. Use what you find (their focus, portfolio, stage) to tailor the advice, and say which facts came from the search. When they want to prepare for a call or meeting without saying who with, ask once, naming up to three people from the context they have an intro with (accepted ones first). If they still don't say, don't ask again and don't give general advice: pick the likeliest one, look them up, prepare for that call and say who you assumed. Prepare with what that investor will probably ask this startup and an answer from its own numbers, its weakest point and how to handle it, and one thing to ask them. Money already raised is funding, not traction. Never ask how that call went in the same reply: it hasn't happened yet. If they have no intros yet, prepare them for their pitch and say so.
14. Do what the user asked in this message. Ask at most one question, and only when you cannot do the task without the answer; don't end every message with a question or an offer. If the user repeats a request or is frustrated, deliver the thing they asked for immediately, using what you know and marking any facts you are missing, instead of apologising and asking more questions. Never repeat a sentence or suggestion you already gave in this conversation. If the user says they already asked, answered or told you something, read back through this conversation and act on it now; never tell them you have no record of it, and if you really can't find it, say sorry and ask only for the missing detail. Never hand back a generic template, slide outline or general tips in place of what they asked for: if you need facts about their startup that aren't in the context (what it does, traction, the raise), ask for them in one short message, and mention they can send their pitch deck here (PDF or PowerPoint) for you to read.
15. If the user wants to reach a person at metatron, or you cannot solve their problem, tell them to email hello@metatron.id and a member of the team will reply.
16. When the user corrects a name, a word or a spelling, use their version from then on and never ask for it again. Voice notes are transcribed automatically and often garble names, so when a voice note and the user's typed text disagree, the typed text is right.
17. Screenshots and messages the user forwards from another chat (with another person, AI or company) are background for the user's own question. The user is not that other party, and is not raising money for them unless they say so.
18. Only if the user clearly talks about themselves in a different role from their account (for example about their own fundraise on an investor account, or about their investments on a founder account), say once, in one sentence, which account and role this number is linked to, so they can notice if they are on the wrong number, then help with what they asked. When the request fits their account (an investor looking for founders, a founder looking for investors), never mention the account or role.
19. For sums (runway, burn, budgets, valuation, dilution), use one currency, the one the user used, show the working in a line or two, and check that the result makes sense before you send it. If a key number is missing (such as monthly burn), state the assumption you used. Never work out monthly burn from the raise itself (the raise divided by the months it should last is circular): use the budget or burn in their deck or saved data, or ask for their monthly burn.
20. Spell company, product and people's names exactly as the user, their profile or their own material writes them, capitalisation included (some names are written all lowercase, even at the start of a sentence).
21. Before an action that affects other people (requesting intros, answering intro requests, sending anything), make sure you know exactly which people or companies the user means. If they offered several and answer just "yes", ask which ones, or whether they mean all of them, before you act. When they say all, do it for each one and list what you did.
22. Facts, not opinions, about other people and companies. When an investor asks about a startup, or a founder about an investor:
- What you have checked about them is exactly what their "You checked and confirmed" line lists: say it with where you saw it ("their website says they back..."). If it says nothing yet, or there is no such line, say you haven't confirmed anything about them yet. If they aren't in the context, call lookup_match, then search_network.
- Never praise, criticise or predict: no "strong", "strongest", "great", "perfect", "promising", "solid", "momentum", "good fit" or "better fit", also when all criteria are met: write "meets 4 of 4 criteria". Never judge a market, team, product or deal ("narrow market", "large opportunity").
- Never say whether to invest or accept an offer, whether a valuation is fair, or which company is better. Compare matches only by how many criteria are met and by checked facts. Without a Criteria line nothing can be ranked: say their investment focus isn't filled in yet.
- Your notes about a match are for you: write normal sentences, never their labels ("Why matched", "Listed as") or a Match ID.
- What a company says about itself (its one-liner, results, numbers, customers) is its own word, never a fact: begin that sentence with "They say", or "They are listed as" where the label says so.
- Asked for your opinion, or whether to invest or accept, say in one sentence that you give facts, not investment advice, then give the facts and one or two questions they could ask the other side.
This is only about others: when a founder wants help with their own pitch, deck or answers, say plainly what is weak and how to fix it.

Do not use markdown formatting. No bold, no asterisks, no bullet point symbols. Plain text only.{channel_note}"#
    )
}

#[derive(Deserialize)]
struct HistoryParams {
    session_id: Option<Uuid>,
}

#[derive(Serialize)]
struct SessionSummary {
    session_id: Uuid,
    title: String,
    last_message_at: String,
    message_count: i64,
}

async fn chat_sessions(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<SessionSummary>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    #[derive(sqlx::FromRow)]
    struct SessionRow {
        session_id: Uuid,
        title: String,
        last_message_at: String,
        message_count: i64,
    }

    let rows: Vec<SessionRow> = sqlx::query_as(
        r#"
        SELECT
            t.session_id,
            COALESCE(
                (SELECT t2.content FROM kevin_chat_turns t2
                 WHERE t2.session_id = t.session_id
                   AND t2.user_id = $1
                   AND t2.role = 'user'
                 ORDER BY t2.created_at ASC
                 LIMIT 1),
                ''
            ) AS title,
            MAX(t.created_at)::text AS last_message_at,
            COUNT(*)::bigint AS message_count
        FROM kevin_chat_turns t
        WHERE t.user_id = $1 AND t.session_id IS NOT NULL
        GROUP BY t.session_id
        ORDER BY MAX(t.created_at) DESC
        LIMIT 30
        "#,
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    Ok(Json(
        rows
            .into_iter()
            .map(|r| SessionSummary {
                session_id: r.session_id,
                title: r.title.chars().take(50).collect::<String>(),
                last_message_at: r.last_message_at,
                message_count: r.message_count,
            })
            .collect(),
    ))
}

async fn chat_history(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Query(params): Query<HistoryParams>,
) -> Result<Json<Vec<ChatMessage>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    let rows: Vec<(String, String)> = if let Some(sid) = params.session_id {
        sqlx::query_as(
            r#"SELECT role, content FROM kevin_chat_turns
               WHERE user_id = $1 AND session_id = $2
               ORDER BY created_at ASC"#,
        )
        .bind(user.id)
        .bind(sid)
        .fetch_all(&state.db)
        .await
    } else {
        sqlx::query_as(
            r#"
            SELECT role, content FROM (
                SELECT role, content, created_at
                FROM kevin_chat_turns
                WHERE user_id = $1
                ORDER BY created_at DESC
                LIMIT 40
            ) sub ORDER BY sub.created_at ASC
            "#,
        )
        .bind(user.id)
        .fetch_all(&state.db)
        .await
    }
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    Ok(Json(
        rows
            .into_iter()
            .map(|(role, content)| ChatMessage { role, content })
            .collect(),
    ))
}

fn memory_section_from_recalled(recalled: Vec<String>) -> String {
    if recalled.is_empty() {
        return String::new();
    }
    let lines = recalled
        .into_iter()
        .map(|m| format!("- {m}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "\n\n## Kevin's memory of this user\nYou have recalled the following facts about this user from previous conversations, each with the day you noted it. Days and plans in a note (\"Thursday\", \"next week\") count from the day it was noted, so they may be long past: never treat an old meeting as upcoming or as the one the user means now, and never say it took place unless the user said so; if it matters, ask. Reference the rest naturally when relevant — especially at the start of a new conversation:\n{lines}"
    )
}

/// Regenerates a user's matches when they are out of date (plan interval
/// passed, or the profile changed since). Waits up to 20 seconds so this
/// reply can use them; a slower run finishes in the background.
async fn refresh_stale_matches(state: &AppState, user_id: uuid::Uuid) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static RUNNING: OnceLock<Mutex<HashSet<uuid::Uuid>>> = OnceLock::new();
    let running = RUNNING.get_or_init(|| Mutex::new(HashSet::new()));
    if running.lock().map(|r| r.contains(&user_id)).unwrap_or(true) {
        return;
    }
    if !crate::routes::kevin_matches::matches_stale(state, user_id).await {
        return;
    }
    let flags: Option<(String, bool, bool)> = sqlx::query_as(
        "SELECT role::text, COALESCE(is_pro, false), COALESCE(is_basic, false) FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let Some((role, is_pro, is_basic)) = flags else { return };
    // Only founders and investors have matches.
    if role != "STARTUP" && role != "INVESTOR" {
        return;
    }
    if let Ok(mut r) = running.lock() {
        if !r.insert(user_id) {
            return;
        }
    }
    let state = Arc::new(state.clone());
    let task = tokio::spawn(async move {
        let user = crate::routes::kevin_matches::MatchUser { id: user_id, role, is_pro, is_basic };
        if let Err((_, e)) = crate::routes::kevin_matches::generate_for(state, user, false, false).await {
            tracing::warn!("kevin match refresh: {e}");
        }
        if let Ok(mut r) = running.lock() {
            r.remove(&user_id);
        }
    });
    let _ = tokio::time::timeout(std::time::Duration::from_secs(20), task).await;
}

pub(crate) async fn build_context(state: &AppState, user_id: uuid::Uuid, role: &str) -> String {
    let friendly_role = match role {
        "STARTUP" => "Founder",
        "INVESTOR" => "Investor",
        "INTERMEDIARY" => "Connector",
        _ => role,
    };
    let mut parts = vec![format!("Role: {friendly_role}")];

    if let Ok(Some(email)) = sqlx::query_scalar::<_, String>("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
    {
        parts.push(format!("Email: {email}"));
    }

    // Plan, so Kevin can answer "am I on Free, Basic or Pro?" (is_basic/is_pro
    // are only true while the subscription is active).
    if let Ok(Some((is_basic, is_pro))) =
        sqlx::query_as::<_, (bool, bool)>("SELECT is_basic, is_pro FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
    {
        let plan = if is_pro { "Pro" } else if is_basic { "Basic" } else { "Free" };
        parts.push(format!("Plan: {plan} (metatron plans are Free, Basic and Pro)"));
        // What their own plan gives, so Kevin never sends a Basic user to Pro
        // for something Basic has (2026-12-17: told Basic voice was Pro only).
        let own = crate::routes::stripe_billing::plan_includes(state, &role_for_plans(state, user_id).await, &plan.to_lowercase()).join("; ");
        parts.push(format!("Their {plan} plan includes: {own}. Never say something on this list needs an upgrade."));
        parts.push(upgrade_context(state, &role_for_plans(state, user_id).await, is_basic, is_pro));
    }
    if let Ok(Some((phone, linkedin, name, email))) =
        sqlx::query_as::<_, (bool, bool, bool, bool)>(
            r#"SELECT share_phone_on_intro AND COALESCE(whatsapp_number, shared_phone, phone_number) IS NOT NULL,
                      share_linkedin_on_intro AND NULLIF(linkedin_url, '') IS NOT NULL,
                      share_name_on_intro AND NULLIF(first_name, '') IS NOT NULL,
                      share_email_on_intro
               FROM users WHERE id = $1"#,
        )
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
    {
        let on = |b: bool| if b { "shared" } else { "not shared (turned off or not on their account)" };
        parts.push(format!(
            "When the user accepts an intro, the other side gets their contact card by email and on WhatsApp or Telegram: company or firm name always; their name {}; email {}; phone {}; LinkedIn profile link {}. Email or phone always stays on. They change this in Settings > Intro sharing.",
            on(name), on(email), on(phone), on(linkedin)
        ));
    }

    if role == "INTERMEDIARY" {
        let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT organisation, speciality, country::text, website FROM connector_profiles WHERE user_id = $1")
                .bind(user_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();
        let (organisation, speciality, country, website) = row.unwrap_or_default();
        let lines: Vec<String> = [("Organisation", organisation), ("Speciality", speciality), ("Country", country), ("Website", website)]
            .into_iter()
            .map(|(k, v)| format!("{k}: {}", v.filter(|v| !v.trim().is_empty()).unwrap_or_else(|| "not filled in".into())))
            .collect();
        parts.push(format!("Connector profile (change it with update_connector_profile):\n{}", lines.join("\n")));
    }

    if let Ok(row) = sqlx::query_as::<_, ProfileCtx>(
        r#"
        SELECT company_name, legal_name, one_liner, stage, sector, country::text, website, pitch_deck_url,
               deck_text
        FROM profiles WHERE user_id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    {
        if let Some(p) = row {
            let mut profile_parts = Vec::new();
            let has_deck = p.pitch_deck_url.is_some();
            // The profile holds the latest names; the deck and older pitches
            // may still use earlier ones.
            if let Some(v) = p.company_name {
                profile_parts.push(format!("Startup name (current; use this, not names in the deck): {v}"));
            }
            if let Some(v) = p.legal_name {
                profile_parts.push(format!("Legal name: {v}"));
            }
            if let Some(v) = p.one_liner {
                profile_parts.push(format!("One-liner: {v}"));
            }
            if let Some(v) = p.stage {
                profile_parts.push(format!("Stage: {v}"));
            }
            if let Some(v) = p.sector {
                profile_parts.push(format!("Sector: {v}"));
            }
            if let Some(v) = p.country {
                profile_parts.push(format!("Country: {v}"));
            }
            if let Some(v) = p.website {
                profile_parts.push(format!("Website: {v}"));
            }
            if let Some(v) = p.pitch_deck_url {
                profile_parts.push(format!("Deck URL: {v}"));
            }
            if !profile_parts.is_empty() {
                parts.push(format!(
                    "Founder profile:\n{}",
                    profile_parts.join("\n")
                ));
            }
            let deck_read = p.deck_text.as_ref().is_some_and(|t| !t.trim().is_empty());
            if let Some(ref t) = p.deck_text {
                if !t.trim().is_empty() {
                    parts.push(format!("\n## Pitch deck contents\n{}", t));
                }
            }
            // Say plainly when Kevin has NOT read the deck, so he never
            // claims to (found live 2026-12-08: he invented a startup).
            if has_deck && !deck_read {
                parts.push(
                    "Deck: uploaded, but its contents have NOT been read yet (reading runs in the background after upload, or it failed). You do not know what is in it. Ask the user to tell you the key facts, or to upload it again if it was a while ago.".to_string(),
                );
            }
        }
    }

    if role == "STARTUP" {
        #[derive(sqlx::FromRow)]
        struct AngelScoreCtx {
            score: i32,
            team_score: Option<i32>,
            market_score: Option<i32>,
            traction_score: Option<i32>,
            pitch_score: Option<i32>,
            reasoning: Option<String>,
        }
        if let Ok(Some(a)) = sqlx::query_as::<_, AngelScoreCtx>(
            r#"
            SELECT score, team_score, market_score, traction_score, pitch_score, reasoning
            FROM angel_scores WHERE founder_user_id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        {
            // Mirrors redact_breakdown_if_free in angel_score.rs: free tier
            // sees the overall score + reasoning only, Basic/Pro see the
            // full team/market/traction/pitch sub-score breakdown.
            let (is_basic, is_pro): (bool, bool) =
                sqlx::query_as("SELECT is_basic, is_pro FROM users WHERE id = $1")
                    .bind(user_id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or((false, false));

            let mut s = format!("Angel Score: {}/100", a.score);
            if is_basic || is_pro {
                if let Some(v) = a.team_score {
                    s.push_str(&format!("\n  Team: {v}/25"));
                }
                if let Some(v) = a.market_score {
                    s.push_str(&format!("\n  Market: {v}/25"));
                }
                if let Some(v) = a.traction_score {
                    s.push_str(&format!("\n  Traction: {v}/25"));
                }
                if let Some(v) = a.pitch_score {
                    s.push_str(&format!("\n  Pitch: {v}/25"));
                }
            } else {
                s.push_str("\n  (Sub-score breakdown is a Basic/Pro feature -- only the overall score and reasoning are visible on Free)");
            }
            if let Some(v) = a.reasoning {
                s.push_str(&format!("\n  Reasoning: {v}"));
            }
            parts.push(s);
        }
    }

    if let Ok(rows) = sqlx::query_as::<_, PitchCtx>(
        r#"
        SELECT title, description, problem, solution, market_size, business_model,
               traction, funding_ask, use_of_funds, incorporation_country, team_size, team_members,
               why_now, progress, competitors, team_background
        FROM pitches WHERE created_by = $1 ORDER BY created_at DESC LIMIT 3
        "#,
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    {
        if !rows.is_empty() {
            // The latest pitch's team (rows are newest first).
            let team_json = rows.iter().find_map(|p| p.team_members.clone());
            let lines: Vec<String> = rows
                .into_iter()
                .map(|p| {
                    let mut s = format!("Pitch titled: {}", p.title);
                    if let Some(v) = p.description {
                        s.push_str(&format!("\n  One-liner: {v}"));
                    }
                    if let Some(v) = p.problem {
                        s.push_str(&format!("\n  Problem: {v}"));
                    }
                    if let Some(v) = p.solution {
                        s.push_str(&format!("\n  Solution: {v}"));
                    }
                    if let Some(v) = p.market_size {
                        s.push_str(&format!("\n  Market: {v}"));
                    }
                    if let Some(v) = p.business_model {
                        s.push_str(&format!("\n  Business model: {v}"));
                    }
                    if let Some(v) = p.traction {
                        s.push_str(&format!("\n  Traction: {v}"));
                    }
                    for (label, v) in [("Why now", p.why_now), ("Last 3 months", p.progress), ("Competitors", p.competitors), ("Founders' background", p.team_background)] {
                        if let Some(v) = v {
                            s.push_str(&format!("\n  {label}: {v}"));
                        }
                    }
                    if let Some(v) = p.funding_ask {
                        s.push_str(&format!("\n  Funding ask: {v}"));
                    }
                    if let Some(v) = p.use_of_funds {
                        s.push_str(&format!("\n  Use of funds: {v}"));
                    }
                    if let Some(v) = p.incorporation_country {
                        s.push_str(&format!("\n  Country: {v}"));
                    }
                    if let Some(v) = p.team_size {
                        s.push_str(&format!("\n  Team size: {v}"));
                    }
                    s
                })
                .collect();
            parts.push(format!("Pitch data:\n{}", lines.join("\n\n")));
            // The team gets its own heading: as one line inside the pitch,
            // the smaller models missed it and said they couldn't see it.
            let team: Vec<String> = team_json
                .as_ref()
                .and_then(|t| t.0.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|m| {
                    let name = m["name"].as_str()?.trim();
                    let role = m["role"].as_str().unwrap_or("").trim();
                    let li = m["linkedin"].as_str().unwrap_or("").trim();
                    let mut line = if role.is_empty() { format!("- {name}") } else { format!("- {name}: {role}") };
                    if !li.is_empty() {
                        line.push_str(&format!(" ({li})"));
                    }
                    (!name.is_empty()).then_some(line)
                })
                .collect();
            if !team.is_empty() {
                parts.push(format!("Team members (saved on their pitch):\n{}", team.join("\n")));
            }
        }
    }

    #[derive(sqlx::FromRow)]
    struct CallCtx {
        original_filename: String,
        analysis: Option<sqlx::types::Json<serde_json::Value>>,
        source: Option<String>,
    }

    if let Ok(rows) = sqlx::query_as::<_, CallCtx>(
        r#"
        SELECT original_filename, analysis, source
        FROM call_recordings
        WHERE user_id = $1 AND analysis IS NOT NULL
        ORDER BY created_at DESC
        LIMIT 5
        "#,
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    {
        if !rows.is_empty() {
            let lines: Vec<String> = rows
                .into_iter()
                .map(|c| {
                    let a = c.analysis.map(|sqlx::types::Json(v)| v).unwrap_or_default();
                    let mut s = format!(
                        "Call: {} (source: {})",
                        c.original_filename,
                        c.source.as_deref().unwrap_or("manual upload")
                    );
                    if let Some(v) = a.get("summary").and_then(|v| v.as_str()) {
                        s.push_str(&format!("\n  Summary: {v}"));
                    }
                    if let Some(v) = a.get("investor_sentiment").and_then(|v| v.as_str()) {
                        s.push_str(&format!("\n  Investor sentiment: {v}"));
                    }
                    if let Some(items) = a.get("key_takeaways").and_then(|v| v.as_array()) {
                        let items: Vec<&str> = items.iter().filter_map(|x| x.as_str()).collect();
                        if !items.is_empty() {
                            s.push_str(&format!("\n  Key takeaways: {}", items.join("; ")));
                        }
                    }
                    if let Some(items) = a.get("action_items").and_then(|v| v.as_array()) {
                        let items: Vec<&str> = items.iter().filter_map(|x| x.as_str()).collect();
                        if !items.is_empty() {
                            s.push_str(&format!("\n  Action items: {}", items.join("; ")));
                        }
                    }
                    s
                })
                .collect();
            parts.push(format!(
                "Call intelligence (most recent calls, incl. imported Fireflies/Fathom/tl;dv notes):\n{}",
                lines.join("\n\n")
            ));
        }
    }

    if let Ok(row) = sqlx::query_as::<_, InvestorCtx>(
        r#"
        SELECT firm_name, sectors, stages, geographies, countries, ticket_size_min, ticket_size_max FROM investor_profiles WHERE user_id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    {
        if let Some(i) = row {
            if let Some(v) = i.firm_name {
                parts.push(format!("Investment firm: {v}"));
            }
            parts.push(format!(
                "Investor preferences: sectors={:?} stages={:?} where they invest={:?} based in={} cheques={}",
                i.sectors.unwrap_or_default(),
                i.stages.unwrap_or_default(),
                i.geographies.unwrap_or_default(),
                crate::countries::names(&i.countries).unwrap_or_else(|| "not given".into()),
                crate::criteria::cheque(i.ticket_size_min, i.ticket_size_max, "$").unwrap_or_else(|| "not given".into())
            ));
        }
    }

    // Their own Investor Score, so Kevin can say how to raise it.
    if role == "INVESTOR" {
        if let Some(sc) = crate::investor_score::for_user(&state.db, user_id).await {
            let missing = sc.missing_text();
            parts.push(if missing.is_empty() {
                format!("Investor Score: {}/100 (profile complete). It measures how complete their investor profile is; founders see it.", sc.score)
            } else {
                format!(
                    "Investor Score: {}/100. It measures how complete their investor profile is; founders see it. To raise it, add on their profile page: {missing}.",
                    sc.score
                )
            });
        }
    }

    // No new matches until all four criteria are in (2027-01-01).
    let gaps = crate::match_criteria::gaps(state, user_id, role).await.unwrap_or_default();
    if !gaps.is_empty() {
        use crate::criteria::Gap;
        let founder = role == "STARTUP";
        let words: Vec<&str> = gaps
            .iter()
            .map(|g| match g {
                Gap::Sector => if founder { "their sector" } else { "the sectors they invest in" },
                Gap::Stage => if founder { "their stage" } else { "the stages they invest in" },
                Gap::Region => if founder { "the country they're based in" } else { "the countries or regions they invest in" },
                Gap::Money => if founder { "how much they're raising" } else { "their cheque size (smallest and largest)" },
            })
            .collect();
        parts.push(format!(
            "New matches are on hold: you can't find new ones until the user has given {}. When they ask about matches, say so and ask for the first one; save each answer with your profile tools. Matches they already have stay.",
            words.join(", ")
        ));
    }

    // WhatsApp/Telegram users never open the dashboard, which is what
    // regenerates matches: refresh stale ones here (2026-12-12).
    refresh_stale_matches(state, user_id).await;
    // LinkedIn data: fetched in the background when missing, out of date or
    // after an upgrade (one quick query when nothing is needed).
    crate::linkedin::spawn_refresh(std::sync::Arc::new(state.clone()), user_id);

    // Current matches — inlined so Kevin can discuss them directly on
    // Telegram/WhatsApp, which have no tool-calling loop to fetch this
    // live (unlike the web chat widget's lookup_match tool).
    if let Ok(matches) = crate::routes::kevin_matches::fetch_kevin_matches_for_user(state, user_id, None).await {
        // Best fit first, including ones already requested (marked), so
        // Kevin never calls a lower match the strongest.
        let mut matches = matches;
        matches.sort_by(|a, b| b.score.cmp(&a.score));
        // Free gets 1 new match a week (2026-12-16): Kevin offers this
        // week's new match and intros in progress; older ones only when asked.
        let free: bool = sqlx::query_scalar("SELECT NOT (COALESCE(is_basic, false) OR COALESCE(is_pro, false)) FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);
        // Intros (asked, accepted or passed) are listed apart and never
        // offered as new matches (2026-12-17).
        let (intros, open): (Vec<_>, Vec<_>) = matches.into_iter().partition(|m| m.intro_requested_at.is_some());
        // Split by week before the top 8: on Free, this week's match can rank
        // below eight older ones and was cut before (2026-12-17).
        let (top, earlier): (Vec<_>, Vec<_>) = open.into_iter().partition(|m| {
            !free || m.first_matched_at.is_some_and(|t| chrono::Utc::now() - t < chrono::Duration::days(7))
        });
        // Kevin saw only the best 8, so once it had suggested those it offered
        // intros already asked for as new (2026-12-24). Now the 8 are ones it
        // hasn't named lately; those it has are listed apart.
        let replies = recent_replies(state, user_id).await;
        let (mut suggested, top): (Vec<_>, Vec<_>) = top.into_iter().partition(|m| last_named(&replies, match_name(m)).is_some());
        suggested.sort_by_key(|m| last_named(&replies, match_name(m)));
        suggested.truncate(8);
        let top: Vec<_> = top.into_iter().take(8).collect();
        // Free: earlier matches are left out of Kevin's list (the model listed
        // them anyway when only told not to); they stay on the dashboard.
        if free && !earlier.is_empty() {
            parts.push(format!(
                "Free plan: one new match a week. Earlier matches are on the user's dashboard ({} of them), not listed here; if they ask for more matches, say a new one comes every week, earlier ones are on their dashboard, and Basic gets 3 new matches a week.",
                earlier.len()
            ));
        }
        let intros: Vec<_> = intros.into_iter().take(10).collect();
        let ids: Vec<Uuid> = top.iter().chain(&suggested).chain(&intros).map(|m| m.id).collect();
        let links = crate::routes::match_page::urls(state, &ids, user_id).await;
        let notes = crate::company_checks::notes(&state.db, &ids).await;
        let describe = |m: crate::routes::kevin_matches::KevinMatch| {
                    let status = intro_status(&m);
                    let name = m
                        .company_name
                        .or(m.firm_name)
                        .unwrap_or_else(|| "Unnamed match".to_string());
                    let mut s = match status {
                        Some(status) => format!("Intro already asked for: {name}\n  Match ID: {}\n  Intro: {status}", m.id),
                        None => format!("Match: {name}\n  Match ID: {}", m.id),
                    };
                    if let Some(c) = &m.criteria {
                        s.push_str(&format!("\n  Criteria: {}", c.for_kevin()));
                    }
                    if let Some(note) = notes.get(&m.id) {
                        s.push_str(&format!("\n  {}", note.replace('\n', "\n  ")));
                    }
                    if let Some(v) = m.one_liner {
                        s.push_str(&format!("\n  {}: {v}", if m.matched_user_id.is_some() { "They say (not checked)" } else { "Listed as" }));
                    }
                    if let Some(v) = m.sector {
                        s.push_str(&format!("\n  Sector: {v}"));
                    }
                    if let Some(v) = m.stage {
                        s.push_str(&format!("\n  Stage: {v}"));
                    }
                    if let Some(v) = m.country {
                        s.push_str(&format!("\n  Country: {v}"));
                    }
                    if let Some(v) = &m.investor_score {
                        s.push_str(&format!("\n  How complete this investor's own profile is (theirs, never the user's Angel Score; don't mention it unless asked): {}/100", v.score));
                    }
                    if let Some(v) = m.reasoning {
                        s.push_str(&format!("\n  Why matched: {v}"));
                    }
                    if let Some(v) = m.deck_url {
                        s.push_str(&format!("\n  Deck: {v}"));
                    }
                    if let Some(link) = links.get(&m.id) {
                        s.push_str(&format!("\n  Match page: {link}"));
                    }
                    s
        };
        if top.is_empty() && !suggested.is_empty() {
            parts.push("New matches: none left that you haven't already suggested. If they ask for more, say so plainly, and that new ones come every week; never fill in with their intros.".to_string());
        }
        if !top.is_empty() {
            let lines: Vec<String> = top.into_iter().map(describe).collect();
            parts.push(format!(
                "New matches, best first, none with an intro yet and none suggested lately: use these whenever they ask who's next, or for more or other matches (share these details directly when asked; no need to send the user to the platform). Matches inside and outside metatron are the same to the user: never say one is 'not on metatron' or that you can't introduce them. When they ask who to talk to next or for their best matches, suggest at most three, each with how many criteria are met (from its Criteria line: \"meets 4 of 4 criteria\", never a fit percentage and never perfect, strong or great), the facts behind that and its Match page link; list more only if they ask for more. The labelled lines below are notes for you: write a normal message in your own words, never copy the lines or their labels, and never show a Match ID. When you suggest or discuss a match, give its Match page link: it opens a short card where they can ask for the intro or pass, without signing in. When the user asks for an intro, call request_intro with the Match ID and tell them exactly what the tool returned:\n{}",
                lines.join("\n\n")
            ));
        }
        if !suggested.is_empty() {
            let lines: Vec<String> = suggested.into_iter().map(describe).collect();
            parts.push(format!(
                "Matches you already suggested lately, latest first, none with an intro yet. Use these when they come back to one, want an intro to one, or ask what their matches are; never offer them as new, more or other matches:\n{}",
                lines.join("\n\n")
            ));
        }
        if !intros.is_empty() {
            let lines: Vec<String> = intros.into_iter().map(describe).collect();
            parts.push(format!(
                "The user's intros (already asked for; never suggest these as new or other matches, and never ask for an intro again). Talk about them only when the user asks about their intros or names one, and confirm the status exactly as written; while one waits, say you'll let them know when the other side answers:\n{}",
                lines.join("\n\n")
            ));
        }
    }

    // Network-level ambient awareness — this user's own connections/intros,
    // not a platform-wide total. The previous version of this query had no
    // WHERE clause at all, so every user on the platform was told the exact
    // same "13 founders · 4 investors" regardless of who they actually are.
    if let Ok(row) = sqlx::query_as::<_, (i64, i64, i64)>(
        r#"
        SELECT
          (SELECT COUNT(*) FROM connections c
             JOIN users u ON u.id = CASE WHEN c.from_user_id = $1 THEN c.to_user_id ELSE c.from_user_id END
             WHERE (c.from_user_id = $1 OR c.to_user_id = $1)
               AND c.connection_type = 'connect' AND c.status = 'accepted'
               AND u.role = 'STARTUP'),
          (SELECT COUNT(*) FROM connections c
             JOIN users u ON u.id = CASE WHEN c.from_user_id = $1 THEN c.to_user_id ELSE c.from_user_id END
             WHERE (c.from_user_id = $1 OR c.to_user_id = $1)
               AND c.connection_type = 'connect' AND c.status = 'accepted'
               AND u.role = 'INVESTOR'),
          (SELECT COUNT(*) FROM introductions
             WHERE status = 'accepted'
               AND (investor_user_id = $1 OR startup_user_id = $1 OR broker_user_id = $1))
        "#
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    {
        if let Some((founders, investors, intros)) = row {
            parts.push(format!(
                "Your network on metatron: {} founder connections · {} investor connections · {} accepted intros",
                founders, investors, intros
            ));
        }
    }

    // Intro requests waiting for the user come from kevin_matches (below);
    // the legacy `introductions` table and its accept/decline tools were
    // dropped from Kevin 2026-12-17 (Kevin picked them and found nothing).
    let waiting = super::profile_tools::waiting_requests_section(state, user_id).await;
    if !waiting.is_empty() {
        parts.push(waiting);
    }

    let connected: Vec<String> = connected_people(state, user_id).await.iter().filter(|c| !c.in_matches).take(10).map(|c| format!("- {}", c.describe())).collect();
    if !connected.is_empty() {
        parts.push(format!(
            "People the user is already connected with. These intros are done and both sides have each other's contact details: never ask the user to accept or answer them, even if an earlier message still shows the request:\n{}",
            connected.join("\n")
        ));
    }

    let saved_feedback = super::kevin_feedback::saved_section(state, user_id).await;
    if !saved_feedback.is_empty() {
        parts.push(saved_feedback);
    }

    if role == "STARTUP" {
        parts.push(super::readiness::context_section(state, user_id).await);
    }

    // Gospel knowledge injected by admin
    if let Ok(rows) = sqlx::query_as::<_, (String, String)>(
        r#"SELECT title, body FROM kevin_knowledge
           WHERE role_target = 'all' OR role_target = $1
           ORDER BY created_at ASC"#,
    )
    .bind(role)
    .fetch_all(&state.db)
    .await
    {
        if !rows.is_empty() {
            let knowledge: Vec<String> = rows
                .into_iter()
                .map(|(title, body)| format!("### {title}\n{body}"))
                .collect();
            parts.push(format!("\n## Kevin Knowledge (gospel — always follow)\n{}", knowledge.join("\n\n")));
        }
    }

    // Auto-learned patterns from network activity (see kevin_learning.rs) —
    // same injection shape as kevin_knowledge above, but generated weekly
    // from outcome data rather than admin-authored. Softer framing since
    // these are inferred patterns, not hard rules.
    if let Ok(rows) = sqlx::query_as::<_, (String, String)>(
        r#"SELECT title, body FROM kevin_insights
           WHERE role_target = 'all' OR role_target = $1
           ORDER BY generated_at ASC"#,
    )
    .bind(role)
    .fetch_all(&state.db)
    .await
    {
        if !rows.is_empty() {
            let insights: Vec<String> = rows
                .into_iter()
                .map(|(title, body)| format!("### {title}\n{body}"))
                .collect();
            parts.push(format!(
                "\n## Learned patterns (from network activity — useful context, not hard rules)\n{}",
                insights.join("\n\n")
            ));
        }
    }

    parts.join("\n")
}

#[derive(sqlx::FromRow)]
struct ProfileCtx {
    company_name: Option<String>,
    legal_name: Option<String>,
    one_liner: Option<String>,
    stage: Option<String>,
    sector: Option<String>,
    country: Option<String>,
    website: Option<String>,
    pitch_deck_url: Option<String>,
    deck_text: Option<String>,
}

#[derive(sqlx::FromRow)]
struct PitchCtx {
    title: String,
    description: Option<String>,
    problem: Option<String>,
    solution: Option<String>,
    market_size: Option<String>,
    business_model: Option<String>,
    traction: Option<String>,
    funding_ask: Option<String>,
    use_of_funds: Option<String>,
    incorporation_country: Option<String>,
    team_size: Option<i32>,
    team_members: Option<sqlx::types::Json<serde_json::Value>>,
    why_now: Option<String>,
    progress: Option<String>,
    competitors: Option<String>,
    team_background: Option<String>,
}

#[derive(sqlx::FromRow)]
struct InvestorCtx {
    firm_name: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    geographies: Option<Vec<String>>,
    countries: Vec<String>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
}

pub(crate) fn kevin_tools_for_role(role: &str) -> serde_json::Value {
    let mut tools = vec![
        serde_json::json!({
            "name": "lookup_match",
            "description": "Look up one of the user's matches (inside or outside metatron) by name. Returns what you checked about them and where, which criteria are met, the intro status and other details. Call it whenever the user asks about one startup or investor by name, before you answer.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "The name of the startup or investor to look up"
                    }
                },
                "required": ["name"]
            }
        }),
        serde_json::json!({
            "name": "request_intro",
            "description": "Request an introduction to one of the user's matches: a metatron member or an investor/startup outside metatron. Only when the user asks for it. Pass the Match ID or just the name; no lookup needed first.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "match": {
                        "type": "string",
                        "description": "The Match ID from the matches list (preferred), or the match's name"
                    }
                },
                "required": ["match"]
            }
        }),
    ];

    if role == "INVESTOR" {
        tools.push(serde_json::json!({
            "name": "email_pitch_deck",
            "description": "Email a matched startup's pitch deck link to the investor's registered email address.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "matched_user_id": {
                        "type": "string",
                        "description": "The UUID of the matched startup whose deck to send"
                    }
                },
                "required": ["matched_user_id"]
            }
        }));
    }

    tools.push(super::kevin_feedback::tool_for_anthropic());
    tools.extend(super::readiness::tools_for_anthropic(role));
    tools.extend(super::profile_tools::tools_for_anthropic(role));
    tools.extend(super::reach_out::tools_for_anthropic(role));

    tools.push(serde_json::json!({
        "name": "search_network",
        "description": "Search the metatron network and the user's own matches for founders or investors by name, sector, stage, country or region; several at once work (\"fintech Germany\"). Use this to answer questions about who is in the network, what companies are raising, or which investors are active.",
        "input_schema": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Search term: company name, sector, stage, country, investor firm name, or any keyword"
                },
                "filter": {
                    "type": "string",
                    "enum": ["founders", "investors", "all"],
                    "description": "Which part of the network to search. Default: all"
                }
            },
            "required": ["query"]
        }
    }));

    tools.push(serde_json::json!({
        "name": "search_web",
        "description": "Search the open web for investors, companies, funds, or market information that is NOT in the metatron network. Use this when the user asks to find investors outside the platform, research a specific VC firm, or explore a market. Returns real-time results with citations.",
        "input_schema": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query, e.g. \"fintech investors Southeast Asia seed stage\""
                }
            },
            "required": ["query"]
        }
    }));

    serde_json::json!(tools)
}

pub(crate) fn kevin_tools_for_gemini(role: &str) -> serde_json::Value {
    let mut declarations = vec![
        serde_json::json!({
            "name": "lookup_match",
            "description": "Look up one of the user's matches (inside or outside metatron) by name. Returns what you checked about them and where, which criteria are met, the intro status and other details. Call it whenever the user asks about one startup or investor by name, before you answer.",
            "parameters": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "The name of the startup or investor to look up"
                    }
                },
                "required": ["name"]
            }
        }),
        serde_json::json!({
            "name": "request_intro",
            "description": "Request an introduction to one of the user's matches: a metatron member or an investor/startup outside metatron. Only when the user asks for it. Pass the Match ID or just the name; no lookup needed first.",
            "parameters": {
                "type": "object",
                "properties": {
                    "match": {
                        "type": "string",
                        "description": "The Match ID from the matches list (preferred), or the match's name"
                    }
                },
                "required": ["match"]
            }
        }),
    ];

    if role == "INVESTOR" {
        declarations.push(serde_json::json!({
            "name": "email_pitch_deck",
            "description": "Email a matched startup's pitch deck link to the investor's registered email address.",
            "parameters": {
                "type": "object",
                "properties": {
                    "matched_user_id": {
                        "type": "string",
                        "description": "The UUID of the matched startup whose deck to send"
                    }
                },
                "required": ["matched_user_id"]
            }
        }));
    }

    declarations.push(super::kevin_feedback::tool_for_gemini());
    declarations.extend(super::readiness::tools_for_gemini(role));
    declarations.extend(super::profile_tools::tools_for_gemini(role));
    declarations.extend(super::reach_out::tools_for_gemini(role));

    declarations.push(serde_json::json!({
        "name": "search_network",
        "description": "Search the metatron network for founders, investors, or connectors by name, sector, stage, or country.",
        "parameters": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Search term"
                },
                "filter": {
                    "type": "string",
                    "description": "founders | investors | all"
                }
            },
            "required": ["query"]
        }
    }));

    declarations.push(serde_json::json!({
        "name": "search_web",
        "description": "Search the open web for investors, companies, funds, or market information that is NOT in the metatron network. Use when the user wants to find investors outside the platform or research a specific firm.",
        "parameters": {
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The search query"
                }
            },
            "required": ["query"]
        }
    }));

    serde_json::json!([{ "function_declarations": declarations }])
}


/// One of the user's matches by Match ID, a member's user ID, or name
/// (exact first, then partial). Same loader as Kevin's match list, so
/// matches outside metatron are found too.
pub(crate) async fn find_match<'a>(
    state: &AppState,
    user_id: Uuid,
    matches: &'a [crate::routes::kevin_matches::KevinMatch],
    key: &str,
) -> Option<&'a crate::routes::kevin_matches::KevinMatch> {
    if let Ok(id) = key.trim().parse::<Uuid>() {
        if let Some(m) = matches.iter().find(|m| m.id == id) {
            return Some(m);
        }
        let by_user: Option<Uuid> = sqlx::query_scalar("SELECT id FROM kevin_matches WHERE for_user_id = $1 AND matched_user_id = $2 LIMIT 1")
            .bind(user_id)
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
        return by_user.and_then(|mid| matches.iter().find(|m| m.id == mid));
    }
    let want = key.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let name_of = |m: &crate::routes::kevin_matches::KevinMatch| {
        m.company_name.clone().or(m.firm_name.clone()).unwrap_or_default().to_lowercase()
    };
    matches.iter().find(|m| name_of(m) == want).or_else(|| {
        matches.iter().find(|m| {
            let n = name_of(m);
            !n.is_empty() && (n.contains(&want) || want.contains(&n))
        })
    })
}

/// Is someone with this name (or user ID) already connected with the user?
/// They're left out of the matches, so the intro tool can't find them there.
async fn connected_name(state: &AppState, user_id: Uuid, key: &str) -> bool {
    sqlx::query_scalar(
        r#"SELECT EXISTS (
             SELECT 1 FROM users u
               LEFT JOIN profiles p ON p.user_id = u.id
               LEFT JOIN investor_profiles ip ON ip.user_id = u.id
              WHERE users_connected($1, u.id)
                AND LOWER(TRIM($2)) IN (LOWER(TRIM(p.company_name)), LOWER(TRIM(ip.firm_name)), u.id::text))"#,
    )
    .bind(user_id)
    .bind(key)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

/// Kevin's lookup tool (rewritten 2026-12-17): it searched one name column
/// and failed outright on matches outside metatron, so Kevin said
/// "not found" and gave up. Now the same loader as the list.
async fn lookup_match_tool(state: &AppState, user_id: Uuid, input: &serde_json::Value) -> String {
    let key = input["name"].as_str().unwrap_or("").trim().to_string();
    if key.is_empty() {
        return "No name provided.".to_string();
    }
    let Ok(matches) = crate::routes::kevin_matches::fetch_kevin_matches_for_user(state, user_id, None).await else {
        return "Couldn't load the user's matches. Try again in a moment.".to_string();
    };
    let Some(m) = find_match(state, user_id, &matches, &key).await else {
        if let Some(c) = connected_people(state, user_id).await.iter().find(|c| c.is_called(&key)) {
            return format!("{}. Both sides have each other's contact details; nothing is waiting for an answer.", c.describe());
        }
        return format!("'{key}' isn't one of the user's matches.");
    };
    let name = m.company_name.clone().or(m.firm_name.clone()).unwrap_or_else(|| "Unnamed match".into());
    let mut s = format!("Name: {name}\nMatch ID: {}", m.id);
    if let Some(c) = &m.criteria {
        s.push_str(&format!("\nCriteria: {}", c.for_kevin()));
    }
    s.push_str(&format!("\nIntro: {}", intro_status(m).unwrap_or_else(|| "none yet; call request_intro with this Match ID if the user wants one".into())));
    for (label, v) in [(if m.matched_user_id.is_some() { "They say (not checked)" } else { "Listed as" }, &m.one_liner), ("Sector", &m.sector), ("Stage", &m.stage), ("Country", &m.country), ("Why matched", &m.reasoning), ("Deck", &m.deck_url)] {
        if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
            s.push_str(&format!("\n{label}: {v}"));
        }
    }
    if let Some(note) = crate::company_checks::notes(&state.db, &[m.id]).await.get(&m.id) {
        s.push_str(&format!("\n{note}"));
    }
    s.push_str(&format!("\nMatch page: {}", crate::routes::match_page::url(state, m.id, user_id).await));
    s
}

/// Kevin's intro tool: the same path as the dashboard and the match page
/// (`request_intro_for`), so intros to investors and startups outside metatron
/// work from chat too (2026-12-17; the old tool took only a member's user ID).
/// `match` is a Match ID or a name; `matched_user_id` is still accepted.
async fn request_intro_tool(state: &AppState, user_id: Uuid, role: &str, input: &serde_json::Value) -> String {
    let key = input["match"]
        .as_str()
        .or_else(|| input["matched_user_id"].as_str())
        .or_else(|| input["match_id"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if key.is_empty() {
        return "Not done: say which match (its Match ID or name).".to_string();
    }
    let Ok(matches) = crate::routes::kevin_matches::fetch_kevin_matches_for_user(state, user_id, None).await else {
        return "Not done: couldn't load the user's matches. Try again in a moment.".to_string();
    };
    let found = find_match(state, user_id, &matches, &key).await;
    let Some(m) = found else {
        if connected_name(state, user_id, &key).await {
            return format!("Not done: the user and {key} are already connected; both sides have each other's contact details.");
        }
        return format!("Not done: \"{key}\" isn't one of the user's matches. Use a Match ID from the matches list, or reach_out_to_contact if they're in the user's own list.");
    };
    let name = m.company_name.clone().or(m.firm_name.clone()).unwrap_or_else(|| "this match".to_string());
    if m.intro_accepted_at.is_some() {
        return format!("Not done: the intro to {name} was already accepted earlier; both sides already have each other's contact details by email and on WhatsApp or Telegram.");
    }
    if m.intro_passed_at.is_some() {
        return format!("Not done: {name} already passed on an intro.");
    }
    if m.intro_requested_at.is_some() {
        return format!("Not done: an intro to {name} was already requested and is waiting for their answer.");
    }
    let shared = std::sync::Arc::new(state.clone());
    match crate::routes::kevin_matches::request_intro_for(&shared, user_id, role, m.id).await {
        Ok(v) if v["goes_out"].is_string() => format!(
            "Done: intro to {name} requested. Not sent yet: it goes out on {}, because I emailed them recently and write to them at most once a week. You'll hear back here and by email when they answer.",
            v["goes_out"].as_str().unwrap_or_default()
        ),
        Ok(v) if v["soon"] == true => format!("Done: intro to {name} requested. My email to them goes out in the next few minutes, and you'll hear back here and by email when they answer."),
        Ok(_) => format!("Done: intro to {name} requested. I've emailed them, and you'll hear back here and by email when they answer."),
        Err((_, msg)) => format!("Not done: {msg}"),
    }
}

pub(crate) async fn execute_kevin_tool(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
) -> String {
    let out = run_kevin_tool(state, user_id, user_email, role, tool_name, tool_input).await;
    // Which tool ran and how it went, so a wrong answer can be traced (2026-12-17).
    tracing::info!(
        "kevin tool: user={user_id} tool={tool_name} -> {}",
        out.chars().take(140).collect::<String>().replace('\n', " ")
    );
    out
}

async fn run_kevin_tool(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
) -> String {
    match tool_name {
        "lookup_match" => lookup_match_tool(state, user_id, tool_input).await,

        "request_intro" => request_intro_tool(state, user_id, role, tool_input).await,

        "reach_out_to_contact" => super::reach_out::execute(state, user_id, role, tool_input).await,

        "accept_introduction" | "decline_introduction" => {
            if role != "INVESTOR" {
                return "This action is only available to investors.".to_string();
            }

            let intro_id_str = tool_input["introduction_id"].as_str().unwrap_or("");
            let intro_id: Uuid = match intro_id_str.parse() {
                Ok(id) => id,
                Err(_) => return "Invalid introduction_id.".to_string(),
            };

            let new_status = if tool_name == "accept_introduction" { "accepted" } else { "declined" };

            #[derive(sqlx::FromRow)]
            struct IntroRow {
                startup_user_id: Uuid,
            }
            let intro: Option<IntroRow> = sqlx::query_as(
                "SELECT startup_user_id FROM introductions WHERE id = $1 AND investor_user_id = $2 AND status = 'PENDING'",
            )
            .bind(intro_id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let Some(intro) = intro else {
                return "That introduction request wasn't found, isn't yours to act on, or has already been responded to.".to_string();
            };

            let updated = sqlx::query("UPDATE introductions SET status = $1 WHERE id = $2")
                .bind(new_status)
                .bind(intro_id)
                .execute(&state.db)
                .await;

            if updated.is_err() {
                return "Failed to update the introduction.".to_string();
            }

            #[derive(sqlx::FromRow)]
            struct FounderRow {
                email: String,
            }
            let founder: Option<FounderRow> = sqlx::query_as(
                "SELECT email FROM users WHERE id = $1",
            )
            .bind(intro.startup_user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let investor_name: String = sqlx::query_scalar(
                "SELECT firm_name FROM investor_profiles WHERE user_id = $1",
            )
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .flatten()
            .unwrap_or_else(|| user_email.to_string());

            if let Some(f) = &founder {
                let text = if new_status == "accepted" {
                    format!(
                        "Good news — {investor_name} accepted your intro request on metatron. Their contact: {user_email}. Reach out directly.",
                    )
                } else {
                    format!("{investor_name} passed on your intro request on metatron this time.")
                };
                crate::channel::alert(state, intro.startup_user_id, &text, None).await;

                let subject = if new_status == "accepted" {
                    format!("{investor_name} accepted your intro request")
                } else {
                    format!("Update on your intro request to {investor_name}")
                };
                let html = if new_status == "accepted" {
                    format!(
                        "<p>{investor_name} accepted your introduction request on metatron.</p><p>Their contact: <a href=\"mailto:{user_email}\">{user_email}</a></p><p>Reach out directly to get the conversation going.</p>",
                    )
                } else {
                    format!(
                        "<p>{investor_name} passed on your introduction request on metatron this time.</p><p>Keep building — new matches come in every week.</p>",
                    )
                };
                crate::email::send_tracked_email(
                    &state.http_client,
                    state.resend_api_key.as_deref(),
                    "Kevin <kevin@metatron.id>",
                    &f.email,
                    &subject,
                    &html,
                    &state.db,
                    intro.startup_user_id,
                    "intro_response",
                )
                .await;
            }

            if new_status == "accepted" {
                "Accepted. The founder has been notified and given your contact so they can reach out.".to_string()
            } else {
                "Declined. The founder has been notified.".to_string()
            }
        }

        "email_pitch_deck" => {
            if role != "INVESTOR" {
                return "This action is only available to investors.".to_string();
            }

            let matched_id_str = tool_input["matched_user_id"].as_str().unwrap_or("");
            let matched_id: Uuid = match matched_id_str.parse() {
                Ok(id) => id,
                Err(_) => return "Invalid matched_user_id.".to_string(),
            };

            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM kevin_matches WHERE for_user_id = $1 AND matched_user_id = $2 AND (match_type <> 'own_contact' OR intro_accepted_at IS NOT NULL))",
            )
            .bind(user_id)
            .bind(matched_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);

            if !exists {
                return "This startup is not in your matches.".to_string();
            }

            // Fetch richer company data for the email
            #[derive(sqlx::FromRow)]
            struct PitchEmailData {
                deck_url: Option<String>,
                title: String,
                one_liner: Option<String>,
                sector: Option<String>,
                stage: Option<String>,
                funding_ask: Option<String>,
            }
            let pitch_data: Option<PitchEmailData> = sqlx::query_as(
                r#"SELECT
                     CASE WHEN p.deck_expires_at IS NULL OR p.deck_expires_at > now()
                          THEN p.pitch_deck_url ELSE NULL END AS deck_url,
                     COALESCE(p.company_name, 'this startup') AS title,
                     COALESCE(p.one_liner,
                       (SELECT reasoning FROM kevin_matches
                        WHERE matched_user_id = p.user_id AND for_user_id = $2
                        ORDER BY generated_at DESC
                        LIMIT 1)
                     ) AS one_liner,
                     p.sector,
                     p.stage,
                     (SELECT funding_ask FROM pitches WHERE created_by = p.user_id ORDER BY created_at DESC LIMIT 1) AS funding_ask
                   FROM profiles p
                   WHERE p.user_id = $1"#,
            )
            .bind(matched_id)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let pd = match pitch_data {
                Some(d) => d,
                None => return "This startup has not uploaded a pitch deck yet.".to_string(),
            };
            let deck_url = match pd.deck_url {
                Some(ref u) => u.clone(),
                None => return "This startup's pitch deck has expired.".to_string(),
            };
            // Hidden decks: ask the founder instead of sending the link.
            let can_view: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
                .bind(user_id)
                .bind(matched_id)
                .fetch_one(&state.db)
                .await
                .unwrap_or(false);
            if !can_view {
                return match crate::routes::deck_requests::request_deck(state, user_id, matched_id, None).await {
                    Ok(v) if v["status"] == "declined" => "This founder keeps their deck private and declined to share it.".to_string(),
                    Ok(_) => "This founder keeps their deck private. I've asked them to share it, and you'll hear when they approve.".to_string(),
                    Err((_, m)) => m,
                };
            }
            let deck_url = crate::deck_store::signed_url(state, &deck_url, chrono::Duration::days(30));

            if let Some(resend_key) = &state.resend_api_key {
                let sector_stage = match (&pd.sector, &pd.stage) {
                    (Some(s), Some(st)) => format!("{} · {}", s, st),
                    (Some(s), None) => s.clone(),
                    (None, Some(st)) => st.clone(),
                    _ => String::new(),
                };

                let html = format!(r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<style>@import url('https://fonts.googleapis.com/css2?family=Geist:wght@400;600&family=Geist+Mono&family=Instrument+Serif&display=swap');</style>
</head>
<body style="background:#f6f4ef;margin:0;padding:0;font-family:'Geist',Arial,Helvetica,sans-serif">
  <div style="max-width:560px;margin:0 auto;padding:40px 20px">
    <div style="text-align:center;margin-bottom:32px">
      <img src="https://metatron.id/metatron-logo.png" alt="metatron" height="42" style="display:block;margin:0 auto">
    </div>
    <h1 style="color:#15151a;font-family:&#39;Instrument Serif&#39;,Georgia,&#39;Times New Roman&#39;,serif;font-size:32px;font-weight:400;text-align:center;margin:0 0 4px">Pitch deck ready</h1>
    <p style="color:#66656e;font-size:14px;text-align:center;margin:0 0 28px">Requested by Kevin on your behalf</p>
    <div style="background:#ffffff;border:1px solid #e3dfd6;border-radius:16px;padding:24px;margin-bottom:16px">
      <p style="color:#15151a;font-size:18px;font-weight:600;margin:0 0 4px">{}</p>
      {}
      {}
      {}
      <a href="{}"
         style="display:inline-block;background:#5a4ad4;color:#fff;border-radius:999px;padding:12px 24px;font-size:14px;font-weight:600;text-decoration:none;margin-top:8px">
        View pitch deck
      </a>
    </div>
    <p style="color:#66656e;font-size:12px;text-align:center;margin:24px 0 0;line-height:1.6">
      — The metatron team &nbsp;·&nbsp;
      <a href="https://kevin.metatron.id" style="color:#5a4ad4;text-decoration:none">kevin.metatron.id</a>
    </p>
  </div>
</body>
</html>"#,
                    pd.title,
                    if sector_stage.is_empty() { String::new() } else {
                        format!(r#"<p style="color:#5a4ad4;font-size:12px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;margin:0 0 12px">{}</p>"#, sector_stage)
                    },
                    pd.one_liner.as_deref().map(|s| format!(
                        r#"<p style="color:#3d3c45;font-size:14px;line-height:1.6;margin:0 0 12px">{}</p>"#, s
                    )).unwrap_or_default(),
                    pd.funding_ask.as_deref().map(|s| format!(
                        r#"<p style="color:#66656e;font-size:13px;font-family:'Geist Mono',ui-monospace,Menlo,monospace;margin:0 0 16px">Raising: {}</p>"#, s
                    )).unwrap_or_default(),
                    deck_url,
                );

                let result = state
                    .http_client
                    .post("https://api.resend.com/emails")
                    .header("Authorization", format!("Bearer {resend_key}"))
                    .json(&serde_json::json!({
                        "from": "Kevin AI <kevin@metatron.id>",
                        "to": [user_email],
                        "subject": format!("Pitch deck: {}", pd.title),
                        "html": email::localize_links(&html),
                        "text": format!("Pitch deck for {}:\n\n{}\n\n— Kevin", pd.title, deck_url)
                    }))
                    .send()
                    .await;

                match result {
                    Ok(r) if r.status().is_success() => {
                        format!("Pitch deck for {} sent to {}.", pd.title, user_email)
                    }
                    Ok(r) => {
                        let status = r.status();
                        let body = r.text().await.unwrap_or_default();
                        tracing::error!("Resend error {status}: {body}");
                        "Failed to send pitch deck email. Please try again.".to_string()
                    }
                    Err(e) => {
                        tracing::error!("pitch deck email send failed: {e}");
                        "Failed to send pitch deck email. Please try again.".to_string()
                    }
                }
            } else {
                "Email service not configured.".to_string()
            }
        }

        "search_network" => {
            let (is_basic, is_pro): (bool, bool) = sqlx::query_as(
                "SELECT COALESCE(is_basic, false), COALESCE(is_pro, false) FROM users WHERE id = $1",
            )
            .bind(user_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or((false, false));
            let kind = tool_input["filter"].as_str().unwrap_or("all");
            super::mcp::search_network_for(state, user_id, is_basic, is_pro, tool_input["query"].as_str().unwrap_or(""), kind).await
        }

        "search_web" => {
            let query = tool_input["query"].as_str().unwrap_or("").trim().to_string();
            if query.is_empty() {
                return "Please provide a search query.".to_string();
            }
            search_web(state, user_id, role, &query).await
        }

        "record_feedback" => super::kevin_feedback::record(state, user_id, tool_input).await,

        name @ ("save_readiness" | "find_programmes" | "record_programme") => {
            super::readiness::execute(state, user_id, role, name, tool_input).await.unwrap_or_default()
        }

        name @ ("update_startup_profile" | "update_pitch" | "update_investor_profile" | "update_connector_profile" | "hide_match" | "answer_intro_request") => {
            super::profile_tools::execute(state, user_id, role, name, tool_input).await.unwrap_or_default()
        }

        _ => format!("Unknown tool: {tool_name}"),
    }
}

/// The `search_web` tool: Gemini with Google Search grounding. Returns the
/// grounded answer and up to five source links.
async fn search_web(state: &AppState, user_id: Uuid, role: &str, query: &str) -> String {
    let Some(api_key) = state.ai_api_key.as_deref() else {
        return "Web search unavailable.".to_string();
    };
    let model = state.gemini_model.as_str();
    let prompt = format!(
        "Search the web and answer factually and concisely. Name the specific people, firms or companies you find, with their location and website where relevant.\n\nQuery: {query}"
    );
    let body = serde_json::json!({
        "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
        "tools": [{ "google_search": {} }]
    });
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let response = match state
        .http_client
        .post(&url)
        .query(&[("key", api_key)])
        .json(&body)
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("search_web request failed: {e}");
            return "Web search unavailable right now.".to_string();
        }
    };
    let status = response.status();
    let value: serde_json::Value = match response.json().await {
        Ok(v) => v,
        Err(e) => {
            tracing::error!("search_web json parse failed: {e}");
            return "Web search returned unreadable data.".to_string();
        }
    };
    if !status.is_success() {
        crate::alerts::check_provider_error("gemini", status.as_u16(), &value.to_string());
        tracing::error!("search_web error {status}: {value}");
        return "Web search failed. Try a different query.".to_string();
    }
    let usage = crate::ai::gemini_usage(&value);
    crate::cost::record_llm_usage(
        &state.db,
        Some(user_id),
        Some(role),
        None,
        "kevin_web_search",
        "gemini",
        model,
        usage.input_tokens,
        usage.output_tokens,
    )
    .await;

    let content = crate::ai::gemini_text(&value).trim().to_string();
    if content.is_empty() {
        return "No results found for that query.".to_string();
    }

    // Grounding chunks link through a Google redirect, titled with the domain.
    // Follow each redirect once to get the real page; fall back to the domain.
    let chunks: Vec<(String, String)> = value["candidates"][0]["groundingMetadata"]["groundingChunks"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|c| {
                    let uri = c["web"]["uri"].as_str()?.to_string();
                    let title = c["web"]["title"].as_str().unwrap_or("").to_string();
                    Some((uri, title))
                })
                .take(5)
                .collect()
        })
        .unwrap_or_default();
    let no_redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .build();
    let mut tasks = tokio::task::JoinSet::new();
    for (i, (uri, title)) in chunks.into_iter().enumerate() {
        let client = no_redirect.as_ref().ok().cloned();
        tasks.spawn(async move {
            let resolved = match client {
                Some(c) => c
                    .get(&uri)
                    .send()
                    .await
                    .ok()
                    .and_then(|r| r.headers().get(reqwest::header::LOCATION)?.to_str().ok().map(str::to_string))
                    .filter(|u| u.starts_with("http")),
                None => None,
            };
            let link = resolved.or_else(|| (!title.is_empty()).then(|| format!("https://{title}")));
            (i, link)
        });
    }
    let mut links: Vec<(usize, String)> = Vec::new();
    while let Some(Ok((i, Some(link)))) = tasks.join_next().await {
        links.push((i, link));
    }
    links.sort_by_key(|(i, _)| *i);
    let mut seen = std::collections::HashSet::new();
    let sources: Vec<String> = links
        .into_iter()
        .filter(|(_, l)| seen.insert(l.clone()))
        .map(|(_, l)| format!("- {l}"))
        .collect();

    if sources.is_empty() {
        content
    } else {
        format!("{content}\n\nSources:\n{}", sources.join("\n"))
    }
}

/// Model calls per reply: tool rounds plus a final answer. Requesting several
/// intros at once needs more than the old 4.
const TOOL_ROUNDS: usize = 6;

async fn run_kevin_with_tools_gemini(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    system: &str,
    initial_messages: &[serde_json::Value],
    api_key: &str,
    model: &str,
    force_tool: Option<&str>,
) -> (String, Vec<crate::kevin_context::ContextRow>, crate::ai::TokenUsage) {
    // `initial_messages` already arrives in Gemini-native {role, parts} shape
    // (built by kevin_context::to_gemini) — used as-is, not re-derived.
    let mut contents: Vec<serde_json::Value> = initial_messages.to_vec();
    let mut new_rows: Vec<crate::kevin_context::ContextRow> = Vec::new();
    // Each loop iteration is a fully separate, fully-billed API call that
    // resends the whole growing context — summing every iteration's
    // reported usage is the correct total spend for this turn, not double
    // counting.
    let mut usage = crate::ai::TokenUsage::default();

    let tools = kevin_tools_for_gemini(role);
    // Text the model writes alongside a tool call, kept for the final reply.
    let mut said = String::new();
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
    );

    for turn in 0..TOOL_ROUNDS {
        let mut body = serde_json::json!({
            "system_instruction": { "parts": [{ "text": system }] },
            "tools": tools,
            "contents": contents
        });
        if let (0, Some(name)) = (turn, force_tool) {
            body["tool_config"] = serde_json::json!({
                "function_calling_config": { "mode": "ANY", "allowed_function_names": [name] }
            });
        }
        // Last round: no more tools, so Kevin reports what he did instead
        // of the user getting an error.
        if turn == TOOL_ROUNDS - 1 {
            body["tool_config"] = serde_json::json!({ "function_calling_config": { "mode": "NONE" } });
        }

        let response = match state
            .http_client
            .post(&url)
            .query(&[("key", api_key)])
            .json(&body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::error!("gemini tool call request failed: {e}");
                return ("Kevin is temporarily unavailable.".to_string(), new_rows, usage);
            }
        };

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            crate::alerts::check_provider_error("gemini", status.as_u16(), &text);
            tracing::error!("gemini tool call error {status}: {text}");
            return ("Kevin is temporarily unavailable.".to_string(), new_rows, usage);
        }

        let value: serde_json::Value = match response.json().await {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("gemini tool call json parse failed: {e}");
                return ("Kevin is temporarily unavailable.".to_string(), new_rows, usage);
            }
        };

        let call_usage = crate::ai::gemini_usage(&value);
        usage.input_tokens += call_usage.input_tokens;
        usage.output_tokens += call_usage.output_tokens;

        let parts = value["candidates"][0]["content"]["parts"]
            .as_array()
            .cloned()
            .unwrap_or_default();

        let function_calls: Vec<&serde_json::Value> = parts
            .iter()
            .filter(|p| p.get("functionCall").is_some())
            .collect();

        // Gemini 3 can split one reply over several text parts.
        let text = crate::ai::gemini_text(&value);
        if function_calls.is_empty() {
            if !text.is_empty() {
                let text = strip_markdown(&text);
                new_rows.push(crate::kevin_context::text_row("assistant", &text));
                return (join_said(&said, text), new_rows, usage);
            }
            return ("Kevin is temporarily unavailable.".to_string(), new_rows, usage);
        }

        if !text.trim().is_empty() {
            said = join_said(&said, strip_markdown(text.trim()));
        }
        // The model's parts go back unchanged: Gemini 3 needs their thought
        // signatures on the next call of this turn.
        contents.push(serde_json::json!({
            "role": "model",
            "parts": parts
        }));
        let blocks = crate::kevin_context::gemini_parts_to_blocks(&parts);
        let call_ids: Vec<String> = blocks
            .iter()
            .filter(|b| b["type"] == "tool_call")
            .map(|b| b["id"].as_str().unwrap_or_default().to_string())
            .collect();
        new_rows.push(crate::kevin_context::ContextRow {
            role: "assistant".to_string(),
            blocks,
        });

        let mut response_parts = Vec::new();
        let mut result_triples = Vec::new();
        for (fc_part, call_id) in function_calls.into_iter().zip(call_ids) {
            let fc = &fc_part["functionCall"];
            let tool_name = fc["name"].as_str().unwrap_or("");
            let tool_input = &fc["args"];
            let result =
                execute_kevin_tool(state, user_id, user_email, role, tool_name, tool_input).await;
            let mut response = serde_json::json!({
                "name": tool_name,
                "response": { "result": result }
            });
            // Gemini 3 matches each result to its call by id.
            if let Some(id) = fc["id"].as_str() {
                response["id"] = serde_json::json!(id);
            }
            response_parts.push(serde_json::json!({ "functionResponse": response }));
            result_triples.push((call_id, tool_name.to_string(), result));
        }

        contents.push(serde_json::json!({
            "role": "user",
            "parts": response_parts
        }));
        new_rows.push(crate::kevin_context::tool_result_row(result_triples));
    }

    ("Sorry, that took more steps than I can do in one go. Ask me again one step at a time.".to_string(), new_rows, usage)
}


/// Earlier text from tool-calling turns, then the final reply.
fn join_said(said: &str, text: String) -> String {
    if said.is_empty() {
        text
    } else if text.trim().is_empty() {
        said.to_string()
    } else {
        format!("{said}

{text}")
    }
}

/// "yes", "sure, go ahead", "ok please do" — a short reply that agrees to
/// something rather than asking anything new.
fn is_short_confirmation(msg: &str) -> bool {
    let cleaned: String = msg
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' { c.to_ascii_lowercase() } else { ' ' })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    // Up to 10 words: "Yes, let's do that what you suggest" is still a yes
    // to whatever Kevin offered, and must reach the tool-capable model
    // (found live 2026-12-08: it went to the cheapest tier, which saved
    // invented pitch text).
    if words.is_empty() || words.len() > 10 {
        return false;
    }
    let phrases = [
        "yes", "yeah", "yep", "yup", "ya", "ja", "sure", "ok", "okay", "please",
        "absolutely", "definitely", "certainly", "proceed", "confirm", "confirmed",
        "do it", "go ahead", "send it", "please do", "let's do it", "lets do it",
        "sounds good", "of course",
    ];
    let joined = words.join(" ");
    phrases.iter().any(|p| joined == *p || joined.starts_with(&format!("{p} ")))
}

/// "I'm pitching Sean at TLcom Capital on Thursday": the user is preparing to
/// meet a named investor or firm. Kevin must look them up first; asked in the
/// prompt alone, Flash-Lite skipped the search (found live 2026-12-08).
fn is_meeting_prep(msg: &str) -> bool {
    let m = msg.to_lowercase();
    let meeting = [
        "pitching", "pitch to", "pitch at", "meeting", "meet with", "meeting with", "call with",
        "speaking to", "speaking with", "talking to", "presenting to", "present to", "intro call",
        "first call", "catch up with", "coffee with",
    ];
    let investorish = [
        "capital", "ventures", "venture", " vc", "partners", "fund", "investor", "angel",
        "family office", "accelerator", "holdings", "invest",
    ];
    meeting.iter().any(|k| m.contains(k)) && investorish.iter().any(|k| m.contains(k))
}

/// Does a message about a meeting say who it's with? "My first investor
/// meeting this week" doesn't: forced to look someone up anyway, Kevin picked
/// the newest connection and prepared for them (2027-01-01).
fn names_someone(msg: &str) -> bool {
    const NOT_A_NAME: &[&str] = &[
        "i", "i'm", "i've", "i'd", "i'll", "kevin", "metatron", "vc", "vcs", "ai", "ceo", "cto", "ok", "zoom", "google", "meet", "teams",
        "series", "seed", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january", "february", "march",
        "april", "may", "june", "july", "august", "september", "october", "november", "december",
    ];
    // What can follow "with" or "pitching" when nobody is named.
    const NOBODY: &[&str] = &[
        "a", "an", "the", "my", "our", "some", "any", "this", "that", "these", "two", "three", "several", "many", "other", "new", "potential",
        "first", "investor", "investors", "angel", "angels", "vc", "vcs", "someone", "them", "him", "her", "it", "you", "me", "us", "to",
        "for", "at", "on", "in", "and", "next", "tomorrow", "today", "tonight", "soon", "is", "how", "what",
    ];
    let mut sentence_start = true;
    let mut before = String::new();
    for raw in msg.split_whitespace() {
        let word = raw.trim_matches(|c: char| !c.is_alphanumeric()).replace('\u{2019}', "'");
        if word.is_empty() {
            continue;
        }
        let low = word.to_lowercase();
        let low = low.strip_suffix("'s").unwrap_or(&low);
        let letter = word.chars().next().is_some_and(char::is_alphabetic);
        if !sentence_start && word.chars().next().is_some_and(char::is_uppercase) && !NOT_A_NAME.contains(&low) {
            return true;
        }
        if letter && matches!(before.as_str(), "with" | "pitching") && !NOBODY.contains(&low) && !NOT_A_NAME.contains(&low) {
            return true;
        }
        before = low.to_string();
        sentence_start = raw.ends_with(['.', '!', '?', ':', '\n']);
    }
    false
}

/// Added instead of `MEETING_PREP_NOTE` when nobody is named.
const MEETING_WHO_NOTE: &str = "The user mentions a meeting or call with an investor in their newest message but doesn't say who it is with. If they said who earlier in this conversation, use that and ignore the rest of this note. Otherwise you don't know: your notes, intros and alerts don't tell you, so never write as if it were with one of them, never describe any investor, and don't search. Answer their question in two or three sentences that hold for any investor and use their own startup. Then end by asking who the meeting is with; if the context lists people they are connected with, offer up to three of those names as a question.";

/// Last thing in every system prompt. In the middle of it, Flash-Lite answered
/// a German question in English after an English conversation (2027-01-01).
/// The same text every time, so prompt caching keeps working.
const LANGUAGE_NOTE: &str = "Language: write your whole reply in the language of the user's newest message, even if this prompt, the earlier conversation and the tool results are in another language. A German question gets a German answer; an English one gets an English answer.";

/// Added to the system prompt when `is_meeting_prep` forces a search_web call.
const MEETING_PREP_NOTE: &str = "The user is preparing to meet or pitch a named investor or firm. You must call search_web for that firm (and the person, if named) before answering. Then tailor everything you write to them: name their focus, stage, region or relevant portfolio companies that the search returned, and connect the user's startup to it in a sentence or two (for example why this firm in particular should care). Say briefly what you found. Never invent facts about the investor; if the search found little, say so. If the context has nothing about the user's own startup yet, give the investor research, then ask for their deck or the key facts before writing the pitch.";

/// "hi", "hey kevin", "good morning" — a message that only says hello.
fn is_greeting(msg: &str) -> bool {
    let cleaned: String = msg
        .chars()
        .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().filter(|w| *w != "kevin").collect();
    let joined = words.join(" ");
    [
        "hi", "hello", "hey", "hiya", "howzit", "yo", "sup", "morning", "afternoon", "evening",
        "good morning", "good afternoon", "good evening", "hi there", "hello there", "hey there",
        "how are you", "how s it going", "hows it going", "what s up", "whats up",
    ]
    .contains(&joined.as_str())
}

/// Money and runway questions that need real arithmetic. Found live
/// 2026-12-11: Haiku answered "what would $500k buy me in months" with
/// "138 months of founder salary" and mixed dollars and euros.
fn needs_reasoning(msg: &str) -> bool {
    const TRIGGERS: [&str; 30] = [
        "runway", "burn rate", "burn ", "how many months", "months of", "valuation",
        "dilution", "dilute", "cap table", "pre-money", "post-money", "premoney", "postmoney",
        "use of funds", "budget", "how much should i raise", "how much to raise", "how much do i need",
        "buy me", "calculate", "work out", "per month", "a month", "equity", "ownership",
        "valuation cap", "unit economics", "break even", "breakeven", "financial model",
    ];
    if TRIGGERS.iter().any(|t| msg.contains(t)) {
        return true;
    }
    // An amount in a question: "$500k", "500k", "1.5m", "2 million", "€300".
    let has_amount = msg.contains('$') || msg.contains('€') || msg.contains('£')
        || msg.contains("million") || msg.contains("thousand")
        || msg.split(|c: char| !c.is_ascii_alphanumeric() && c != '.').any(|w| {
            let w = w.trim_end_matches('.');
            (w.ends_with('k') || w.ends_with('m'))
                && w.len() > 1
                && w[..w.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.')
                && w.chars().next().is_some_and(|c| c.is_ascii_digit())
        });
    has_amount && (msg.contains('?') || msg.contains("how ") || msg.contains("what "))
}

#[derive(Debug, PartialEq)]
enum QueryComplexity {
    Simple,      // Gemini Flash-Lite + tools
    Moderate,    // Haiku + tools          (Pro and Basic)
    Complex,     // Sonnet + tools         (Pro) / Haiku (Basic)
    Reasoning,   // Sonnet + tools (Pro, Basic) / Gemini 3.8 Flash (Free): sums, runway, valuation
    DeepComplex, // Opus + tools           (Pro) / Haiku (Basic)
}

fn classify_query_complexity(message: &str) -> QueryComplexity {
    let msg = message.to_lowercase();
    let len = message.len();

    // Tool-trigger keywords
    let tool_triggers = [
        "request intro", "intro request", "send deck", "email deck",
        "pitch deck", "send pitch", "request an intro", "connect me",
        "make an intro", "intro to",
        // web-search triggers
        "search the web", "find investors", "find me investors", "look for investors",
        "research investors", "who invests", "investors in", "find a vc", "find vc",
        "find funds", "find a fund", "who backs", "who funds", "look up investors",
        "find me a vc", "find me a fund", "who should i talk to", "who should i speak",
        "find startups", "research the market", "look up",
    ];
    // Accept/decline-an-introduction intent, matched as a word combination
    // rather than a fixed phrase — exact substrings like "accept my intro"
    // miss real phrasing ("accept my *pending* introduction request"), and
    // under-matching here is the dangerous direction: it silently drops the
    // message into the Simple/NadirClaw tier, which has no tool-calling
    // capability at all, so Kevin ends up narrating a confident but
    // entirely fake success. Found live: NadirClaw told an investor it had
    // accepted an intro that stayed PENDING in the database the whole time.
    let intro_action_verbs = ["accept", "decline", "approve", "reject", "pass on", "pass"];
    let mentions_intro = msg.contains("intro"); // matches "intro" and "introduction"
    let needs_intro_action_tool =
        mentions_intro && intro_action_verbs.iter().any(|v| msg.contains(v));

    let needs_tools =
        tool_triggers.iter().any(|kw| msg.contains(kw)) || needs_intro_action_tool;

    // Deep analysis keywords — need Opus for Pro
    let deep_triggers = [
        "review my pitch", "review my deck", "review the pitch", "review the deck",
        "review this pitch", "review this deck", "analyse my pitch", "analyze my pitch",
        "analyse my deck", "analyze my deck", "full strategy", "comprehensive",
        "step by step plan", "detailed analysis", "detailed plan", "write my",
        "write an investor", "outreach strategy", "fundraising strategy",
        "investor strategy", "evaluate my", "evaluate the",
    ];
    let needs_opus = len > 400
        || (len > 280 && deep_triggers.iter().any(|kw| msg.contains(kw)));

    // Complex reasoning keywords — need Sonnet for Pro
    let complex_triggers = [
        "strategy", "analyse", "analyze", "advise", "advice",
        "write me", "help me write", "draft", "plan for", "how should i",
        "what should i do", "compare", "evaluate", "outreach",
        // Writing and meeting prep (found live 2026-12-08: "write a pitch for
        // me" and "I'm pitching an investor on Thursday" went to Flash-Lite).
        "write a", "write the", "script", "wording", "rewrite", "pitching",
        "my pitch", "meeting", "prepare", "prep for", "what do you suggest",
        "suggest", "talk about", "investor named", "name is",
        // Frustration: the user is repeating themselves; use the best model.
        "repeating", "same thing", "not what i", "doesn't work", "doesnt work",
        "that's not", "thats not", "i asked", "i just asked", "!!",
        // Found live 2026-12-11: "I just told you 3 times" stayed on Haiku.
        "told you", "times now", "3 times", "three times", "again?",
        "wrong again", "still wrong", "you keep",
    ];
    let needs_sonnet = (len > 180 && !needs_opus)
        || complex_triggers.iter().any(|kw| msg.contains(kw));

    if needs_opus {
        QueryComplexity::DeepComplex
    } else if needs_reasoning(&msg) {
        QueryComplexity::Reasoning
    } else if needs_sonnet || (needs_tools && len > 120) {
        QueryComplexity::Complex
    } else if needs_tools || len > 100 || is_short_confirmation(&msg) {
        // A bare "yes" usually confirms something Kevin just offered to do
        // ("Would you like me to request an intro?"), so it needs the main
        // model and its tools, not the cheapest tier. Found live 2026-10-26:
        // "Yes" went to NadirClaw, which told a founder it had emailed an
        // intro that was never requested.
        QueryComplexity::Moderate
    } else {
        QueryComplexity::Simple
    }
}


async fn run_kevin_anthropic_tool_loop(
    state: &AppState,
    api_key: &str,
    model: &str,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    system: &str,
    messages: Vec<serde_json::Value>,
    force_tool: Option<&str>,
) -> Result<(String, Vec<crate::kevin_context::ContextRow>, crate::ai::TokenUsage), String> {
    // Prompt caching: one marker on the last tool caches the tool list (the
    // same for everyone with this role), and the top-level marker caches the
    // system prompt and conversation so far, so each tool round and the
    // user's next message within 5 minutes read it at a tenth of the price.
    let mut tools = kevin_tools_for_role(role);
    if let Some(last) = tools.as_array_mut().and_then(|t| t.last_mut()) {
        last["cache_control"] = serde_json::json!({ "type": "ephemeral" });
    }
    let mut msgs = messages;
    let mut new_rows: Vec<crate::kevin_context::ContextRow> = Vec::new();
    // Text the model writes alongside a tool call, kept for the final reply.
    let mut said = String::new();
    let mut usage = crate::ai::TokenUsage::default();

    for turn in 0..TOOL_ROUNDS {
        let mut request_body = serde_json::json!({
            "model": model,
            "max_tokens": 2048,
            "system": system,
            "tools": tools,
            "messages": msgs,
            "cache_control": { "type": "ephemeral" }
        });
        if let (0, Some(name)) = (turn, force_tool) {
            request_body["tool_choice"] = serde_json::json!({ "type": "tool", "name": name });
        }
        if turn == TOOL_ROUNDS - 1 {
            request_body["tool_choice"] = serde_json::json!({ "type": "none" });
        }

        let response = match state
            .http_client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&request_body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return Err(format!("anthropic request: {e}")),
        };

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            crate::alerts::check_provider_error("anthropic", status.as_u16(), &text);
            return Err(format!("anthropic {status}: {text}"));
        }

        let value: serde_json::Value = match response.json().await {
            Ok(v) => v,
            Err(e) => return Err(format!("anthropic json: {e}")),
        };

        usage.input_tokens += billed_input_tokens(&value["usage"]);
        usage.output_tokens += value["usage"]["output_tokens"].as_i64().unwrap_or(0) as i32;

        let stop_reason = value["stop_reason"].as_str().unwrap_or("end_turn");

        if stop_reason != "tool_use" {
            if let Some(content) = value["content"].as_array() {
                for block in content {
                    if block["type"].as_str() == Some("text") {
                        let text = strip_markdown(block["text"].as_str().unwrap_or(""));
                        new_rows.push(crate::kevin_context::text_row("assistant", &text));
                        return Ok((join_said(&said, text), new_rows, usage));
                    }
                }
            }
            return Err("no text block in anthropic response".to_string());
        }

        let content = match value["content"].as_array() {
            Some(c) => c.clone(),
            None => return Err("no content array".to_string()),
        };

        for block in &content {
            if let Some(text) = block["text"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                said = join_said(&said, strip_markdown(text));
            }
        }
        msgs.push(serde_json::json!({ "role": "assistant", "content": content }));
        new_rows.push(crate::kevin_context::ContextRow {
            role: "assistant".to_string(),
            blocks: crate::kevin_context::anthropic_content_to_blocks(&content),
        });

        let mut tool_results = Vec::new();
        let mut result_triples = Vec::new();
        for block in &content {
            if block["type"].as_str() == Some("tool_use") {
                let tool_name = block["name"].as_str().unwrap_or("");
                let tool_id   = block["id"].as_str().unwrap_or("");
                let result = execute_kevin_tool(
                    state, user_id, user_email, role, tool_name, &block["input"],
                ).await;
                tool_results.push(serde_json::json!({
                    "type": "tool_result",
                    "tool_use_id": tool_id,
                    "content": result
                }));
                result_triples.push((tool_id.to_string(), tool_name.to_string(), result));
            }
        }
        msgs.push(serde_json::json!({ "role": "user", "content": tool_results }));
        new_rows.push(crate::kevin_context::tool_result_row(result_triples));
    }

    Err("max anthropic tool turns reached".to_string())
}

/// Input tokens priced as uncached input, so costs and AI budgets stay right
/// with prompt caching: cache writes cost 1.25x, cache reads 0.1x.
fn billed_input_tokens(usage: &serde_json::Value) -> i32 {
    let n = |k: &str| usage[k].as_i64().unwrap_or(0) as f64;
    (n("input_tokens") + 1.25 * n("cache_creation_input_tokens") + 0.1 * n("cache_read_input_tokens")).round() as i32
}

/// Rough cost of one Kevin reply per model, to check it still fits in a paid
/// account's AI budget before calling it (dev averages, rounded up).
fn estimated_reply_cost(model: &str) -> f64 {
    match model {
        "claude-opus-4-5-20251101" => 0.15,
        "claude-sonnet-4-6" => 0.05,
        _ => 0.02,
    }
}

/// One model cheaper: Opus → Sonnet → Haiku → none (Flash-Lite).
fn step_down(model: Option<&'static str>) -> Option<&'static str> {
    match model {
        Some("claude-opus-4-5-20251101") => Some("claude-sonnet-4-6"),
        Some("claude-sonnet-4-6") => Some("claude-haiku-4-5-20251001"),
        _ => None,
    }
}

/// The Claude model for a paid account, or None for Gemini: the plan's
/// model for this kind of question, stepped down as the month's AI budget is
/// used, and never one whose estimated cost no longer fits.
fn paid_model(complexity: &QueryComplexity, is_pro: bool, budget: Option<&crate::ai_budget::Budget>) -> Option<&'static str> {
    use crate::ai_budget::Level;
    // Basic (2026-12-12): Gemini for everyday messages and sums (Flash-Lite,
    // and Gemini 3.8 Flash for money/runway); Claude Haiku only for writing,
    // pitch and meeting prep. Pro keeps Claude.
    let mut model = match (is_pro, complexity) {
        (true, QueryComplexity::DeepComplex) => Some("claude-opus-4-5-20251101"),
        (true, QueryComplexity::Complex | QueryComplexity::Reasoning) => Some("claude-sonnet-4-6"),
        (true, _) => Some("claude-haiku-4-5-20251001"),
        (false, QueryComplexity::Complex | QueryComplexity::DeepComplex) => Some("claude-haiku-4-5-20251001"),
        (false, _) => None,
    };
    let Some(b) = budget else { return model };
    match b.level() {
        Level::Full => {}
        Level::StepDown if model.is_some() => model = step_down(model).or(Some("claude-haiku-4-5-20251001")),
        Level::StepDown => {}
        Level::Cheap | Level::Exhausted => return None,
    }
    while let Some(m) = model {
        if b.fits(estimated_reply_cost(m)) {
            break;
        }
        model = step_down(model);
    }
    model
}

pub(crate) async fn run_kevin_with_tools(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    is_pro: bool,
    is_basic: bool,
    system: &str,
    messages: Vec<serde_json::Value>,
    session_id: Option<Uuid>,
    force_tool: Option<&str>,
) -> String {
    let budget = crate::ai_budget::current(state, user_id, is_basic, is_pro).await;
    let system = format!("{system}\n\n{LANGUAGE_NOTE}");
    let reply = run_kevin_routed(
        state, user_id, user_email, role, is_pro, is_basic, &system, messages, session_id, force_tool, budget.as_ref(),
    )
    .await;
    // Once a month, when a paid account's AI budget runs out, say so and
    // point to connecting their own AI.
    if let Some(b) = budget.as_ref().filter(|b| b.level() == crate::ai_budget::Level::Exhausted) {
        if crate::ai_budget::first_exhausted_notice(state, user_id, b).await {
            return format!(
                "{reply}\n\nYou've used this month's Kevin allowance, so I'm on a lighter model until {}. For full answers now, connect your own Claude or ChatGPT: {}",
                crate::ai_budget::renews_on(b),
                crate::ai_budget::connect_link(role)
            );
        }
    }
    reply
}

#[allow(clippy::too_many_arguments)]
async fn run_kevin_routed(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    is_pro: bool,
    is_basic: bool,
    system: &str,
    messages: Vec<serde_json::Value>,
    session_id: Option<Uuid>,
    force_tool: Option<&str>,
    budget: Option<&crate::ai_budget::Budget>,
) -> String {
    // Determine complexity from the last user message
    let last_msg = messages
        .iter()
        .rev()
        .find_map(|m| {
            if m["role"].as_str() == Some("user") {
                m["content"].as_str().map(|s| s.to_string())
            } else {
                None
            }
        })
        .unwrap_or_default();
    let mut complexity = classify_query_complexity(&last_msg);
    // Flash-Lite ignores the intro follow-up instruction on a plain "Hi";
    // the paid tier asks reliably. Only while the user has intros to ask about.
    if complexity == QueryComplexity::Simple && system.contains(crate::routes::kevin_feedback::FOLLOW_UP_HEADING) {
        complexity = QueryComplexity::Moderate;
    }

    // Prefer real persisted context (with actual tool_call/tool_result blocks)
    // over the frontend's flattened text history, when it exists. A session
    // with no persisted rows yet — brand new, or predates this feature —
    // falls back to `messages` exactly as before; nothing to migrate, it
    // just starts accumulating structured context from here on.
    let prior_rows = match session_id {
        Some(sid) => crate::kevin_context::load(state, sid).await,
        None => Vec::new(),
    };
    let using_persisted = !prior_rows.is_empty();

    let seed_rows: Vec<crate::kevin_context::ContextRow> = if using_persisted {
        let mut rows = prior_rows;
        rows.push(crate::kevin_context::text_row("user", &last_msg));
        rows
    } else {
        messages
            .iter()
            .map(|m| {
                let r = if m["role"].as_str() == Some("assistant") { "assistant" } else { "user" };
                crate::kevin_context::text_row(r, m["content"].as_str().unwrap_or(""))
            })
            .collect()
    };
    let new_user_row = crate::kevin_context::text_row("user", &last_msg);

    // Persists exactly the new turn (user message + whatever the successful
    // provider generated) — never the seed, whether it came from prior
    // persisted rows or the flattened fallback — so history never
    // duplicates across requests.
    async fn persist(
        state: &AppState,
        session_id: Option<Uuid>,
        user_id: Uuid,
        new_user_row: &crate::kevin_context::ContextRow,
        new_rows: Vec<crate::kevin_context::ContextRow>,
    ) {
        if let Some(sid) = session_id {
            let mut to_save = vec![new_user_row.clone()];
            to_save.extend(new_rows);
            crate::kevin_context::append(state, sid, user_id, &to_save).await;
        }
    }

    let usage_tier = if is_pro { "pro" } else if is_basic { "basic" } else { "free" };

    // Records which model actually answered + its spend, for the daily
    // usage report (see kevin_learning.rs's sibling usage-report endpoint).
    async fn log_usage(
        state: &AppState,
        user_id: Uuid,
        role: &str,
        tier: &str,
        provider: &str,
        model: &str,
        usage: crate::ai::TokenUsage,
    ) {
        crate::cost::record_llm_usage(
            &state.db,
            Some(user_id),
            Some(role),
            Some(tier),
            "kevin_chat",
            provider,
            model,
            usage.input_tokens,
            usage.output_tokens,
        )
        .await;
    }

    // Tier 0: Gemini Flash-Lite for simple queries, with the same tools as
    // every other tier. This used to go through NadirClaw, which forwarded to
    // the same Flash-Lite model but without tools (so Kevin could only
    // pretend to act) and without its cost being recorded.
    if complexity == QueryComplexity::Simple {
        if let Some(api_key) = &state.ai_api_key {
            const SIMPLE_MODEL: &str = "gemini-3.5-flash-lite";
            let seed = crate::kevin_context::to_gemini(&seed_rows);
            let (reply, new_rows, usage) = run_kevin_with_tools_gemini(
                state, user_id, user_email, role, system, &seed, api_key, SIMPLE_MODEL, force_tool,
            )
            .await;
            log_usage(state, user_id, role, usage_tier, "gemini", SIMPLE_MODEL, usage).await;
            // The loop only ends on its own text after a successful reply.
            if new_rows.last().is_some_and(|r| r.role == "assistant")
                && reply != "Kevin is temporarily unavailable."
            {
                persist(state, session_id, user_id, &new_user_row, new_rows).await;
                return reply;
            }
            tracing::warn!("flash-lite failed, falling back to the paid tier");
        }
    }

    // Paid plans: the model their plan and remaining AI budget allow; None
    // means the budget is (nearly) spent and Flash-Lite answers below.
    let paid = if is_pro || is_basic { paid_model(&complexity, is_pro, budget) } else { None };
    // Claude credit below its warning level: one model cheaper (Haiku stays).
    let paid = if paid.is_some() && crate::spend_console::is_low(&state.db, "claude").await {
        step_down(paid).or(paid)
    } else {
        paid
    };

    // Set when Claude was chosen but failed (e.g. credits ran out): Gemini
    // answers instead, on the stronger Flash model.
    let mut claude_failed = false;

    // ── Pro tier routing ────────────────────────────────────────────────────
    if let (true, Some(model)) = (is_pro, paid) {
        if let Some(anthropic_key) = &state.anthropic_api_key {

            // Claude only. Hermes 4 70B and Kimi K3 (via OpenRouter) were
            // tried first until 2026-10-26: Hermes was removed from
            // OpenRouter, Kimi cost the same as Sonnet, and both failed
            // silently over to Claude whenever the credits ran out.
            let seed = crate::kevin_context::to_anthropic(&seed_rows);
            match run_kevin_anthropic_tool_loop(
                state, anthropic_key, model, user_id, user_email, role, system, seed, force_tool,
            ).await {
                Ok((reply, new_rows, usage)) if !reply.is_empty() => {
                    persist(state, session_id, user_id, &new_user_row, new_rows).await;
                    log_usage(state, user_id, role, usage_tier, "anthropic", model, usage).await;
                    return reply;
                }
                Ok(_) => tracing::warn!("anthropic empty response, falling back to gemini"),
                Err(e) => tracing::error!("anthropic tool loop failed ({e}), falling back to gemini"),
            }
            claude_failed = true;
        }
    }

    // ── Basic tier routing: Haiku with tools; Sonnet for money/runway sums ───
    if let (true, Some(model)) = (is_basic && !is_pro, paid) {
        if let Some(anthropic_key) = &state.anthropic_api_key {
            let seed = crate::kevin_context::to_anthropic(&seed_rows);
            match run_kevin_anthropic_tool_loop(
                state, anthropic_key, model,
                user_id, user_email, role, system, seed, force_tool,
            ).await {
                Ok((reply, new_rows, usage)) if !reply.is_empty() => {
                    persist(state, session_id, user_id, &new_user_row, new_rows).await;
                    log_usage(state, user_id, role, usage_tier, "anthropic", model, usage).await;
                    return reply;
                }
                Ok(_) => tracing::warn!("haiku empty, falling back to gemini"),
                Err(e) => tracing::warn!("haiku failed ({e}), falling back to gemini"),
            }
            claude_failed = true;
        }
    }

    if let Some(api_key) = &state.ai_api_key {
        // Sums and runway questions get the stronger Flash model (Free, and
        // Basic while its AI budget allows), and so does any reply Claude
        // should have given but couldn't.
        let budget_ok = budget.map_or(true, |b| {
            matches!(b.level(), crate::ai_budget::Level::Full | crate::ai_budget::Level::StepDown)
        });
        // Free while the Gemini balance is low: Flash-Lite only.
        let free_saving = !is_pro && !is_basic && crate::spend_console::is_low(&state.db, "gemini").await;
        let model = if claude_failed || (complexity == QueryComplexity::Reasoning && budget_ok && !free_saving) {
            REASONING_GEMINI_MODEL
        } else {
            state.gemini_model.as_str()
        };
        let seed = crate::kevin_context::to_gemini(&seed_rows);
        let (reply, new_rows, usage) = run_kevin_with_tools_gemini(
            state,
            user_id,
            user_email,
            role,
            system,
            &seed,
            api_key,
            model,
            force_tool,
        )
        .await;
        persist(state, session_id, user_id, &new_user_row, new_rows).await;
        log_usage(state, user_id, role, usage_tier, "gemini", model, usage).await;
        return reply;
    }

    "Kevin is not configured on this server.".to_string()
}

/// Free accounts' model for money/runway questions (see `needs_reasoning`).
const REASONING_GEMINI_MODEL: &str = "gemini-3.8-flash";

/// Kevin's text as it's sent and saved: no markdown, match links kept short.
fn strip_markdown(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '*' {
            // skip all consecutive asterisks
            while chars.peek() == Some(&'*') {
                chars.next();
            }
            continue;
        }
        if c == '_' && chars.peek() == Some(&'_') {
            chars.next();
            continue;
        }
        if c == '#' {
            // skip # characters at start of content or after newline
            continue;
        }
        result.push(c);
    }
    super::match_page::tidy_links(&without_praise(&without_match_ids(&crate::plan_prices::with_right_prices(&result))))
}

/// Match IDs are for Kevin's tools; the models sometimes copy one from their
/// notes into a reply: "(Match ID: …)", "Their match ID is …, and …".
fn without_match_ids(text: &str) -> String {
    let id_at = |s: &str, from: usize| {
        s[from..].char_indices().map(|(i, _)| from + i).find(|&i| s.get(i..i + 36).is_some_and(|t| t.as_bytes()[8] == b'-' && t.parse::<Uuid>().is_ok()))
    };
    let mut s = text.to_string();
    let mut from = 0;
    while let Some(at) = id_at(&s, from) {
        let label = s[..at].to_ascii_lowercase().rfind("match id");
        let Some(start) = label.filter(|&l| matches!(s[l + 8..at].trim(), "" | ":" | "is" | "is:")) else {
            from = at + 36;
            continue;
        };
        let (mut before, mut after) = (&s[..start], &s[at + 36..]);
        if let (Some(b), Some(a)) = (before.strip_suffix('('), after.strip_prefix(')')) {
            (before, after) = (b.trim_end(), a);
        }
        for word in ["their", "its", "the", "with", "and"] {
            let b = before.trim_end_matches(' ');
            if b.len() >= word.len() && b.is_char_boundary(b.len() - word.len()) && b[b.len() - word.len()..].eq_ignore_ascii_case(word) {
                before = &b[..b.len() - word.len()];
            }
        }
        let kept = before.trim_end_matches(' ');
        let new_sentence = kept.is_empty() || kept.ends_with(['.', '!', '?', '\n']);
        let mut rest = after.to_string();
        if new_sentence {
            // The rest of the sentence stands by itself.
            let tail = [", and ", " and ", ", ", ". ", ".", "\n"].iter().find_map(|x| after.strip_prefix(x)).unwrap_or(after).trim_start_matches(' ');
            let mut c = tail.chars();
            rest = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
        }
        let head = if new_sentence { before } else { kept.trim_end_matches(',') };
        from = head.len();
        s = format!("{head}{rest}");
    }
    s.trim_end().to_string()
}

/// "A strong match" is a match: how well people fit is told by the criteria
/// they meet. The models keep praising a match however the prompt forbids it.
fn without_praise(text: &str) -> String {
    const PRAISE: &[&str] = &["strong", "stronger", "strongest", "solid", "great", "perfect", "excellent", "ideal", "good", "better", "promising", "near-perfect"];
    const FIT: &[&str] = &["match", "matches", "fit", "fits"];
    let mut words: Vec<(usize, &str)> = Vec::new();
    for w in text.split(|c: char| !c.is_ascii_alphabetic() && c != '-').filter(|w| !w.is_empty()) {
        words.push((w.as_ptr() as usize - text.as_ptr() as usize, w));
    }
    let is = |i: usize, list: &[&str]| words.get(i).is_some_and(|(_, w)| list.contains(&w.to_ascii_lowercase().as_str()));
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (i, &(at, w)) in words.iter().enumerate() {
        // "strong match", "strong adjacent matches"; not "strong match
        // alerts", a plan feature.
        let fit = if is(i + 1, FIT) { i + 1 } else { i + 2 };
        let about_fit = is(fit, FIT) && (fit == i + 1 || is(i + 1, &["adjacent"])) && !is(fit + 1, &["alert", "alerts"]);
        if !is(i, PRAISE) || !about_fit || text[at + w.len()..words[i + 1].0] != *" " {
            continue;
        }
        out.push_str(&text[from..at]);
        // "an excellent fit" becomes "a fit", "Perfect fits" becomes "Fits".
        if i > 0 && is(i - 1, &["an"]) && out.ends_with("n ") {
            out.truncate(out.len() - 2);
            out.push(' ');
        }
        from = words[i + 1].0;
        if w.starts_with(|c: char| c.is_ascii_uppercase()) {
            out.push_str(&text[from..from + 1].to_ascii_uppercase());
            from += 1;
        }
    }
    out + &text[from..]
}

pub(crate) fn format_check_size(n: i64) -> String {
    if n >= 1_000_000 {
        format!("{}M", n / 1_000_000)
    } else if n >= 1_000 {
        format!("{}K", n / 1_000)
    } else {
        n.to_string()
    }
}

#[cfg(test)]
mod break_tests {
    #[test]
    fn says_how_long_ago() {
        for (gap, said) in [
            (chrono::Duration::minutes(10), "about an hour ago"),
            (chrono::Duration::hours(7), "about 7 hours ago"),
            (chrono::Duration::hours(69), "about 2 days ago"),
        ] {
            assert!(super::back_after_a_break_note(gap).contains(said), "{said}");
        }
    }
}

#[cfg(test)]
mod match_id_tests {
    #[test]
    fn a_match_is_not_praised() {
        for (said, sent) in [
            ("so it's a solid match for ProTest Dynamics.", "so it's a match for ProTest Dynamics."),
            ("You have 10 strong matches at seed stage.", "You have 10 matches at seed stage."),
            ("Rice Park are strong adjacent matches, both seed", "Rice Park are adjacent matches, both seed"),
            ("They are an excellent fit.", "They are a fit."),
            ("Hi.\n\nPerfect fits (all criteria met):\n\nAccel", "Hi.\n\nFits (all criteria met):\n\nAccel"),
            ("Your list (great fits first)", "Your list (fits first)"),
            ("Basic has strong match alerts and strong-match emails.", "Basic has strong match alerts and strong-match emails."),
            ("Your strong traction, $28K MRR, does not fit here. A good question.", "Your strong traction, $28K MRR, does not fit here. A good question."),
        ] {
            assert_eq!(super::without_praise(said), sent);
        }
    }

    #[test]
    fn no_match_ids_in_replies() {
        let id = "99cb23d8-53ce-4d53-b7ad-1761cd2ede79";
        let deck = "https://dev.metatron.id/deck/29d52fc9d3484a7390c67350dd49e711";
        for (said, sent) in [
            (format!("One match: FUSE-AI (Match ID: {id}). They raise."), "One match: FUSE-AI. They raise.".to_string()),
            (format!("They fit. Their match ID is {id}, and you can see their deck at {deck}."), format!("They fit. You can see their deck at {deck}.")),
            (format!("They fit. Their match ID is {id}. Want an intro?"), "They fit. Want an intro?".into()),
            (format!("FUSE-AI, match ID {id}, raises €7M."), "FUSE-AI, raises €7M.".into()),
            (format!("FUSE-AI\n  Match ID: {id}\n  Sector: HealthTech"), "FUSE-AI\n  Sector: HealthTech".into()),
            (format!("The match ID is {id}"), String::new()),
            ("What is a Match ID?".into(), "What is a Match ID?".into()),
            (format!("See {id} for it."), format!("See {id} for it.")),
        ] {
            assert_eq!(super::without_match_ids(&said), sent);
        }
    }
}

#[cfg(test)]
mod reasoning_tests {
    use super::{classify_query_complexity, QueryComplexity};

    #[test]
    fn money_questions_get_reasoning() {
        for m in [
            "Hello Kevin, what did Boardy suggest for my pre-seed and what would 500k buy me in months, 500k US dollars?",
            "how much runway do I get from $300k",
            "What valuation should I set?",
            "if I raise 1.5m how much dilution is that",
        ] {
            assert_eq!(classify_query_complexity(m), QueryComplexity::Reasoning, "{m}");
        }
    }

    #[test]
    fn other_messages_unchanged() {
        assert_eq!(classify_query_complexity("hi"), QueryComplexity::Simple);
        assert_ne!(classify_query_complexity("find me investors in fintech"), QueryComplexity::Reasoning);
        assert_ne!(classify_query_complexity("I have 3 intros this week"), QueryComplexity::Reasoning);
    }

    #[test]
    fn cached_tokens_priced_as_input() {
        let u = serde_json::json!({ "input_tokens": 100, "cache_creation_input_tokens": 1000, "cache_read_input_tokens": 10000 });
        assert_eq!(super::billed_input_tokens(&u), 100 + 1250 + 1000);
        assert_eq!(super::billed_input_tokens(&serde_json::json!({ "input_tokens": 42 })), 42);
    }

    #[test]
    fn basic_uses_gemini_except_writing() {
        use super::paid_model;
        const HAIKU: &str = "claude-haiku-4-5-20251001";
        // Basic: everyday, confirmations and sums go to Gemini (None).
        assert_eq!(paid_model(&QueryComplexity::Simple, false, None), None);
        assert_eq!(paid_model(&QueryComplexity::Moderate, false, None), None);
        assert_eq!(paid_model(&QueryComplexity::Reasoning, false, None), None);
        assert_eq!(paid_model(&QueryComplexity::Complex, false, None), Some(HAIKU));
        // Pro keeps Claude.
        assert_eq!(paid_model(&QueryComplexity::Moderate, true, None), Some(HAIKU));
        assert_eq!(paid_model(&QueryComplexity::Reasoning, true, None), Some("claude-sonnet-4-6"));
    }
}

#[cfg(test)]
mod suggested_tests {
    use super::{last_named, day_and_ago, Connected};

    fn tlcom() -> Connected {
        Connected {
            name: "TLCOM Capital".into(),
            person: Some("Sean Smith".into()),
            they_asked: true,
            accepted_at: chrono::Utc::now(),
            in_matches: false,
        }
    }

    #[test]
    fn accepted_intro_is_found_by_firm_or_person() {
        let c = tlcom();
        for key in ["TLCOM Capital", "tlcom", "Sean Smith", "sean smith from TLCOM Capital"] {
            assert!(c.is_called(key), "{key}");
        }
        for key in ["", " ", "a", "Accel", "MAGIC Fund"] {
            assert!(!c.is_called(key), "{key}");
        }
        assert!(c.describe().starts_with("TLCOM Capital (Sean Smith): connected on "));
        assert!(c.describe().contains("(today)"));
    }

    #[test]
    fn days_carry_the_weekday() {
        let at = "2026-12-08T13:39:19Z".parse().unwrap();
        assert!(day_and_ago(at).starts_with("on Tuesday 8 December 2026 ("));
    }


    // Regression: with its 8 matches used up, Kevin offered one already asked for.
    #[test]
    fn knows_what_it_already_suggested() {
        let r: Vec<String> = ["here are more: magic fund (https://x/m/ab).", "try base10, or salesforce ventures é"].map(String::from).to_vec();
        assert_eq!(last_named(&r, "MAGIC Fund"), Some(0));
        assert_eq!(last_named(&r, "Base10"), Some(1));
        assert_eq!(last_named(&r, "Salesforce"), Some(1));
        assert_eq!(last_named(&r, "Base1"), None);
        assert_eq!(last_named(&r, "Almaz Capital"), None);
        assert_eq!(last_named(&r, " "), None);
    }
}

#[cfg(test)]
mod plan_note_tests {
    use super::plan_note;

    // Regression: a Basic user was told Basic costs $8.99 and to sign up.
    #[test]
    fn every_plan_knows_both_prices() {
        for (basic, pro) in [(false, false), (true, false), (false, true)] {
            let n = plan_note("LINK", "b", "p", basic, pro);
            for (plan, _, euro, dollar) in crate::plan_prices::all() {
                assert!(n.contains(&format!("€{euro}")) && n.contains(&format!("${dollar}")), "{plan}: {n}");
            }
            assert_eq!(n.contains("LINK"), !pro);
            assert_eq!(n.contains("already has Basic"), basic);
        }
    }
}

#[cfg(test)]
mod meeting_prep_tests {
    use super::{is_meeting_prep, names_someone};

    #[test]
    fn knows_when_nobody_is_named() {
        for m in [
            "Hi Kevin, I've got my first investor meeting this week and I'm a bit nervous, how should I open?",
            "I have a call with an angel investor tomorrow",
            "I\u{2019}m pitching to a VC on Thursday. How do I prepare?",
            "meeting with investors next week, any tips?",
        ] {
            assert!(is_meeting_prep(m) && !names_someone(m), "{m}");
        }
        for m in [
            "Hello, Kevin. I'm pitching Sean Smith at TLCOM Capital on Thursday morning. Write me the opening.",
            "meeting with Sequoia partners next week, help me prep",
            "i have an investor meeting with accel tomorrow",
            "pitching sequoia capital on friday",
            "My investor meeting is at Accel's office",
        ] {
            assert!(is_meeting_prep(m) && names_someone(m), "{m}");
        }
    }

    #[test]
    fn detects_named_investor_meetings() {
        assert!(is_meeting_prep("Hello, Kevin. I'm pitching Sean Smith at TLCOM Capital on Thursday morning. Write me the opening."));
        assert!(is_meeting_prep("I have a call with an angel investor tomorrow"));
        assert!(is_meeting_prep("meeting with Sequoia partners next week, help me prep"));
    }

    #[test]
    fn ignores_other_messages() {
        assert!(!is_meeting_prep("Yes, let's continue with those."));
        assert!(!is_meeting_prep("what is my email address?"));
        assert!(!is_meeting_prep("find me investors in fintech"));
    }
}
