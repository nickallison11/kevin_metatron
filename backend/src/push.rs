//! Kevin's alerts as notifications in the app (2026-12-24), sent through
//! Firebase. `channel::alert` tries this first and uses WhatsApp or Telegram
//! when no phone could take it.
//! Needs FIREBASE_KEY_FILE: the path to the project's service account key.
//! Without it nothing is sent here and every alert goes out as before.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::put;
use axum::{Json, Router};
use axum_extra::headers::{authorization::Bearer, Authorization};
use axum_extra::TypedHeader;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::identity::require_user;
use crate::state::AppState;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Phones per account; the ones not seen for longest make room.
const MAX_DEVICES: i64 = 10;
/// Firebase takes 4 KB in all; the whole message is in the conversation.
const MAX_BODY_CHARS: usize = 800;

pub fn router() -> Router<Arc<AppState>> {
    Router::new().route("/device", put(add_device).delete(remove_device))
}

#[derive(Deserialize)]
struct Device {
    token: String,
    platform: String,
}

/// This phone has notifications on. The app calls it at every start.
async fn add_device(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<Device>,
) -> Result<StatusCode, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let token = body.token.trim();
    if token.is_empty() || token.len() > 4096 || !matches!(body.platform.as_str(), "android" | "ios") {
        return Err((StatusCode::BAD_REQUEST, "invalid device".into()));
    }
    let session = crate::auth::session_of(&state, bearer.token())
        .ok_or((StatusCode::UNAUTHORIZED, "please sign in again".to_string()))?;
    sqlx::query(
        r#"INSERT INTO push_devices (token, user_id, session_id, platform) VALUES ($1, $2, $3, $4)
           ON CONFLICT (token) DO UPDATE
              SET user_id = EXCLUDED.user_id, session_id = EXCLUDED.session_id, platform = EXCLUDED.platform, updated_at = now()"#,
    )
    .bind(token)
    .bind(user.id)
    .bind(session)
    .bind(&body.platform)
    .execute(&state.db)
    .await
    .map_err(internal)?;
    // A sign-in is one phone, so an older token of it is out of date.
    sqlx::query(
        r#"DELETE FROM push_devices WHERE user_id = $1 AND token <> $2
             AND (session_id = $3 OR token NOT IN
                  (SELECT token FROM push_devices WHERE user_id = $1 ORDER BY updated_at DESC LIMIT $4))"#,
    )
    .bind(user.id)
    .bind(token)
    .bind(session)
    .bind(MAX_DEVICES)
    .execute(&state.db)
    .await
    .map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Notifications were turned off on this phone.
async fn remove_device(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<StatusCode, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    sqlx::query("DELETE FROM push_devices WHERE user_id = $1 AND session_id = $2")
        .bind(user.id)
        .bind(crate::auth::session_of(&state, bearer.token()))
        .execute(&state.db)
        .await
        .map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

fn internal(e: sqlx::Error) -> (StatusCode, String) {
    tracing::error!("push device: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
}

/// Shows `text` on every phone where the user is signed in with notifications
/// on. True when Firebase took it for at least one.
pub async fn send(state: &AppState, user_id: Uuid, text: &str) -> bool {
    let Some(key) = key() else { return false };
    let devices: Vec<(String, String)> = match sqlx::query_as(
        r#"SELECT d.token, d.platform FROM push_devices d JOIN auth_sessions s ON s.id = d.session_id
            WHERE d.user_id = $1 AND s.revoked_at IS NULL
              AND s.started_at > now() - make_interval(secs => $2)
              AND s.last_active_at > now() - make_interval(secs => $3)"#,
    )
    .bind(user_id)
    .bind(crate::auth::SESSION_MAX_SECS as f64)
    .bind(crate::auth::IDLE_TIMEOUT_SECS as f64)
    .fetch_all(&state.db)
    .await
    {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("push {user_id}: {e}");
            return false;
        }
    };
    if devices.is_empty() {
        return false;
    }
    let access = match key.access_token(&state.http_client).await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!("push: no access token: {e}");
            return false;
        }
    };
    let mut shown = false;
    for (device, platform) in &devices {
        shown |= send_one(state, key, &access, device, message(device, platform, user_id, text)).await;
    }
    shown
}

async fn send_one(state: &AppState, key: &Key, access: &str, device: &str, message: Value) -> bool {
    let r = state
        .http_client
        .post(format!("https://fcm.googleapis.com/v1/projects/{}/messages:send", key.project_id))
        .bearer_auth(access)
        .timeout(TIMEOUT)
        .json(&message)
        .send()
        .await;
    let r = match r {
        Ok(r) if r.status().is_success() => return true,
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("push: {e}");
            return false;
        }
    };
    let status = r.status();
    let answer: Value = r.json().await.unwrap_or_default();
    if gone(&answer) {
        // The app was removed from this phone.
        let _ = sqlx::query("DELETE FROM push_devices WHERE token = $1").bind(device).execute(&state.db).await;
    } else {
        tracing::warn!("push: {status} {}", answer["error"]["message"].as_str().unwrap_or(""));
    }
    false
}

fn gone(answer: &Value) -> bool {
    answer["error"]["details"]
        .as_array()
        .is_some_and(|d| d.iter().any(|d| matches!(d["errorCode"].as_str(), Some("UNREGISTERED" | "SENDER_ID_MISMATCH"))))
}

/// On Android the app shows the notification itself, and only to the account
/// it is for; an iPhone shows what it gets.
fn message(device: &str, platform: &str, user_id: Uuid, text: &str) -> Value {
    let mut data = json!({ "user": user_id, "text": body(text) });
    if let Some(id) = match_in(text) {
        data["match"] = json!(id);
    }
    if platform == "android" {
        return json!({ "message": { "token": device, "data": data, "android": { "priority": "HIGH" } } });
    }
    let alert = json!({ "title": "Kevin", "body": data["text"].take() });
    data.as_object_mut().map(|d| d.remove("text"));
    json!({ "message": {
        "token": device,
        "notification": alert,
        "data": data,
        "apns": { "payload": { "aps": { "sound": "default" } } },
    }})
}

/// The match a link in the text opens.
fn match_in(text: &str) -> Option<Uuid> {
    let after = text.split("/m/").nth(1)?;
    Uuid::parse_str(after.get(..36)?).ok()
}

/// The text without its links: tapping the notification opens the app, where
/// the message has them, and a link can hold a signature that shouldn't be on a lock screen.
fn body(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').filter(|w| !w.contains("://")).collect();
        let had_link = line.contains("://");
        let mut line = words.join(" ").trim_end().to_string();
        if had_link && line.ends_with(':') {
            // "Deck: <link>" says nothing without its link; after a sentence,
            // "Accept here: <link>" still does.
            if !line.contains(". ") {
                continue;
            }
            line.pop();
        }
        if !line.is_empty() || out.last().is_some_and(|l| !l.is_empty()) {
            out.push(line);
        }
    }
    let out = out.join("\n").trim().to_string();
    if out.chars().count() <= MAX_BODY_CHARS {
        return out;
    }
    let cut: String = out.chars().take(MAX_BODY_CHARS).collect();
    format!("{} …", cut.rsplit_once(char::is_whitespace).map_or(cut.as_str(), |(a, _)| a).trim_end())
}

struct Key {
    project_id: String,
    client_email: String,
    signing: EncodingKey,
    /// Lasts an hour.
    access: Mutex<Option<(String, Instant)>>,
}

const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

/// Read once, at the first alert.
fn key() -> Option<&'static Key> {
    static KEY: OnceLock<Option<Key>> = OnceLock::new();
    KEY.get_or_init(|| {
        let path = std::env::var("FIREBASE_KEY_FILE").ok().filter(|p| !p.trim().is_empty())?;
        match read_key(path.trim()) {
            Ok(k) => Some(k),
            Err(e) => {
                tracing::error!("push: FIREBASE_KEY_FILE can't be used: {e}");
                None
            }
        }
    })
    .as_ref()
}

fn read_key(path: &str) -> Result<Key, String> {
    #[derive(Deserialize)]
    struct File {
        project_id: String,
        client_email: String,
        private_key: String,
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    // serde's message could quote the file, so it stays out of the log.
    let f: File = serde_json::from_str(&text).map_err(|_| "not a service account key".to_string())?;
    let signing = EncodingKey::from_rsa_pem(f.private_key.as_bytes()).map_err(|_| "bad private key".to_string())?;
    Ok(Key { project_id: f.project_id, client_email: f.client_email, signing, access: Mutex::new(None) })
}

impl Key {
    async fn access_token(&self, http: &reqwest::Client) -> Result<String, String> {
        let mut access = self.access.lock().await;
        if let Some((token, until)) = access.as_ref() {
            if Instant::now() < *until {
                return Ok(token.clone());
            }
        }
        let now = chrono::Utc::now().timestamp();
        let claims = json!({
            "iss": self.client_email,
            "scope": "https://www.googleapis.com/auth/firebase.messaging",
            "aud": TOKEN_URL,
            "iat": now,
            "exp": now + 3600,
        });
        let assertion = encode(&Header::new(Algorithm::RS256), &claims, &self.signing).map_err(|e| e.to_string())?;
        #[derive(Deserialize)]
        struct Answer {
            access_token: String,
            expires_in: u64,
        }
        let r = http
            .post(TOKEN_URL)
            .timeout(TIMEOUT)
            .form(&[("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"), ("assertion", assertion.as_str())])
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("Google answered {}", r.status()));
        }
        let a: Answer = r.json().await.map_err(|e| e.to_string())?;
        *access = Some((a.access_token.clone(), Instant::now() + Duration::from_secs(a.expires_in.saturating_sub(300))));
        Ok(a.access_token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "8b1b9a02-1111-4222-8333-444455556666";

    #[test]
    fn opens_the_match_in_the_text() {
        let text = format!("Lion Rock would like an intro to Acme. Accept or decline here: https://kevin.metatron.id/m/{ID}?sig=abc");
        let shown = "Lion Rock would like an intro to Acme. Accept or decline here";
        let m = message("t", "android", Uuid::nil(), &text);
        assert_eq!(m["message"]["data"], json!({ "user": Uuid::nil(), "text": shown, "match": ID }));
        assert_eq!(m["message"]["notification"], Value::Null);
        let m = message("t", "ios", Uuid::nil(), &text);
        assert_eq!(m["message"]["data"], json!({ "user": Uuid::nil(), "match": ID }));
        assert_eq!(m["message"]["notification"]["body"], shown);
        assert_eq!(message("t", "android", Uuid::nil(), "Hi.")["message"]["data"], json!({ "user": Uuid::nil(), "text": "Hi." }));
        assert_eq!(match_in("see /m/short"), None);
        assert_eq!(match_in("see /m/ééééééééééééééééééééééé"), None);
    }

    #[test]
    fn body_has_no_links_and_keeps_its_lines() {
        assert_eq!(body("Hi.\n\nWhy:\nGood fit\n\nDeck: https://a.b/c\n\nAccept: https://a.b/d"), "Hi.\n\nWhy:\nGood fit");
        assert_eq!(body("Reach out to sam@acme.com."), "Reach out to sam@acme.com.");
    }

    #[test]
    fn long_text_is_cut_between_words() {
        let b = body(&"word ".repeat(400));
        assert!(b.ends_with("word …") && b.chars().count() <= MAX_BODY_CHARS + 2);
    }

    #[test]
    fn only_dead_tokens_are_dropped() {
        let e = |c: &str| json!({ "error": { "details": [{ "@type": "x" }, { "errorCode": c }] } });
        assert!(gone(&e("UNREGISTERED")) && gone(&e("SENDER_ID_MISMATCH")));
        assert!(!gone(&e("INVALID_ARGUMENT")) && !gone(&e("UNAVAILABLE")) && !gone(&Value::Null));
    }
}
