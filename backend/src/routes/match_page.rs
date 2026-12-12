//! Match page (2026-12-12): a simple, Boardy-style card for one match that
//! Kevin links to on WhatsApp/Telegram. The link is signed for one person
//! and one match, so it opens without signing in. The match's owner can ask
//! for the intro or pass; the person an intro was requested from can accept
//! or decline. The web app itself is mostly settings now.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use uuid::Uuid;

use crate::state::AppState;

/// How long a match link keeps working.
const LINK_DAYS: i64 = 30;
const NOTES_MODEL: &str = "gemini-3.5-flash-lite";

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/:match_id", get(show))
        .route("/:match_id/act", post(act))
        // The same card inside the web app, for the signed-in user.
        .route("/:match_id/me", get(show_me))
        .route("/:match_id/me/act", post(act_me))
}

fn mac(state: &AppState, match_id: Uuid, viewer: Uuid, expires: i64) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&state.encryption_key).expect("hmac key");
    m.update(format!("match:{match_id}:{viewer}:{expires}").as_bytes());
    hex::encode(m.finalize().into_bytes())
}

/// The match page link for `viewer` (the match's owner, or the person an
/// intro was requested from).
pub(crate) fn url(state: &AppState, match_id: Uuid, viewer: Uuid) -> String {
    let expires = (chrono::Utc::now() + chrono::Duration::days(LINK_DAYS)).timestamp();
    format!(
        "{}/m/{match_id}?v={viewer}&t={expires}.{}",
        state.frontend_url.trim_end_matches('/'),
        mac(state, match_id, viewer, expires)
    )
}

#[derive(Deserialize)]
struct Signed {
    v: Uuid,
    t: String,
}

fn verify(state: &AppState, match_id: Uuid, s: &Signed) -> Result<(), (StatusCode, String)> {
    let bad = || (StatusCode::FORBIDDEN, "This link has expired or isn't valid. Ask Kevin for a new one.".to_string());
    let (exp, sig) = s.t.split_once('.').ok_or_else(bad)?;
    let expires: i64 = exp.parse().map_err(|_| bad())?;
    if expires < chrono::Utc::now().timestamp() {
        return Err(bad());
    }
    let expected = mac(state, match_id, s.v, expires);
    let same = expected.len() == sig.len()
        && expected.bytes().zip(sig.bytes()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0;
    if same { Ok(()) } else { Err(bad()) }
}

fn internal<E: std::fmt::Display>(e: E) -> (StatusCode, String) {
    tracing::error!("match page: {e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.".to_string())
}

#[derive(sqlx::FromRow)]
struct MatchRow {
    for_user_id: Uuid,
    matched_user_id: Option<Uuid>,
    score: i32,
    reasoning: Option<String>,
    intro_reasoning: Option<String>,
    intro_requested_at: Option<chrono::DateTime<chrono::Utc>>,
    intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
    intro_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    owner_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    display_name: Option<String>,
    display_one_liner: Option<String>,
    display_sector: Option<String>,
    display_stage: Option<String>,
    display_country: Option<String>,
}

async fn load_match(state: &AppState, match_id: Uuid) -> Result<MatchRow, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT for_user_id, matched_user_id, score, reasoning, intro_reasoning,
                  intro_requested_at, intro_accepted_at, intro_passed_at, owner_passed_at,
                  display_name, display_one_liner, display_sector, display_stage, display_country
             FROM kevin_matches WHERE id = $1"#,
    )
    .bind(match_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    .ok_or((StatusCode::NOT_FOUND, "This match no longer exists.".to_string()))
}

/// Who is looking: the match's owner, or the person an intro was asked from.
#[derive(PartialEq, Clone, Copy)]
enum Side {
    Owner,
    Recipient,
}

fn side(m: &MatchRow, viewer: Uuid) -> Result<Side, (StatusCode, String)> {
    if m.for_user_id == viewer {
        Ok(Side::Owner)
    } else if m.matched_user_id == Some(viewer) && m.intro_requested_at.is_some() {
        Ok(Side::Recipient)
    } else {
        Err((StatusCode::FORBIDDEN, "This link isn't for this match.".to_string()))
    }
}

/// The person or company shown on the card.
#[derive(Serialize, Default)]
struct Card {
    kind: String, // "startup" | "investor"
    name: String,
    person: Option<String>,
    headline: Option<String>,
    location: Option<String>,
    logo_url: Option<String>,
    website: Option<String>,
    linkedin_url: Option<String>,
    /// Short facts shown in one line under the name (stage, sector).
    tags: Vec<String>,
    details: Vec<String>,
    in_short: Option<String>,
    notes: Vec<String>,
    /// From LinkedIn (via a data provider): the person behind the card.
    person_headline: Option<String>,
    person_photo: Option<String>,
    /// Past roles, "Founder, Phoenix Eleven Capital (2019–2024)".
    career: Vec<String>,
}

/// LinkedIn data fills gaps; what the user typed on metatron always wins.
fn add_linkedin(card: &mut Card, e: &crate::linkedin::Enrichment) {
    if let Some(c) = &e.company {
        if card.logo_url.is_none() {
            card.logo_url = c.logo.clone();
        }
        if card.website.is_none() {
            card.website = c.website.clone();
        }
        if card.location.is_none() {
            card.location = c.hq.clone();
        }
        if card.kind == "startup" {
            if let Some(size) = &c.size {
                card.tags.push(size.replace(" employees", " staff"));
            }
            if let Some(y) = c.founded {
                card.tags.push(format!("Founded {y}"));
            }
        }
    }
    if let Some(p) = &e.person {
        if card.person.is_none() {
            card.person = p.name.clone().map(|n| if card.kind == "startup" { format!("Founder: {n}") } else { n });
        }
        card.person_headline = p.headline.clone();
        card.person_photo = p.photo.clone();
        card.career = p
            .roles
            .iter()
            .filter(|r| r.to.is_some())
            .take(3)
            .map(|r| format!("{}, {}{}", r.title, r.company, crate::linkedin::years(r)))
            .collect();
        if card.kind == "investor" {
            if card.logo_url.is_none() {
                card.logo_url = p.photo.clone();
            }
            if card.location.is_none() {
                card.location = p.location.clone();
            }
        }
    }
}

#[derive(sqlx::FromRow)]
struct Person {
    role: String,
    first_name: Option<String>,
    last_name: Option<String>,
    logo_url: Option<String>,
    linkedin_url: Option<String>,
    /// The user's own headline (wins over LinkedIn's).
    own_headline: Option<String>,
    updated_at: Option<chrono::DateTime<chrono::Utc>>,
    // startup
    company_name: Option<String>,
    one_liner: Option<String>,
    stage: Option<String>,
    sector: Option<String>,
    p_country: Option<String>,
    p_website: Option<String>,
    company_linkedin_url: Option<String>,
    deck_text: Option<String>,
    pitch_deck_url: Option<String>,
    // investor
    firm_name: Option<String>,
    bio: Option<String>,
    investment_thesis: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
    i_country: Option<String>,
    i_website: Option<String>,
}

async fn load_person(state: &AppState, user_id: Uuid) -> Result<Option<Person>, (StatusCode, String)> {
    sqlx::query_as(
        r#"SELECT u.role::text AS role, u.first_name, u.last_name, COALESCE(u.icon_url, u.logo_url) AS logo_url, u.linkedin_url, u.headline AS own_headline,
                  GREATEST(p.updated_at, ip.updated_at) AS updated_at,
                  p.company_name, p.one_liner, p.stage, p.sector, p.country AS p_country,
                  p.website AS p_website, p.company_linkedin_url, p.deck_text, p.pitch_deck_url,
                  ip.firm_name, ip.bio, ip.investment_thesis, ip.sectors, ip.stages,
                  ip.ticket_size_min, ip.ticket_size_max, ip.country AS i_country, ip.website AS i_website
             FROM users u
             LEFT JOIN profiles p ON p.user_id = u.id
             LEFT JOIN investor_profiles ip ON ip.user_id = u.id
            WHERE u.id = $1 AND NOT COALESCE(u.is_suspended, false)"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)
}

fn money(n: i64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if m.fract() == 0.0 { format!("${m:.0}M") } else { format!("${m:.1}M") }
    } else if n >= 1_000 {
        format!("${}K", n / 1_000)
    } else {
        format!("${n}")
    }
}

fn clean(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn card_for(p: &Person) -> Card {
    let person = match (clean(&p.first_name), clean(&p.last_name)) {
        (Some(f), Some(l)) => Some(format!("{f} {l}")),
        (Some(f), None) => Some(f),
        _ => None,
    };
    if p.role == "INVESTOR" {
        let mut details = Vec::new();
        if let Some(s) = p.sectors.as_ref().filter(|s| !s.is_empty()) {
            details.push(format!("Sectors: {}", s.join(", ")));
        }
        if let Some(s) = p.stages.as_ref().filter(|s| !s.is_empty()) {
            details.push(format!("Stages: {}", s.join(", ")));
        }
        match (p.ticket_size_min, p.ticket_size_max) {
            (Some(a), Some(b)) if b > 0 => details.push(format!("Cheque size: {} to {}", money(a), money(b))),
            (Some(a), None) if a > 0 => details.push(format!("Cheque size: from {}", money(a))),
            _ => {}
        }
        Card {
            kind: "investor".into(),
            name: clean(&p.firm_name).or_else(|| person.clone()).unwrap_or_else(|| "Investor".into()),
            headline: person.as_ref().and(clean(&p.firm_name)).map(|f| format!("Investor at {f}")),
            person,
            location: clean(&p.i_country),
            logo_url: clean(&p.logo_url),
            website: clean(&p.i_website),
            linkedin_url: clean(&p.linkedin_url),
            details,
            ..Default::default()
        }
    } else {
        let cap = |s: String| {
            let mut c = s.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        };
        let tags: Vec<String> = [clean(&p.stage).map(cap), clean(&p.sector)].into_iter().flatten().collect();
        Card {
            kind: "startup".into(),
            name: clean(&p.company_name).unwrap_or_else(|| "Startup".into()),
            headline: clean(&p.one_liner),
            person: person.map(|n| format!("Founder: {n}")),
            location: clean(&p.p_country),
            logo_url: clean(&p.logo_url),
            website: clean(&p.p_website),
            linkedin_url: clean(&p.company_linkedin_url).or_else(|| clean(&p.linkedin_url)),
            tags,
            ..Default::default()
        }
    }
}

/// What Kevin writes about a profile: a one-line summary and up to three
/// notes, from the profile, thesis and deck only. Made once per profile
/// version and kept.
async fn notes_for(
    state: &AppState,
    user_id: Uuid,
    p: &Person,
    linkedin: Option<&crate::linkedin::Enrichment>,
) -> (Option<String>, Vec<String>) {
    let cached: Option<(String, Value, chrono::DateTime<chrono::Utc>)> =
        sqlx::query_as("SELECT in_short, notes, made_at FROM profile_notes WHERE user_id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten();
    let as_list = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).take(3).collect())
            .unwrap_or_default()
    };
    if let Some((in_short, notes, made_at)) = &cached {
        if p.updated_at.map_or(true, |u| u <= *made_at) {
            return (Some(in_short.clone()), as_list(notes));
        }
    }
    let Some(api_key) = state.ai_api_key.as_deref() else {
        return cached.map(|(s, n, _)| (Some(s), as_list(&n))).unwrap_or_default();
    };

    let mut facts = Vec::new();
    let mut push = |label: &str, v: Option<String>| {
        if let Some(v) = v {
            facts.push(format!("{label}: {v}"));
        }
    };
    if p.role == "INVESTOR" {
        push("Firm", clean(&p.firm_name));
        push("About", clean(&p.bio));
        push("Thesis", clean(&p.investment_thesis));
        push("Sectors", p.sectors.as_ref().map(|s| s.join(", ")));
        push("Stages", p.stages.as_ref().map(|s| s.join(", ")));
        push("Cheque min (USD)", p.ticket_size_min.map(|n| n.to_string()));
        push("Cheque max (USD)", p.ticket_size_max.map(|n| n.to_string()));
        push("Country", clean(&p.i_country));
    } else {
        push("Company", clean(&p.company_name));
        push("One-liner", clean(&p.one_liner));
        push("Stage", clean(&p.stage));
        push("Sector", clean(&p.sector));
        push("Country", clean(&p.p_country));
        push("Pitch deck (excerpt)", clean(&p.deck_text).map(|t| t.chars().take(3000).collect()));
    }
    if let Some(e) = linkedin {
        let who = if p.role == "INVESTOR" { "The investor" } else { "The founder" };
        if let Some(sm) = e.person.as_ref().and_then(crate::linkedin::Person::summary) {
            push(&format!("{who} on LinkedIn"), Some(sm));
        }
        if let Some(c) = &e.company {
            let bits: Vec<String> = [c.industry.clone(), c.size.clone(), c.founded.map(|y| format!("founded {y}"))]
                .into_iter()
                .flatten()
                .collect();
            if !bits.is_empty() {
                push("Company on LinkedIn", Some(bits.join(", ")));
            }
        }
    }
    if facts.is_empty() {
        return (None, Vec::new());
    }
    let system = "You write the short summary on a match card that a founder or investor reads before deciding to meet. \
Use only the facts given; never add anything that isn't there. Plain text, no markdown. \
in_short: one line, at most 14 words, what they do (an investor: what and where they back; a startup: what they build and for whom). \
notes: up to 3 short, specific facts (amounts with currency symbols, stage, market, traction, team), at most 25 words each; leave out anything vague.";
    let prompt = format!("{}\n\nReturn {{\"in_short\": \"...\", \"notes\": [\"...\"]}}", facts.join("\n"));
    match crate::ai::complete_json_object(&state.http_client, "gemini", api_key, NOTES_MODEL, system, &prompt).await {
        Ok((v, usage)) => {
            crate::cost::record_llm_usage(&state.db, None, None, None, "match_card_notes", "gemini", NOTES_MODEL, usage.input_tokens, usage.output_tokens).await;
            let in_short = v["in_short"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let notes = as_list(&v["notes"]);
            if let Some(s) = &in_short {
                let _ = sqlx::query(
                    r#"INSERT INTO profile_notes (user_id, in_short, notes, made_at) VALUES ($1, $2, $3, NOW())
                       ON CONFLICT (user_id) DO UPDATE SET in_short = EXCLUDED.in_short, notes = EXCLUDED.notes, made_at = NOW()"#,
                )
                .bind(user_id)
                .bind(s)
                .bind(json!(notes))
                .execute(&state.db)
                .await;
            }
            (in_short, notes)
        }
        Err(e) => {
            tracing::warn!("match card notes: {e}");
            cached.map(|(s, n, _)| (Some(s), as_list(&n))).unwrap_or_default()
        }
    }
}

/// GET /match-page/:match_id?v=&t= — the card, why it fits, and what the
/// viewer can do.
async fn show(
    State(state): State<Arc<AppState>>,
    Path(match_id): Path<Uuid>,
    Query(s): Query<Signed>,
) -> Result<Json<Value>, (StatusCode, String)> {
    verify(&state, match_id, &s)?;
    view(&state, match_id, s.v).await.map(Json)
}

/// GET /match-page/:match_id/me — the card for the signed-in user.
async fn show_me(
    State(state): State<Arc<AppState>>,
    Path(match_id): Path<Uuid>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    view(&state, match_id, user.id).await.map(Json)
}

async fn view(state: &Arc<AppState>, match_id: Uuid, viewer: Uuid) -> Result<Value, (StatusCode, String)> {
    let state = state.clone();
    let s = Signed { v: viewer, t: String::new() };
    let m = load_match(&state, match_id).await?;
    let side = side(&m, s.v)?;
    let other = match side {
        Side::Owner => m.matched_user_id,
        Side::Recipient => Some(m.for_user_id),
    };

    let mut deck_url = None;
    let card = match other {
        Some(uid) => {
            let Some(p) = load_person(&state, uid).await? else {
                return Err((StatusCode::NOT_FOUND, "This account is no longer available.".to_string()));
            };
            let mut card = card_for(&p);
            let linkedin = crate::linkedin::load(&state, uid).await;
            if let Some(e) = &linkedin {
                add_linkedin(&mut card, e);
            }
            if let Some(h) = clean(&p.own_headline) {
                card.person_headline = Some(h);
            }
            crate::linkedin::spawn_refresh(state.clone(), uid);
            let (in_short, notes) = notes_for(&state, uid, &p, linkedin.as_ref()).await;
            card.in_short = in_short;
            card.notes = notes;
            if p.role == "STARTUP" {
                if let Some(url) = clean(&p.pitch_deck_url) {
                    let can: bool = sqlx::query_scalar("SELECT can_view_deck($1, $2)")
                        .bind(s.v)
                        .bind(uid)
                        .fetch_one(&state.db)
                        .await
                        .unwrap_or(false);
                    if can {
                        deck_url = Some(crate::deck_store::signed_url(&state, &url, chrono::Duration::days(1)));
                    }
                }
            }
            card
        }
        // A connector's investor contact: only what the match stored.
        None => Card {
            kind: "investor".into(),
            name: clean(&m.display_name).unwrap_or_else(|| "Investor".into()),
            headline: clean(&m.display_one_liner),
            location: clean(&m.display_country),
            details: [clean(&m.display_sector).map(|s| format!("Sectors: {s}")), clean(&m.display_stage).map(|s| format!("Stages: {s}"))]
                .into_iter()
                .flatten()
                .collect(),
            ..Default::default()
        },
    };

    let why = match side {
        Side::Owner => clean(&m.reasoning),
        Side::Recipient => clean(&m.intro_reasoning).or_else(|| clean(&m.reasoning)),
    };
    let status = if m.intro_accepted_at.is_some() {
        "accepted"
    } else if m.intro_passed_at.is_some() {
        "declined"
    } else if m.owner_passed_at.is_some() {
        "passed"
    } else if m.intro_requested_at.is_some() {
        "requested"
    } else {
        "open"
    };
    let actions: Vec<&str> = match (side, status) {
        (Side::Owner, "open") => vec!["intro", "pass"],
        (Side::Recipient, "requested") => vec!["accept", "decline"],
        _ => vec![],
    };
    let viewer_row: Option<(Option<String>, String)> = sqlx::query_as("SELECT first_name, role::text FROM users WHERE id = $1")
        .bind(s.v)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();
    let (viewer_name, viewer_role) = viewer_row.map_or((None, None), |(n, r)| (n, Some(r)));

    Ok(json!({
        "viewer_name": viewer_name,
        "viewer_role": viewer_role,
        "other_user_id": other,
        "side": if side == Side::Owner { "owner" } else { "recipient" },
        "card": card,
        "score": m.score,
        "why": why,
        "deck_url": deck_url,
        "status": status,
        "actions": actions,
    }))
}

#[derive(Deserialize)]
struct Act {
    action: String,
    reason: Option<String>,
}

/// POST /match-page/:match_id/act?v=&t= {action: intro|pass|accept|decline, reason?}
async fn act(
    State(state): State<Arc<AppState>>,
    Path(match_id): Path<Uuid>,
    Query(s): Query<Signed>,
    Json(body): Json<Act>,
) -> Result<Json<Value>, (StatusCode, String)> {
    verify(&state, match_id, &s)?;
    do_act(&state, match_id, s.v, body).await.map(Json)
}

/// POST /match-page/:match_id/me/act — the same actions, signed in.
async fn act_me(
    State(state): State<Arc<AppState>>,
    Path(match_id): Path<Uuid>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<Act>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let user = crate::identity::require_user(&state, bearer.token()).await?;
    do_act(&state, match_id, user.id, body).await.map(Json)
}

async fn do_act(state: &Arc<AppState>, match_id: Uuid, viewer: Uuid, body: Act) -> Result<Value, (StatusCode, String)> {
    let state = state.clone();
    let s = Signed { v: viewer, t: String::new() };
    let m = load_match(&state, match_id).await?;
    let side = side(&m, s.v)?;
    let reason = body.reason.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string);
    // Passing or declining with a reason teaches matching what to avoid.
    let note = |what: &str| {
        let r = reason.clone();
        let detail = match &r {
            Some(r) => format!("{what} (from the match page). What was missing: {r}"),
            None => format!("{what} (from the match page)."),
        };
        // The page's chips, as matching's reason codes.
        let code = match r.as_deref() {
            Some("Sector") => Some("sector"),
            Some("Stage") => Some("too_early"),
            Some("Cheque size") => Some("ticket_size"),
            Some("Region") => Some("geography"),
            Some("Traction") => Some("traction"),
            Some("Not now") => Some("not_now"),
            Some(_) => Some("other"),
            None => None,
        };
        json!({
            "kind": "intro_outcome",
            "detail": detail,
            "outcome": "passed",
            "reason": code,
            "about_user_id": if side == Side::Owner { m.matched_user_id.map(|u| u.to_string()) } else { Some(m.for_user_id.to_string()) },
        })
    };

    match (side, body.action.as_str()) {
        (Side::Owner, "intro") => {
            let role: String = sqlx::query_scalar("SELECT role::text FROM users WHERE id = $1")
                .bind(s.v)
                .fetch_one(&state.db)
                .await
                .map_err(internal)?;
            crate::routes::kevin_matches::request_intro_for(&state, s.v, &role, match_id).await?;
            Ok(json!({ "status": "requested" }))
        }
        (Side::Owner, "pass") => {
            sqlx::query("UPDATE kevin_matches SET owner_passed_at = NOW() WHERE id = $1")
                .bind(match_id)
                .execute(&state.db)
                .await
                .map_err(internal)?;
            let name = clean(&m.display_name).unwrap_or_else(|| "this match".into());
            crate::routes::kevin_feedback::record(&state, s.v, &note(&format!("Passed on {name}"))).await;
            Ok(json!({ "status": "passed" }))
        }
        (Side::Recipient, "accept" | "decline") => {
            let accept = body.action == "accept";
            crate::routes::kevin_matches::answer_intro_request(&state, s.v, match_id, accept).await?;
            if !accept {
                crate::routes::kevin_feedback::record(&state, s.v, &note("Declined an intro request")).await;
            }
            Ok(json!({ "status": if accept { "accepted" } else { "declined" } }))
        }
        _ => Err((StatusCode::BAD_REQUEST, "That isn't possible for this match any more.".to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::money;

    #[test]
    fn cheque_sizes() {
        assert_eq!(money(1_000_000), "$1M");
        assert_eq!(money(2_500_000), "$2.5M");
        assert_eq!(money(250_000), "$250K");
    }
}
