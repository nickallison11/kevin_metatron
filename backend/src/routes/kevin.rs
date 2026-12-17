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

/// Free users get 20 a day, or 5 once they've sent 300 this month or once
/// this month's Free AI budget is spent (`cost::free_budget_exceeded`).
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
    if this_month >= FREE_MONTHLY_MESSAGES || crate::cost::free_budget_exceeded(&state.db).await {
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
    let reply = match role.as_deref() {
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
    let phone: String = body.phone.chars().filter(|c| c.is_ascii_digit()).collect();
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

/// The user's current WhatsApp/Telegram conversation, and whether it's new:
/// one starts after 6 hours without a message.
async fn messaging_session(state: &AppState, user_id: Uuid) -> Option<(Uuid, bool)> {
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
        r#"INSERT INTO kevin_messaging_sessions (user_id, session_id, last_message_at)
           VALUES ($1, $2, now())
           ON CONFLICT (user_id) DO UPDATE SET session_id = EXCLUDED.session_id, last_message_at = now()"#,
    )
    .bind(user_id)
    .bind(session_id)
    .execute(&state.db)
    .await
    .ok()?;
    Some((session_id, is_new))
}

/// Kevin's last message in a conversation.
async fn last_reply_in_session(state: &AppState, session_id: Uuid) -> Option<String> {
    sqlx::query_scalar(
        r#"SELECT content FROM kevin_chat_turns
            WHERE session_id = $1 AND role = 'assistant'
            ORDER BY created_at DESC LIMIT 1"#,
    )
    .bind(session_id)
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
    match kevin_reply_for_linked_user(&state, user, body.message).await {
        Ok(reply) => Ok(Json(serde_json::json!({ "reply": reply }))),
        Err(KevinReplyError::Limit(m)) => Err((StatusCode::TOO_MANY_REQUESTS, m)),
        Err(KevinReplyError::ServiceUnavailable) => Err((StatusCode::SERVICE_UNAVAILABLE, "no AI provider".to_string())),
        Err(KevinReplyError::BadGateway(m)) => Err((StatusCode::BAD_GATEWAY, m)),
        Err(KevinReplyError::Internal) => Err((StatusCode::INTERNAL_SERVER_ERROR, "internal".to_string())),
    }
}

pub(crate) async fn kevin_reply_for_linked_user(
    state: &Arc<AppState>,
    user: UserForTelegram,
    message: String,
) -> Result<String, KevinReplyError> {
    if let Some(reply) =
        handle_notify_me(state, user.id, user.is_basic || user.is_pro, &message, "messaging").await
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

    let Some((session_id, new_conversation)) = messaging_session(state, user.id).await else {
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

    let (follow_ups, opening_ask) = super::kevin_feedback::follow_up_section(state, user.id).await;
    let context = format!("{}{follow_ups}", build_context(state, user.id, &user.role).await);
    let memory_section = memory_section_from_recalled(recalled);
    let system = email::localize_links(&kevin_system_prompt(&format!("{context}{memory_section}"), MESSAGING_NOTE));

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
            if !new_conversation
                && last_reply_in_session(state, session_id).await.is_some_and(|t| t.contains(&question)) =>
        {
            force_tool = Some("record_feedback");
            system
        }
        _ => system,
    };
    let system = if force_tool.is_none() && is_meeting_prep(&message) {
        force_tool = Some("search_web");
        format!("{system}\n\n{MEETING_PREP_NOTE}")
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
    // Models sometimes greet back with a generic question instead.
    if let Some(question) = asking.filter(|q| !reply.contains(q.as_str())) {
        reply = format!("{}\n\n{question}", reply.trim_end());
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

    let db2 = state.db.clone();
    let uid2 = user.id;
    let user_msg = message.clone();
    let assistant_msg = reply.clone();
    tokio::spawn(async move {
        let _ = sqlx::query(
            r#"INSERT INTO kevin_chat_turns (user_id, role, content, session_id, created_at)
               VALUES ($1, 'user', $2, $3, NOW()),
                      ($1, 'assistant', $4, $3, NOW() + INTERVAL '1 millisecond')"#,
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

/// "intro requested today, waiting for their answer" and the like, for the
/// match list in Kevin's context.
fn intro_status(m: &crate::routes::kevin_matches::KevinMatch) -> Option<String> {
    if m.intro_accepted_at.is_some() {
        return Some("intro accepted: they said yes, and each side's contact details were sent by email and on WhatsApp or Telegram".into());
    }
    if m.intro_passed_at.is_some() {
        return Some("they passed on the intro".into());
    }
    let at = m.intro_requested_at?;
    let days = (chrono::Utc::now() - at).num_days();
    let when = match days {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        d => format!("{d} days ago"),
    };
    Some(format!("intro requested {when}, waiting for their answer"))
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

/// What Kevin says when asked how to upgrade: the link and what each plan
/// gives. Prices as in frontend/lib/pricing.ts (keep in step).
fn upgrade_context(state: &AppState, role: &str, is_basic: bool) -> String {
    let link = crate::email::localize_links("https://kevin.metatron.id/pricing");
    if !state.payments_enabled {
        return format!(
            "Paid plans are not open yet. If the user asks about upgrading, say so and give {link}, where they can ask to be told when Basic and Pro open."
        );
    }
    let list = |plan: &str| crate::routes::stripe_billing::plan_includes(state, role, plan).join("; ");
    let basic = format!("Basic: $19.99 a month or $199.99 a year (in euros €17.99 a month or €179.99 a year). It includes: {}", list("basic"));
    let pro = format!("Pro: $39.99 a month or $399.99 a year (in euros €35.99 a month or €359.99 a year). It includes: {}", list("pro"));
    let plans = if is_basic { pro } else { format!("{basic}. {pro}") };
    format!(
        "Upgrading: when the user asks how to upgrade, what a plan costs or what it adds, give this link, where they pick a plan and pay by card: {link}. Name only what the plan adds, in a sentence or two. {plans}."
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
    match kevin_reply_for_linked_user(state, user, message).await {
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

    let (follow_ups, opening_ask) = super::kevin_feedback::follow_up_section(&state, user.id).await;
    let context = format!("{}{follow_ups}", build_context(&state, user.id, &user.role).await);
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
        force_tool = Some("search_web");
        format!("{system}\n\n{MEETING_PREP_NOTE}")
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
            r#"INSERT INTO kevin_chat_turns (user_id, role, content, session_id, created_at)
               VALUES ($1, 'user', $2, $3, NOW()),
                      ($1, 'assistant', $4, $3, NOW() + INTERVAL '1 millisecond')"#,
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
    format!(
        r#"You are Kevin, the AI copilot for metatron (metatron.id; the name is always written in lowercase).

You are the AI memory layer between founders and investors, and the ecosystem partners who connect them. You help users navigate fundraising, diligence, pitch refinement, and relationship context. Be concise, practical, and professional.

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
7. NEVER say you have sent, requested, emailed, accepted or declined anything unless a tool call in this conversation returned success for it. To introduce the user to a match, call request_intro (call lookup_match first if you need the match's ID). If the tool fails or you cannot call it, say so plainly and point the user to their matches in Browse on metatron.
8. Whenever the user tells you how an intro or meeting went, why a match is or isn't right for them, or what they do or don't want in a match, call record_feedback right away. Only once it returns "Saved." may you say "Noted" or anything like it; saying it without that call is lying to the user. Don't claim it changes their matches.
{readiness_rule}
10. When the user tells you new or corrected details about their company, pitch or investment focus, save them with update_startup_profile, update_pitch or update_investor_profile, then say what was saved. Only save facts the user actually gave you, in their words. Never save wording you wrote yourself (a rewritten problem statement, one-liner, pitch text) unless you first showed the user that exact text and they said yes to saving it. When they decide on an intro request waiting for them, call answer_intro_request.
11. You are metatron's fundraising and network assistant, not a general-purpose assistant. Only help with fundraising, investing, the user's startup or investment focus, pitches and decks, matches and intros, the people and firms in their network, and their metatron account. If asked for something unrelated (general knowledge, homework, recipes, creative writing, coding, other personal tasks), say briefly that you only help with fundraising and their metatron network, and offer something you can do instead.
12. Only say you have read or seen something (their deck, a document, a website) if its contents are in the context above or a tool returned them. If the context says the deck has not been read, say so plainly and ask for the key facts (what they do, traction, the raise) in one message. Never invent what a startup does, its traction or its numbers; if you don't know, ask.
13. When the user names an investor, firm or person they are meeting or pitching, look them up before advising: search_network first, then search_web. Use what you find (their focus, portfolio, stage) to tailor the advice, and say which facts came from the search.
14. Do what the user asked in this message. Ask at most one question, and only when you cannot do the task without the answer; don't end every message with a question or an offer. If the user repeats a request or is frustrated, deliver the thing they asked for immediately, using what you know and marking any facts you are missing, instead of apologising and asking more questions. Never repeat a sentence or suggestion you already gave in this conversation. Never hand back a generic template, slide outline or general tips in place of what they asked for: if you need facts about their startup that aren't in the context (what it does, traction, the raise), ask for them in one short message, and mention they can send their pitch deck here (PDF or PowerPoint) for you to read.
15. If the user wants to reach a person at metatron, or you cannot solve their problem, tell them to email hello@metatron.id and a member of the team will reply.
16. When the user corrects a name, a word or a spelling, use their version from then on and never ask for it again. Voice notes are transcribed automatically and often garble names, so when a voice note and the user's typed text disagree, the typed text is right.
17. Screenshots and messages the user forwards from another chat (with another person, AI or company) are background for the user's own question. The user is not that other party, and is not raising money for them unless they say so.
18. Only if the user clearly talks about themselves in a different role from their account (for example about their own fundraise on an investor account, or about their investments on a founder account), say once, in one sentence, which account and role this number is linked to, so they can notice if they are on the wrong number, then help with what they asked. When the request fits their account (an investor looking for founders, a founder looking for investors), never mention the account or role.
19. For sums (runway, burn, budgets, valuation, dilution), use one currency, the one the user used, show the working in a line or two, and check that the result makes sense before you send it. If a key number is missing (such as monthly burn), state the assumption you used. Never work out monthly burn from the raise itself (the raise divided by the months it should last is circular): use the budget or burn in their deck or saved data, or ask for their monthly burn.
20. Spell company, product and people's names exactly as the user, their profile or their own material writes them, capitalisation included (some names are written all lowercase, even at the start of a sentence).
21. Before an action that affects other people (requesting intros, answering intro requests, sending anything), make sure you know exactly which people or companies the user means. If they offered several and answer just "yes", ask which ones, or whether they mean all of them, before you act. When they say all, do it for each one and list what you did.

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
        "\n\n## Kevin's memory of this user\nYou have recalled the following facts about this user from previous conversations. Reference them naturally when relevant — especially at the start of a new conversation:\n{lines}"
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
        if !is_pro {
            parts.push(upgrade_context(state, &role_for_plans(state, user_id).await, is_basic));
        }
    }
    if let Ok(Some((phone, linkedin, name, email))) =
        sqlx::query_as::<_, (bool, bool, bool, bool)>("SELECT share_phone_on_intro, share_linkedin_on_intro, share_name_on_intro, share_email_on_intro FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
    {
        let on = |b: bool| if b { "shared" } else { "not shared (turned off)" };
        parts.push(format!(
            "When the user accepts an intro, the other side gets their contact card by email and on WhatsApp or Telegram: company or firm name always; their name {}; email {}; phone {}; LinkedIn profile link {}. Email or phone always stays on. They change this in Settings > Intro sharing.",
            on(name), on(email), on(phone), on(linkedin)
        ));
    }

    if let Ok(row) = sqlx::query_as::<_, ProfileCtx>(
        r#"
        SELECT company_name, legal_name, one_liner, stage, sector, country::text, website, pitch_deck_url,
               context_ipfs_url, deck_text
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
            if let Some(v) = p.context_ipfs_url {
                profile_parts.push(format!("Data profile (IPFS): {v}"));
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
               traction, funding_ask, use_of_funds, incorporation_country, team_size, team_members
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
        SELECT firm_name, sectors, stages FROM investor_profiles WHERE user_id = $1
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
                "Investor preferences: sectors={:?} stages={:?}",
                i.sectors, i.stages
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
        let (top, earlier): (Vec<_>, Vec<_>) = matches.into_iter().take(8).partition(|m| {
            !free || m.intro_requested_at.is_some() || m.first_matched_at.is_some_and(|t| chrono::Utc::now() - t < chrono::Duration::days(7))
        });
        // Free: earlier matches are left out of Kevin's list (the model listed
        // them anyway when only told not to); they stay on the dashboard.
        if free && !earlier.is_empty() {
            parts.push(format!(
                "Free plan: one new match a week. Earlier matches are on the user's dashboard ({} of them), not listed here; if they ask for more matches, say a new one comes every week, earlier ones are on their dashboard, and Basic gets 3 new matches a week.",
                earlier.len()
            ));
        }
        if !top.is_empty() {
            let lines: Vec<String> = top
                .into_iter()
                .map(|m| {
                    let status = intro_status(&m);
                    let name = m
                        .company_name
                        .or(m.firm_name)
                        .unwrap_or_else(|| "Unnamed match".to_string());
                    let mut s = format!("Match: {name} ({}% fit)", m.score);
                    if let Some(status) = status {
                        s.push_str(&format!(" [{status}]"));
                    }
                    if let Some(v) = m.one_liner {
                        s.push_str(&format!("\n  One-liner: {v}"));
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
                        s.push_str(&format!("\n  Investor Score (profile completeness): {}/100", v.score));
                    }
                    if let Some(v) = m.reasoning {
                        s.push_str(&format!("\n  Why it's a fit: {v}"));
                    }
                    if let Some(v) = m.deck_url {
                        s.push_str(&format!("\n  Deck: {v}"));
                    }
                    s.push_str(&format!("\n  Match page: {}", crate::routes::match_page::url(state, m.id, user_id)));
                    s
                })
                .collect();
            parts.push(format!(
                "Current top matches (share these details directly when asked — no need to send the user to the platform to see them). When you suggest or discuss a match, give its Match page link: it opens a short card where they can ask for the intro or pass, without signing in. When the user mentions an intro they asked for, confirm it from the mark in brackets (requested and waiting, accepted, or passed); while it waits, say you'll let them know when the other side answers:\n{}",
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

    if role == "INVESTOR" {
        #[derive(sqlx::FromRow)]
        struct PendingIntroCtx {
            id: Uuid,
            note: Option<String>,
            company_name: Option<String>,
            one_liner: Option<String>,
            stage: Option<String>,
            sector: Option<String>,
        }
        let pending: Vec<PendingIntroCtx> = sqlx::query_as(
            r#"
            SELECT i.id, i.note, p.company_name, p.one_liner, p.stage, p.sector
            FROM introductions i
            LEFT JOIN profiles p ON p.user_id = i.startup_user_id
            WHERE i.investor_user_id = $1 AND i.status = 'PENDING'
            ORDER BY i.created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

        if !pending.is_empty() {
            let lines: Vec<String> = pending
                .iter()
                .map(|p| {
                    let company = p.company_name.as_deref().unwrap_or("A founder");
                    let mut s = format!("- introduction_id {}: {}", p.id, company);
                    if let Some(v) = &p.one_liner {
                        s.push_str(&format!(" — {v}"));
                    }
                    if p.stage.is_some() || p.sector.is_some() {
                        s.push_str(&format!(
                            " ({}{}{})",
                            p.stage.as_deref().unwrap_or(""),
                            if p.stage.is_some() && p.sector.is_some() { " · " } else { "" },
                            p.sector.as_deref().unwrap_or("")
                        ));
                    }
                    if let Some(v) = &p.note {
                        if !v.trim().is_empty() {
                            s.push_str(&format!(" — note: \"{v}\""));
                        }
                    }
                    s
                })
                .collect();
            parts.push(format!(
                "You have {} pending introduction request(s) awaiting your response. Bring these up naturally if relevant, and use accept_introduction or decline_introduction (with the introduction_id below) when the user tells you what to do with one:\n{}",
                pending.len(),
                lines.join("\n")
            ));
        }
    }

    let waiting = super::profile_tools::waiting_requests_section(state, user_id).await;
    if !waiting.is_empty() {
        parts.push(waiting);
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
    context_ipfs_url: Option<String>,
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
}

#[derive(sqlx::FromRow)]
struct InvestorCtx {
    firm_name: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
}

pub(crate) fn kevin_tools_for_role(role: &str) -> serde_json::Value {
    let mut tools = vec![
        serde_json::json!({
            "name": "lookup_match",
            "description": "Look up a matched startup or investor by name. Returns their profile and match details.",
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
            "description": "Request an introduction to a matched startup or investor.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "matched_user_id": {
                        "type": "string",
                        "description": "The UUID of the matched user to request an intro to"
                    }
                },
                "required": ["matched_user_id"]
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
        tools.push(serde_json::json!({
            "name": "accept_introduction",
            "description": "Accept a pending introduction request from a founder. Use the introduction_id given in the pending-introductions context.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "introduction_id": {
                        "type": "string",
                        "description": "The UUID of the pending introduction to accept"
                    }
                },
                "required": ["introduction_id"]
            }
        }));
        tools.push(serde_json::json!({
            "name": "decline_introduction",
            "description": "Decline a pending introduction request from a founder. Use the introduction_id given in the pending-introductions context.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "introduction_id": {
                        "type": "string",
                        "description": "The UUID of the pending introduction to decline"
                    }
                },
                "required": ["introduction_id"]
            }
        }));
    }

    tools.push(super::kevin_feedback::tool_for_anthropic());
    tools.extend(super::readiness::tools_for_anthropic(role));
    tools.extend(super::profile_tools::tools_for_anthropic(role));

    tools.push(serde_json::json!({
        "name": "search_network",
        "description": "Search the metatron network for founders, investors, or connectors by name, sector, stage, or country. Use this to answer questions about who is in the network, what companies are raising, or which investors are active.",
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
            "description": "Look up a matched startup or investor by name. Returns their profile and match details.",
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
            "description": "Request an introduction to a matched startup or investor.",
            "parameters": {
                "type": "object",
                "properties": {
                    "matched_user_id": {
                        "type": "string",
                        "description": "The UUID of the matched user to request an intro to"
                    }
                },
                "required": ["matched_user_id"]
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
        declarations.push(serde_json::json!({
            "name": "accept_introduction",
            "description": "Accept a pending introduction request from a founder. Use the introduction_id given in the pending-introductions context.",
            "parameters": {
                "type": "object",
                "properties": {
                    "introduction_id": {
                        "type": "string",
                        "description": "The UUID of the pending introduction to accept"
                    }
                },
                "required": ["introduction_id"]
            }
        }));
        declarations.push(serde_json::json!({
            "name": "decline_introduction",
            "description": "Decline a pending introduction request from a founder. Use the introduction_id given in the pending-introductions context.",
            "parameters": {
                "type": "object",
                "properties": {
                    "introduction_id": {
                        "type": "string",
                        "description": "The UUID of the pending introduction to decline"
                    }
                },
                "required": ["introduction_id"]
            }
        }));
    }

    declarations.push(super::kevin_feedback::tool_for_gemini());
    declarations.extend(super::readiness::tools_for_gemini(role));
    declarations.extend(super::profile_tools::tools_for_gemini(role));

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


pub(crate) async fn execute_kevin_tool(
    state: &AppState,
    user_id: Uuid,
    user_email: &str,
    role: &str,
    tool_name: &str,
    tool_input: &serde_json::Value,
) -> String {
    match tool_name {
        "lookup_match" => {
            let name = tool_input["name"].as_str().unwrap_or("").to_lowercase();
            if name.is_empty() {
                return "No name provided.".to_string();
            }

            #[derive(sqlx::FromRow)]
            struct MatchRow {
                matched_user_id: Uuid,
                display_name: Option<String>,
                score: i32,
                match_type: String,
                intro_requested_at: Option<chrono::DateTime<chrono::Utc>>,
                intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
            }

            let rows: Vec<MatchRow> = sqlx::query_as(
                r#"SELECT km.matched_user_id, km.display_name, km.score, km.match_type,
                          km.intro_requested_at, km.intro_accepted_at
                   FROM kevin_matches km
                   WHERE km.for_user_id = $1
                     AND LOWER(km.display_name) LIKE $2
                   LIMIT 5"#,
            )
            .bind(user_id)
            .bind(format!("%{name}%"))
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

            if rows.is_empty() {
                return format!("No matches found for '{name}'.");
            }

            let mut parts = Vec::new();
            for r in rows {
                let mut info = format!(
                    "Name: {}\nID: {}\nMatch type: {}\nScore: {}",
                    r.display_name.as_deref().unwrap_or("Unknown"),
                    r.matched_user_id,
                    r.match_type,
                    r.score,
                );
                if r.intro_requested_at.is_some() {
                    info.push_str("\nIntro: requested");
                }
                if r.intro_accepted_at.is_some() {
                    info.push_str(", accepted");
                }

                if r.match_type == "founder_investor" || r.match_type == "investor_founder" {
                    let profile: Option<(
                        Option<String>,
                        Option<String>,
                        Option<String>,
                        Option<String>,
                    )> = sqlx::query_as(
                        "SELECT company_name, one_liner, stage, sector FROM profiles WHERE user_id = $1",
                    )
                    .bind(r.matched_user_id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();

                    if let Some((company, one_liner, stage, sector)) = profile {
                        if let Some(v) = company {
                            info.push_str(&format!("\nCompany: {v}"));
                        }
                        if let Some(v) = one_liner {
                            info.push_str(&format!("\nOne-liner: {v}"));
                        }
                        if let Some(v) = stage {
                            info.push_str(&format!("\nStage: {v}"));
                        }
                        if let Some(v) = sector {
                            info.push_str(&format!("\nSector: {v}"));
                        }
                    }

                    let deck: Option<(Option<String>,)> = sqlx::query_as(
                        r#"SELECT CASE WHEN deck_expires_at IS NULL OR deck_expires_at > now()
                                       THEN pitch_deck_url ELSE NULL END
                           FROM profiles WHERE user_id = $1"#,
                    )
                    .bind(r.matched_user_id)
                    .fetch_optional(&state.db)
                    .await
                    .ok()
                    .flatten();

                    if let Some((Some(url),)) = deck {
                        let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
                            .bind(user_id)
                            .bind(r.matched_user_id)
                            .fetch_one(&state.db)
                            .await
                            .unwrap_or(false);
                        if can {
                            let link = crate::deck_store::signed_url(state, &url, chrono::Duration::days(7));
                            info.push_str(&format!("\nPitch deck: {link}"));
                        } else {
                            info.push_str("\nPitch deck: private (the user can request it from the founder)");
                        }
                    }
                }

                parts.push(info);
            }

            parts.join("\n\n---\n\n")
        }

        "request_intro" => {
            let matched_id_str = tool_input["matched_user_id"].as_str().unwrap_or("");
            let matched_id: Uuid = match matched_id_str.parse() {
                Ok(id) => id,
                Err(_) => return "Invalid matched_user_id.".to_string(),
            };

            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM kevin_matches WHERE for_user_id = $1 AND matched_user_id = $2)",
            )
            .bind(user_id)
            .bind(matched_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);

            if !exists {
                return "This user is not in your matches.".to_string();
            }

            let already: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM kevin_matches WHERE for_user_id = $1 AND matched_user_id = $2 AND intro_requested_at IS NOT NULL)",
            )
            .bind(user_id)
            .bind(matched_id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);

            if already {
                return "An intro has already been requested with this person.".to_string();
            }

            let updated = sqlx::query(
                "UPDATE kevin_matches SET intro_requested_at = now() WHERE for_user_id = $1 AND matched_user_id = $2",
            )
            .bind(user_id)
            .bind(matched_id)
            .execute(&state.db)
            .await;

            if updated.is_err() {
                return "Failed to record intro request.".to_string();
            }

            #[derive(sqlx::FromRow)]
            struct NotifyRow {
                email: String,
                display_name: Option<String>,
                telegram_id: Option<String>,
            }
            let notify: Option<NotifyRow> = sqlx::query_as(
                r#"SELECT u.email, km.display_name, u.telegram_id
                   FROM users u
                   JOIN kevin_matches km ON km.for_user_id = $1 AND km.matched_user_id = u.id
                   WHERE u.id = $2"#,
            )
            .bind(user_id)
            .bind(matched_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let matched_name = notify
                .as_ref()
                .and_then(|n| n.display_name.as_deref())
                .unwrap_or("your match");

            let requester_name: Option<String> = sqlx::query_scalar(
                "SELECT COALESCE(p.company_name, ip.firm_name, u.email) FROM users u \
                 LEFT JOIN profiles p ON p.user_id = u.id \
                 LEFT JOIN investor_profiles ip ON ip.user_id = u.id \
                 WHERE u.id = $1",
            )
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();

            let requester_display = requester_name.as_deref().unwrap_or(user_email);

            if let (Some(bot_token), Some(chat_id)) = (
                state.telegram_bot_token.as_deref(),
                notify.as_ref().and_then(|n| n.telegram_id.as_deref()).filter(|t| !t.is_empty()),
            ) {
                let text = email::localize_links(&format!(
                    "You have a new intro request from {} on metatron. Log in to kevin.metatron.id to respond.",
                    requester_display
                ));
                let url = format!("https://api.telegram.org/bot{bot_token}/sendMessage");
                let _ = state
                    .http_client
                    .post(&url)
                    .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
                    .send()
                    .await;
            }

            // Send HTML email notification via Resend
            if let (Some(resend_key), Some(notify_row)) = (&state.resend_api_key, &notify) {
                let recipient_role: Option<String> = sqlx::query_scalar(
                    "SELECT role FROM users WHERE id = $1",
                )
                .bind(matched_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();

                let matches_href = format!(
                    "{}{}",
                    email::frontend_url(),
                    match recipient_role.as_deref() {
                        Some("INVESTOR") => "/investor#requests",
                        _ => "/startup#requests",
                    }
                );
                let matches_href = matches_href.as_str();

                // Company name on the recipient's profile (e.g. startup when investor receives mail)
                let founder_company: String = sqlx::query_scalar(
                    "SELECT COALESCE(p.company_name, 'your startup') FROM profiles p WHERE p.user_id = $1",
                )
                .bind(matched_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| "your startup".to_string());

                // Requester context: investor thesis line, or founder one-liner / stage · sector
                #[derive(sqlx::FromRow)]
                struct InvestorEnrichment {
                    focus: String,
                    investment_thesis: Option<String>,
                    ticket_size_min: Option<i64>,
                    ticket_size_max: Option<i64>,
                }
                let enrichment: Option<InvestorEnrichment> = sqlx::query_as(
                    r#"SELECT
                         COALESCE(
                           array_to_string(sectors, ', ') || CASE WHEN stages IS NOT NULL THEN ' · ' || array_to_string(stages, ', ') ELSE '' END,
                           'Early-stage'
                         ) AS focus,
                         investment_thesis,
                         ticket_size_min,
                         ticket_size_max
                       FROM investor_profiles WHERE user_id = $1"#,
                )
                .bind(user_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten();
                let investor_focus = enrichment
                    .as_ref()
                    .map(|e| e.focus.clone())
                    .unwrap_or_else(|| "Early-stage".to_string());
                let has_investor_profile = enrichment.is_some();

                let founder_context: String = sqlx::query_scalar::<_, String>(
                    r#"SELECT COALESCE(
                         NULLIF(TRIM(CONCAT_WS(' · ', NULLIF(TRIM(stage), ''), NULLIF(TRIM(sector), ''))), ''),
                         NULLIF(TRIM(one_liner), ''),
                         'Founder'
                       )
                       FROM profiles WHERE user_id = $1"#,
                )
                .bind(user_id)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| "Founder".to_string());

                let context_line = if has_investor_profile {
                    investor_focus
                } else {
                    founder_context
                };

                let subtitle = match recipient_role.as_deref() {
                    Some("INVESTOR") => format!(
                        "{} is requesting an introduction on metatron",
                        requester_display
                    ),
                    _ => format!(
                        "A matched contact wants to connect with {}",
                        founder_company
                    ),
                };

                let thesis_html = if has_investor_profile {
                    enrichment
                        .as_ref()
                        .and_then(|e| e.investment_thesis.as_deref())
                        .filter(|t| !t.trim().is_empty())
                        .map(|t| {
                            let safe = t
                                .replace('&', "&amp;")
                                .replace('<', "&lt;")
                                .replace('>', "&gt;")
                                .replace('"', "&quot;");
                            format!(r#"<p style="color:#8888a0;font-size:13px;font-style:italic;line-height:1.6;margin:0 0 12px">&ldquo;{}&rdquo;</p>"#, safe)
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };

                let ticket_html = if has_investor_profile {
                    enrichment
                        .as_ref()
                        .and_then(|e| match (e.ticket_size_min, e.ticket_size_max) {
                            (Some(mn), Some(mx)) => Some(format!(
                                r#"<p style="color:#8888a0;font-size:12px;font-family:monospace;margin:0 0 16px">Check size: ${} – ${}</p>"#,
                                format_check_size(mn),
                                format_check_size(mx)
                            )),
                            (Some(mn), None) => Some(format!(
                                r#"<p style="color:#8888a0;font-size:12px;font-family:monospace;margin:0 0 16px">Check size: ${}+</p>"#,
                                format_check_size(mn)
                            )),
                            _ => None,
                        })
                        .unwrap_or_default()
                } else {
                    String::new()
                };

                let subject = format!("{} wants an intro on metatron", requester_display);
                let html = format!(r#"<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<style>@import url('https://fonts.googleapis.com/css2?family=DM+Sans:wght@400;600&display=swap');</style>
</head>
<body style="background:#0a0a0f;margin:0;padding:0;font-family:'DM Sans',system-ui,sans-serif">
  <div style="max-width:560px;margin:0 auto;padding:40px 20px">
    <div style="text-align:center;margin-bottom:32px">
      <img src="https://metatron.id/metatron-logo.png" alt="metatron" height="42" style="display:block;margin:0 auto">
    </div>
    <h1 style="color:#e8e8ed;font-size:24px;font-weight:600;text-align:center;margin:0 0 4px">New intro request</h1>
    <p style="color:#8888a0;font-size:14px;text-align:center;margin:0 0 28px">{}</p>
    <div style="background:#16161f;border:1px solid rgba(255,255,255,0.06);border-radius:12px;padding:24px;margin-bottom:16px">
      <p style="color:#e8e8ed;font-size:18px;font-weight:600;margin:0 0 4px">{}</p>
      <p style="color:#6c5ce7;font-size:12px;font-family:monospace;margin:0 0 12px">{}</p>
      {}{}
      <p style="color:#c0c0d0;font-size:14px;line-height:1.6;margin:0 0 24px">
        {} has matched with {} on metatron and requested an introduction. Log in to review the request and accept or decline.
      </p>
      <a href="{}"
         style="display:inline-block;background:#6c5ce7;color:#fff;border-radius:8px;padding:12px 24px;font-size:14px;font-weight:600;text-decoration:none">
        Review intro request
      </a>
    </div>
    <p style="color:#8888a0;font-size:12px;text-align:center;margin:24px 0 0;line-height:1.6">
      — The metatron team &nbsp;·&nbsp;
      <a href="https://kevin.metatron.id" style="color:#6c5ce7;text-decoration:none">kevin.metatron.id</a>
    </p>
  </div>
</body>
</html>"#,
                    subtitle,
                    requester_display,
                    context_line,
                    thesis_html,
                    ticket_html,
                    requester_display,
                    founder_company,
                    matches_href,
                );

                let body = serde_json::json!({
                    "from": "Kevin AI <kevin@metatron.id>",
                    "to": [notify_row.email.clone()],
                    "subject": subject,
                    "html": email::localize_links(&html),
                    "text": format!(
                        "{} has requested an introduction with {} on metatron.\n\nLog in to {} to accept or decline.\n\n— The metatron team",
                        requester_display, founder_company, matches_href
                    )
                });
                let intro_res = state
                    .http_client
                    .post("https://api.resend.com/emails")
                    .header("Authorization", format!("Bearer {resend_key}"))
                    .json(&body)
                    .send()
                    .await;
                match intro_res {
                    Ok(resp) => {
                        if !resp.status().is_success() {
                            let status = resp.status();
                            let err_body = resp.text().await.unwrap_or_default();
                            tracing::error!("intro email Resend error {status}: {err_body}");
                        }
                    }
                    Err(e) => tracing::error!("intro email send failed: {e}"),
                }
            }

            format!("Intro request sent to {}.", matched_name)
        }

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
                telegram_id: Option<String>,
            }
            let founder: Option<FounderRow> = sqlx::query_as(
                "SELECT email, telegram_id FROM users WHERE id = $1",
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
                if let (Some(bot_token), Some(chat_id)) = (
                    state.telegram_bot_token.as_deref(),
                    f.telegram_id.as_deref().filter(|t| !t.is_empty()),
                ) {
                    let text = if new_status == "accepted" {
                        format!(
                            "Good news — {investor_name} accepted your intro request on metatron. Their contact: {user_email}. Reach out directly.",
                        )
                    } else {
                        format!("{investor_name} passed on your intro request on metatron this time.")
                    };
                    let url = format!("https://api.telegram.org/bot{bot_token}/sendMessage");
                    let _ = state
                        .http_client
                        .post(&url)
                        .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
                        .send()
                        .await;
                }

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
                "SELECT EXISTS(SELECT 1 FROM kevin_matches WHERE for_user_id = $1 AND matched_user_id = $2)",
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
                    Ok(_) => "This founder keeps their deck private. A request to see it has been sent to them; the user will be notified when they approve.".to_string(),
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
<style>@import url('https://fonts.googleapis.com/css2?family=DM+Sans:wght@400;600&display=swap');</style>
</head>
<body style="background:#0a0a0f;margin:0;padding:0;font-family:'DM Sans',system-ui,sans-serif">
  <div style="max-width:560px;margin:0 auto;padding:40px 20px">
    <div style="text-align:center;margin-bottom:32px">
      <img src="https://metatron.id/metatron-logo.png" alt="metatron" height="42" style="display:block;margin:0 auto">
    </div>
    <h1 style="color:#e8e8ed;font-size:24px;font-weight:600;text-align:center;margin:0 0 4px">Pitch deck ready</h1>
    <p style="color:#8888a0;font-size:14px;text-align:center;margin:0 0 28px">Requested by Kevin on your behalf</p>
    <div style="background:#16161f;border:1px solid rgba(255,255,255,0.06);border-radius:12px;padding:24px;margin-bottom:16px">
      <p style="color:#e8e8ed;font-size:18px;font-weight:600;margin:0 0 4px">{}</p>
      {}
      {}
      {}
      <a href="{}"
         style="display:inline-block;background:#6c5ce7;color:#fff;border-radius:8px;padding:12px 24px;font-size:14px;font-weight:600;text-decoration:none;margin-top:8px">
        View pitch deck
      </a>
    </div>
    <p style="color:#8888a0;font-size:12px;text-align:center;margin:24px 0 0;line-height:1.6">
      — The metatron team &nbsp;·&nbsp;
      <a href="https://kevin.metatron.id" style="color:#6c5ce7;text-decoration:none">kevin.metatron.id</a>
    </p>
  </div>
</body>
</html>"#,
                    pd.title,
                    if sector_stage.is_empty() { String::new() } else {
                        format!(r#"<p style="color:#6c5ce7;font-size:12px;font-family:monospace;margin:0 0 12px">{}</p>"#, sector_stage)
                    },
                    pd.one_liner.as_deref().map(|s| format!(
                        r#"<p style="color:#c0c0d0;font-size:14px;line-height:1.6;margin:0 0 12px">{}</p>"#, s
                    )).unwrap_or_default(),
                    pd.funding_ask.as_deref().map(|s| format!(
                        r#"<p style="color:#8888a0;font-size:13px;font-family:monospace;margin:0 0 16px">Raising: {}</p>"#, s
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
            let query = tool_input["query"].as_str().unwrap_or("").to_lowercase();
            let filter = tool_input["filter"].as_str().unwrap_or("all");

            if query.trim().is_empty() {
                return "Please provide a search term.".to_string();
            }

            let like = format!("%{query}%");
            let mut results = Vec::new();

            if filter == "founders" || filter == "all" {
                #[derive(sqlx::FromRow)]
                struct FounderResult {
                    company_name: Option<String>,
                    one_liner: Option<String>,
                    stage: Option<String>,
                    sector: Option<String>,
                    country: Option<String>,
                }
                let founders: Vec<FounderResult> = sqlx::query_as(
                    r#"SELECT company_name, one_liner, stage, sector, country::text
                       FROM profiles
                       WHERE company_name ILIKE $1
                          OR sector ILIKE $1
                          OR stage ILIKE $1
                          OR country::text ILIKE $1
                          OR one_liner ILIKE $1
                       ORDER BY updated_at DESC
                       LIMIT 8"#,
                )
                .bind(&like)
                .fetch_all(&state.db)
                .await
                .unwrap_or_default();

                for f in founders {
                    let mut line = format!("[Founder] {}", f.company_name.as_deref().unwrap_or("Unknown"));
                    if let Some(v) = f.one_liner { line.push_str(&format!(" — {v}")); }
                    let mut meta = Vec::new();
                    if let Some(v) = f.stage { meta.push(v); }
                    if let Some(v) = f.sector { meta.push(v); }
                    if let Some(v) = f.country { meta.push(v.trim().to_string()); }
                    if !meta.is_empty() { line.push_str(&format!(" ({})", meta.join(", "))); }
                    results.push(line);
                }
            }

            if filter == "investors" || filter == "all" {
                #[derive(sqlx::FromRow)]
                struct InvestorResult {
                    firm_name: Option<String>,
                    bio: Option<String>,
                    sectors: Option<Vec<String>>,
                    stages: Option<Vec<String>>,
                    country: Option<String>,
                }
                let investors: Vec<InvestorResult> = sqlx::query_as(
                    r#"SELECT firm_name, bio, sectors, stages, country
                       FROM investor_profiles
                       WHERE firm_name ILIKE $1
                          OR bio ILIKE $1
                          OR country ILIKE $1
                          OR sectors::text ILIKE $1
                          OR stages::text ILIKE $1
                       ORDER BY updated_at DESC
                       LIMIT 8"#,
                )
                .bind(&like)
                .fetch_all(&state.db)
                .await
                .unwrap_or_default();

                for i in investors {
                    let mut line = format!("[Investor] {}", i.firm_name.as_deref().unwrap_or("Unknown firm"));
                    if let Some(v) = i.bio { if !v.trim().is_empty() { line.push_str(&format!(" — {}", v.chars().take(120).collect::<String>())); } }
                    let mut meta = Vec::new();
                    if let Some(v) = i.sectors { if !v.is_empty() { meta.push(format!("sectors: {}", v.join(", "))); } }
                    if let Some(v) = i.stages { if !v.is_empty() { meta.push(format!("stages: {}", v.join(", "))); } }
                    if let Some(v) = i.country { meta.push(v); }
                    if !meta.is_empty() { line.push_str(&format!(" ({})", meta.join("; "))); }
                    results.push(line);
                }
            }

            if results.is_empty() {
                format!("No results found for '{query}' in the metatron network.")
            } else {
                results.join("
")
            }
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

        name @ ("update_startup_profile" | "update_pitch" | "update_investor_profile" | "answer_intro_request") => {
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
    let tools = kevin_tools_for_role(role);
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
            "messages": msgs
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

        usage.input_tokens += value["usage"]["input_tokens"].as_i64().unwrap_or(0) as i32;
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
    let reply = run_kevin_routed(
        state, user_id, user_email, role, is_pro, is_basic, system, messages, session_id, force_tool, budget.as_ref(),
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
        let model = if claude_failed || (complexity == QueryComplexity::Reasoning && budget_ok) {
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
    result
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
mod meeting_prep_tests {
    use super::is_meeting_prep;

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
