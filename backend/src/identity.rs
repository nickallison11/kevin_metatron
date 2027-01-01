use axum::http::StatusCode;
use jsonwebtoken::{decode, Algorithm, Validation};
use uuid::Uuid;

use crate::auth::Claims;
use crate::crypto;
use crate::state::AppState;

pub struct AuthedUser {
    pub id: Uuid,
    pub role: String,
    pub is_pro: bool,
    pub is_basic: bool,
    pub is_admin: bool,
    pub is_super_admin: bool,
    pub subscription_tier: String,
    pub custom_ai_provider: Option<String>,
    pub custom_ai_api_key: Option<String>,
    pub custom_ai_model: Option<String>,
}

/// An access token's claims. The short token handed out between the password
/// and the two-factor code is signed with the same key, so it has to be
/// refused here: it proves the password only.
#[derive(serde::Deserialize)]
struct AccessClaims {
    #[serde(flatten)]
    claims: Claims,
    #[serde(default)]
    two_fa_pending: bool,
}

fn access_claims(key: &jsonwebtoken::DecodingKey, token: &str) -> Option<Claims> {
    let c = decode::<AccessClaims>(token, key, &Validation::new(Algorithm::HS256)).ok()?.claims;
    (!c.two_fa_pending).then_some(c.claims)
}

pub async fn require_user(
    state: &AppState,
    token: &str,
) -> Result<AuthedUser, (StatusCode, String)> {
    let claims = access_claims(&state.jwt_decoding, token)
        .ok_or((StatusCode::UNAUTHORIZED, "invalid token".to_string()))?;

    let uid = Uuid::parse_str(&claims.sub)
        .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid token".to_string()))?;

    // A signed-out device's access token stops working at once, not after
    // its 20 minutes; a live one records the device's activity.
    if let Some(sid) = claims.sid.as_deref().and_then(|s| Uuid::parse_str(s).ok()) {
        let live = crate::auth::touch_session(state, sid)
            .await
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not check session".to_string()))?;
        if !live {
            return Err((StatusCode::UNAUTHORIZED, "signed out".to_string()));
        }
    }

    let (
        role,
        is_pro,
        is_basic,
        is_admin,
        is_super_admin,
        subscription_tier,
        custom_ai_provider,
        custom_ai_api_key,
        custom_ai_model,
        is_suspended,
    ): (
        String,
        bool,
        bool,
        bool,
        bool,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    ) = sqlx::query_as(
        r#"
        SELECT
            role::text,
            is_pro,
            is_basic,
            is_admin,
            is_super_admin,
            subscription_tier,
            custom_ai_provider,
            custom_ai_api_key,
            custom_ai_model,
            is_suspended
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(uid)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::UNAUTHORIZED, "user not found".to_string()))?;

    if is_suspended {
        return Err((StatusCode::FORBIDDEN, "account suspended".to_string()));
    }

    // Account-wide last activity. The idle sign-out uses each device's own
    // `auth_sessions.last_active_at` (touched above), not this.
    // Throttled to avoid a write on every single request from active users.
    if let Err(e) = sqlx::query(
        "UPDATE users SET last_active_at = now() WHERE id = $1 AND last_active_at < now() - INTERVAL '2 minutes'",
    )
    .bind(uid)
    .execute(&state.db)
    .await
    {
        tracing::warn!("require_user: last_active_at update failed for {}: {}", uid, e);
    }

    let custom_ai_api_key = match custom_ai_api_key {
        Some(encrypted) => match crypto::decrypt(&state.encryption_key, &encrypted) {
            Ok(value) => Some(value),
            Err(e) => {
                tracing::warn!("custom_ai_api_key decrypt failed for user {}: {}", uid, e);
                None
            }
        },
        None => None,
    };

    Ok(AuthedUser {
        id: uid,
        role,
        is_pro,
        is_basic,
        is_admin,
        is_super_admin,
        subscription_tier,
        custom_ai_provider,
        custom_ai_api_key,
        custom_ai_model,
    })
}

pub async fn require_admin(
    state: &AppState,
    token: &str,
) -> Result<AuthedUser, (StatusCode, String)> {
    let u = require_user(state, token).await?;
    if !u.is_admin {
        return Err((StatusCode::FORBIDDEN, "admin only".to_string()));
    }
    Ok(u)
}

pub async fn require_super_admin(
    state: &AppState,
    token: &str,
) -> Result<AuthedUser, (StatusCode, String)> {
    let u = require_user(state, token).await?;
    if !u.is_super_admin {
        return Err((StatusCode::FORBIDDEN, "Forbidden".to_string()));
    }
    Ok(u)
}

pub async fn require_role(
    state: &AppState,
    token: &str,
    allowed: &[&str],
) -> Result<AuthedUser, (StatusCode, String)> {
    let u = require_user(state, token).await?;
    if !allowed.iter().any(|r| r.eq_ignore_ascii_case(&u.role)) {
        return Err((StatusCode::FORBIDDEN, "wrong role for this resource".to_string()));
    }
    Ok(u)
}

/// Like `require_user`, but for routes usable both logged-in and logged-out
/// (e.g. rating submission) -- returns `Ok(None)` instead of erroring when
/// no token is present or the token is invalid/expired.
pub async fn require_user_optional(
    state: &AppState,
    token: Option<&str>,
) -> Result<Option<AuthedUser>, (StatusCode, String)> {
    match token {
        Some(t) => match require_user(state, t).await {
            Ok(u) => Ok(Some(u)),
            Err((StatusCode::UNAUTHORIZED, _)) => Ok(None),
            Err(e) => Err(e),
        },
        None => Ok(None),
    }
}

pub struct ReviewerAuthed {
    pub id: Uuid,
    pub email: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Auth for the lightweight `reviewer_accounts` tier (magic-link JWTs with
/// `role: "REVIEWER"`) -- entirely separate from `require_user`, which only
/// ever looks up `users`.
pub async fn require_reviewer(
    state: &AppState,
    token: &str,
) -> Result<ReviewerAuthed, (StatusCode, String)> {
    let claims = decode::<Claims>(
        token,
        &state.jwt_decoding,
        &Validation::new(Algorithm::HS256),
    )
    .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid token".to_string()))?
    .claims;

    if claims.role != "REVIEWER" {
        return Err((StatusCode::UNAUTHORIZED, "invalid token".to_string()));
    }

    let rid = Uuid::parse_str(&claims.sub)
        .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid token".to_string()))?;

    let (email, created_at): (String, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "SELECT email, created_at FROM reviewer_accounts WHERE id = $1",
    )
    .bind(rid)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::UNAUTHORIZED, "reviewer not found".to_string()))?;

    Ok(ReviewerAuthed {
        id: rid,
        email,
        created_at,
    })
}

/// What others may call this account: company, firm or organisation, else the
/// person's name if they share it. Never the email address.
pub async fn public_name(db: &sqlx::PgPool, user_id: uuid::Uuid) -> String {
    sqlx::query_scalar("SELECT public_name($1)")
        .bind(user_id)
        .fetch_one(db)
        .await
        .unwrap_or_else(|_| "A metatron member".to_string())
}

#[cfg(test)]
mod tests {
    use super::access_claims;
    use jsonwebtoken::{encode, DecodingKey, EncodingKey, Header};

    fn token(extra: serde_json::Value) -> String {
        let mut c = serde_json::json!({ "sub": "u", "role": "STARTUP", "exp": 4_102_444_800u64 });
        c.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        encode(&Header::default(), &c, &EncodingKey::from_secret(b"k")).unwrap()
    }

    #[test]
    fn the_password_step_alone_is_not_a_sign_in() {
        let key = DecodingKey::from_secret(b"k");
        assert!(access_claims(&key, &token(serde_json::json!({ "two_fa_pending": true }))).is_none());
        let c = access_claims(&key, &token(serde_json::json!({ "sid": "s" }))).unwrap();
        assert_eq!((c.sub.as_str(), c.sid.as_deref()), ("u", Some("s")));
        assert!(access_claims(&key, &token(serde_json::json!({}))).is_some());
        assert!(access_claims(&DecodingKey::from_secret(b"other"), &token(serde_json::json!({}))).is_none());
    }
}
