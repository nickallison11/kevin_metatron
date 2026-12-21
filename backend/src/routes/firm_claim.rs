//! Claiming a firm or startup from metatron's list on sign-up (2026-12-14).
//!
//! When an account's email or website is at the domain of a firm or startup
//! in the list that nobody has claimed, the dashboard asks "Is this you?".
//! Proof that they belong to it:
//!   - their account email is at the company domain: claim at once;
//!   - otherwise a code sent to a work address at that domain.
//! A claim links the list entry to the account (matches, intros, profile
//! details) and records the proven domain, which shows as Verified.

use std::collections::HashSet;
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
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::domains::{at_domain, company_domain_of_email, email_at, site_domain};
use crate::{email, identity::require_user, state::AppState};

/// Codes sent per account per hour, and to one firm per day.
const CODES_PER_HOUR: i64 = 3;
const CODES_PER_FIRM_PER_DAY: i64 = 5;
const CODE_MINUTES: i64 = 15;
const MAX_ATTEMPTS: i32 = 5;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(suggestions))
        .route("/:contact_id", post(claim_now))
        .route("/:contact_id/code", post(send_code))
        .route("/:contact_id/confirm", post(confirm))
}

fn internal(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!("firm claim: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
}

/// The list's role for an account role.
fn contact_role(role: &str) -> Option<&'static str> {
    match role {
        "INVESTOR" => Some("investor"),
        "STARTUP" => Some("founder"),
        _ => None,
    }
}

/// A list entry's company domain: its website, else its email's domain.
fn contact_domain(website: Option<&str>, email: Option<&str>) -> Option<String> {
    website.and_then(site_domain).or_else(|| email.and_then(company_domain_of_email))
}

#[derive(sqlx::FromRow)]
struct Account {
    id: Uuid,
    email: String,
    role: String,
    website: Option<String>,
}

async fn account(state: &AppState, user_id: Uuid) -> Result<Account, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT u.id, u.email, u.role::text AS role,
                  NULLIF(TRIM(CASE WHEN u.role::text = 'INVESTOR' THEN ip.website ELSE p.website END), '') AS website
             FROM users u
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             LEFT JOIN profiles p ON p.user_id = u.id
            WHERE u.id = $1"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(internal)
}

#[derive(sqlx::FromRow)]
struct Entry {
    id: Uuid,
    role: String,
    name: String,
    firm: Option<String>,
    website: Option<String>,
    email: Option<String>,
    joined_user_id: Option<Uuid>,
}

impl Entry {
    fn display(&self) -> String {
        self.firm.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| self.name.clone())
    }
    fn domain(&self) -> Option<String> {
        contact_domain(self.website.as_deref(), self.email.as_deref())
    }
}

const ENTRY_SQL: &str = "SELECT id, role, name, firm_or_company AS firm, website, email, joined_user_id FROM connector_network_contacts";

/// Unclaimed list entries at one of these domains, for this role.
async fn entries_at(state: &AppState, role: &str, domains: &[String]) -> Result<Vec<Entry>, (StatusCode, String)> {
    let patterns: Vec<String> = domains.iter().map(|d| format!("%{d}%")).collect();
    let rows: Vec<Entry> = sqlx::query_as(&format!(
        "{ENTRY_SQL} WHERE role = $1 AND joined_user_id IS NULL
           AND connector_user_id IN (SELECT id FROM users WHERE role = 'INTERMEDIARY')
           AND (website ILIKE ANY($2) OR email ILIKE ANY($2))
         LIMIT 50"
    ))
    .bind(role)
    .bind(&patterns)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;
    // The SQL is a rough filter; the domain has to match exactly here.
    Ok(rows
        .into_iter()
        .filter(|e| e.domain().map(|d| domains.iter().any(|x| at_domain(x, &d))).unwrap_or(false))
        .collect())
}

/// An entry this account may claim: right role, nobody has it, a company domain.
async fn claimable(state: &AppState, contact_id: Uuid, acct: &Account) -> Result<(Entry, String), (StatusCode, String)> {
    let e: Entry = sqlx::query_as(&format!("{ENTRY_SQL} WHERE id = $1"))
        .bind(contact_id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .ok_or((StatusCode::NOT_FOUND, "Not found.".to_string()))?;
    if contact_role(&acct.role) != Some(e.role.as_str()) {
        return Err((StatusCode::CONFLICT, "This profile belongs to another kind of account.".to_string()));
    }
    if e.joined_user_id.is_some() {
        return Err((StatusCode::CONFLICT, "This profile has already been claimed.".to_string()));
    }
    if already_claimed_one(state, acct.id).await {
        return Err((StatusCode::CONFLICT, "Your account already has a claimed profile.".to_string()));
    }
    let domain = e.domain().ok_or((StatusCode::CONFLICT, "This profile can't be claimed here.".to_string()))?;
    Ok((e, domain))
}

async fn already_claimed_one(state: &AppState, user_id: Uuid) -> bool {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM connector_network_contacts WHERE joined_user_id = $1)")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .unwrap_or(true)
}

pub(crate) async fn record_domain(state: &AppState, user_id: Uuid, domain: &str, method: &str) {
    let _ = sqlx::query(
        "INSERT INTO verified_domains (user_id, domain, method) VALUES ($1, $2, $3) ON CONFLICT (user_id, domain) DO NOTHING",
    )
    .bind(user_id)
    .bind(domain)
    .bind(method)
    .execute(&state.db)
    .await;
}

/// "Is this you?": list entries at the account's email or website domain.
async fn suggestions(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let acct = account(&state, user.id).await?;
    let Some(role) = contact_role(&acct.role) else { return Ok(Json(json!({"suggestions": []}))) };
    if already_claimed_one(&state, user.id).await {
        return Ok(Json(json!({"suggestions": []})));
    }
    let mut domains: Vec<String> = vec![];
    for d in [company_domain_of_email(&acct.email), acct.website.as_deref().and_then(site_domain)].into_iter().flatten() {
        if !domains.contains(&d) {
            domains.push(d);
        }
    }
    if domains.is_empty() {
        return Ok(Json(json!({"suggestions": []})));
    }
    let list: Vec<Value> = entries_at(&state, role, &domains)
        .await?
        .into_iter()
        .take(3)
        .filter_map(|e| {
            let d = e.domain()?;
            Some(json!({
                "id": e.id,
                "name": e.display(),
                "domain": d,
                "website": e.website,
                // Their sign-in email already proves it.
                "instant": email_at(&acct.email, &d),
            }))
        })
        .collect();
    Ok(Json(json!({"suggestions": list})))
}

/// Claim with the account's own email (it is at the company domain).
async fn claim_now(
    State(state): State<Arc<AppState>>,
    Path(contact_id): Path<Uuid>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let acct = account(&state, user.id).await?;
    let (e, domain) = claimable(&state, contact_id, &acct).await?;
    if !email_at(&acct.email, &domain) {
        return Err((StatusCode::FORBIDDEN, format!("To claim {}, confirm an @{domain} email.", e.display())));
    }
    super::outside_intro::link_contact(&state, e.id, user.id).await?;
    record_domain(&state, user.id, &domain, "account_email").await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct CodeBody {
    email: String,
}

fn hash_code(user_id: Uuid, code: &str) -> String {
    hex::encode(Sha256::digest(format!("{user_id}:{code}").as_bytes()))
}

/// Sends a code to a work address at the company domain.
async fn send_code(
    State(state): State<Arc<AppState>>,
    Path(contact_id): Path<Uuid>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CodeBody>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let acct = account(&state, user.id).await?;
    let (e, domain) = claimable(&state, contact_id, &acct).await?;
    let work = body.email.trim().to_lowercase();
    if !email_at(&work, &domain) {
        return Err((StatusCode::BAD_REQUEST, format!("Use an @{domain} email.")));
    }
    if crate::routes::unsubscribe::is_suppressed(&state.db, &work).await {
        return Err((StatusCode::CONFLICT, "We can't send email to that address.".to_string()));
    }
    let (mine, theirs): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM firm_claim_codes WHERE user_id = $1 AND created_at > NOW() - INTERVAL '1 hour'),
                (SELECT COUNT(*) FROM firm_claim_codes WHERE contact_id = $2 AND created_at > NOW() - INTERVAL '1 day')",
    )
    .bind(user.id)
    .bind(e.id)
    .fetch_one(&state.db)
    .await
    .map_err(internal)?;
    if mine >= CODES_PER_HOUR || theirs >= CODES_PER_FIRM_PER_DAY {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Too many codes sent. Try again later.".to_string()));
    }
    let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
    sqlx::query(
        "INSERT INTO firm_claim_codes (user_id, contact_id, email, code_hash, expires_at)
         VALUES ($1, $2, $3, $4, NOW() + make_interval(mins => $5))",
    )
    .bind(user.id)
    .bind(e.id)
    .bind(&work)
    .bind(hash_code(user.id, &code))
    .bind(CODE_MINUTES as i32)
    .execute(&state.db)
    .await
    .map_err(internal)?;
    // While intros go to a test inbox (dev), so do these codes.
    let to = crate::routes::kevin_matches::intro_test_email().unwrap_or_else(|| work.clone());
    let firm = e.display();
    let html = format!(
        r#"<p style="margin:0 0 12px 0;font-size:14px;color:#15151a;">Here's your code to confirm you're at {firm} on metatron:</p>
<p style="margin:0 0 16px 0;font-family:&#39;Geist Mono&#39;,ui-monospace,Menlo,monospace;font-size:32px;font-weight:600;letter-spacing:8px;color:#15151a;">{code}</p>
<p style="margin:0;font-size:13px;color:#66656e;">It expires in {CODE_MINUTES} minutes. If you didn't ask for it, you can ignore this email.</p>"#
    );
    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.account_email_from,
        &to,
        &format!("Your metatron code: {code}"),
        &crate::email::shell_html("Confirm your firm", &html),
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct ConfirmBody {
    email: String,
    code: String,
}

/// Checks the code and claims.
async fn confirm(
    State(state): State<Arc<AppState>>,
    Path(contact_id): Path<Uuid>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ConfirmBody>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let acct = account(&state, user.id).await?;
    let (e, domain) = claimable(&state, contact_id, &acct).await?;
    let work = body.email.trim().to_lowercase();
    let row: Option<(Uuid, String, i32)> = sqlx::query_as(
        "SELECT id, code_hash, attempts FROM firm_claim_codes
          WHERE user_id = $1 AND contact_id = $2 AND email = $3 AND expires_at > NOW()
          ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user.id)
    .bind(e.id)
    .bind(&work)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;
    let Some((id, hash, attempts)) = row else {
        return Err((StatusCode::BAD_REQUEST, "That code has expired. Send a new one.".to_string()));
    };
    if attempts >= MAX_ATTEMPTS {
        return Err((StatusCode::TOO_MANY_REQUESTS, "Too many wrong codes. Send a new one.".to_string()));
    }
    let entered: String = body.code.chars().filter(|c| c.is_ascii_digit()).collect();
    if hash_code(user.id, &entered) != hash {
        let _ = sqlx::query("UPDATE firm_claim_codes SET attempts = attempts + 1 WHERE id = $1").bind(id).execute(&state.db).await;
        return Err((StatusCode::BAD_REQUEST, "That code doesn't match.".to_string()));
    }
    let _ = sqlx::query("DELETE FROM firm_claim_codes WHERE user_id = $1 AND contact_id = $2").bind(user.id).bind(e.id).execute(&state.db).await;
    super::outside_intro::link_contact(&state, e.id, user.id).await?;
    record_domain(&state, user.id, &domain, "work_email").await;
    Ok(Json(json!({"ok": true})))
}

/// Accounts shown as Verified: their website's domain is one they proved
/// (a claim or a work-email code), or their own email is at it.
pub async fn verified_users(db: &sqlx::PgPool, ids: &[Uuid]) -> HashSet<Uuid> {
    let rows: Vec<(Uuid, String, Option<String>, Vec<String>)> = sqlx::query_as(
        r#"SELECT u.id, u.email,
                  NULLIF(TRIM(CASE WHEN u.role::text = 'INVESTOR' THEN ip.website ELSE p.website END), ''),
                  COALESCE(ARRAY(SELECT domain FROM verified_domains v WHERE v.user_id = u.id), '{}')
             FROM users u
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
             LEFT JOIN profiles p ON p.user_id = u.id
            WHERE u.id = ANY($1)"#,
    )
    .bind(ids)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .filter(|(_, email, website, proven)| verified(email, website.as_deref(), proven))
        .map(|(id, ..)| id)
        .collect()
}

fn verified(email: &str, website: Option<&str>, proven: &[String]) -> bool {
    let Some(site) = website.and_then(site_domain) else { return false };
    email_at(email, &site) || proven.iter().any(|d| at_domain(&site, d))
}

#[cfg(test)]
mod tests {
    use super::{contact_domain, verified};

    #[test]
    fn list_entry_domain() {
        assert_eq!(contact_domain(Some("https://www.floodgate.com"), Some("iris@floodgate.com")).as_deref(), Some("floodgate.com"));
        assert_eq!(contact_domain(None, Some("info@yethi.in")).as_deref(), Some("yethi.in"));
        assert_eq!(contact_domain(Some("https://acme.notion.site"), Some("acme@gmail.com")), None);
    }

    #[test]
    fn verified_badge() {
        assert!(verified("iris@floodgate.com", Some("https://floodgate.com"), &[]));
        assert!(verified("iris@gmail.com", Some("floodgate.com"), &["floodgate.com".into()]));
        assert!(!verified("iris@gmail.com", Some("floodgate.com"), &[]));
        assert!(!verified("iris@floodgate.com", None, &[]));
        assert!(!verified("x@acme.notion.site", Some("https://acme.notion.site"), &[]));
    }
}
