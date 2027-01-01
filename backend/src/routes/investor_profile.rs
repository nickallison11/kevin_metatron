use std::sync::Arc;

use axum::{
    extract::State,
    routing::{get, post},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::{require_role, require_user, AuthedUser};
use crate::countries::clean_codes;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_own).put(put_own))
        .route("/all", get(list_all))
        // Founder reviews of investors (routes/investor_ratings.rs).
        .route("/public/:investor_id", get(super::investor_ratings::get_investor_public))
        .route("/public/:investor_id/review", post(super::investor_ratings::post_investor_review))
        .route("/review-summaries", get(super::investor_ratings::review_summaries))
        .route("/website-fill", post(super::website_fill::investor_fill))
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InvestorProfileDto {
    pub firm_name: Option<String>,
    pub bio: Option<String>,
    pub investment_thesis: Option<String>,
    pub sectors: Option<Vec<String>>,
    pub stages: Option<Vec<String>>,
    pub ticket_size_min: Option<i64>,
    pub ticket_size_max: Option<i64>,
    /// The main country they're based in: the first of `countries`.
    pub country: Option<String>,
    /// Every country they're based in, as 2-letter codes, main one first.
    /// Left out of a save (older apps), the other stored ones are kept.
    #[serde(default)]
    pub countries: Option<Vec<String>>,
    /// Where they invest: regions and countries by name. Left out of a save
    /// (older apps), the stored list is kept.
    #[serde(default)]
    pub geographies: Option<Vec<String>>,
    pub investor_tier: Option<String>,
    #[serde(default)]
    pub is_accredited: bool,
    #[serde(default)]
    pub pass_message_template: Option<String>,
    #[serde(default)]
    pub website: Option<String>,
    /// The investor's own LinkedIn (users.linkedin_url).
    #[serde(default)]
    pub linkedin_url: Option<String>,
    /// The investment team: [{name, role, linkedin}]. Left out of a save,
    /// the stored team is kept.
    #[serde(default)]
    pub team_members: Option<Vec<TeamMember>>,
    /// Read-only: their Investor Score with the full breakdown.
    #[serde(default, skip_deserializing)]
    pub investor_score: Option<crate::investor_score::InvestorScore>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq)]
pub struct TeamMember {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub linkedin: String,
}

/// Trims each member and drops rows without a name; at most 20.
pub fn clean_team(team: &[TeamMember]) -> Vec<TeamMember> {
    team.iter()
        .map(|m| TeamMember {
            name: m.name.trim().chars().take(120).collect(),
            role: m.role.trim().chars().take(120).collect(),
            linkedin: m.linkedin.trim().chars().take(300).collect(),
        })
        .filter(|m| !m.name.is_empty())
        .take(20)
        .collect()
}

/// Trims each place and drops repeats; at most 30.
pub(crate) fn clean_places(places: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in places.iter().map(|p| p.trim().chars().take(60).collect::<String>()) {
        if !p.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out.truncate(30);
    out
}

/// The countries to store, main one first. Older apps send only `country`:
/// it then takes the main one's place and the others stay.
fn bases(country: Option<&str>, countries: Option<&[String]>, saved: &[String]) -> Vec<String> {
    let main = country.and_then(|c| clean_codes(&[c.to_string()]).pop());
    let mut all = match (countries, &main) {
        (Some(c), _) => clean_codes(c),
        (None, Some(_)) => clean_codes(saved),
        (None, None) => vec![],
    };
    if let Some(m) = main {
        match all.iter().position(|c| *c == m) {
            Some(i) => all[..=i].rotate_right(1),
            None if all.is_empty() => all.push(m),
            None => all[0] = m,
        }
    }
    all
}

/// Reads the stored JSON; anything malformed reads as no team.
pub fn team_from_json(v: Option<serde_json::Value>) -> Vec<TeamMember> {
    v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct InvestorPublicDto {
    pub user_id: Uuid,
    pub firm_name: Option<String>,
    pub bio: Option<String>,
    pub sectors: Option<Vec<String>>,
    pub stages: Option<Vec<String>>,
    pub ticket_size_min: Option<i64>,
    pub ticket_size_max: Option<i64>,
    pub country: Option<String>,
    pub countries: Vec<String>,
    pub logo_url: Option<String>,
    /// Profile completeness; breakdown only for Basic/Pro viewers.
    #[sqlx(skip)]
    pub investor_score: Option<crate::investor_score::InvestorScore>,
    /// Proved they belong to the firm at their website's domain.
    #[sqlx(skip)]
    pub verified: bool,
}

#[derive(sqlx::FromRow)]
struct InvestorRow {
    firm_name: Option<String>,
    bio: Option<String>,
    investment_thesis: Option<String>,
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
    country: Option<String>,
    countries: Vec<String>,
    geographies: Option<Vec<String>>,
    investor_tier: Option<String>,
    is_accredited: bool,
    pass_message_template: Option<String>,
    website: Option<String>,
    linkedin_url: Option<String>,
    team_members: Option<serde_json::Value>,
}

async fn fetch_dto(
    state: &AppState,
    user_id: Uuid,
) -> Result<InvestorProfileDto, (axum::http::StatusCode, String)> {
    let row = sqlx::query_as::<_, InvestorRow>(
        r#"
        SELECT ip.firm_name, ip.bio, ip.investment_thesis, ip.sectors, ip.stages,
               ip.ticket_size_min, ip.ticket_size_max, ip.country, ip.countries, ip.geographies, ip.investor_tier,
               COALESCE(ip.is_accredited, false) AS is_accredited, ip.pass_message_template, ip.website,
               u.linkedin_url, ip.team_members
        FROM users u LEFT JOIN investor_profiles ip ON ip.user_id = u.id
        WHERE u.id = $1 AND ip.user_id IS NOT NULL
        "#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let mut dto = row.map(into_dto).unwrap_or_default();
    if dto.linkedin_url.is_none() {
        dto.linkedin_url = sqlx::query_scalar("SELECT linkedin_url FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .ok()
            .flatten()
            .flatten();
    }
    dto.investor_score = crate::investor_score::for_user(&state.db, user_id).await;
    Ok(dto)
}

async fn get_own(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<InvestorProfileDto>, (axum::http::StatusCode, String)> {
    let AuthedUser { id, .. } =
        require_role(&state, bearer.token(), &["INVESTOR"]).await?;

    Ok(Json(fetch_dto(&state, id).await?))
}

fn into_dto(r: InvestorRow) -> InvestorProfileDto {
    InvestorProfileDto {
        firm_name: r.firm_name,
        bio: r.bio,
        investment_thesis: r.investment_thesis,
        sectors: r.sectors,
        stages: r.stages,
        ticket_size_min: r.ticket_size_min,
        ticket_size_max: r.ticket_size_max,
        country: r.country,
        countries: Some(r.countries),
        geographies: r.geographies,
        investor_tier: r.investor_tier,
        is_accredited: r.is_accredited,
        pass_message_template: r.pass_message_template,
        website: r.website,
        linkedin_url: r.linkedin_url,
        team_members: Some(team_from_json(r.team_members)),
        investor_score: None,
    }
}

async fn put_own(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<InvestorProfileDto>,
) -> Result<Json<InvestorProfileDto>, (axum::http::StatusCode, String)> {
    let AuthedUser { id, .. } =
        require_role(&state, bearer.token(), &["INVESTOR"]).await?;

    let stored: Option<Vec<String>> = sqlx::query_scalar("SELECT countries FROM investor_profiles WHERE user_id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;
    let countries = bases(body.country.as_deref(), body.countries.as_deref(), &stored.unwrap_or_default());

    use crate::input::{LONG, NAME, SHORT};
    crate::input::texts(&[
        ("Firm name", body.firm_name.as_deref(), NAME),
        ("Bio", body.bio.as_deref(), LONG),
        ("Investment thesis", body.investment_thesis.as_deref(), LONG),
        ("Pass message", body.pass_message_template.as_deref(), LONG),
        ("Website", body.website.as_deref(), SHORT),
    ])?;
    crate::input::list("Sectors", body.sectors.as_deref())?;
    crate::input::list("Stages", body.stages.as_deref())?;
    crate::input::cheque(body.ticket_size_min, body.ticket_size_max)?;

    sqlx::query(
        r#"
        INSERT INTO investor_profiles (
            user_id, firm_name, bio, investment_thesis, sectors, stages,
            ticket_size_min, ticket_size_max, country, is_accredited, pass_message_template, website,
            team_members, geographies, countries
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
        ON CONFLICT (user_id) DO UPDATE SET
            firm_name = EXCLUDED.firm_name,
            bio = EXCLUDED.bio,
            investment_thesis = EXCLUDED.investment_thesis,
            sectors = EXCLUDED.sectors,
            stages = EXCLUDED.stages,
            ticket_size_min = EXCLUDED.ticket_size_min,
            ticket_size_max = EXCLUDED.ticket_size_max,
            country = EXCLUDED.country,
            countries = EXCLUDED.countries,
            is_accredited = EXCLUDED.is_accredited,
            pass_message_template = EXCLUDED.pass_message_template,
            website = EXCLUDED.website,
            team_members = COALESCE(EXCLUDED.team_members, investor_profiles.team_members),
            geographies = COALESCE(EXCLUDED.geographies, investor_profiles.geographies),
            updated_at = now()
        "#,
    )
    .bind(id)
    .bind(&body.firm_name)
    .bind(&body.bio)
    .bind(&body.investment_thesis)
    .bind(&body.sectors)
    .bind(&body.stages)
    .bind(body.ticket_size_min)
    .bind(body.ticket_size_max)
    .bind(countries.first())
    .bind(body.is_accredited)
    .bind(&body.pass_message_template)
    .bind(crate::domains::web_address(body.website.as_deref()))
    .bind(body.team_members.as_deref().map(|t| serde_json::json!(clean_team(t))))
    .bind(body.geographies.as_deref().map(clean_places))
    .bind(&countries)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    // LinkedIn lives on the user (founders use the same column).
    let linkedin = match body.linkedin_url.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        None => None,
        Some(v) => Some(crate::routes::founder_extras::normalize_link(v, &["linkedin.com"]).ok_or((
            axum::http::StatusCode::BAD_REQUEST,
            "That doesn't look like a LinkedIn link.".to_string(),
        ))?),
    };
    sqlx::query("UPDATE users SET linkedin_url = $2 WHERE id = $1")
        .bind(id)
        .bind(linkedin)
        .execute(&state.db)
        .await
        .map_err(internal)?;

    // Look for the firm's logo on its website (skipped if they uploaded one).
    if body.website.as_deref().is_some_and(|w| !w.trim().is_empty()) {
        tokio::spawn(crate::routes::uploads::refresh_logo_from_website(state.clone(), id));
    }
    crate::linkedin::spawn_refresh(state.clone(), id);

    Ok(Json(fetch_dto(&state, id).await?))
}

async fn list_all(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<InvestorPublicDto>>, (axum::http::StatusCode, String)> {
    let viewer = require_user(&state, bearer.token()).await?;
    let sql = r#"
        SELECT
            u.id AS user_id,
            ip.firm_name,
            ip.bio,
            ip.sectors,
            ip.stages,
            ip.ticket_size_min,
            ip.ticket_size_max,
            ip.country,
            ip.countries,
            COALESCE(u.icon_url, u.logo_url) AS logo_url
        FROM users u
        INNER JOIN investor_profiles ip ON ip.user_id = u.id
        WHERE u.role = 'INVESTOR' AND NOT COALESCE(u.is_suspended, false)
        ORDER BY ip.updated_at DESC NULLS LAST, ip.created_at DESC
        "#;

    let mut rows = sqlx::query_as::<_, InvestorPublicDto>(sql)
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;

    let ids: Vec<Uuid> = rows.iter().map(|r| r.user_id).collect();
    let mut scores = crate::investor_score::for_users(&state.db, &ids).await;
    let paid = crate::investor_score::viewer_is_paid(&state.db, viewer.id).await;
    let verified = super::firm_claim::verified_users(&state.db, &ids).await;
    for r in &mut rows {
        r.investor_score = scores.remove(&r.user_id).map(|s| s.for_viewer(paid || r.user_id == viewer.id));
        r.verified = verified.contains(&r.user_id);
    }

    Ok(Json(rows))
}

fn internal<E: std::fmt::Debug>(_e: E) -> (axum::http::StatusCode, String) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        "internal error".to_string(),
    )
}

#[cfg(test)]
mod team_tests {
    use super::*;

    #[test]
    fn several_bases() {
        let l = |c: &[&str]| c.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let (saved, none) = (l(&["GB", "KE"]), l(&[]));
        assert_eq!(super::bases(Some("gb"), Some(&l(&["GB", "Kenya", "ke", "Narnia"])), &none), ["GB", "KE"]);
        assert_eq!(super::bases(None, Some(&none), &saved), none);
        // Older apps know one country.
        assert_eq!(super::bases(Some("GB"), None, &saved), ["GB", "KE"]);
        assert_eq!(super::bases(Some("DE"), None, &saved), ["DE", "KE"]);
        assert_eq!(super::bases(Some("DE"), Some(&saved), &saved), ["DE", "KE"]);
        assert_eq!(super::bases(Some("KE"), None, &saved), ["KE", "GB"]);
        assert_eq!(super::bases(None, None, &saved), none);
    }

    #[test]
    fn team_is_cleaned() {
        let m = |n: &str, r: &str| TeamMember { name: n.into(), role: r.into(), linkedin: String::new() };
        assert_eq!(clean_team(&[m("  Ada ", " Partner "), m("  ", "Analyst")]), vec![m("Ada", "Partner")]);
        assert!(team_from_json(Some(serde_json::json!("bad"))).is_empty());
        assert_eq!(clean_places(&[" Kenya ".into(), "kenya".into(), "".into(), "Global".into()]), ["Kenya", "Global"]);
    }
}
