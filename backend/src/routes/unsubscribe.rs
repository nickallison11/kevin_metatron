use std::sync::Arc;

use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::Html,
    routing::get,
    Router,
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use uuid::Uuid;

use crate::state::AppState;

type HmacSha256 = Hmac<Sha256>;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(unsubscribe_get).post(unsubscribe_post))
        .route("/contact", get(contact_get).post(contact_post))
}

/// Signed link for someone outside metatron to stop all contact from Kevin.
/// The email is lowercased, hex-encoded and signed, so the link can't be
/// changed to block someone else.
pub fn contact_token(secret: &str, email: &str) -> String {
    let email = email.trim().to_lowercase();
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC key");
    mac.update(format!("contact:{email}").as_bytes());
    format!("{}:{}", hex::encode(email.as_bytes()), hex::encode(mac.finalize().into_bytes()))
}

fn verify_contact_token(secret: &str, token: &str) -> Option<String> {
    let (email_hex, _) = token.split_once(':')?;
    let email = String::from_utf8(hex::decode(email_hex).ok()?).ok()?;
    (contact_token(secret, &email) == token).then_some(email)
}

/// Whether this address asked never to be contacted.
pub async fn is_suppressed(db: &sqlx::PgPool, email: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM contact_suppressions WHERE email = LOWER(TRIM($1)))")
        .bind(email)
        .fetch_one(db)
        .await
        .unwrap_or(false)
}

/// GET only shows a button: mail scanners open links, and that must not
/// block anyone.
async fn contact_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    verify_contact_token(&state.unsubscribe_secret, &q.token).ok_or(StatusCode::BAD_REQUEST)?;
    let token = q.token.replace('"', "");
    Ok(Html(CONTACT_CONFIRM_HTML.replace("{token}", &token)))
}

async fn contact_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    let email = verify_contact_token(&state.unsubscribe_secret, &q.token).ok_or(StatusCode::BAD_REQUEST)?;
    sqlx::query("INSERT INTO contact_suppressions (email) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(&email)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("contact suppression db error: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Html(CONTACT_DONE_HTML.to_string()))
}

pub fn generate_token(secret: &str, user_id: Uuid, email_type: &str) -> String {
    let data = format!("{}:{}", user_id, email_type);
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC key");
    mac.update(data.as_bytes());
    let result = mac.finalize();
    let sig = hex::encode(result.into_bytes());
    format!("{}:{}:{}", user_id, email_type, sig)
}

pub(crate) fn verify_token(secret: &str, token: &str) -> Option<(Uuid, String)> {
    let parts: Vec<&str> = token.splitn(3, ':').collect();
    if parts.len() != 3 {
        return None;
    }
    let user_id = Uuid::parse_str(parts[0]).ok()?;
    let email_type = parts[1];
    let provided_sig = parts[2];

    let data = format!("{}:{}", user_id, email_type);
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC key");
    mac.update(data.as_bytes());

    let expected = hex::encode(mac.finalize().into_bytes());
    if expected != provided_sig {
        return None;
    }
    Some((user_id, email_type.to_string()))
}

#[derive(Deserialize)]
struct UnsubscribeQuery {
    token: String,
}

async fn do_unsubscribe(state: &AppState, token: &str) -> Result<Html<String>, StatusCode> {
    let (user_id, _email_type) = verify_token(&state.unsubscribe_secret, token)
        .ok_or(StatusCode::BAD_REQUEST)?;

    sqlx::query(
        r#"
        INSERT INTO email_preferences (user_id, unsubscribed_all, last_updated)
        VALUES ($1, TRUE, NOW())
        ON CONFLICT (user_id)
        DO UPDATE SET unsubscribed_all = TRUE, last_updated = NOW()
        "#,
    )
    .bind(user_id)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("unsubscribe db error: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Html(UNSUBSCRIBED_HTML.to_string()))
}

async fn unsubscribe_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    do_unsubscribe(&state, &q.token).await
}

async fn unsubscribe_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    do_unsubscribe(&state, &q.token).await
}

const CONTACT_CONFIRM_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Stop introductions — metatron</title>
<style>body{font-family:'DM Sans',system-ui,sans-serif;background:#0a0a0f;color:#e8e8ed;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#16161f;border:1px solid rgba(255,255,255,0.06);border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#8888a0;line-height:1.6}
button{background:#6c5ce7;color:#fff;border:0;border-radius:12px;padding:10px 18px;font:600 14px 'DM Sans',system-ui,sans-serif;cursor:pointer}</style></head>
<body><div class="card"><h1>Stop introductions from Kevin?</h1>
<p>Kevin won't contact you again or suggest you to founders.</p>
<form method="post" action="?token={token}"><button type="submit">Don't contact me again</button></form>
</div></body></html>"#;

const CONTACT_DONE_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Done — metatron</title>
<style>body{font-family:'DM Sans',system-ui,sans-serif;background:#0a0a0f;color:#e8e8ed;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#16161f;border:1px solid rgba(255,255,255,0.06);border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#8888a0;line-height:1.6}</style></head>
<body><div class="card"><h1>Done</h1>
<p>Kevin won't contact you again. To have your details deleted too, email hello@metatron.id.</p>
</div></body></html>"#;

const UNSUBSCRIBED_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Unsubscribed — metatron</title>
<style>body{font-family:'DM Sans',system-ui,sans-serif;background:#0a0a0f;color:#e8e8ed;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#16161f;border:1px solid rgba(255,255,255,0.06);border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#8888a0;line-height:1.6}</style></head>
<body><div class="card"><h1>You've been unsubscribed</h1>
<p>You will no longer receive weekly match emails from metatron. You can re-enable them anytime in your dashboard settings.</p>
</div></body></html>"#;

#[cfg(test)]
mod contact_tests {
    use super::{contact_token, verify_contact_token};

    #[test]
    fn contact_token_round_trip() {
        let t = contact_token("s", " Partner@Fund.com ");
        assert_eq!(verify_contact_token("s", &t).as_deref(), Some("partner@fund.com"));
        assert_eq!(verify_contact_token("other", &t), None);
        let forged = format!("{}:{}", hex::encode("x@y.com"), t.split_once(':').unwrap().1);
        assert_eq!(verify_contact_token("s", &forged), None);
    }
}
