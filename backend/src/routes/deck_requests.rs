//! Deck requests (2026-12-06): an investor or connector asks to see a founder's
//! hidden deck; the founder approves or declines. Approval (or an accepted
//! intro) lets `can_view_deck` open it. `GET /deck-requests/open/:startup`
//! returns a short-lived signed link the browser can open directly.

use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use uuid::Uuid;

use crate::deck_store;
use crate::identity::require_user;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(list_requests).post(create_request))
        .route("/:id/approve", post(approve_request))
        .route("/:id/decline", post(decline_request))
        .route("/open/:startup_user_id", get(open_deck))
        .route("/access/:startup_user_id", get(deck_access))
}

type ApiError = (StatusCode, String);

#[derive(Deserialize)]
struct CreateBody {
    startup_user_id: Uuid,
    message: Option<String>,
}

async fn create_request(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CreateBody>,
) -> Result<Json<JsonValue>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    if user.role.eq_ignore_ascii_case("STARTUP") {
        return Err((StatusCode::FORBIDDEN, "Only investors and connectors can request decks.".into()));
    }
    let r = request_deck(&state, user.id, body.startup_user_id, body.message.as_deref()).await?;
    Ok(Json(r))
}

/// Shared by the web route and Kevin's tool. Returns {status}.
pub(crate) async fn request_deck(
    state: &AppState,
    requester: Uuid,
    startup: Uuid,
    message: Option<&str>,
) -> Result<JsonValue, ApiError> {
    let deck: Option<(Option<String>, bool, Option<String>)> = sqlx::query_as(
        "SELECT p.pitch_deck_url, p.deck_public, p.company_name FROM profiles p \
         JOIN users u ON u.id = p.user_id WHERE p.user_id = $1 AND u.role::text = 'STARTUP'",
    )
    .bind(startup)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;
    let Some((Some(_), _, company)) = deck else {
        return Err((StatusCode::NOT_FOUND, "This founder has no deck on metatron yet.".into()));
    };
    let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
        .bind(requester)
        .bind(startup)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
    if can {
        return Ok(json!({ "status": "approved" }));
    }

    let message = message.map(|m| m.trim().chars().take(500).collect::<String>()).filter(|m| !m.is_empty());
    let prior: Option<String> = sqlx::query_scalar(
        "SELECT status FROM deck_requests WHERE startup_user_id = $1 AND requester_user_id = $2",
    )
    .bind(startup)
    .bind(requester)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;
    match prior.as_deref() {
        Some("pending") => return Ok(json!({ "status": "pending" })),
        // A declined request stays declined; the founder can still share later.
        Some("declined") => return Ok(json!({ "status": "declined" })),
        _ => {}
    }
    sqlx::query(
        "INSERT INTO deck_requests (startup_user_id, requester_user_id, message) VALUES ($1, $2, $3) \
         ON CONFLICT (startup_user_id, requester_user_id) DO NOTHING",
    )
    .bind(startup)
    .bind(requester)
    .bind(&message)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;

    let who = display_name(state, requester).await;
    let note = message.map(|m| format!("\n\nTheir note: {m}")).unwrap_or_default();
    let text = format!(
        "{who} would like to see the {} deck.{note}\n\nShare it or decline on your profile: {}/startup/profile",
        company.unwrap_or_else(|| "your".into()),
        crate::email::frontend_url()
    );
    notify_user(state, startup, "Deck request on metatron", &text).await;
    Ok(json!({ "status": "pending" }))
}

#[derive(Serialize, sqlx::FromRow)]
struct RequestRow {
    id: Uuid,
    startup_user_id: Uuid,
    requester_user_id: Uuid,
    status: String,
    message: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    name: Option<String>,
    firm: Option<String>,
    company_name: Option<String>,
}

/// Founders see requests for their deck; investors/connectors see their own.
async fn list_requests(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<RequestRow>>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    let rows: Vec<RequestRow> = sqlx::query_as(
        r#"
        SELECT r.id, r.startup_user_id, r.requester_user_id, r.status, r.message, r.created_at,
               COALESCE(NULLIF(TRIM(COALESCE(ru.first_name,'') || ' ' || COALESCE(ru.last_name,'')), ''), ru.email) AS name,
               ip.firm_name AS firm,
               p.company_name
        FROM deck_requests r
        JOIN users ru ON ru.id = r.requester_user_id
        LEFT JOIN investor_profiles ip ON ip.user_id = r.requester_user_id
        LEFT JOIN profiles p ON p.user_id = r.startup_user_id
        WHERE r.startup_user_id = $1 OR r.requester_user_id = $1
        ORDER BY (r.status = 'pending') DESC, r.created_at DESC
        LIMIT 200
        "#,
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("deck requests list: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "db error".into())
    })?;
    Ok(Json(rows))
}

async fn approve_request(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<Json<JsonValue>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    decide(&state, user.id, id, true).await
}

async fn decline_request(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<Json<JsonValue>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    decide(&state, user.id, id, false).await
}

/// The founder decides; shared with Kevin's tool.
pub(crate) async fn decide(
    state: &AppState,
    founder: Uuid,
    request_id: Uuid,
    approve: bool,
) -> Result<Json<JsonValue>, ApiError> {
    let status = if approve { "approved" } else { "declined" };
    let row: Option<Uuid> = sqlx::query_scalar(
        "UPDATE deck_requests SET status = $3, decided_at = NOW() \
         WHERE id = $1 AND startup_user_id = $2 RETURNING requester_user_id",
    )
    .bind(request_id)
    .bind(founder)
    .bind(status)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "db error".into()))?;
    let requester = row.ok_or((StatusCode::NOT_FOUND, "Request not found.".to_string()))?;

    if approve {
        let company: Option<String> =
            sqlx::query_scalar("SELECT company_name FROM profiles WHERE user_id = $1")
                .bind(founder)
                .fetch_optional(&state.db)
                .await
                .ok()
                .flatten()
                .flatten();
        let text = format!(
            "{} approved your deck request. Open it on metatron: {}/investor/startups",
            company.unwrap_or_else(|| "The founder".into()),
            crate::email::frontend_url()
        );
        notify_user(state, requester, "Deck request approved", &text).await;
    }
    Ok(Json(json!({ "status": status })))
}

/// A link to the founder's deck the browser can open, or 403 with
/// {can_request} when the viewer has no access yet.
async fn open_deck(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(startup): Path<Uuid>,
) -> Result<Json<JsonValue>, (StatusCode, Json<JsonValue>)> {
    let user = require_user(&state, bearer.token())
        .await
        .map_err(|(c, m)| (c, Json(json!({ "error": m }))))?;
    let url: Option<String> = sqlx::query_scalar("SELECT pitch_deck_url FROM profiles WHERE user_id = $1")
        .bind(startup)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .flatten();
    let Some(url) = url.filter(|u| !u.trim().is_empty()) else {
        return Err((StatusCode::NOT_FOUND, Json(json!({ "error": "No deck." }))));
    };
    let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
        .bind(user.id)
        .bind(startup)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
    if !can {
        let status: Option<String> = sqlx::query_scalar(
            "SELECT status FROM deck_requests WHERE startup_user_id = $1 AND requester_user_id = $2",
        )
        .bind(startup)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "This deck is private.", "can_request": true, "request_status": status })),
        ));
    }
    let _ = sqlx::query("INSERT INTO deck_views (startup_user_id, viewer_user_id) VALUES ($1, $2)")
        .bind(startup)
        .bind(user.id)
        .execute(&state.db)
        .await;
    Ok(Json(json!({ "url": deck_store::signed_url(&state, &url, chrono::Duration::minutes(30)) })))
}

/// Whether the viewer can open a founder's deck, and the state of their
/// request; for the button label. Unlike /open it records no view.
async fn deck_access(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(startup): Path<Uuid>,
) -> Result<Json<JsonValue>, ApiError> {
    let user = require_user(&state, bearer.token()).await?;
    let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
        .bind(user.id)
        .bind(startup)
        .fetch_one(&state.db)
        .await
        .unwrap_or(false);
    let status: Option<String> = sqlx::query_scalar(
        "SELECT status FROM deck_requests WHERE startup_user_id = $1 AND requester_user_id = $2",
    )
    .bind(startup)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    Ok(Json(json!({ "can_view": can, "request_status": status })))
}

async fn display_name(state: &AppState, user_id: Uuid) -> String {
    let r: Option<(Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT NULLIF(TRIM(COALESCE(u.first_name,'') || ' ' || COALESCE(u.last_name,'')), ''), ip.firm_name, u.role::text \
         FROM users u LEFT JOIN investor_profiles ip ON ip.user_id = u.id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    match r {
        Some((Some(n), Some(f), _)) if !f.trim().is_empty() => format!("{n} ({f})"),
        Some((Some(n), _, _)) => n,
        Some((None, Some(f), _)) if !f.trim().is_empty() => format!("An investor at {f}"),
        _ => "An investor".into(),
    }
}

/// Email plus the user's one messaging channel (WhatsApp or Telegram).
pub(crate) async fn notify_user(state: &AppState, user_id: Uuid, subject: &str, text: &str) {
    let r: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT email, telegram_id, whatsapp_number FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let Some((email, tg, wa)) = r else { return };

    let html = format!(
        "<p>{}</p>",
        html_escape(text).replace("\n\n", "</p><p>").replace('\n', "<br>")
    );
    crate::email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        &email,
        subject,
        &html,
    )
    .await;

    if let (Some(tg), Some(token)) = (tg.filter(|s| !s.trim().is_empty()), state.telegram_bot_token.as_deref()) {
        let _ = state
            .http_client
            .post(format!("https://api.telegram.org/bot{token}/sendMessage"))
            .json(&json!({ "chat_id": tg, "text": text }))
            .send()
            .await;
    } else if let (Some(wa), Some(token), Some(phone_id)) = (
        wa.filter(|s| !s.trim().is_empty()),
        state.whatsapp_access_token.as_deref(),
        state.whatsapp_phone_number_id.as_deref(),
    ) {
        let digits: String = wa.chars().filter(|c| c.is_ascii_digit()).collect();
        let _ = state
            .http_client
            .post(format!("https://graph.facebook.com/v18.0/{phone_id}/messages"))
            .bearer_auth(token)
            .json(&json!({
                "messaging_product": "whatsapp",
                "recipient_type": "individual",
                "to": digits,
                "type": "text",
                "text": { "body": text }
            }))
            .send()
            .await;
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
