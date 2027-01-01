//! The intro page for someone outside metatron (2026-12-14).
//!
//! An intro email to an investor or startup that isn't on metatron carries
//! one link (a random token, no personal data in it). Its page shows who
//! asked and why, takes "I'd like to meet" or "Not for us" with no account,
//! then offers to claim the profile: sign-up opens filled in, and once the
//! account exists every match and waiting intro for that contact moves to it.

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
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use chrono::Utc;
use crate::{email, identity::require_user, state::AppState};

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/:token", get(show))
        .route("/:token/answer", post(answer))
        .route("/:token/claim", post(claim))
}

fn internal(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!("outside intro: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.".to_string())
}

/// Makes the link for one intro email; returns the page URL.
pub async fn create_link(state: &AppState, match_id: Uuid, contact_id: Uuid) -> Option<String> {
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    sqlx::query("INSERT INTO outside_intro_links (token, match_id, contact_id) VALUES ($1, $2, $3)")
        .bind(&token)
        .bind(match_id)
        .bind(contact_id)
        .execute(&state.db)
        .await
        .map_err(|e| tracing::warn!("outside intro link: {e}"))
        .ok()?;
    Some(format!("{}/intro/{token}", state.frontend_url))
}

#[derive(sqlx::FromRow)]
struct Link {
    created_at: chrono::DateTime<chrono::Utc>,
    match_id: Uuid,
    contact_id: Uuid,
    claimed_by: Option<Uuid>,
    requester_id: Uuid,
    requester_role: String,
    requester_email: String,
    own_contact: bool,
    intro_reasoning: Option<String>,
    reasoning: Option<String>,
    intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
    intro_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    contact_role: String,
    contact_name: String,
    contact_firm: Option<String>,
    contact_email: Option<String>,
}

async fn load(state: &AppState, token: &str) -> Result<Link, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT l.created_at, l.match_id, l.contact_id, COALESCE(l.claimed_by, c.joined_user_id) AS claimed_by,
                  km.for_user_id AS requester_id, u.role::text AS requester_role, u.email AS requester_email,
                  km.match_type = 'own_contact' AS own_contact, km.intro_reasoning, km.reasoning, km.intro_accepted_at, km.intro_passed_at,
                  c.role AS contact_role, c.name AS contact_name, c.firm_or_company AS contact_firm,
                  c.email AS contact_email
             FROM outside_intro_links l
             JOIN kevin_matches km ON km.id = l.match_id
             JOIN users u ON u.id = km.for_user_id
             JOIN connector_network_contacts c ON c.id = l.contact_id
            WHERE l.token = $1"#,
    )
    .bind(token)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    .ok_or((StatusCode::NOT_FOUND, "This link isn't valid any more.".to_string()))
}

/// Days an intro link can be used to claim the profile.
const CLAIM_DAYS: i64 = 30;

/// The company domain that may claim, or None when only the exact address
/// can (a webmail address).
fn claim_domain(contact_email: &str) -> Option<String> {
    domain_of(contact_email).filter(|d| !is_free_mail(d))
}

use crate::domains::{base_address, domain_of, is_free_mail};

/// Whether an account with this email may claim a contact Kevin emailed at
/// `contact_email`. Every way to make an account confirms its email (code,
/// or a provider that verified it), so the account's address proves who
/// they are: the same address, or one at the same company domain.
/// `test_inbox` (INTRO_TEST_EMAIL on dev): its +tag variants may claim too.
fn may_claim(account_email: &str, contact_email: &str, test_inbox: Option<&str>) -> bool {
    let account = account_email.trim().to_lowercase();
    if let Some(t) = test_inbox {
        if base_address(&account) == base_address(t) {
            return true;
        }
    }
    let contact = contact_email.trim().to_lowercase();
    if contact.is_empty() || domain_of(&account).is_none() {
        return false;
    }
    if account == contact {
        return true;
    }
    match (claim_domain(&contact), domain_of(&account)) {
        (Some(d), Some(a)) => a == d || a.ends_with(&format!(".{d}")),
        _ => false,
    }
}

/// What the page tells someone about claiming: which email to use.
fn claim_hint(l: &Link) -> Value {
    let expired = Utc::now() - l.created_at > chrono::Duration::days(CLAIM_DAYS);
    let test = crate::routes::kevin_matches::intro_test_email().is_some();
    let domain = if test { None } else { l.contact_email.as_deref().and_then(claim_domain) };
    json!({"expired": expired, "domain": domain})
}

/// The person who asked, as the page shows them.
async fn requester(state: &AppState, l: &Link) -> Value {
    if l.requester_role == "INVESTOR" {
        let row: Option<(Option<String>, Option<String>, Option<String>, Vec<String>)> = sqlx::query_as(
            "SELECT firm_name, COALESCE(NULLIF(TRIM(investment_thesis), ''), bio), website, countries FROM investor_profiles WHERE user_id = $1",
        )
        .bind(l.requester_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
        let (name, about, website, countries) = row.unwrap_or_default();
        json!({"kind": "investor", "name": name.unwrap_or_else(|| "An investor".into()), "about": about, "website": website, "country": crate::countries::names(&countries)})
    } else {
        let row: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, bool)> = sqlx::query_as(
            "SELECT company_name, one_liner, stage, sector, website, country, COALESCE(is_publicly_listed, false) FROM profiles WHERE user_id = $1",
        )
        .bind(l.requester_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
        let (name, about, stage, sector, website, country, listed) = row.unwrap_or_default();
        json!({
            "kind": "startup",
            "name": name.unwrap_or_else(|| "A founder".into()),
            "about": about, "stage": stage, "sector": sector, "website": website, "country": country,
            "page": listed.then(|| format!("/startups/{}", l.requester_id)),
        })
    }
}

async fn view(state: &AppState, l: &Link) -> Value {
    let status = if l.intro_accepted_at.is_some() {
        "accepted"
    } else if l.intro_passed_at.is_some() {
        "declined"
    } else {
        "open"
    };
    let mut from = requester(state, l).await;
    // Contact details only once they said yes.
    if status == "accepted" {
        from["email"] = json!(l.requester_email);
    }
    json!({
        "status": status,
        "from": from,
        // The requester wrote it themselves (reach_out.rs).
        "own_contact": l.own_contact,
        "why": l.intro_reasoning.as_deref().filter(|s| !s.trim().is_empty()).or(l.reasoning.as_deref()),
        "you": {
            "role": if l.contact_role == "founder" { "founder" } else { "investor" },
            "name": l.contact_name,
            "company": l.contact_firm,
            // Not pre-filled while intros go to a test inbox (dev): the
            // sign-up code would go to the real company.
            "email": if crate::routes::kevin_matches::intro_test_email().is_some() { None } else { l.contact_email.clone() },
        },
        "claimed": l.claimed_by.is_some(),
        "claim": claim_hint(l),
    })
}

async fn show(State(state): State<Arc<AppState>>, Path(token): Path<String>) -> Result<Json<Value>, (StatusCode, String)> {
    let l = load(&state, &token).await?;
    Ok(Json(view(&state, &l).await))
}

#[derive(Deserialize)]
struct AnswerBody {
    answer: String,
}

async fn answer(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
    Json(body): Json<AnswerBody>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let l = load(&state, &token).await?;
    let meet = match body.answer.as_str() {
        "meet" => true,
        "pass" => false,
        _ => return Err((StatusCode::BAD_REQUEST, "Unknown answer.".to_string())),
    };
    if l.intro_accepted_at.is_some() || l.intro_passed_at.is_some() {
        return Ok(Json(view(&state, &l).await));
    }
    let column = if meet { "intro_accepted_at" } else { "intro_passed_at" };
    sqlx::query(&format!("UPDATE kevin_matches SET {column} = NOW() WHERE id = $1 AND {column} IS NULL"))
        .bind(l.match_id)
        .execute(&state.db)
        .await
        .map_err(internal)?;
    if let Some(address) = l.contact_email.as_deref() {
        super::outside_email::answered(&state.db, address).await;
    }

    // Tell the person who asked.
    let name = super::kevin_matches::contact_label(l.contact_firm.as_deref(), &l.contact_name).to_string();
    let html = email::outside_answer_html(&name, meet, l.contact_email.as_deref());
    email::send_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        &l.requester_email,
        &if meet { format!("{name} would like to meet") } else { format!("{name} passed") },
        &html,
    )
    .await;

    let l = load(&state, &token).await?;
    Ok(Json(view(&state, &l).await))
}

#[derive(sqlx::FromRow)]
struct ContactFill {
    role: String,
    name: String,
    firm: Option<String>,
    website: Option<String>,
    linkedin: Option<String>,
    one_liner: Option<String>,
}

/// Links an outside contact to the account that proved it is theirs: every
/// match pointing at the contact moves to the account, and an empty profile
/// is filled in. Only the first claim wins. Callers check the proof and the
/// role first.
pub(crate) async fn link_contact(state: &AppState, contact_id: Uuid, user_id: Uuid) -> Result<(), (StatusCode, String)> {
    let c: ContactFill = sqlx::query_as(
        "SELECT role, name, firm_or_company AS firm, website, linkedin_url AS linkedin, one_liner FROM connector_network_contacts WHERE id = $1",
    )
    .bind(contact_id)
    .fetch_one(&state.db)
    .await
    .map_err(internal)?;
    let mut tx = state.db.begin().await.map_err(internal)?;
    sqlx::query("UPDATE outside_intro_links SET claimed_by = $2 WHERE contact_id = $1")
        .bind(contact_id)
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    // Only the first claim wins, even when two arrive at once.
    let taken = sqlx::query(
        "UPDATE connector_network_contacts SET joined_user_id = $2 WHERE id = $1 AND joined_user_id IS NULL",
    )
    .bind(contact_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    if taken.rows_affected() != 1 {
        return Err((StatusCode::CONFLICT, "This profile has already been claimed.".to_string()));
    }
    // Matches that pointed at the contact now point at the account, so
    // waiting intros show on their dashboard. A founder who already has a
    // match with this account keeps that one.
    sqlx::query(
        r#"UPDATE kevin_matches km SET matched_user_id = $2
            WHERE km.contact_id = $1 AND km.matched_user_id IS NULL
              AND NOT EXISTS (SELECT 1 FROM kevin_matches o
                               WHERE o.for_user_id = km.for_user_id AND o.matched_user_id = $2)"#,
    )
    .bind(contact_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;

    let firm = c.firm.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| c.name.clone());
    if c.role != "founder" {
        sqlx::query(
            r#"INSERT INTO investor_profiles (user_id, firm_name, website) VALUES ($1, $2, $3)
               ON CONFLICT (user_id) DO UPDATE SET
                 firm_name = COALESCE(NULLIF(TRIM(investor_profiles.firm_name), ''), EXCLUDED.firm_name),
                 website = COALESCE(NULLIF(TRIM(investor_profiles.website), ''), EXCLUDED.website)"#,
        )
        .bind(user_id)
        .bind(&firm)
        .bind(&c.website)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    } else {
        sqlx::query(
            r#"INSERT INTO profiles (user_id, company_name, one_liner, website, company_linkedin_url) VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT (user_id) DO UPDATE SET
                 company_name = COALESCE(NULLIF(TRIM(profiles.company_name), ''), EXCLUDED.company_name),
                 one_liner = COALESCE(NULLIF(TRIM(profiles.one_liner), ''), EXCLUDED.one_liner),
                 website = COALESCE(NULLIF(TRIM(profiles.website), ''), EXCLUDED.website),
                 company_linkedin_url = COALESCE(NULLIF(TRIM(profiles.company_linkedin_url), ''), EXCLUDED.company_linkedin_url)"#,
        )
        .bind(user_id)
        .bind(&firm)
        .bind(&c.one_liner)
        .bind(&c.website)
        .bind(&c.linkedin)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    }
    tx.commit().await.map_err(internal)?;
    tracing::info!("outside contact {} claimed by {}", contact_id, user_id);
    Ok(())
}

/// Links the new account to the contact: every match pointing at the
/// contact moves to the account, and an empty profile is filled in.
async fn claim(
    State(state): State<Arc<AppState>>,
    Path(token): Path<String>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let l = load(&state, &token).await?;
    if let Some(by) = l.claimed_by {
        if by == user.id {
            return Ok(Json(json!({"ok": true})));
        }
        return Err((StatusCode::CONFLICT, "This profile has already been claimed.".to_string()));
    }
    if Utc::now() - l.created_at > chrono::Duration::days(CLAIM_DAYS) {
        return Err((StatusCode::GONE, "This link has expired. Ask the person who wrote to you for a new intro.".to_string()));
    }
    let account_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;
    let test_inbox = crate::routes::kevin_matches::intro_test_email();
    let contact_email = l.contact_email.clone().unwrap_or_default();
    if !may_claim(&account_email, &contact_email, test_inbox.as_deref()) {
        tracing::warn!("outside contact {} claim refused for {}", l.contact_id, user.id);
        let firm = super::kevin_matches::contact_label(l.contact_firm.as_deref(), &l.contact_name).to_string();
        let how = match claim_domain(&contact_email) {
            Some(d) if test_inbox.is_none() => format!("an @{d} email"),
            _ => "the email address this intro was sent to".to_string(),
        };
        return Err((StatusCode::FORBIDDEN, format!("To claim {firm}, sign up or sign in with {how}.")));
    }
    let want = if l.contact_role == "founder" { "STARTUP" } else { "INVESTOR" };
    if user.role != want {
        return Err((
            StatusCode::CONFLICT,
            format!("This profile belongs to {} account.", if want == "STARTUP" { "a founder" } else { "an investor" }),
        ));
    }

    link_contact(&state, l.contact_id, user.id).await?;
    // Their email at the firm's domain also shows them as Verified.
    if let (Some(mine), Some(theirs)) = (
        crate::domains::company_domain_of_email(&account_email),
        claim_domain(&contact_email),
    ) {
        if crate::domains::at_domain(&mine, &theirs) {
            super::firm_claim::record_domain(&state, user.id, &theirs, "intro_link").await;
        }
    }
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::may_claim;

    #[test]
    fn claim_needs_the_firms_email() {
        // Exact address, and colleagues on the company domain.
        assert!(may_claim("iris@floodgate.com", "iris@floodgate.com", None));
        assert!(may_claim("Mike@Floodgate.com", "iris@floodgate.com", None));
        assert!(may_claim("ann@eu.floodgate.com", "info@floodgate.com", None));
        // Anyone else.
        assert!(!may_claim("iris@gmail.com", "iris@floodgate.com", None));
        assert!(!may_claim("x@floodgate.com.evil.io", "iris@floodgate.com", None));
        assert!(!may_claim("x@notfloodgate.com", "iris@floodgate.com", None));
        // Webmail: only the exact address.
        assert!(may_claim("jo.fund@gmail.com", "jo.fund@gmail.com", None));
        assert!(!may_claim("someone@gmail.com", "jo.fund@gmail.com", None));
        assert!(!may_claim("a@yahoo.co.uk", "b@yahoo.co.uk", None));
        // No address on file: nobody.
        assert!(!may_claim("iris@floodgate.com", "", None));
        // Dev test inbox and its +tags only.
        let t = Some("kevin.metatron.testing+investorbasic@gmail.com");
        assert!(may_claim("kevin.metatron.testing+claim1@gmail.com", "iris@floodgate.com", t));
        assert!(!may_claim("other@gmail.com", "iris@floodgate.com", t));
    }
}
