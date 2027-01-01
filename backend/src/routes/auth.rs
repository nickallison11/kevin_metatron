use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, SaltString},
    Argon2, PasswordVerifier,
};
use axum::{
    extract::{Query, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{delete, get, post, put},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};
use totp_rs::{Algorithm as TotpAlgorithm, Secret as TotpSecret, TOTP};

use jsonwebtoken::{decode, encode, Algorithm as JwtAlgorithm, Header, Validation};
use rand::Rng;
use rand::RngCore;
use rand_core::OsRng;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::auth;
use crate::crypto;
use crate::email;
use crate::session_cookie;
use crate::identity::require_user;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/register", post(register_closed))
        .route("/signup/start", post(signup_start))
        .route("/signup/resend", post(signup_resend))
        .route("/signup/verify", post(signup_verify))
        .route("/signup/interest", post(signup_interest))
        .route("/login", post(login))
        .route("/refresh", post(refresh))
        .route("/logout", post(logout))
        .route("/logout-all", post(logout_all))
        .route("/forgot-password", post(forgot_password))
        .route("/reset-password", post(reset_password))
        .route("/telegram", post(telegram_auth))
        .route("/telegram/link-token", post(telegram_link_token))
        .route("/telegram/confirm", post(telegram_confirm))
        .route("/telegram/unlink", delete(unlink_telegram))
        .route("/change-email", put(change_email))
        .route("/change-email/confirm", put(confirm_email_change))
        .route("/change-password", put(change_password))
        .route("/profile", put(update_profile))
        .route("/intro-sharing", get(get_intro_sharing).put(update_intro_sharing))
        .route("/me", get(get_me))
        .route("/messaging-signup", get(messaging_signup))
        .route("/whatsapp/link-code", post(whatsapp_link_code))
        .route("/2fa/setup", post(two_fa_setup))
        .route("/2fa/confirm", post(two_fa_confirm))
        .route("/2fa", delete(two_fa_disable))
        .route("/2fa/login", post(two_fa_login))
        .route("/2fa/backup-codes", post(two_fa_regenerate_backup_codes))
        .route("/account", delete(delete_account))
        .route("/me/export", get(export_data))
        .route("/oauth/setup", post(oauth_setup))
        .route("/ai-settings", put(set_ai_settings))
}

#[derive(Deserialize)]
pub struct ForgotPasswordRequest {
    pub email: String,
}

#[derive(Deserialize)]
pub struct ResetPasswordRequest {
    pub token: String,
    pub new_password: String,
}

#[derive(Deserialize)]
pub struct SignupRequest {
    pub email: String,
    pub password: String,
    /// Optional: `founder`, `investor`, or `connector` (maps to DB roles).
    #[serde(default)]
    pub role: Option<String>,
    /// Set when signing up via e.g. `?invite=founder` (stored client-side, sent with register).
    #[serde(default)]
    pub invite_code: Option<String>,
    /// Shared secret from e.g. `?code=` — must match `INVITE_SECRET` when that env is set.
    #[serde(default)]
    pub invite_secret: Option<String>,
    #[serde(default)]
    pub referral_code: Option<String>,
    #[serde(default = "default_true")]
    pub email_opt_in: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub struct ChangeEmailRequest {
    pub current_password: String,
    pub new_email: String,
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    #[serde(default)]
    pub current_password: String,
    pub new_password: String,
}

#[derive(Deserialize)]
pub struct UpdateProfileRequest {
    pub first_name: String,
    pub last_name: String,
}

#[derive(Deserialize)]
pub struct TwoFaConfirmRequest {
    pub code: String,
}

#[derive(Deserialize)]
pub struct TwoFaDisableRequest {
    pub code: String,
}

#[derive(Deserialize)]
pub struct TwoFaLoginRequest {
    pub partial_token: String,
    pub code: String,
}

#[derive(Serialize)]
pub struct TwoFaSetupResponse {
    pub otpauth_uri: String,
    pub secret: String,
}

#[derive(Deserialize)]
pub struct TwoFaBackupCodesRequest {
    pub code: String,
}

/// Returned once, when backup codes are generated; only hashes are kept.
#[derive(Serialize)]
pub struct TwoFaBackupCodesResponse {
    pub backup_codes: Vec<String>,
}

#[derive(Serialize)]
pub struct AuthResponse {
    pub token: String,
    pub refresh_token: String,
}

#[derive(Serialize)]
struct LoginResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
    requires_2fa: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    partial_token: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct TwoFaPendingClaims {
    pub sub: String,
    pub role: String,
    pub exp: usize,
    pub two_fa_pending: bool,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: String,
}

#[derive(Deserialize)]
pub struct TelegramAuthRequest {
    pub telegram_id: String,
    pub telegram_name: Option<String>,
    pub bot_secret: String,
}

/// New accounts are refused until launch unless REGISTRATION_OPEN is set.
fn registration_closed() -> (StatusCode, String) {
    (StatusCode::FORBIDDEN, "Sign-ups open at launch. Join the waitlist at kevin.metatron.id.".to_string())
}

fn require_registration_open(state: &AppState) -> Result<(), (StatusCode, String)> {
    if state.registration_open {
        Ok(())
    } else {
        Err(registration_closed())
    }
}

/// The old sign-up made an account for any email without checking it. Every
/// account's email is now confirmed (sign-up code, a provider's verified
/// address, or a code over WhatsApp/Telegram): claims of outside profiles
/// rely on that.
async fn register_closed() -> (StatusCode, String) {
    (StatusCode::GONE, "Sign up at kevin.metatron.id.".to_string())
}

#[allow(dead_code)]
async fn signup(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SignupRequest>,
) -> Result<Json<AuthResponse>, (axum::http::StatusCode, String)> {
    require_registration_open(&state)?;
    // Signup is open to everyone; invite links still work and are logged below.
    if !password_meets_rules(&body.password) {
        return Err((StatusCode::BAD_REQUEST, PASSWORD_RULES_MSG.to_string()));
    }
    let db_role = auth::signup_role_from_frontend(body.role.as_deref());
    let user_id =
        auth::create_user_with_password(&state.db, &body.email, &body.password, db_role).await
        .map_err(|e| match e {
            auth::AuthError::EmailExists => (
                axum::http::StatusCode::CONFLICT,
                "email already in use".to_string(),
            ),
            _ => (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not create user".to_string(),
            ),
        })?;

    let (token, refresh_token) = finish_signup(
        &state,
        user_id,
        &body.email,
        db_role,
        body.referral_code.as_deref(),
        body.email_opt_in,
    )
    .await?;

    if let Some(ref code) = body.invite_code {
        let trimmed = code.trim();
        if !trimmed.is_empty() {
            let email_trim = body.email.trim();
            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO prospects (name, email, linkedin_url, role, status, notes)
                VALUES ($1, $2, NULL, $3, 'signed_up', $4)
                "#,
            )
            .bind("")
            .bind(email_trim)
            .bind("Founder")
            .bind("Signed up via invite link")
            .execute(&state.db)
            .await
            {
                tracing::error!(
                    "signup: insert prospect for invite signup email={}: {e}",
                    email_trim
                );
            }

            let ts = chrono::Utc::now().to_rfc3339();
            let role_label = match db_role {
                "INVESTOR" => "Investor",
                "INTERMEDIARY" => "Connector",
                _ => "Founder",
            };
            let subject = format!("New founder signed up via invite — {email_trim}");
            let html = email::founder_invite_signup_notification_html(
                email_trim,
                &user_id.to_string(),
                role_label,
                trimmed,
                &ts,
            );
            email::send_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.account_email_from,
                "nick@metatron.id",
                &subject,
                &html,
            )
            .await;
        }
    }

    Ok(Json(AuthResponse { token, refresh_token }))
}

/// Steps every new email account goes through once its `users` row exists:
/// referral credit, email preferences, welcome email, then a token pair.
async fn finish_signup(
    state: &Arc<AppState>,
    user_id: Uuid,
    email_addr: &str,
    db_role: &str,
    referral_code: Option<&str>,
    email_opt_in: bool,
) -> Result<(String, String), (StatusCode, String)> {
    if let Some(code) = referral_code {
        if let Ok(Some(connector_id)) = sqlx::query_scalar::<_, Uuid>(
            "SELECT user_id FROM connector_profiles WHERE referral_code = $1",
        )
        .bind(code.trim())
        .fetch_optional(&state.db)
        .await
        {
            let _ = sqlx::query(
                "INSERT INTO referrals (referrer_user_id, referred_email, referred_user_id, status) VALUES ($1, $2, $3, 'signed_up')",
            )
            .bind(connector_id)
            .bind(email_addr)
            .bind(user_id)
            .execute(&state.db)
            .await;
        }
    }

    let _ = sqlx::query(
        "INSERT INTO email_preferences (user_id, weekly_matches, instant_alerts, unsubscribed_all) VALUES ($1, $2, FALSE, FALSE) ON CONFLICT (user_id) DO NOTHING",
    )
    .bind(user_id)
    .bind(email_opt_in)
    .execute(&state.db)
    .await;

    let pair = auth::issue_token_pair(state, user_id, db_role)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not issue token".to_string(),
            )
        })?;

    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        email_addr,
        "Welcome to metatron",
        &email::welcome_email_html(
            db_role,
            if db_role == "INVESTOR" { state.investor_match_limit_free } else { state.match_limit_free },
        ),
    )
    .await;

    let email_type = match db_role {
        "INVESTOR" => "welcome_investor",
        "INTERMEDIARY" => "welcome_connector",
        _ => "welcome_founder",
    };
    let _ = sqlx::query(
        "INSERT INTO email_send_log (user_id, email_type) VALUES ($1, $2)",
    )
    .bind(user_id)
    .bind(email_type)
    .execute(&state.db)
    .await;

    Ok(pair)
}

// ── Home-page sign-up ──────────────────────────────────────────────────────
// start: checks the details and emails a 6-digit code. verify: checks the code,
// creates the account with the chosen password and logs the user in.

const SIGNUP_CODE_MAX_ATTEMPTS: i32 = 5;

#[derive(Deserialize)]
pub struct SignupStartRequest {
    pub email: String,
    /// Mobile number with country code; anything but digits is ignored.
    pub phone: String,
    /// `whatsapp` or `telegram`.
    pub channel: String,
    /// `founder` or `investor`.
    pub role: String,
    #[serde(default)]
    pub referral_code: Option<String>,
    /// Optional LinkedIn profile URL.
    #[serde(default)]
    pub linkedin_url: Option<String>,
}

/// An optional LinkedIn link from sign-up: empty is fine, anything else must
/// be a linkedin.com link.
fn signup_linkedin(raw: Option<&str>) -> Result<Option<String>, (StatusCode, String)> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(v) => crate::routes::founder_extras::normalize_link(v, &["linkedin.com"])
            .map(Some)
            .ok_or((StatusCode::BAD_REQUEST, "That isn't a LinkedIn link.".to_string())),
    }
}

#[derive(Deserialize)]
pub struct SignupResendRequest {
    pub email: String,
}

#[derive(Deserialize)]
pub struct SignupVerifyRequest {
    pub email: String,
    pub code: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct SignupInterestRequest {
    pub email: String,
    pub note: String,
}

fn normalize_signup_email(raw: &str) -> Option<String> {
    let e = raw.trim().to_lowercase();
    let (local, domain) = e.split_once('@')?;
    if local.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') || e.contains(char::is_whitespace) {
        return None;
    }
    Some(e)
}

async fn email_taken(state: &AppState, email_addr: &str) -> Result<bool, (StatusCode, String)> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE LOWER(email) = $1)")
        .bind(email_addr)
        .fetch_one(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("signup: email lookup: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
        })
}

/// One mobile number per account, whichever channel was chosen: the number
/// counts as taken if another account typed it at sign-up, linked it on
/// WhatsApp or shared it from Telegram. (Linking WhatsApp with a one-time
/// code proves the phone, so that path moves the number over instead.)
async fn phone_taken(
    state: &AppState,
    phone: &str,
    except_user: Option<Uuid>,
) -> Result<bool, (StatusCode, String)> {
    sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM users
         WHERE $1 IN (regexp_replace(COALESCE(phone_number, ''), '[^0-9]', '', 'g'),
                      regexp_replace(COALESCE(whatsapp_number, ''), '[^0-9]', '', 'g'),
                      regexp_replace(COALESCE(shared_phone, ''), '[^0-9]', '', 'g'))
           AND id IS DISTINCT FROM $2)",
    )
    .bind(phone)
    .bind(except_user)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("signup: phone lookup: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })
}

/// Mobile number (digits only), channel and role from a sign-up form, checked
/// the same way for email sign-up and for finishing an OAuth sign-up
/// (`except_user` is that account).
async fn check_signup_details(
    state: &AppState,
    phone: &str,
    channel: &str,
    role: &str,
    except_user: Option<Uuid>,
) -> Result<(String, String, String), (StatusCode, String)> {
    let phone = crate::input::phone_digits(phone);
    if !(8..=15).contains(&phone.len()) {
        return Err((StatusCode::BAD_REQUEST, "Enter a valid mobile number.".to_string()));
    }
    let channel = channel.trim().to_lowercase();
    if channel != "whatsapp" && channel != "telegram" {
        return Err((StatusCode::BAD_REQUEST, "Choose WhatsApp or Telegram.".to_string()));
    }
    let role = role.trim().to_lowercase();
    if role != "founder" && role != "investor" {
        return Err((StatusCode::BAD_REQUEST, "Choose founder or investor.".to_string()));
    }
    if phone_taken(state, &phone, except_user).await? {
        return Err((
            StatusCode::CONFLICT,
            "This mobile number is already used by another metatron account. Sign in to that account instead.".to_string(),
        ));
    }
    Ok((phone, channel, role))
}

async fn send_signup_code(state: &AppState, email_addr: &str, code: &str) {
    let html = format!(
        r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Here's your code to finish signing up to metatron:</p>
<p style="margin:0 0 16px 0;font-family:&#39;Geist Mono&#39;,ui-monospace,Menlo,monospace;font-size:32px;font-weight:600;letter-spacing:8px;color:#15151a;">{code}</p>
<p style="margin:0;font-size:13px;color:#66656e;">Enter it on the sign-up page. It expires in 15 minutes. If you didn't ask for it, you can ignore this email.</p>"#
    );
    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        email_addr,
        &format!("Your metatron code: {code}"),
        &crate::email::shell_html("Finish signing up", &html),
    )
    .await;
}

const PASSWORD_RULES_MSG: &str =
    "Your password needs 10 or more characters and can't be a common password.";

/// Rules for every new password (sign-up, reset, change); the frontend's
/// checklist (lib/passwordRules.ts) shows the same ones. Since 2026-12-08:
/// length plus a common-password block, no character-type rules (NIST SP
/// 800-63B advises against composition rules; they push people to
/// predictable patterns like "Password1!").
fn password_meets_rules(p: &str) -> bool {
    p.chars().count() >= 10 && !is_common_password(p)
}

/// Well-known passwords of 10+ characters (shorter ones fail the length
/// rule anyway) and the patterns behind most of the rest. Keep in step with
/// COMMON_PASSWORDS in frontend/lib/passwordRules.ts.
const COMMON_PASSWORDS: &[&str] = &[
    "1234567890", "0123456789", "0987654321", "9876543210", "12345678910", "123456789a",
    "a123456789", "1234567890a", "qwertyuiop", "qwertyuiop1", "qwerty1234", "qwerty12345",
    "qwerty123456", "1q2w3e4r5t", "1q2w3e4r5t6y", "1qaz2wsx3edc", "q1w2e3r4t5", "zaq12wsxcde3",
    "asdfghjkl1", "asdfghjkl;", "zxcvbnm123", "password12", "password123", "password1234",
    "password12345", "password!1", "password1!", "passw0rd123", "p@ssw0rd123", "p@ssword123",
    "passwordpassword", "iloveyou12", "iloveyou123", "iloveyou1234", "abcdefghij", "abcdefghijk",
    "abc1234567", "abcd123456", "abcde12345", "abcdef1234", "letmein123", "welcome123",
    "welcome1234", "changeme123", "trustno1234", "football123", "baseball123", "superman123",
    "starwars123", "sunshine123", "princess123", "dragon1234", "monkey1234", "michael123",
    "computer123", "internet123", "administrator", "admin12345", "admin123456", "useruser12",
    "metatron123", "metatron1234", "kevinkevin", "kevin12345", "qwertyqwerty", "1111111111",
];

fn is_common_password(p: &str) -> bool {
    let lower = p.to_lowercase();
    let squashed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    if COMMON_PASSWORDS.contains(&squashed.as_str()) {
        return true;
    }
    let chars: Vec<char> = squashed.chars().collect();
    // One character repeated ("aaaaaaaaaa") or a short block repeated ("abcabcabcabc").
    for block in 1..=3 {
        if chars.len() >= block * 3 && chars.chunks(block).all(|c| c == &chars[..c.len()]) {
            return true;
        }
    }
    // A straight run up or down the keyboard digits or alphabet ("123456789012", "abcdefghijkl").
    let run_up = chars.windows(2).all(|w| (w[1] as i32 - w[0] as i32) == 1 || (w[0] == '9' && w[1] == '0'));
    let run_down = chars.windows(2).all(|w| (w[0] as i32 - w[1] as i32) == 1);
    if run_up || run_down {
        return true;
    }
    // "password" or "qwerty" with only digits or symbols added.
    for base in ["password", "passw0rd", "p@ssw0rd", "qwerty", "letmein", "welcome", "iloveyou"] {
        if let Some(rest) = squashed.strip_prefix(base) {
            if rest.chars().all(|c| !c.is_alphabetic()) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod password_rule_tests {
    use super::password_meets_rules;

    #[test]
    fn accepts_long_simple_passphrases() {
        assert!(password_meets_rules("kevin likes coffee"));
        assert!(password_meets_rules("blue horse battery"));
        assert!(password_meets_rules("Tr0ub4dor&3x"));
    }

    #[test]
    fn rejects_short_and_common() {
        assert!(!password_meets_rules("short1!A"));
        assert!(!password_meets_rules("password123"));
        assert!(!password_meets_rules("Password2024!"));
        assert!(!password_meets_rules("1234567890"));
        assert!(!password_meets_rules("aaaaaaaaaaaa"));
        assert!(!password_meets_rules("abcabcabcabc"));
        assert!(!password_meets_rules("qwertyuiop"));
        assert!(!password_meets_rules("abcdefghijkl"));
    }
}

fn new_signup_code() -> String {
    format!("{:06}", rand::thread_rng().gen_range(0..1_000_000))
}

async fn signup_start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SignupStartRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    require_registration_open(&state)?;
    // Sign-up code emails: 10 an hour per IP (each address also waits 30s).
    let ip = crate::rate_limit::client_ip(&headers);
    if crate::rate_limit::hit(&format!("signup-ip:{ip}"), crate::rate_limit::HOUR) > 10 {
        return Err(crate::rate_limit::too_many("Too many codes sent. Try again in an hour."));
    }
    let email_addr = normalize_signup_email(&body.email)
        .ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address.".to_string()))?;
    let (phone, channel, role) =
        check_signup_details(&state, &body.phone, &body.channel, &body.role, None).await?;

    if email_taken(&state, &email_addr).await? {
        return Err((
            StatusCode::CONFLICT,
            "An account with this email already exists. Sign in instead.".to_string(),
        ));
    }

    let recent: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM signup_pending WHERE email = $1 AND last_sent_at > NOW() - INTERVAL '30 seconds')",
    )
    .bind(&email_addr)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);
    if recent {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "We just sent you a code. Wait a few seconds before asking for another.".to_string(),
        ));
    }

    let linkedin = signup_linkedin(body.linkedin_url.as_deref())?;
    let code = new_signup_code();
    sqlx::query(
        r#"
        INSERT INTO signup_pending (email, phone, channel, role, referral_code, code, code_expires_at, linkedin_url)
        VALUES ($1, $2, $3, $4, $5, $6, NOW() + INTERVAL '15 minutes', $7)
        ON CONFLICT (email) DO UPDATE
        SET phone = EXCLUDED.phone, channel = EXCLUDED.channel, role = EXCLUDED.role,
            referral_code = EXCLUDED.referral_code, code = EXCLUDED.code, linkedin_url = EXCLUDED.linkedin_url,
            code_expires_at = EXCLUDED.code_expires_at, code_attempts = 0, last_sent_at = NOW()
        "#,
    )
    .bind(&email_addr)
    .bind(&phone)
    .bind(&channel)
    .bind(&role)
    .bind(body.referral_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(&code)
    .bind(&linkedin)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("signup_start: insert: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    send_signup_code(&state, &email_addr, &code).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn signup_resend(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SignupResendRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    require_registration_open(&state)?;
    // Sign-up code emails: 10 an hour per IP (each address also waits 30s).
    let ip = crate::rate_limit::client_ip(&headers);
    if crate::rate_limit::hit(&format!("signup-ip:{ip}"), crate::rate_limit::HOUR) > 10 {
        return Err(crate::rate_limit::too_many("Too many codes sent. Try again in an hour."));
    }
    let email_addr = normalize_signup_email(&body.email)
        .ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address.".to_string()))?;
    let code = new_signup_code();
    // Only rows last sent over 30 seconds ago get a new code.
    let updated = sqlx::query(
        r#"
        UPDATE signup_pending
        SET code = $2, code_expires_at = NOW() + INTERVAL '15 minutes', code_attempts = 0, last_sent_at = NOW()
        WHERE email = $1 AND last_sent_at <= NOW() - INTERVAL '30 seconds'
        "#,
    )
    .bind(&email_addr)
    .bind(&code)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("signup_resend: update: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;
    if updated.rows_affected() == 0 {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM signup_pending WHERE email = $1)")
            .bind(&email_addr)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);
        return Err(if exists {
            (
                StatusCode::TOO_MANY_REQUESTS,
                "We just sent you a code. Wait a few seconds before asking for another.".to_string(),
            )
        } else {
            (StatusCode::NOT_FOUND, "Start again to get a new code.".to_string())
        });
    }
    send_signup_code(&state, &email_addr, &code).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn signup_verify(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SignupVerifyRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    require_registration_open(&state)?;
    let email_addr = normalize_signup_email(&body.email)
        .ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address.".to_string()))?;
    if !password_meets_rules(&body.password) {
        return Err((StatusCode::BAD_REQUEST, PASSWORD_RULES_MSG.to_string()));
    }

    let row: Option<(String, String, String, Option<String>, String, bool, i32, Option<String>)> = sqlx::query_as(
        r#"
        SELECT phone, channel, role, referral_code, code, code_expires_at > NOW(), code_attempts, linkedin_url
        FROM signup_pending WHERE email = $1
        "#,
    )
    .bind(&email_addr)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("signup_verify: lookup: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;
    let Some((phone, channel, role, referral_code, code, fresh, attempts, linkedin)) = row else {
        return Err((StatusCode::NOT_FOUND, "Start again to get a new code.".to_string()));
    };
    if attempts >= SIGNUP_CODE_MAX_ATTEMPTS {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many wrong codes. Send yourself a new one.".to_string(),
        ));
    }
    if !fresh {
        return Err((StatusCode::BAD_REQUEST, "That code has expired. Send yourself a new one.".to_string()));
    }
    let entered: String = body.code.chars().filter(|c| c.is_ascii_digit()).collect();
    if entered != code {
        let _ = sqlx::query("UPDATE signup_pending SET code_attempts = code_attempts + 1 WHERE email = $1")
            .bind(&email_addr)
            .execute(&state.db)
            .await;
        return Err((StatusCode::BAD_REQUEST, "That code doesn't match. Check the email and try again.".to_string()));
    }
    // Checked again here: another account may have taken the number in the
    // minutes since the code was sent.
    if phone_taken(&state, &phone, None).await? {
        return Err((
            StatusCode::CONFLICT,
            "This mobile number is already used by another metatron account. Sign in to that account instead.".to_string(),
        ));
    }

    let db_role = auth::signup_role_from_frontend(Some(&role));
    let user_id = auth::create_user_with_password(&state.db, &email_addr, &body.password, db_role)
        .await
        .map_err(|e| match e {
            auth::AuthError::EmailExists => (
                StatusCode::CONFLICT,
                "An account with this email already exists. Sign in instead.".to_string(),
            ),
            _ => (StatusCode::INTERNAL_SERVER_ERROR, "could not create user".to_string()),
        })?;

    if let Err(e) = sqlx::query("UPDATE users SET phone_number = $2, preferred_channel = $3, linkedin_url = $4 WHERE id = $1")
        .bind(user_id)
        .bind(&phone)
        .bind(&channel)
        .bind(&linkedin)
        .execute(&state.db)
        .await
    {
        tracing::error!("signup_verify: save phone: {e}");
    }
    // WhatsApp isn't linked here: the typed number is unproven. The dashboard
    // gives a one-time code to send Kevin, and that message links the number
    // (whatsapp::link_by_code), the way Telegram links with its /start code.

    let _ = sqlx::query("DELETE FROM signup_pending WHERE email = $1")
        .bind(&email_addr)
        .execute(&state.db)
        .await;

    if linkedin.is_some() {
        crate::linkedin::spawn_refresh(state.clone(), user_id);
    }
    let (token, refresh_token) =
        finish_signup(&state, user_id, &email_addr, db_role, referral_code.as_deref(), true).await?;

    Ok(Json(serde_json::json!({
        "token": token,
        "refresh_token": refresh_token,
        "role": db_role,
    })))
}

async fn signup_interest(
    State(state): State<Arc<AppState>>,
    Json(body): Json<SignupInterestRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let email_addr = normalize_signup_email(&body.email)
        .ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address.".to_string()))?;
    let note = body.note.trim();
    if note.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Tell us what you're looking for.".to_string()));
    }
    let note: String = note.chars().take(1000).collect();
    sqlx::query("INSERT INTO signup_interest (email, note) VALUES ($1, $2)")
        .bind(&email_addr)
        .bind(&note)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("signup_interest: insert: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
        })?;
    Ok(StatusCode::NO_CONTENT)
}

fn sha256_hex_token(token_hex: &str) -> String {
    let digest = Sha256::digest(token_hex.as_bytes());
    hex::encode(digest)
}

async fn forgot_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ForgotPasswordRequest>,
) -> StatusCode {
    use crate::rate_limit as rl;
    let email = body.email.trim();
    if email.is_empty() {
        return StatusCode::OK;
    }
    // Reset emails: 3 per address and 10 per IP an hour. Over the limit we
    // still answer OK (no hint whether the address has an account).
    let ip_n = rl::hit(&format!("reset-ip:{}", rl::client_ip(&headers)), rl::HOUR);
    let email_n = rl::hit(&format!("reset-email:{}", email.to_lowercase()), rl::HOUR);
    if ip_n > 10 || email_n > 3 {
        tracing::warn!("forgot-password: rate limited");
        return StatusCode::OK;
    }

    let user: Option<(Uuid, String)> = sqlx::query_as::<_, (Uuid, String)>(
        "SELECT id, email FROM users WHERE LOWER(email) = LOWER($1)",
    )
    .bind(email)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    if let Some((user_id, user_email)) = user {
        let mut raw = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut raw);
        let token_hex = hex::encode(raw);
        let token_hash = sha256_hex_token(&token_hex);

        let insert = sqlx::query(
            r#"
            INSERT INTO password_reset_tokens (user_id, token_hash, expires_at)
            VALUES ($1, $2, NOW() + INTERVAL '1 hour')
            "#,
        )
        .bind(user_id)
        .bind(&token_hash)
        .execute(&state.db)
        .await;

        if insert.is_ok() {
            email::send_password_reset_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.account_email_from,
                &user_email,
                &token_hex,
            )
            .await;
        }
    }

    StatusCode::OK
}

async fn reset_password(
    State(state): State<Arc<AppState>>,
    Json(body): Json<ResetPasswordRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let token_hex = body.token.trim();
    if token_hex.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid or expired reset link".to_string(),
        ));
    }

    if !password_meets_rules(&body.new_password) {
        return Err((StatusCode::BAD_REQUEST, PASSWORD_RULES_MSG.to_string()));
    }

    let token_hash = sha256_hex_token(token_hex);

    let row: Option<(Uuid, Uuid)> = sqlx::query_as::<_, (Uuid, Uuid)>(
        r#"
        SELECT id, user_id
        FROM password_reset_tokens
        WHERE token_hash = $1
          AND used_at IS NULL
          AND expires_at > NOW()
        "#,
    )
    .bind(&token_hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;

    let Some((token_id, user_id)) = row else {
        return Err((
            StatusCode::BAD_REQUEST,
            "Invalid or expired reset link".to_string(),
        ));
    };

    let new_hash =
        hash_password(&body.new_password).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let mut tx = state.db.begin().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;

    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(&new_hash)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;

    // Older links in the mailbox stop working too.
    sqlx::query("UPDATE password_reset_tokens SET used_at = NOW() WHERE (id = $1 OR user_id = $2) AND used_at IS NULL")
        .bind(token_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;

    tx.commit().await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;

    // Whoever had the old password is signed out everywhere.
    if auth::revoke_all_refresh_tokens(&state, user_id).await.is_err() {
        tracing::error!("reset_password: could not revoke sessions");
    }
    send_password_changed_notice(&state, user_id).await;

    Ok(StatusCode::OK)
}

async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SignupRequest>,
) -> Result<Json<LoginResponse>, (axum::http::StatusCode, String)> {
    use crate::rate_limit as rl;
    // Wrong passwords: 10 per email and 30 per IP every 15 minutes.
    let ip_key = format!("login-ip:{}", rl::client_ip(&headers));
    let email_key = format!("login-email:{}", body.email.trim().to_lowercase());
    if rl::over(&ip_key, 30, rl::MIN15) || rl::over(&email_key, 10, rl::MIN15) {
        return Err(rl::too_many("Too many sign-in attempts. Try again in 15 minutes, or reset your password."));
    }
    let user_id =
        auth::verify_user_credentials(&state.db, &body.email, &body.password)
            .await
            .map_err(|_| {
                rl::hit(&ip_key, rl::MIN15);
                rl::hit(&email_key, rl::MIN15);
                (
                    axum::http::StatusCode::UNAUTHORIZED,
                    "invalid credentials".to_string(),
                )
            })?;

    let suspended: bool = sqlx::query_scalar("SELECT is_suspended FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not load account status".to_string(),
            )
        })?;
    if suspended {
        return Err((
            axum::http::StatusCode::FORBIDDEN,
            "account suspended".to_string(),
        ));
    }

    let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not load role".to_string(),
            )
        })?;

    let totp_enabled: bool = sqlx::query_scalar("SELECT totp_enabled FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not load 2FA status".to_string(),
            )
        })?;

    if totp_enabled {
        let partial_token = issue_two_fa_pending_jwt(&state, user_id, &role).map_err(
            |_| {
                (
                    axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                    "could not issue 2FA token".to_string(),
                )
            },
        )?;
        return Ok(Json(LoginResponse {
            token: None,
            refresh_token: None,
            requires_2fa: true,
            partial_token: Some(partial_token),
        }));
    }

    let (token, refresh_token) = auth::issue_token_pair(&state, user_id, &role)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not issue token".to_string(),
            )
        })?;

    Ok(Json(LoginResponse {
        token: Some(token),
        refresh_token: Some(refresh_token),
        requires_2fa: false,
        partial_token: None,
    }))
}

/// Body token: scripts, and browsers moving a token from local storage to
/// the cookie once. Otherwise the cookie, from our own frontend only.
#[derive(Deserialize, Default)]
struct RefreshRequest {
    #[serde(default)]
    refresh_token: Option<String>,
}

fn presented_refresh_token(state: &AppState, headers: &HeaderMap, body: Option<&RefreshRequest>) -> Option<String> {
    if let Some(t) = body.and_then(|b| b.refresh_token.clone()).filter(|t| !t.is_empty()) {
        return Some(t);
    }
    session_cookie::read(headers).filter(|_| session_cookie::origin_allowed(state, headers))
}

async fn refresh(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Option<Json<RefreshRequest>>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let body_token = body.as_ref().is_some_and(|b| b.refresh_token.as_deref().is_some_and(|t| !t.is_empty()));
    let presented = presented_refresh_token(&state, &headers, body.as_ref().map(|b| &b.0))
        .ok_or((StatusCode::UNAUTHORIZED, "invalid refresh token".to_string()))?;
    let (_, _, token, refresh_token) = auth::rotate_refresh_token(&state, &presented)
        .await
        .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid refresh token".to_string()))?;

    // No new refresh token when another tab just rotated it; the cookie
    // already holds the newer one. A caller without the cookie (the apps)
    // lost the first answer, so it gets another token: the old one, sent
    // again later, would look like theft and sign out every device.
    let refresh_token = match refresh_token {
        None if body_token => auth::reissue_after_race(&state, &presented).await.ok(),
        t => t,
    };
    let json = Json(match refresh_token {
        Some(refresh_token) => serde_json::json!({ "token": token, "refresh_token": refresh_token }),
        None => serde_json::json!({ "token": token }),
    });
    // A caller that sent its token in the body already holds it, so it gets
    // the new one back in the body too. Frontends from before the cookie
    // (a tab left open across a deploy) keep working that way.
    let keep = if body_token { "1" } else { "0" };
    Ok(([(session_cookie::KEEP_BODY_HEADER, keep)], json))
}

async fn logout(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Option<Json<RefreshRequest>>,
) -> impl IntoResponse {
    if let Some(t) = presented_refresh_token(&state, &headers, body.as_ref().map(|b| &b.0)) {
        let _ = auth::revoke_refresh_token(&state, &t).await;
    }
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, session_cookie::clear())])
}

async fn logout_all(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    auth::revoke_all_refresh_tokens(&state, user.id)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not revoke sessions".to_string(),
            )
        })?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, session_cookie::clear())]))
}

pub(crate) fn issue_two_fa_pending_jwt(
    state: &AppState,
    user_id: uuid::Uuid,
    role: &str,
) -> Result<String, auth::AuthError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| auth::AuthError::Internal)?
        .as_secs();
    let exp = now + Duration::from_secs(300).as_secs(); // short-lived (5 minutes)

    let claims = TwoFaPendingClaims {
        sub: user_id.to_string(),
        role: role.to_string(),
        exp: exp as usize,
        two_fa_pending: true,
    };

    encode(
        &Header::new(JwtAlgorithm::HS256),
        &claims,
        &state.jwt_encoding,
    )
    .map_err(|_| auth::AuthError::Internal)
}

fn verify_password_hash(stored_hash: &str, password: &str) -> Result<(), String> {
    let parsed_hash = PasswordHash::new(stored_hash).map_err(|_| "invalid password hash".to_string())?;
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed_hash)
        .map_err(|_| "invalid current password".to_string())?;
    Ok(())
}

fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|_| "could not hash password".to_string())
        .map(|h| h.to_string())
}

fn totp_from_base32_secret(secret_base32: &str, account_name: String) -> Result<TOTP, String> {
    let secret = TotpSecret::Encoded(secret_base32.to_string());
    TOTP::new(
        TotpAlgorithm::SHA1,
        6,
        1,
        30,
        secret.to_bytes().map_err(|_| "invalid 2FA secret".to_string())?,
        Some("Metatron".to_string()),
        account_name,
    )
    .map_err(|e| format!("could not build TOTP: {e}"))
}

const BACKUP_CODE_COUNT: usize = 10;
/// No 0/o, 1/l/i: easy to copy by hand. 31 symbols x 10 = ~50 bits per code.
const BACKUP_CODE_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";

/// Lowercase, keep only letters and digits, so "ABCDE-12345" and "abcde12345" match.
fn normalize_backup_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn hash_backup_code(normalized: &str) -> String {
    hex::encode(Sha256::digest(normalized.as_bytes()))
}

/// Replaces the user's backup codes with a fresh set and returns them (xxxxx-xxxxx).
/// High-entropy random codes, so a plain SHA-256 is enough and allows a direct lookup.
async fn replace_backup_codes(state: &AppState, user_id: Uuid) -> Result<Vec<String>, (StatusCode, String)> {
    let internal = |_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string());
    let codes: Vec<String> = {
        let mut rng = rand::thread_rng();
        (0..BACKUP_CODE_COUNT)
            .map(|_| {
                let raw: String = (0..10)
                    .map(|_| BACKUP_CODE_ALPHABET[rng.gen_range(0..BACKUP_CODE_ALPHABET.len())] as char)
                    .collect();
                format!("{}-{}", &raw[..5], &raw[5..])
            })
            .collect()
    };

    let mut tx = state.db.begin().await.map_err(internal)?;
    sqlx::query("DELETE FROM two_fa_backup_codes WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    for code in &codes {
        sqlx::query("INSERT INTO two_fa_backup_codes (user_id, code_hash) VALUES ($1, $2)")
            .bind(user_id)
            .bind(hash_backup_code(&normalize_backup_code(code)))
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
    }
    tx.commit().await.map_err(internal)?;
    Ok(codes)
}

/// Accepts the current authenticator code, or an unused backup code, which is
/// used up in the same statement so it can never work twice.
async fn second_factor_ok(
    state: &AppState,
    user_id: Uuid,
    totp: &TOTP,
    code: &str,
) -> Result<bool, (StatusCode, String)> {
    let code = code.trim();
    if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) {
        return totp
            .check_current(code)
            .map_err(|_| (StatusCode::BAD_REQUEST, "invalid code".to_string()));
    }
    let normalized = normalize_backup_code(code);
    if normalized.len() != 10 {
        return Ok(false);
    }
    let used: Option<Uuid> = sqlx::query_scalar(
        "UPDATE two_fa_backup_codes SET used_at = NOW()
         WHERE user_id = $1 AND code_hash = $2 AND used_at IS NULL
         RETURNING id",
    )
    .bind(user_id)
    .bind(hash_backup_code(&normalized))
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;
    Ok(used.is_some())
}

fn decode_partial_token(
    state: &AppState,
    partial_token: &str,
) -> Result<TwoFaPendingClaims, (StatusCode, String)> {
    let claims = decode::<TwoFaPendingClaims>(
        partial_token,
        &state.jwt_decoding,
        &Validation::new(JwtAlgorithm::HS256),
    )
    .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid 2FA token".to_string()))?
    .claims;

    if !claims.two_fa_pending {
        return Err((
            StatusCode::UNAUTHORIZED,
            "2FA token not pending".to_string(),
        ));
    }

    Ok(claims)
}

async fn change_email(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ChangeEmailRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let stored_hash: Option<String> = sqlx::query_scalar(
        "SELECT password_hash FROM users WHERE id = $1",
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let stored_hash = stored_hash.ok_or((
        StatusCode::FORBIDDEN,
        "password not set for this account".to_string(),
    ))?;

    verify_password_hash(&stored_hash, &body.current_password)
        .map_err(|e| (StatusCode::UNAUTHORIZED, e))?;

    let old_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(authed.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let new_email = normalize_signup_email(&body.new_email)
        .ok_or((StatusCode::BAD_REQUEST, "Enter a valid email address.".to_string()))?;
    if new_email == old_email.to_lowercase() {
        return Err((StatusCode::BAD_REQUEST, "That's already your email.".to_string()));
    }

    let email_in_use: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM users WHERE LOWER(email) = $1 AND id <> $2",
    )
    .bind(&new_email)
    .bind(authed.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    if email_in_use.is_some() {
        return Err((
            StatusCode::CONFLICT,
            "email already in use".to_string(),
        ));
    }

    // The switch waits until the code sent to the new address is entered.
    let code = new_signup_code();
    sqlx::query(
        r#"
        INSERT INTO email_change_requests (user_id, new_email, code_hash, attempts, expires_at)
        VALUES ($1, $2, $3, 0, NOW() + INTERVAL '15 minutes')
        ON CONFLICT (user_id) DO UPDATE
           SET new_email = EXCLUDED.new_email, code_hash = EXCLUDED.code_hash,
               attempts = 0, expires_at = EXCLUDED.expires_at, created_at = NOW()
        "#,
    )
    .bind(authed.id)
    .bind(&new_email)
    .bind(sha256_hex_token(&code))
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let html = format!(
        r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Here's your code to confirm this as your new metatron email:</p>
<p style="margin:0 0 16px 0;font-family:&#39;Geist Mono&#39;,ui-monospace,Menlo,monospace;font-size:32px;font-weight:600;letter-spacing:8px;color:#15151a;">{code}</p>
<p style="margin:0;font-size:13px;color:#66656e;">Enter it in Settings. It expires in 15 minutes. If you didn't ask for it, you can ignore this email.</p>"#
    );
    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        &new_email,
        &format!("Your metatron code: {code}"),
        &crate::email::shell_html("Confirm your new email", &html),
    )
    .await;

    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct ConfirmEmailChangeRequest {
    pub code: String,
}

async fn confirm_email_change(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ConfirmEmailChangeRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;
    let internal = |_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string());

    let row: Option<(String, String, i32, bool)> = sqlx::query_as(
        "SELECT new_email, code_hash, attempts, expires_at > NOW() FROM email_change_requests WHERE user_id = $1",
    )
    .bind(authed.id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;
    let Some((new_email, code_hash, attempts, fresh)) = row else {
        return Err((StatusCode::NOT_FOUND, "Start again to get a new code.".to_string()));
    };
    if attempts >= SIGNUP_CODE_MAX_ATTEMPTS {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many wrong codes. Send yourself a new one.".to_string(),
        ));
    }
    if !fresh {
        return Err((StatusCode::BAD_REQUEST, "That code has expired. Send yourself a new one.".to_string()));
    }
    let entered: String = body.code.chars().filter(|c| c.is_ascii_digit()).collect();
    if sha256_hex_token(&entered) != code_hash {
        let _ = sqlx::query("UPDATE email_change_requests SET attempts = attempts + 1 WHERE user_id = $1")
            .bind(authed.id)
            .execute(&state.db)
            .await;
        return Err((StatusCode::BAD_REQUEST, "That code doesn't match. Check the email and try again.".to_string()));
    }

    let old_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(authed.id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;

    // Someone may have signed up with the address while the code was out.
    let updated = sqlx::query(
        "UPDATE users SET email = $1 WHERE id = $2 AND NOT EXISTS (SELECT 1 FROM users WHERE LOWER(email) = $1 AND id <> $2)",
    )
    .bind(&new_email)
    .bind(authed.id)
    .execute(&state.db)
    .await
    .map_err(internal)?;
    let _ = sqlx::query("DELETE FROM email_change_requests WHERE user_id = $1")
        .bind(authed.id)
        .execute(&state.db)
        .await;
    if updated.rows_affected() == 0 {
        return Err((StatusCode::CONFLICT, "email already in use".to_string()));
    }

    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        &old_email,
        "Your metatron email has been changed",
        &email::email_changed_notice_html(&new_email),
    )
    .await;

    Ok(Json(serde_json::json!({ "email": new_email })))
}

/// Tells the user their password changed, so a change they didn't make is noticed.
async fn send_password_changed_notice(state: &AppState, user_id: Uuid) {
    let Ok(to) = sqlx::query_scalar::<_, String>("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
    else {
        return;
    };
    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        &to,
        "Your metatron password was changed",
        &email::password_changed_notice_html(),
    )
    .await;
}

async fn change_password(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ChangePasswordRequest>,
) -> Result<Json<AuthResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    if !password_meets_rules(&body.new_password) {
        return Err((StatusCode::BAD_REQUEST, PASSWORD_RULES_MSG.to_string()));
    }

    let stored_hash: Option<String> = sqlx::query_scalar(
        "SELECT password_hash FROM users WHERE id = $1",
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let stored_hash = stored_hash.ok_or((
        StatusCode::FORBIDDEN,
        "password not set for this account".to_string(),
    ))?;

    if !stored_hash.trim().is_empty() {
        verify_password_hash(&stored_hash, &body.current_password)
            .map_err(|e| (StatusCode::UNAUTHORIZED, e))?;
    }

    let new_hash =
        hash_password(&body.new_password).map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    sqlx::query("UPDATE users SET password_hash = $1 WHERE id = $2")
        .bind(new_hash)
        .bind(authed.id)
        .execute(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    // Sign out every other session; this one gets a fresh pair.
    auth::revoke_all_refresh_tokens(&state, authed.id)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not revoke sessions".to_string()))?;
    let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
        .bind(authed.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;
    let (token, refresh_token) = auth::issue_token_pair(&state, authed.id, &role)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not issue token".to_string()))?;

    // A first password (messaging sign-up) isn't a change.
    if !stored_hash.trim().is_empty() {
        send_password_changed_notice(&state, authed.id).await;
    }

    Ok(Json(AuthResponse { token, refresh_token }))
}

#[derive(Deserialize)]
pub struct MessagingSignupQuery {
    pub token: String,
}

async fn messaging_signup(
    State(state): State<Arc<AppState>>,
    Query(q): Query<MessagingSignupQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        r#"SELECT user_id, role::text, channel FROM messaging_onboarding
           WHERE token = $1 AND token_expires_at > NOW() AND state = 'complete'"#,
    )
    .bind(&q.token)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("messaging_signup: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    let (user_id, role, channel) =
        row.ok_or((StatusCode::NOT_FOUND, "invalid or expired link".to_string()))?;

    let (jwt, refresh_token) = auth::issue_token_pair(&state, user_id, &role)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "token error".to_string(),
            )
        })?;

    let _ = sqlx::query("DELETE FROM messaging_onboarding WHERE token = $1")
        .bind(&q.token)
        .execute(&state.db)
        .await;

    // channel: the page sends the user back to that chat when they're done.
    Ok(Json(serde_json::json!({ "token": jwt, "refresh_token": refresh_token, "role": role, "channel": channel })))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct MeResponse {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub is_basic: bool,
    pub is_pro: bool,
    pub is_admin: bool,
    pub is_super_admin: bool,
    pub totp_enabled: bool,
    pub backup_codes_remaining: i64,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub telegram_id: Option<String>,
    pub whatsapp_number: Option<String>,
    pub phone_number: Option<String>,
    pub preferred_channel: Option<String>,
    pub channel_connected_at: Option<chrono::DateTime<chrono::Utc>>,
    /// LinkedIn profile photo, from linkedin_enrichment.
    #[sqlx(default)]
    pub photo_url: Option<String>,
}

async fn update_profile(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<UpdateProfileRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let first = body.first_name.trim();
    let last = body.last_name.trim();
    let first_opt = if first.is_empty() { None } else { Some(first.to_string()) };
    let last_opt = if last.is_empty() { None } else { Some(last.to_string()) };

    sqlx::query(
        r#"
        UPDATE users
        SET first_name = $1,
            last_name = $2
        WHERE id = $3
        "#,
    )
    .bind(first_opt)
    .bind(last_opt)
    .bind(authed.id)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    Ok(StatusCode::OK)
}

#[derive(Serialize, sqlx::FromRow)]
struct IntroSharing {
    share_name: bool,
    share_email: bool,
    share_phone: bool,
    share_linkedin: bool,
    phone: Option<String>,
    linkedin_url: Option<String>,
    org_name: Option<String>,
}

/// What is shared when the user accepts an intro: name, company and email
/// always; phone and LinkedIn as set here (both on by default).
async fn get_intro_sharing(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<IntroSharing>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;
    let row = sqlx::query_as::<_, IntroSharing>(
        r#"SELECT share_name_on_intro AS share_name, share_email_on_intro AS share_email,
                  share_phone_on_intro AS share_phone, share_linkedin_on_intro AS share_linkedin,
                  COALESCE(whatsapp_number, shared_phone, phone_number) AS phone, linkedin_url,
                  COALESCE((SELECT NULLIF(company_name, '') FROM profiles WHERE user_id = users.id LIMIT 1),
                           (SELECT NULLIF(firm_name, '') FROM investor_profiles WHERE user_id = users.id LIMIT 1)) AS org_name
           FROM users WHERE id = $1"#,
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("get_intro_sharing: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "db error".into())
    })?;
    Ok(Json(row))
}

#[derive(Deserialize)]
struct IntroSharingBody {
    share_name: bool,
    share_email: bool,
    share_phone: bool,
    share_linkedin: bool,
}

async fn update_intro_sharing(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<IntroSharingBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;
    // Email or phone always stays on, and email only goes off when there is
    // a phone number to share instead.
    if !body.share_email {
        let has_phone: bool = sqlx::query_scalar("SELECT COALESCE(whatsapp_number, shared_phone, phone_number) IS NOT NULL FROM users WHERE id = $1")
            .bind(authed.id)
            .fetch_one(&state.db)
            .await
            .unwrap_or(false);
        if !body.share_phone || !has_phone {
            return Err((StatusCode::BAD_REQUEST, "Share your email or your phone number.".into()));
        }
    }
    sqlx::query("UPDATE users SET share_phone_on_intro = $2, share_linkedin_on_intro = $3, share_name_on_intro = $4, share_email_on_intro = $5, updated_at = now() WHERE id = $1")
        .bind(authed.id)
        .bind(body.share_phone)
        .bind(body.share_linkedin)
        .bind(body.share_name)
        .bind(body.share_email)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("update_intro_sharing: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "db error".into())
        })?;
    Ok(StatusCode::OK)
}

async fn get_me(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<MeResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let me = sqlx::query_as::<_, MeResponse>(
        r#"
        SELECT
            id,
            email,
            role::text AS role,
            is_basic,
            is_pro,
            is_admin,
            is_super_admin,
            totp_enabled,
            (SELECT COUNT(*) FROM two_fa_backup_codes b
              WHERE b.user_id = users.id AND b.used_at IS NULL) AS backup_codes_remaining,
            first_name,
            last_name,
            telegram_id,
            whatsapp_number,
            phone_number,
            preferred_channel,
            channel_connected_at,
            (SELECT le.person->>'photo' FROM linkedin_enrichment le WHERE le.user_id = users.id) AS photo_url
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    Ok(Json(me))
}

/// Letters and digits that can't be mixed up when read (no 0/O, 1/I/L).
const WHATSAPP_CODE_CHARS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

#[derive(Serialize)]
pub struct WhatsappLinkCodeResponse {
    pub code: String,
}

/// A one-time code the user sends Kevin on WhatsApp. The number is saved only
/// when that message arrives (whatsapp::link_by_code), so it's always the
/// number WhatsApp says sent it, never one typed in.
async fn whatsapp_link_code(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<WhatsappLinkCodeResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    for _ in 0..64 {
        let code: String = {
            let mut rng = rand::thread_rng();
            (0..8)
                .map(|_| WHATSAPP_CODE_CHARS[rng.gen_range(0..WHATSAPP_CODE_CHARS.len())] as char)
                .collect()
        };
        let res = sqlx::query(
            "INSERT INTO whatsapp_link_codes (user_id, code, expires_at) VALUES ($1, $2, NOW() + INTERVAL '15 minutes')",
        )
        .bind(authed.id)
        .bind(&code)
        .execute(&state.db)
        .await;

        match res {
            Ok(_) => return Ok(Json(WhatsappLinkCodeResponse { code })),
            Err(e) if is_pg_unique_violation(&e) => continue,
            Err(e) => {
                tracing::error!("whatsapp_link_code: insert failed: {e}");
                return Err((StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()));
            }
        }
    }

    Err((StatusCode::INTERNAL_SERVER_ERROR, "could not generate unique code".to_string()))
}

async fn two_fa_setup(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<TwoFaSetupResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let (email, totp_enabled): (String, bool) =
        sqlx::query_as("SELECT email, totp_enabled FROM users WHERE id = $1")
            .bind(authed.id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;
    // Setting up again would replace the secret and switch 2FA off without a code.
    if totp_enabled {
        return Err((
            StatusCode::CONFLICT,
            "Two-factor authentication is already on. Turn it off first.".to_string(),
        ));
    }

    let secret = TotpSecret::generate_secret();
    let totp = TOTP::new(
        TotpAlgorithm::SHA1,
        6,
        1,
        30,
        secret.to_bytes().map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid 2FA secret".to_string(),
            )
        })?,
        Some("Metatron".to_string()),
        email.clone(),
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("could not build TOTP: {e}")))?;
    let secret_base32 = totp.get_secret_base32();
    let otpauth_uri = totp.get_url();

    let encrypted_secret =
        crypto::encrypt(&state.encryption_key, &secret_base32).map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;

    sqlx::query(
        r#"
        UPDATE users
        SET totp_secret = $1,
            totp_enabled = FALSE
        WHERE id = $2
        "#,
    )
    .bind(encrypted_secret)
    .bind(authed.id)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    Ok(Json(TwoFaSetupResponse {
        otpauth_uri,
        secret: secret_base32,
    }))
}

async fn two_fa_confirm(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<TwoFaConfirmRequest>,
) -> Result<Json<TwoFaBackupCodesResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let (totp_enabled, totp_secret_enc): (bool, Option<String>) = sqlx::query_as(
        "SELECT totp_enabled, totp_secret FROM users WHERE id = $1",
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp_secret_enc = totp_secret_enc.ok_or((
        StatusCode::BAD_REQUEST,
        "2FA not set up".to_string(),
    ))?;

    // Allow confirming even if already enabled; we just validate the code.
    let secret_base32 = crypto::decrypt(&state.encryption_key, &totp_secret_enc)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(authed.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp = totp_from_base32_secret(&secret_base32, email)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    let ok = totp
        .check_current(&body.code)
        .map_err(|_| (StatusCode::BAD_REQUEST, "invalid code".to_string()))?;

    if !ok {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid 2FA code".to_string(),
        ));
    }

    sqlx::query("UPDATE users SET totp_enabled = TRUE WHERE id = $1")
        .bind(authed.id)
        .execute(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    // Use `totp_enabled` only to avoid an unused variable warning.
    let _ = totp_enabled;

    let backup_codes = replace_backup_codes(&state, authed.id).await?;
    Ok(Json(TwoFaBackupCodesResponse { backup_codes }))
}

async fn two_fa_disable(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<TwoFaDisableRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let (totp_secret_enc, _totp_enabled): (Option<String>, bool) = sqlx::query_as(
        "SELECT totp_secret, totp_enabled FROM users WHERE id = $1",
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp_secret_enc = totp_secret_enc.ok_or((
        StatusCode::BAD_REQUEST,
        "2FA not set up".to_string(),
    ))?;

    let secret_base32 = crypto::decrypt(&state.encryption_key, &totp_secret_enc)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(authed.id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp = totp_from_base32_secret(&secret_base32, email)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if !second_factor_ok(&state, authed.id, &totp, &body.code).await? {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid 2FA code".to_string(),
        ));
    }

    sqlx::query("DELETE FROM two_fa_backup_codes WHERE user_id = $1")
        .bind(authed.id)
        .execute(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    sqlx::query(
        r#"
        UPDATE users
        SET totp_secret = NULL,
            totp_enabled = FALSE
        WHERE id = $1
        "#,
    )
    .bind(authed.id)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    Ok(StatusCode::OK)
}

/// New set of backup codes (the old ones stop working). Needs a current
/// authenticator code or an unused backup code.
async fn two_fa_regenerate_backup_codes(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<TwoFaBackupCodesRequest>,
) -> Result<Json<TwoFaBackupCodesResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let (totp_enabled, totp_secret_enc, email): (bool, Option<String>, String) = sqlx::query_as(
        "SELECT totp_enabled, totp_secret, email FROM users WHERE id = $1",
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp_secret_enc = match (totp_enabled, totp_secret_enc) {
        (true, Some(enc)) => enc,
        _ => return Err((StatusCode::BAD_REQUEST, "2FA not enabled".to_string())),
    };
    let secret_base32 = crypto::decrypt(&state.encryption_key, &totp_secret_enc)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;
    let totp = totp_from_base32_secret(&secret_base32, email)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    if !second_factor_ok(&state, authed.id, &totp, &body.code).await? {
        return Err((StatusCode::BAD_REQUEST, "invalid 2FA code".to_string()));
    }

    let backup_codes = replace_backup_codes(&state, authed.id).await?;
    Ok(Json(TwoFaBackupCodesResponse { backup_codes }))
}

async fn two_fa_login(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TwoFaLoginRequest>,
) -> Result<Json<AuthResponse>, (StatusCode, String)> {
    let claims = decode_partial_token(&state, &body.partial_token)?;
    let user_id = uuid::Uuid::parse_str(&claims.sub)
        .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid token".to_string()))?;
    // Wrong 2FA codes: 10 per account every 15 minutes.
    let twofa_key = format!("2fa:{user_id}");
    if crate::rate_limit::over(&twofa_key, 10, crate::rate_limit::MIN15) {
        return Err(crate::rate_limit::too_many("Too many wrong codes. Try again in 15 minutes."));
    }

    let (totp_enabled, totp_secret_enc): (bool, Option<String>) = sqlx::query_as(
        "SELECT totp_enabled, totp_secret FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::UNAUTHORIZED, "invalid token".to_string()))?;

    if !totp_enabled {
        return Err((StatusCode::FORBIDDEN, "2FA not enabled".to_string()));
    }

    let totp_secret_enc = totp_secret_enc.ok_or((
        StatusCode::FORBIDDEN,
        "2FA secret missing".to_string(),
    ))?;

    let secret_base32 = crypto::decrypt(&state.encryption_key, &totp_secret_enc)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let totp = totp_from_base32_secret(&secret_base32, email)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !second_factor_ok(&state, user_id, &totp, &body.code).await? {
        crate::rate_limit::hit(&twofa_key, crate::rate_limit::MIN15);
        return Err((StatusCode::BAD_REQUEST, "invalid 2FA code".to_string()));
    }

    let (token, refresh_token) = auth::issue_token_pair(&state, user_id, &claims.role)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "could not issue token".to_string(),
            )
        })?;

    let _ = totp_enabled;

    Ok(Json(AuthResponse { token, refresh_token }))
}

async fn telegram_auth(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TelegramAuthRequest>,
) -> Result<Json<AuthResponse>, (axum::http::StatusCode, String)> {
    let expected = state.telegram_bot_secret.as_deref().ok_or((
        axum::http::StatusCode::UNAUTHORIZED,
        "bot auth not configured".to_string(),
    ))?;

    if body.bot_secret != expected {
        return Err((
            axum::http::StatusCode::UNAUTHORIZED,
            "invalid bot secret".to_string(),
        ));
    }

    let _ = &body.telegram_name;
    let existing: Option<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT id, role::text FROM users WHERE telegram_id = $1",
    )
    .bind(&body.telegram_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;

    let (user_id, role) = if let Some((id, role)) = existing {
        (id, role)
    } else if !state.registration_open {
        return Err(registration_closed());
    } else {
        let generated_email = format!("tg_{}@telegram.local", body.telegram_id);
        let user_id: uuid::Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO users (email, telegram_id, role)
            VALUES ($1, $2, 'STARTUP')
            RETURNING id
            "#,
        )
        .bind(generated_email)
        .bind(&body.telegram_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;
        (user_id, "STARTUP".to_string())
    };

    let (token, refresh_token) = auth::issue_token_pair(&state, user_id, &role)
        .await
        .map_err(|_| {
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not issue token".to_string(),
            )
        })?;

    Ok(Json(AuthResponse { token, refresh_token }))
}

#[derive(Serialize)]
pub struct TelegramLinkTokenResponse {
    pub code: String,
}

#[derive(Deserialize)]
pub struct TelegramConfirmRequest {
    pub telegram_id: i64,
    pub code: String,
}

#[derive(Serialize)]
pub struct TelegramConfirmResponse {
    pub ok: bool,
    /// Kevin's welcome for the bot to send, built from the account.
    pub welcome: Option<String>,
}

fn is_pg_unique_violation(e: &sqlx::Error) -> bool {
    match e {
        sqlx::Error::Database(db) => db.code().map(|c| c == "23505").unwrap_or(false),
        _ => false,
    }
}

async fn telegram_link_token(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<TelegramLinkTokenResponse>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    for _ in 0..64 {
        let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
        let res = sqlx::query(
            r#"
            INSERT INTO telegram_link_tokens (user_id, code, expires_at)
            VALUES ($1, $2, NOW() + INTERVAL '15 minutes')
            "#,
        )
        .bind(authed.id)
        .bind(&code)
        .execute(&state.db)
        .await;

        match res {
            Ok(_) => return Ok(Json(TelegramLinkTokenResponse { code })),
            Err(e) if is_pg_unique_violation(&e) => continue,
            Err(e) => {
                tracing::error!("telegram_link_token: insert failed: {e}");
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "database error".to_string(),
                ));
            }
        }
    }

    Err((
        StatusCode::INTERNAL_SERVER_ERROR,
        "could not generate unique code".to_string(),
    ))
}

async fn telegram_confirm(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TelegramConfirmRequest>,
) -> Result<Json<TelegramConfirmResponse>, (StatusCode, String)> {
    let code = body.code.trim();
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return Err((StatusCode::BAD_REQUEST, "invalid code".to_string()));
    }

    let telegram_id_str = body.telegram_id.to_string();

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| {
            tracing::error!("telegram_confirm: begin tx: {e}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "database error".to_string(),
            )
        })?;

    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        r#"
        SELECT id, user_id FROM telegram_link_tokens
        WHERE code = $1 AND used_at IS NULL AND expires_at > NOW()
        FOR UPDATE
        "#,
    )
    .bind(code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("telegram_confirm: lookup token: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    let Some((token_id, user_id)) = row else {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid or expired code".to_string(),
        ));
    };

    // Clear telegram_id from any ghost accounts auto-created by the old bot (tg_XXX@telegram.local)
    // so we can link it to the real platform account.
    sqlx::query(
        r#"
        UPDATE users SET telegram_id = NULL
        WHERE telegram_id = $1 AND email LIKE 'tg_%@telegram.local'
        "#,
    )
    .bind(&telegram_id_str)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("telegram_confirm: clear ghost telegram_id: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    let update_user = sqlx::query(
        r#"
        -- One messaging channel per account: linking Telegram disconnects WhatsApp.
        UPDATE users SET telegram_id = $1, whatsapp_number = NULL,
            channel_connected_at = COALESCE(channel_connected_at, NOW())
        WHERE id = $2
        "#,
    )
    .bind(&telegram_id_str)
    .bind(user_id)
    .execute(&mut *tx)
    .await;

    if let Err(e) = update_user {
        if is_pg_unique_violation(&e) {
            return Err((
                StatusCode::CONFLICT,
                "telegram already linked to another account".to_string(),
            ));
        }
        tracing::error!("telegram_confirm: update user: {e}");
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        ));
    }

    sqlx::query(
        r#"
        UPDATE telegram_link_tokens SET used_at = NOW() WHERE id = $1
        "#,
    )
    .bind(token_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| {
        tracing::error!("telegram_confirm: mark token used: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    tx.commit().await.map_err(|e| {
        tracing::error!("telegram_confirm: commit: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .unwrap_or_default();
    let welcome = crate::routes::onboarding::messaging_welcome(&state, user_id, &role).await;

    Ok(Json(TelegramConfirmResponse { ok: true, welcome: Some(welcome) }))
}

async fn unlink_telegram(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<StatusCode, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    sqlx::query("UPDATE users SET telegram_id = NULL, shared_phone = NULL WHERE id = $1")
        .bind(user.id)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("unlink_telegram: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
        })?;
    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
pub struct OAuthSetupRequest {
    pub phone: String,
    /// `whatsapp` or `telegram`.
    pub channel: String,
    /// `founder` or `investor`.
    pub role: String,
    /// Optional LinkedIn profile URL.
    #[serde(default)]
    pub linkedin_url: Option<String>,
}

/// Finishes an account created by Google, LinkedIn or GitHub sign-in. The
/// provider already verified the email, so this asks for the rest of what
/// sign-up asks for (founder or investor, mobile number, WhatsApp or
/// Telegram) and then runs the usual new-account steps. Only for accounts
/// without a password that haven't chosen a channel yet; returns a new token
/// pair because the role may have changed.
async fn oauth_setup(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<OAuthSetupRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;
    let linkedin = signup_linkedin(body.linkedin_url.as_deref())?;
    let email_addr: Option<String> = sqlx::query_scalar(
        "SELECT email FROM users WHERE id = $1 AND password_hash IS NULL AND preferred_channel IS NULL",
    )
    .bind(authed.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("oauth_setup: lookup: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;
    let Some(email_addr) = email_addr else {
        return Err((StatusCode::CONFLICT, "Your account is already set up.".to_string()));
    };
    let (phone, channel, role) =
        check_signup_details(&state, &body.phone, &body.channel, &body.role, Some(authed.id)).await?;
    let db_role = auth::signup_role_from_frontend(Some(&role));

    sqlx::query(
        "UPDATE users SET role = $2::user_role, phone_number = $3, preferred_channel = $4,
                linkedin_url = COALESCE($5, linkedin_url) WHERE id = $1",
    )
    .bind(authed.id)
    .bind(db_role)
    .bind(&phone)
    .bind(&channel)
    .bind(&linkedin)
    .execute(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("oauth_setup: update: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    crate::linkedin::spawn_refresh(state.clone(), authed.id);
    let (token, refresh_token) =
        finish_signup(&state, authed.id, &email_addr, db_role, None, true).await?;

    Ok(Json(serde_json::json!({
        "token": token,
        "refresh_token": refresh_token,
        "role": db_role,
    })))
}

#[derive(Deserialize)]
pub struct AiSettingsRequest {
    pub provider: String,
    pub api_key: String,
    pub model: String,
}

async fn set_ai_settings(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<AiSettingsRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    if !authed.is_pro {
        return Err((
            StatusCode::FORBIDDEN,
            "pro subscription required".to_string(),
        ));
    }
    let encrypted_api_key = crypto::encrypt(&state.encryption_key, &body.api_key)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    sqlx::query(
        r#"
        UPDATE users
        SET custom_ai_provider = $1,
            custom_ai_api_key = $2,
            custom_ai_model = $3
        WHERE id = $4
        "#,
    )
    .bind(body.provider)
    .bind(encrypted_api_key)
    .bind(body.model)
    .bind(authed.id)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    Ok(StatusCode::OK)
}

#[derive(Serialize, sqlx::FromRow)]
struct AccountExport {
    id: uuid::Uuid,
    email: String,
    role: String,
    organization_id: Option<uuid::Uuid>,
    jurisdiction_country: Option<String>,
    is_accredited: Option<bool>,
    is_pro: bool,
    totp_enabled: bool,
    custom_ai_provider: Option<String>,
    custom_ai_model: Option<String>,
    telegram_id: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct ProfileExport {
    id: uuid::Uuid,
    user_id: uuid::Uuid,
    company_name: Option<String>,
    one_liner: Option<String>,
    stage: Option<String>,
    sector: Option<String>,
    country: Option<String>,
    website: Option<String>,
    pitch_deck_url: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct PitchExport {
    id: uuid::Uuid,
    organization_id: uuid::Uuid,
    created_by: uuid::Uuid,
    title: String,
    description: Option<String>,
    sector: Option<String>,
    stage: Option<String>,
    target_raise: Option<String>,
    currency: Option<String>,
    jurisdiction_country: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct CallExport {
    id: uuid::Uuid,
    user_id: uuid::Uuid,
    original_filename: String,
    mime_type: Option<String>,
    transcript: Option<String>,
    analysis: Option<serde_json::Value>,
    created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct MemoryExport {
    id: uuid::Uuid,
    user_id: uuid::Uuid,
    content: String,
    created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct OauthAccountExport {
    id: uuid::Uuid,
    user_id: uuid::Uuid,
    provider: String,
    provider_uid: String,
    created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct IntroductionExport {
    id: uuid::Uuid,
    investor_user_id: uuid::Uuid,
    startup_user_id: uuid::Uuid,
    status: String,
    note: Option<String>,
    created_at: String,
}

#[derive(Serialize)]
struct ExportPayload {
    account: AccountExport,
    profile: Option<ProfileExport>,
    pitches: Vec<PitchExport>,
    calls: Vec<CallExport>,
    memories: Vec<MemoryExport>,
    oauth_accounts: Vec<OauthAccountExport>,
    introductions: Vec<IntroductionExport>,
    #[serde(flatten)]
    rest: serde_json::Value,
}

/// What the database doesn't clear by itself when an account goes: their own
/// messages, and conversations left empty. Their invoices stay (tax law),
/// with the address they were sent to.
pub(crate) async fn clear_before_delete(db: &mut sqlx::PgConnection, user_id: Uuid) -> Result<(), sqlx::Error> {
    for sql in [
        "UPDATE subscription_invoices SET deleted_account_email = (SELECT email FROM users WHERE id = $1) WHERE user_id = $1",
        "DELETE FROM messages WHERE sender_id = $1",
        "DELETE FROM conversations c USING conversation_participants cp
          WHERE cp.conversation_id = c.id AND cp.user_id = $1
            AND (c.type = 'kevin' OR NOT EXISTS (SELECT 1 FROM messages m WHERE m.conversation_id = c.id))",
    ] {
        sqlx::query(sql).bind(user_id).execute(&mut *db).await?;
    }
    Ok(())
}

/// The rest of what is stored about them, straight from the tables.
async fn export_rest(db: &sqlx::PgPool, user_id: Uuid) -> Result<serde_json::Value, sqlx::Error> {
    const PARTS: &[(&str, &str)] = &[
        ("investor_profile", "SELECT * FROM investor_profiles WHERE user_id = $1"),
        ("connector_profile", "SELECT organisation, bio, speciality, country, website, linkedin_url, created_at, updated_at FROM connector_profiles WHERE user_id = $1"),
        ("kevin_chats", "SELECT role, content, channel, session_id, created_at FROM kevin_chat_turns WHERE user_id = $1 ORDER BY created_at"),
        ("kevin_feedback", "SELECT kind, outcome, reason, detail, created_at FROM kevin_feedback WHERE user_id = $1 ORDER BY created_at"),
        ("matches", "SELECT km.id, km.match_type, COALESCE(p.company_name, ip.firm_name, km.display_name) AS name, km.score, km.reasoning, km.generated_at,
                            km.intro_requested_at, km.intro_accepted_at, km.intro_passed_at, km.owner_passed_at AS hidden_at
                       FROM kevin_matches km LEFT JOIN profiles p ON p.user_id = km.matched_user_id LEFT JOIN investor_profiles ip ON ip.user_id = km.matched_user_id
                      WHERE km.for_user_id = $1 ORDER BY km.generated_at"),
        ("network_contacts", "SELECT role, name, email, firm_or_company, linkedin_url, website, sector_focus, stage_focus, ticket_size, geography, one_liner, notes, is_archived, created_at
                                FROM connector_network_contacts WHERE connector_user_id = $1 ORDER BY created_at"),
        ("messages_sent", "SELECT conversation_id, body, created_at FROM messages WHERE sender_id = $1 ORDER BY created_at"),
        ("invoices", "SELECT amount, currency, payment_method, tier, period_start, period_end, reference, created_at FROM subscription_invoices WHERE user_id = $1 ORDER BY created_at"),
    ];
    let mut out = serde_json::Map::new();
    for (name, sql) in PARTS {
        let rows: serde_json::Value = sqlx::query_scalar(&format!("SELECT COALESCE(jsonb_agg(to_jsonb(t)), '[]'::jsonb) FROM ({sql}) t"))
            .bind(user_id)
            .fetch_one(db)
            .await?;
        out.insert((*name).to_string(), rows);
    }
    Ok(serde_json::Value::Object(out))
}

async fn delete_account(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<StatusCode, (StatusCode, Json<ErrorResponse>)> {
    let authed = require_user(&state, bearer.token())
        .await
        .map_err(|(_, msg)| {
            (
                StatusCode::UNAUTHORIZED,
                Json(ErrorResponse { error: msg }),
            )
        })?;

    let stored_paths: Vec<String> = sqlx::query_scalar(
        "SELECT stored_path FROM call_recordings WHERE user_id = $1",
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("delete account: failed loading file paths for {}: {e}", authed.id);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: "internal error".to_string(),
            }),
        )
    })?;

    // Nothing is final until the commit below, so a failure at any step
    // leaves the account as it was.
    let failed = |e: sqlx::Error| {
        tracing::error!("delete account: transaction failed for {}: {e}", authed.id);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: "internal error".to_string(),
            }),
        )
    };
    let mut tx = state.db.begin().await.map_err(failed)?;

    // investor_profiles, startup_profiles, and kyc_profiles predate the
    // ON DELETE CASCADE convention used elsewhere (e.g. connector_profiles)
    // -- without this, deleting an account that has any of these rows fails
    // on the FK constraint below. Delete explicitly rather than migrating
    // the constraints, since these deletes need to run in this handler
    // regardless.
    for table in ["investor_profiles", "startup_profiles", "kyc_profiles"] {
        let query = format!("DELETE FROM {table} WHERE user_id = $1");
        if let Err(e) = sqlx::query(&query).bind(authed.id).execute(&mut *tx).await {
            tracing::error!("delete account: failed deleting {table} for {}: {e}", authed.id);
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "internal error".to_string(),
                }),
            ));
        }
    }

    // Private deck files live on disk, not in the database: collect them
    // before the profile row cascades away, delete them after.
    let deck_files = crate::deck_store::user_tokens(&state, authed.id).await;
    clear_before_delete(&mut tx, authed.id).await.map_err(failed)?;
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(authed.id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            tracing::error!("delete account: failed deleting user {}: {e}", authed.id);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ErrorResponse {
                    error: "internal error".to_string(),
                }),
            )
        })?;
    // A deleted account must not keep paying. Last before the commit: a
    // cancelled subscription can't be brought back.
    if let Err(e) = crate::routes::stripe_billing::cancel_all_subscriptions(&state, authed.id).await {
        tracing::error!("delete account: failed cancelling subscription for {}: {e}", authed.id);
        return Err((
            StatusCode::BAD_GATEWAY,
            Json(ErrorResponse {
                error: "We couldn't cancel your plan, so your account wasn't deleted. Please try again.".to_string(),
            }),
        ));
    }
    tx.commit().await.map_err(failed)?;

    let mut file_delete_failures = 0usize;
    for stored_path in stored_paths {
        match tokio::fs::remove_file(&stored_path).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                file_delete_failures += 1;
                tracing::error!("delete account: failed deleting file {}: {e}", stored_path);
            }
        }
    }
    crate::deck_store::remove_all(&state, &deck_files).await;

    if file_delete_failures > 0 {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ErrorResponse {
                error: format!(
                    "account deleted, but failed removing {file_delete_failures} uploaded file(s)"
                ),
            }),
        ));
    }

    Ok(StatusCode::NO_CONTENT)
}

async fn export_data(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<ExportPayload>, (StatusCode, String)> {
    let authed = require_user(&state, bearer.token()).await?;

    let account: AccountExport = sqlx::query_as(
        r#"
        SELECT
            id,
            email,
            role::text AS role,
            organization_id,
            jurisdiction_country::text AS jurisdiction_country,
            is_accredited,
            is_pro,
            totp_enabled,
            custom_ai_provider,
            custom_ai_model,
            telegram_id,
            created_at::text AS created_at,
            updated_at::text AS updated_at
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(authed.id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let profile: Option<ProfileExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            user_id,
            company_name,
            one_liner,
            stage,
            sector,
            country::text AS country,
            website,
            pitch_deck_url,
            created_at::text AS created_at,
            updated_at::text AS updated_at
        FROM profiles
        WHERE user_id = $1
        "#,
    )
    .bind(authed.id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let pitches: Vec<PitchExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            organization_id,
            created_by,
            title,
            description,
            sector,
            stage,
            target_raise::text AS target_raise,
            currency::text AS currency,
            jurisdiction_country::text AS jurisdiction_country,
            created_at::text AS created_at,
            updated_at::text AS updated_at
        FROM pitches
        WHERE created_by = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let calls: Vec<CallExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            user_id,
            original_filename,
            mime_type,
            transcript,
            analysis,
            created_at::text AS created_at
        FROM call_recordings
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let memories: Vec<MemoryExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            user_id,
            content,
            created_at::text AS created_at
        FROM kevin_memories
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let oauth_accounts: Vec<OauthAccountExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            user_id,
            provider,
            provider_uid,
            created_at::text AS created_at
        FROM oauth_accounts
        WHERE user_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let introductions: Vec<IntroductionExport> = sqlx::query_as(
        r#"
        SELECT
            id,
            investor_user_id,
            startup_user_id,
            status,
            note,
            created_at::text AS created_at
        FROM introductions
        WHERE investor_user_id = $1 OR startup_user_id = $1
        ORDER BY created_at DESC
        "#,
    )
    .bind(authed.id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string()))?;

    let rest = export_rest(&state.db, authed.id).await.map_err(|e| {
        tracing::error!("export: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
    })?;

    Ok(Json(ExportPayload {
        rest,
        account,
        profile,
        pitches,
        calls,
        memories,
        oauth_accounts,
        introductions,
    }))
}
