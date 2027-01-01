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

/// The "Don't contact me again" link for someone outside metatron: a
/// random code saved for their address (one per address, reused), so the
/// link doesn't carry the email and can't be changed to block someone else.
pub async fn contact_block_url(state: &AppState, email: &str) -> Option<String> {
    use rand::RngCore;
    let email = email.trim().to_lowercase();
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token: String = sqlx::query_scalar(
        "INSERT INTO contact_block_tokens (email, token) VALUES ($1, $2)
         ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email
         RETURNING token",
    )
    .bind(&email)
    .bind(hex::encode(bytes))
    .fetch_one(&state.db)
    .await
    .map_err(|e| tracing::warn!("contact block token: {e}"))
    .ok()?;
    Some(format!("{}/unsubscribe/contact?token={token}", state.public_base_url))
}

async fn contact_for_token(db: &sqlx::PgPool, token: &str) -> Option<String> {
    sqlx::query_scalar("SELECT email FROM contact_block_tokens WHERE token = $1")
        .bind(token)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
}

/// Whether this address asked never to be contacted.
pub async fn is_suppressed(db: &sqlx::PgPool, email: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM contact_suppressions WHERE email = LOWER(TRIM($1)))")
        .bind(email)
        .fetch_one(db)
        .await
        .unwrap_or(false)
}

/// Never contact this address again, for anyone. Whoever is waiting for
/// their answer gets a pass.
pub async fn opt_out(db: &sqlx::PgPool, email: &str) -> Result<(), sqlx::Error> {
    let email = email.trim().to_lowercase();
    sqlx::query("INSERT INTO contact_suppressions (email) VALUES ($1) ON CONFLICT DO NOTHING").bind(&email).execute(db).await?;
    sqlx::query(
        r#"UPDATE kevin_matches km SET intro_passed_at = NOW() FROM connector_network_contacts c
            WHERE c.id = km.contact_id AND LOWER(TRIM(c.email)) = $1 AND km.intro_requested_at IS NOT NULL
              AND km.intro_accepted_at IS NULL AND km.intro_passed_at IS NULL"#,
    )
    .bind(&email)
    .execute(db)
    .await?;
    Ok(())
}

/// Both GET pages only show a button: mail scanners open links, and that must not
/// block anyone.
async fn contact_get(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    contact_for_token(&state.db, &q.token).await.ok_or(StatusCode::BAD_REQUEST)?;
    let token: String = q.token.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    Ok(Html(CONTACT_CONFIRM_HTML.replace("{token}", &token)))
}

async fn contact_post(
    State(state): State<Arc<AppState>>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Html<String>, StatusCode> {
    let email = contact_for_token(&state.db, &q.token).await.ok_or(StatusCode::BAD_REQUEST)?;
    opt_out(&state.db, &email).await.map_err(|e| {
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
    // Checked above all else, so the token is safe to put in the page.
    verify_token(&state.unsubscribe_secret, &q.token).ok_or(StatusCode::BAD_REQUEST)?;
    Ok(Html(UNSUBSCRIBE_CONFIRM_HTML.replace("{token}", &q.token)))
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
<style>body{font-family:'Geist',Arial,Helvetica,sans-serif;background:#f6f4ef;color:#15151a;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#ffffff;border:1px solid #e3dfd6;border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#66656e;line-height:1.6}
button{background:#5a4ad4;color:#fff;border:0;border-radius:12px;padding:10px 18px;font:600 14px 'Geist',Arial,Helvetica,sans-serif;cursor:pointer}</style></head>
<body><div class="card"><h1>Stop introductions from Kevin?</h1>
<p>Kevin won't contact you again or suggest you to founders.</p>
<form method="post" action="?token={token}"><button type="submit">Don't contact me again</button></form>
</div></body></html>"#;

const UNSUBSCRIBE_CONFIRM_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Unsubscribe — metatron</title>
<style>body{font-family:'Geist',Arial,Helvetica,sans-serif;background:#f6f4ef;color:#15151a;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#ffffff;border:1px solid #e3dfd6;border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#66656e;line-height:1.6}
button{background:#5a4ad4;color:#fff;border:0;border-radius:12px;padding:10px 18px;font:600 14px 'Geist',Arial,Helvetica,sans-serif;cursor:pointer}</style></head>
<body><div class="card"><h1>Stop weekly match emails?</h1>
<form method="post" action="?token={token}"><button type="submit">Unsubscribe</button></form>
</div></body></html>"#;

const CONTACT_DONE_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Done — metatron</title>
<style>body{font-family:'Geist',Arial,Helvetica,sans-serif;background:#f6f4ef;color:#15151a;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#ffffff;border:1px solid #e3dfd6;border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#66656e;line-height:1.6}</style></head>
<body><div class="card"><h1>Done</h1>
<p>Kevin won't contact you again. To have your details deleted too, email hello@metatron.id.</p>
</div></body></html>"#;

const UNSUBSCRIBED_HTML: &str = r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Unsubscribed — metatron</title>
<style>body{font-family:'Geist',Arial,Helvetica,sans-serif;background:#f6f4ef;color:#15151a;display:flex;align-items:center;justify-content:center;min-height:100vh;margin:0}
.card{background:#ffffff;border:1px solid #e3dfd6;border-radius:12px;padding:40px;max-width:440px;text-align:center}
h1{font-size:1.4rem;margin-bottom:12px}p{color:#66656e;line-height:1.6}</style></head>
<body><div class="card"><h1>You've been unsubscribed</h1>
<p>You will no longer receive weekly match emails from metatron. You can re-enable them anytime in your dashboard settings.</p>
</div></body></html>"#;
