use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::company_checks::Who;
use crate::criteria;
use crate::email;
use crate::identity::require_user;
use crate::routes::connections;
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_matches).post(generate_matches))
        .route("/suggestions", get(list_suggestions))
        .route("/suggestions/:id/approve", post(approve_suggestion))
        .route("/suggestions/:id/decline", post(decline_suggestion))
        .route("/received-intros", get(get_received_intros))
        .route("/deals", get(get_deals))
        .route("/:id/view-deck", post(view_deck))
        .route("/:id/accept-intro", post(accept_intro))
        .route("/:id/pass-intro", post(pass_intro))
        .route("/:id/request-intro", post(request_intro))
}

#[derive(Serialize, sqlx::FromRow)]
pub struct KevinMatch {
    pub id: Uuid,
    pub matched_user_id: Option<Uuid>,
    pub match_type: String,
    pub score: i32,
    pub reasoning: Option<String>,
    pub generated_at: chrono::DateTime<chrono::Utc>,
    pub firm_name: Option<String>,
    pub company_name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub angel_score: Option<i32>,
    pub intro_requested_at: Option<chrono::DateTime<chrono::Utc>>,
    #[sqlx(default)]
    pub intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
    #[sqlx(default)]
    pub intro_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    /// When Kevin first matched these two ("new this week" counts by this;
    /// generated_at moves every time the match is re-checked).
    #[sqlx(default)]
    pub first_matched_at: Option<chrono::DateTime<chrono::Utc>>,
    pub deck_url: Option<String>,
    pub logo_url: Option<String>,
    /// False when the founder hid their deck (it can be requested).
    #[sqlx(default)]
    pub deck_public: Option<bool>,
    /// When the match is an investor: their profile completeness (breakdown
    /// only when the viewer is on Basic/Pro).
    #[sqlx(skip)]
    pub investor_score: Option<crate::investor_score::InvestorScore>,
    /// An intro held back because Kevin emailed them this week: when it goes out.
    #[sqlx(skip)]
    pub goes_out: Option<String>,
    #[serde(skip)]
    pub criteria_saved: Option<sqlx::types::Json<Vec<criteria::Criterion>>>,
    /// Which of the investor's criteria are met, as this viewer reads it.
    #[sqlx(skip)]
    pub criteria: Option<criteria::View>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ReceivedIntro {
    pub id: Uuid,
    pub for_user_id: Uuid,
    pub score: i32,
    pub reasoning: Option<String>,
    pub intro_requested_at: chrono::DateTime<chrono::Utc>,
    pub company_name: Option<String>,
    pub firm_name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub angel_score: Option<i32>,
    pub deck_url: Option<String>,
    pub deck_viewed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub intro_accepted_at: Option<chrono::DateTime<chrono::Utc>>,
    pub intro_passed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub logo_url: Option<String>,
    /// They wrote to the viewer from their own list: no fit score.
    pub own_contact: bool,
    #[serde(skip)]
    pub match_type: String,
    #[serde(skip)]
    pub criteria_saved: Option<sqlx::types::Json<Vec<criteria::Criterion>>>,
    #[sqlx(skip)]
    pub criteria: Option<criteria::View>,
}

/// One intro on the viewer's "Your deals" board: an intro they asked for, or
/// one they were asked for and answered. `status` is requested | connected |
/// declined (the other side said no) | passed (the viewer said no); `outcome`
/// is what the viewer last told Kevin about it (kevin_feedback).
#[derive(Serialize, sqlx::FromRow)]
pub struct Deal {
    pub id: Uuid,
    /// None for an intro to someone outside metatron (no profile to open).
    pub other_user_id: Option<Uuid>,
    pub direction: String,
    pub status: String,
    pub requested_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub angel_score: Option<i32>,
    pub logo_url: Option<String>,
    pub outcome: Option<String>,
    pub outcome_reason: Option<String>,
    /// From the user's own list (reach_out.rs), not one of Kevin's matches.
    pub own_contact: bool,
    /// Held back because Kevin emailed them this week: when it goes out.
    pub goes_out: Option<chrono::DateTime<chrono::Utc>>,
}

fn internal(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!("{e}");
    (StatusCode::INTERNAL_SERVER_ERROR, "internal error".to_string())
}

/// Lowest fit at which Kevin offers a startup that isn't on metatron.
pub(crate) const OUTSIDE_STARTUP_MIN_FIT: i32 = 60;

const FETCH_SQL: &str = r#"
    SELECT km.id, km.matched_user_id, km.match_type, km.score, km.reasoning, km.generated_at,
        COALESCE(km.display_name, ip.firm_name) AS firm_name,
        p.company_name,
        COALESCE(km.display_one_liner, p.one_liner) AS one_liner,
        COALESCE(km.display_stage, p.stage) AS stage,
        COALESCE(km.display_sector, p.sector) AS sector,
        COALESCE(km.display_country, ip.country, p.country) AS country,
        a.score AS angel_score,
        km.criteria AS criteria_saved,
        km.intro_requested_at,
        km.intro_accepted_at,
        km.intro_passed_at,
        COALESCE(km.first_matched_at, km.generated_at) AS first_matched_at,
        CASE WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS deck_url,
        COALESCE(u.icon_url, u.logo_url) AS logo_url,
        COALESCE(p.deck_public, TRUE) AS deck_public
    FROM kevin_matches km
    LEFT JOIN users u ON u.id = km.matched_user_id
    LEFT JOIN investor_profiles ip ON ip.user_id = km.matched_user_id
    LEFT JOIN profiles p ON p.user_id = km.matched_user_id
    LEFT JOIN startup_scores a ON a.founder_user_id = km.matched_user_id
    WHERE km.for_user_id = $1
      AND NOT COALESCE(u.is_suspended, false)
      AND NULLIF(TRIM(COALESCE(km.display_name, ip.firm_name, p.company_name, '')), '') IS NOT NULL
      AND km.owner_passed_at IS NULL
      -- Never one Kevin can't introduce (no working email).
      AND (km.intro_requested_at IS NOT NULL OR NOT contact_unreachable(km.contact_id))
      -- Nor someone they're already connected with (the other side asked first).
      AND (km.intro_requested_at IS NOT NULL OR NOT users_connected(km.for_user_id, km.matched_user_id))
      -- Only matches for the account's current role (a reset test account
      -- can keep rows from when it had the other role).
      AND km.match_type = CASE (SELECT role::text FROM users WHERE id = $1)
          WHEN 'STARTUP' THEN 'founder_investor'
          WHEN 'INVESTOR' THEN 'investor_founder'
          ELSE km.match_type END
    ORDER BY (km.intro_requested_at IS NOT NULL), km.score DESC, km.generated_at DESC
"#;

const FETCH_TYPED_SQL: &str = r#"
    SELECT km.id, km.matched_user_id, km.match_type, km.score, km.reasoning, km.generated_at,
        COALESCE(km.display_name, ip.firm_name) AS firm_name,
        p.company_name,
        COALESCE(km.display_one_liner, p.one_liner) AS one_liner,
        COALESCE(km.display_stage, p.stage) AS stage,
        COALESCE(km.display_sector, p.sector) AS sector,
        COALESCE(km.display_country, ip.country, p.country) AS country,
        a.score AS angel_score,
        km.criteria AS criteria_saved,
        km.intro_requested_at,
        km.intro_accepted_at,
        km.intro_passed_at,
        COALESCE(km.first_matched_at, km.generated_at) AS first_matched_at,
        CASE WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS deck_url,
        COALESCE(u.icon_url, u.logo_url) AS logo_url,
        COALESCE(p.deck_public, TRUE) AS deck_public
    FROM kevin_matches km
    LEFT JOIN users u ON u.id = km.matched_user_id
    LEFT JOIN investor_profiles ip ON ip.user_id = km.matched_user_id
    LEFT JOIN profiles p ON p.user_id = km.matched_user_id
    LEFT JOIN startup_scores a ON a.founder_user_id = km.matched_user_id
    WHERE km.for_user_id = $1 AND km.match_type = $2
      AND NOT COALESCE(u.is_suspended, false)
      AND NULLIF(TRIM(COALESCE(km.display_name, ip.firm_name, p.company_name, '')), '') IS NOT NULL
      AND km.owner_passed_at IS NULL
      AND (km.intro_requested_at IS NOT NULL OR NOT contact_unreachable(km.contact_id))
      AND (km.intro_requested_at IS NOT NULL OR NOT users_connected(km.for_user_id, km.matched_user_id))
    ORDER BY (km.intro_requested_at IS NOT NULL), km.score DESC, km.generated_at DESC
"#;

pub(crate) async fn fetch_kevin_matches_for_user(
    state: &AppState,
    user_id: Uuid,
    match_type: Option<&str>,
) -> Result<Vec<KevinMatch>, (StatusCode, String)> {
    crate::match_criteria::refresh(state, user_id).await;
    let rows = if let Some(mt) = match_type {
        sqlx::query_as::<_, KevinMatch>(FETCH_TYPED_SQL)
            .bind(user_id)
            .bind(mt)
            .fetch_all(&state.db)
            .await
    } else {
        sqlx::query_as::<_, KevinMatch>(FETCH_SQL)
            .bind(user_id)
            .fetch_all(&state.db)
            .await
    }
    .map_err(internal)?;
    let mut rows = rows;
    let waiting: HashMap<Uuid, chrono::DateTime<chrono::Utc>> = sqlx::query_as::<_, (Uuid, chrono::DateTime<chrono::Utc>)>(
        "SELECT q.match_id, outside_send_at(q.email) FROM outside_queue q JOIN kevin_matches km ON km.id = q.match_id
          WHERE km.for_user_id = $1 AND q.sent_at IS NULL AND outside_send_at(q.email) > now()",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?
    .into_iter()
    .collect();
    for r in &mut rows {
        r.goes_out = waiting.get(&r.id).copied().map(super::outside_email::day);
        r.criteria = criteria::view(r.criteria_saved.as_ref().map(|c| c.0.as_slice()), r.match_type == "investor_founder");
    }
    let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.matched_user_id).collect();
    let mut scores = crate::investor_score::for_users(&state.db, &ids).await;
    if !scores.is_empty() {
        let paid = crate::investor_score::viewer_is_paid(&state.db, user_id).await;
        for r in &mut rows {
            if let Some(id) = r.matched_user_id {
                r.investor_score = scores.remove(&id).map(|s| s.for_viewer(paid));
            }
        }
    }
    Ok(rows)
}

async fn get_matches(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<KevinMatch>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let rows = fetch_kevin_matches_for_user(&state, user.id, None).await?;
    Ok(Json(rows))
}

async fn get_deals(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<Deal>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    deals(&state, user.id).await.map(Json)
}

pub(crate) async fn deals(state: &AppState, user_id: Uuid) -> Result<Vec<Deal>, (StatusCode, String)> {
    let rows = sqlx::query_as::<_, Deal>(
        r#"WITH d AS (
               -- Intros the viewer asked for.
               SELECT km.id, km.matched_user_id AS other_user_id, 'sent' AS direction,
                      CASE WHEN km.intro_passed_at IS NOT NULL THEN 'declined'
                           WHEN km.intro_accepted_at IS NOT NULL THEN 'connected'
                           ELSE 'requested' END AS status,
                      km.intro_requested_at AS requested_at,
                      COALESCE(km.intro_passed_at, km.intro_accepted_at, km.intro_requested_at) AS updated_at,
                      NULL::text AS outside_name
                 FROM kevin_matches km
                WHERE km.for_user_id = $1 AND km.matched_user_id IS NOT NULL AND km.intro_requested_at IS NOT NULL
               UNION ALL
               -- Intros the viewer asked for to someone outside metatron
               -- (left out until 2026-12-17, so they never showed).
               SELECT km.id, NULL::uuid, 'sent',
                      CASE WHEN km.intro_passed_at IS NOT NULL THEN 'declined'
                           WHEN km.intro_accepted_at IS NOT NULL THEN 'connected'
                           ELSE 'requested' END,
                      COALESCE(q.sent_at, km.intro_requested_at),
                      COALESCE(km.intro_passed_at, km.intro_accepted_at, q.sent_at, km.intro_requested_at),
                      NULLIF(TRIM(COALESCE(km.display_name, contact_label(cnc.firm_or_company, cnc.name))), '')
                 FROM kevin_matches km
                 LEFT JOIN connector_network_contacts cnc ON cnc.id = km.contact_id
                 LEFT JOIN outside_queue q ON q.match_id = km.id
                WHERE km.for_user_id = $1 AND km.matched_user_id IS NULL AND km.contact_id IS NOT NULL
                  AND km.intro_requested_at IS NOT NULL
               UNION ALL
               -- Intros the viewer was asked for and has answered.
               SELECT km.id, km.for_user_id, 'received',
                      CASE WHEN km.intro_passed_at IS NOT NULL THEN 'passed' ELSE 'connected' END,
                      km.intro_requested_at,
                      COALESCE(km.intro_passed_at, km.intro_accepted_at),
                      NULL::text
                 FROM kevin_matches km
                WHERE km.matched_user_id = $1 AND km.intro_requested_at IS NOT NULL
                  AND (km.intro_accepted_at IS NOT NULL OR km.intro_passed_at IS NOT NULL)
           ),
           -- One row per person: the intro that got furthest, then the latest.
           one AS (
               SELECT DISTINCT ON (COALESCE(other_user_id, id)) * FROM d
                ORDER BY COALESCE(other_user_id, id),
                         CASE status WHEN 'connected' THEN 0 WHEN 'requested' THEN 2 ELSE 1 END,
                         updated_at DESC
           )
           SELECT d.id, d.other_user_id, d.direction, d.status, d.requested_at, d.updated_at,
                  COALESCE(NULLIF(p.company_name, ''), ip.firm_name, d.outside_name) AS name,
                  p.one_liner, p.stage, p.sector, p.country,
                  a.score AS angel_score, COALESCE(u.icon_url, u.logo_url) AS logo_url,
                  f.outcome, f.reason AS outcome_reason,
                  d.direction = 'sent' AND EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = d.id) AS own_contact,
                  CASE WHEN d.status = 'requested' THEN (SELECT NULLIF(outside_send_at(q.email), now()) FROM outside_queue q WHERE q.match_id = d.id AND q.sent_at IS NULL) END AS goes_out
             FROM one d
             LEFT JOIN users u ON u.id = d.other_user_id
             LEFT JOIN profiles p ON p.user_id = d.other_user_id
             LEFT JOIN investor_profiles ip ON ip.user_id = d.other_user_id
             LEFT JOIN startup_scores a ON a.founder_user_id = d.other_user_id
             LEFT JOIN LATERAL (
                 SELECT kf.outcome, kf.reason FROM kevin_feedback kf
                  WHERE kf.user_id = $1 AND kf.about_user_id = d.other_user_id
                    AND kf.kind = 'intro_outcome' AND kf.outcome IS NOT NULL
                  ORDER BY kf.created_at DESC LIMIT 1
             ) f ON TRUE
            ORDER BY d.updated_at DESC"#,
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;
    Ok(rows)
}

async fn get_received_intros(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<ReceivedIntro>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    received_intros(&state, user.id).await.map(Json)
}

/// Intros others asked this user for, answered or not, newest first.
pub(crate) async fn received_intros(state: &AppState, user_id: Uuid) -> Result<Vec<ReceivedIntro>, (StatusCode, String)> {
    crate::match_criteria::refresh(state, user_id).await;
    let investor_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;
    let rows = sqlx::query_as::<_, ReceivedIntro>(
        r#"SELECT km.id, km.for_user_id, km.score, km.reasoning, km.intro_requested_at,
                    p.company_name, ip_req.firm_name, p.one_liner, p.stage, p.sector, p.country,
                    a.score AS angel_score,
                    CASE WHEN km.intro_accepted_at IS NULL AND EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = km.id AND NOT r.share_deck) THEN NULL
                         WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS deck_url,
                    km.deck_viewed_at, km.intro_accepted_at, km.intro_passed_at, COALESCE(u.icon_url, u.logo_url) AS logo_url,
                    km.match_type = 'own_contact' AS own_contact, km.match_type, km.criteria AS criteria_saved
             FROM kevin_matches km
             JOIN users u ON u.id = km.for_user_id
             LEFT JOIN profiles p ON p.user_id = km.for_user_id
             LEFT JOIN investor_profiles ip_req ON ip_req.user_id = km.for_user_id
             LEFT JOIN startup_scores a ON a.founder_user_id = km.for_user_id
             WHERE km.matched_user_id = $1 AND km.intro_requested_at IS NOT NULL

             UNION ALL

             SELECT km.id, km.for_user_id, km.score, km.reasoning, km.intro_requested_at,
                    p.company_name, NULL::text AS firm_name, p.one_liner, p.stage, p.sector, p.country,
                    a.score AS angel_score,
                    CASE WHEN km.intro_accepted_at IS NULL AND EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = km.id AND NOT r.share_deck) THEN NULL
                         WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS deck_url,
                    km.deck_viewed_at, km.intro_accepted_at, km.intro_passed_at, COALESCE(u.icon_url, u.logo_url) AS logo_url,
                    km.match_type = 'own_contact' AS own_contact, km.match_type, km.criteria AS criteria_saved
             FROM kevin_matches km
             JOIN connector_network_contacts cnc ON cnc.id = km.contact_id
             JOIN users u ON u.id = km.for_user_id
             LEFT JOIN profiles p ON p.user_id = km.for_user_id
             LEFT JOIN startup_scores a ON a.founder_user_id = km.for_user_id
             WHERE km.contact_id IS NOT NULL
               AND km.intro_requested_at IS NOT NULL
               AND LOWER(cnc.email) = LOWER($2)

             ORDER BY intro_requested_at DESC"#,
    )
    .bind(user_id)
    .bind(&investor_email)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;
    let mut rows = rows;
    for r in &mut rows {
        // Read by the person who was asked: the other side of the match.
        r.criteria = criteria::view(r.criteria_saved.as_ref().map(|c| c.0.as_slice()), r.match_type == "founder_investor");
    }
    Ok(rows)
}

/// A founder passing on an investor's intro request.
const FOUNDER_PASS_TEMPLATE: &str = "Thank you for your interest in {firm}. It isn't the right time for us to take this further, but we appreciate you reaching out and hope our paths cross again.\n\n— {firm}";

const DEFAULT_PASS_TEMPLATE: &str = "Thank you for sharing {company} with us. After careful review, this isn't the right fit for our current portfolio focus. We wish you the very best with your raise and hope our paths cross again.\n\n— {firm}";

async fn view_deck(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(match_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let investor_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;

    let row: Option<(Uuid, Option<chrono::DateTime<chrono::Utc>>, Option<String>)> = sqlx::query_as(
        r#"SELECT km.for_user_id, km.deck_viewed_at,
                    CASE WHEN km.intro_accepted_at IS NULL AND EXISTS (SELECT 1 FROM contact_reach_outs r WHERE r.match_id = km.id AND NOT r.share_deck) THEN NULL
                         WHEN u.is_basic OR u.is_pro OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS deck_url
             FROM kevin_matches km
             JOIN users u ON u.id = km.for_user_id
             LEFT JOIN profiles p ON p.user_id = km.for_user_id
             WHERE km.id = $1
               AND (km.matched_user_id = $2 OR EXISTS (
                 SELECT 1 FROM connector_network_contacts cnc
                 WHERE cnc.id = km.contact_id AND LOWER(cnc.email) = LOWER($3)
               ))"#,
    )
    .bind(match_id)
    .bind(user.id)
    .bind(&investor_email)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let (founder_id, deck_viewed_at, deck_url) =
        row.ok_or((StatusCode::NOT_FOUND, "match not found".to_string()))?;

    // Feeds the founder's unified "who viewed my deck" log (`GET
    // /deck-views/mine`) -- logged on every view, not just the first one,
    // unlike `kevin_matches.deck_viewed_at` below which stays first-view-only
    // since it only gates the one-time email notification.
    sqlx::query(
        "INSERT INTO deck_views (startup_user_id, viewer_user_id, source) VALUES ($1, $2, 'matched_intro')",
    )
    .bind(founder_id)
    .bind(user.id)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    let firm_name: Option<String> = sqlx::query_scalar::<_, Option<String>>(
        "SELECT firm_name FROM investor_profiles WHERE user_id = $1",
    )
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    .flatten();
    let investor_name = firm_name.unwrap_or_else(|| investor_email.clone());

    if deck_viewed_at.is_none() {
        sqlx::query("UPDATE kevin_matches SET deck_viewed_at = NOW() WHERE id = $1")
            .bind(match_id)
            .execute(&state.db)
            .await
            .map_err(internal)?;

        let founder: Option<(String, Option<String>)> = sqlx::query_as(
            "SELECT u.email, p.company_name FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1",
        )
        .bind(founder_id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;

        if let Some((f_email, company_name)) = founder {
            let company = company_name.unwrap_or_else(|| "your company".to_string());
            let subject = format!("{} viewed your pitch deck", investor_name);
            let html = email::deck_viewed_html(&investor_name, &company);
            let msg = format!(
                "👀 {} viewed your pitch deck for {}.",
                investor_name, company
            );
            email::send_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.email_from,
                &f_email,
                &subject,
                &html,
            )
            .await;
            let link = format!("{}/startup", state.frontend_url);
            let t = crate::channel::Template {
                name: "deck_activity",
                params: vec![format!("{investor_name} viewed your deck for {company}"), link],
            };
            crate::channel::alert(&state, founder_id, &msg, Some(t)).await;
        }
    }
    Ok(Json(serde_json::json!({"ok": true, "deck_url": deck_url})))
}

async fn accept_intro(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(match_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    answer_intro_request(&state, user.id, match_id, true).await?;
    Ok(Json(serde_json::json!({"ok": true})))
}

async fn pass_intro(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(match_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    answer_intro_request(&state, user.id, match_id, false).await?;
    Ok(Json(serde_json::json!({"ok": true})))
}

/// The user who received an intro request (a founder or an investor) accepts
/// or passes on it: from the Matches page, or through Kevin.
pub(crate) async fn answer_intro_request(
    state: &AppState,
    user_id: Uuid,
    match_id: Uuid,
    accept: bool,
) -> Result<(), (StatusCode, String)> {
    let user_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;

    let row: Option<(
        Uuid,
        Option<Uuid>,
        bool,
        Option<chrono::DateTime<chrono::Utc>>,
        Option<chrono::DateTime<chrono::Utc>>,
    )> = sqlx::query_as(
        r#"SELECT km.for_user_id, km.matched_user_id, km.intro_requested_at IS NOT NULL, km.intro_accepted_at, km.intro_passed_at
             FROM kevin_matches km
             WHERE km.id = $1
               AND (km.matched_user_id = $2 OR EXISTS (
                 SELECT 1 FROM connector_network_contacts cnc
                 WHERE cnc.id = km.contact_id AND LOWER(cnc.email) = LOWER($3)
               ))"#,
    )
    .bind(match_id)
    .bind(user_id)
    .bind(&user_email)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let (requester_id, matched_user_id, requested, intro_accepted_at, intro_passed_at) =
        row.ok_or((StatusCode::NOT_FOUND, "match not found".to_string()))?;
    if !requested {
        return Err((StatusCode::CONFLICT, "Nobody has asked for this intro yet.".to_string()));
    }
    if intro_accepted_at.is_some() {
        return Err((StatusCode::CONFLICT, "already accepted".to_string()));
    }
    if intro_passed_at.is_some() {
        return Err((StatusCode::CONFLICT, "already passed".to_string()));
    }

    // Only the first answer counts: two taps at once must not email twice.
    let column = if accept { "intro_accepted_at" } else { "intro_passed_at" };
    let first_answer = sqlx::query(&format!(
        "UPDATE kevin_matches SET {column} = NOW()
          WHERE id = $1 AND intro_requested_at IS NOT NULL AND intro_accepted_at IS NULL AND intro_passed_at IS NULL"
    ))
    .bind(match_id)
    .execute(&state.db)
    .await
    .map_err(internal)?
    .rows_affected()
        == 1;
    if !first_answer {
        return Err((StatusCode::CONFLICT, "already answered".to_string()));
    }

    if accept {

        if let Some(matched_uid) = matched_user_id {
            let first = connections::try_first_accept_connect(&state.db, requester_id, matched_uid)
                .await
                .map_err(internal)?;
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM connections WHERE from_user_id = $1 AND to_user_id = $2 AND connection_type = 'connect')",
            )
            .bind(requester_id)
            .bind(matched_uid)
            .fetch_one(&state.db)
            .await
            .map_err(internal)?;
            if first || !exists {
                connections::send_kevin_warm_email_for_intro_accept(state, user_id, requester_id).await;
            }
        } else {
            connections::send_kevin_warm_email_for_intro_accept(state, user_id, requester_id).await;
        }
        return Ok(());
    }

    let profile: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT firm_name, pass_message_template FROM investor_profiles WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;
    let (firm_name, template_opt) = profile.unwrap_or((None, None));
    // The one passing can be a founder answering an investor's request: then
    // it's signed with their startup and worded from their side (2026-12-17:
    // an investor got "thank you for sharing your company", signed with the
    // founder's email address).
    let (decliner_company, decliner_person): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT NULLIF(TRIM(p.company_name), ''), NULLIF(TRIM(CONCAT_WS(' ', u.first_name, u.last_name)), '')
           FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    .unwrap_or((None, None));
    let founder_passing = firm_name.is_none() && decliner_company.is_some();
    let investor_name = firm_name
        .or(decliner_company)
        .or(decliner_person)
        .unwrap_or_else(|| user_email.clone());
    let template_opt = if founder_passing { Some(FOUNDER_PASS_TEMPLATE.to_string()) } else { template_opt };

    if let Some(matched_uid) = matched_user_id {
        let _ = connections::mark_connect_declined_for_pair(&state.db, requester_id, matched_uid).await;
    }

    let founder: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT u.email, p.company_name FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1",
    )
    .bind(requester_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    if let Some((f_email, company_name)) = founder {
        let company = company_name.unwrap_or_else(|| "your company".to_string());
        let template = template_opt.as_deref().unwrap_or(DEFAULT_PASS_TEMPLATE);
        let pass_msg = template
            .replace("{company}", &company)
            .replace("{firm}", &investor_name);
        let subject = format!("An update from {}", investor_name);
        let html = email::intro_passed_html(&investor_name, &pass_msg, founder_passing);
        email::send_email(
            &state.http_client,
            state.resend_api_key.as_deref(),
            &state.email_from,
            &f_email,
            &subject,
            &html,
        )
        .await;
        let link = format!("{}/startup/investors?mine=1", state.frontend_url);
        let t = crate::channel::Template { name: "intro_update", params: vec![investor_name.clone(), link] };
        crate::channel::alert(state, requester_id, &pass_msg, Some(t)).await;
    }
    Ok(())
}

// Display info tracked per candidate ID
struct CandidateInfo {
    source: &'static str, // "user" or "contact"
    display_name: Option<String>,
    display_one_liner: Option<String>,
    display_sector: Option<String>,
    display_stage: Option<String>,
    display_country: Option<String>,
    /// Worked out in code from the raise and ticket range; overrides the
    /// model's ticket part (see `ticket_fit`).
    ticket_fit: TicketFit,
    side: Side,
}

/// What the candidate's side gives to compare (criteria.rs).
enum Side {
    Investor(criteria::Investor),
    Startup(criteria::Startup),
}

/// Does the investor's cheque fit the founder's round? A cheque can be a
/// part of a bigger round, so it fits unless their smallest cheque is bigger
/// than the whole round, or their largest is under 5% of it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum TicketFit {
    Fits,
    TooBig,
    TooSmall,
    Unknown,
}

impl TicketFit {
    fn label(self) -> &'static str {
        match self {
            Self::Fits => "fits",
            Self::TooBig => "too_big: their smallest cheque is larger than the whole round",
            Self::TooSmall => "too_small: their largest cheque is under 5% of the round",
            Self::Unknown => "unknown",
        }
    }
    fn points(self) -> i32 {
        match self {
            Self::Fits => MatchFit::TICKET_MAX,
            Self::Unknown => MatchFit::TICKET_MAX / 2,
            Self::TooBig | Self::TooSmall => 0,
        }
    }
}

pub(crate) fn ticket_fit(raise: Option<f64>, min: Option<i64>, max: Option<i64>) -> TicketFit {
    let Some(raise) = raise.filter(|r| *r > 0.0) else { return TicketFit::Unknown };
    if min.is_none() && max.is_none() {
        return TicketFit::Unknown;
    }
    if min.is_some_and(|m| m as f64 > raise) {
        TicketFit::TooBig
    } else if max.is_some_and(|m| (m as f64) < raise * 0.05) {
        TicketFit::TooSmall
    } else {
        TicketFit::Fits
    }
}

/// A funding ask as an amount to compare with a cheque.
fn raise_amount(text: &str) -> Option<f64> {
    criteria::raise(text).and_then(|r| r.0)
}

/// What to call a listed investor: their firm, or their own name when the
/// firm only says what they are ("Angel Investor"). Keep in step with the SQL
/// contact_label (migration 0147).
pub(crate) fn contact_label<'a>(firm: Option<&'a str>, person: &'a str) -> &'a str {
    const GENERIC: [&str; 11] = [
        "angel", "angel investor", "business angel", "investor", "private investor", "independent investor",
        "individual investor", "independent", "self-employed", "n/a", "none",
    ];
    match firm.map(str::trim) {
        Some(f) if !f.is_empty() && !GENERIC.contains(&f.to_lowercase().as_str()) => f,
        _ => person,
    }
}

fn repair_double_encoded_utf8(input: &str) -> String {
    // Recover common mojibake sequences like "EntrÃ©e" -> "Entrée" when UTF-8
    // bytes were interpreted as Latin-1 and re-encoded.
    if !input.contains('Ã') && !input.contains('Â') {
        return input.to_string();
    }
    let mut latin1_bytes = Vec::with_capacity(input.len());
    for ch in input.chars() {
        let cp = ch as u32;
        if cp > 0xFF {
            return input.to_string();
        }
        latin1_bytes.push(cp as u8);
    }
    let Ok(repaired) = String::from_utf8(latin1_bytes) else {
        return input.to_string();
    };
    let repaired_markers = repaired.matches('Ã').count() + repaired.matches('Â').count();
    let original_markers = input.matches('Ã').count() + input.matches('Â').count();
    if repaired_markers < original_markers {
        repaired
    } else {
        input.to_string()
    }
}

async fn generate_matches(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    headers: HeaderMap,
) -> Result<Json<Vec<KevinMatch>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    // The Monday refresh before the weekly digest: the digest covers these
    // matches, so no strong-match alert from this run.
    let weekly_run = headers.get(WEEKLY_RUN_HEADER).is_some();
    // One-off re-score of the matches the person already has (cron secret only):
    // new scores and reasons, nothing else about the matches changes.
    let rescore = match (
        headers.get(RESCORE_HEADER).and_then(|v| v.to_str().ok()),
        state.cron_secret.as_deref(),
    ) {
        (Some(got), Some(want)) => !want.is_empty() && got == want,
        _ => false,
    };
    let user = MatchUser { id: user.id, role: user.role, is_pro: user.is_pro, is_basic: user.is_basic };
    generate_for(state, user, weekly_run, rescore).await.map(Json)
}

/// Who matches are generated for.
pub(crate) struct MatchUser {
    pub id: Uuid,
    pub role: String,
    pub is_pro: bool,
    pub is_basic: bool,
}

/// True when the user's profile changed after their matches were last made.
async fn profile_changed_since_matches(state: &AppState, user_id: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>(
        r#"SELECT COALESCE(GREATEST(
                    (SELECT MAX(updated_at) FROM profiles WHERE user_id = $1),
                    (SELECT MAX(updated_at) FROM investor_profiles WHERE user_id = $1))
                  > (SELECT MAX(generated_at) FROM kevin_matches WHERE for_user_id = $1 AND match_type <> 'own_contact'), false)"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

/// True when the user's saved matches are out of date: none yet, made
/// before their last profile change, or older than a week (the Monday run
/// normally refreshes them; chat doesn't, to keep AI spend down).
pub(crate) async fn matches_stale(state: &AppState, user_id: Uuid) -> bool {
    sqlx::query_scalar::<_, bool>(
        r#"WITH m AS (SELECT MAX(generated_at) AS at FROM kevin_matches WHERE for_user_id = $1 AND match_type <> 'own_contact'),
                p AS (SELECT GREATEST(
                        (SELECT MAX(updated_at) FROM profiles WHERE user_id = $1),
                        (SELECT MAX(updated_at) FROM investor_profiles WHERE user_id = $1)) AS at)
           SELECT m.at IS NULL
               OR m.at < NOW() - INTERVAL '8 days'
               OR (p.at IS NOT NULL AND p.at > m.at)
           FROM m, p"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false)
}

/// Generates (or returns cached) matches for a user. Used by the dashboard
/// and by Kevin on WhatsApp/Telegram, which never open the dashboard.
/// New matches the user may still get this week: the plan's number minus
/// what the last 7 days already brought (never below 0).
fn weekly_room(limit: i64, new_this_week: i64) -> i64 {
    (limit - new_this_week).max(0)
}

pub(crate) async fn generate_for(
    state: Arc<AppState>,
    user: MatchUser,
    weekly_run: bool,
    rescore: bool,
) -> Result<Vec<KevinMatch>, (StatusCode, String)> {
    let (is_basic, is_pro_user): (bool, bool) =
        sqlx::query_as::<_, (bool, bool)>(
            "SELECT COALESCE(is_basic, false), COALESCE(is_pro, false) FROM users WHERE id = $1",
        )
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .unwrap_or((false, false));
    let role = user.role.as_str();
    let (limit_free, limit_basic, limit_pro) = if role == "INVESTOR" {
        (
            state.investor_match_limit_free,
            state.investor_match_limit_basic,
            state.investor_match_limit_pro,
        )
    } else {
        (
            state.match_limit_free,
            state.match_limit_basic,
            state.match_limit_pro,
        )
    };
    let match_limit: i64 = if is_pro_user {
        if limit_pro == 0 {
            i64::MAX
        } else {
            limit_pro
        }
    } else if is_basic {
        limit_basic
    } else {
        limit_free
    };
    let cache_interval = if is_basic || is_pro_user { "6 hours" } else { "7 days" };

    let fresh_count: i64 = sqlx::query_scalar(
        &format!("SELECT COUNT(*)::bigint FROM kevin_matches WHERE for_user_id = $1 AND match_type <> 'own_contact' AND generated_at > NOW() - INTERVAL '{cache_interval}'"),
    )
    .bind(user.id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    if !rescore
        && fresh_count > 0
        && !matches_stale(&state, user.id).await
        && !super::kevin_feedback::preference_since_last_matches(&state, user.id).await
        && !super::readiness::assessed_since_last_matches(&state, user.id).await
    {
        let rows = fetch_kevin_matches_for_user(&state, user.id, None).await?;
        return Ok(rows);
    }

    // After a profile change every existing match is scored again first, so
    // none keeps a score or reason written for the old profile (found
    // 2026-12-12: an investor kept 45% matches scored before their thesis).
    if !rescore && profile_changed_since_matches(&state, user.id).await {
        let again = MatchUser { id: user.id, role: user.role.clone(), is_pro: user.is_pro, is_basic: user.is_basic };
        if let Err((_, e)) = Box::pin(generate_for(state.clone(), again, weekly_run, true)).await {
            tracing::warn!("rescore after profile change failed for {}: {e}", user.id);
        }
    }

    // The plan's number is new matches per week, enforced here (2026-12-17):
    // each refresh (every 6 hours on paid plans) used to add the top
    // `match_limit` again, so Basic could collect 3 new every refresh.
    // Same rolling week as the outside fill and the dashboard's count.
    let new_this_week: i64 = sqlx::query_scalar(
        // Only matches the user can see (same rules as the match list): a
        // hidden one (no name, suspended) used the week's room. Passed ones still
        // count, or each pass would bring another
        // (2026-12-17: an investor saw 2 of their 3).
        r#"SELECT COUNT(*)::bigint FROM kevin_matches km
             LEFT JOIN users u ON u.id = km.matched_user_id
             LEFT JOIN investor_profiles ip ON ip.user_id = km.matched_user_id
             LEFT JOIN profiles p ON p.user_id = km.matched_user_id
            WHERE km.for_user_id = $1 AND km.match_type <> 'own_contact'
              AND COALESCE(km.first_matched_at, km.generated_at) > NOW() - INTERVAL '7 days'
              AND NOT COALESCE(u.is_suspended, false)
              AND (km.intro_requested_at IS NOT NULL OR NOT contact_unreachable(km.contact_id))
              AND NULLIF(TRIM(COALESCE(km.display_name, ip.firm_name, p.company_name, '')), '') IS NOT NULL"#,
    )
    .bind(user.id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);
    let mut room = weekly_room(match_limit, new_this_week);
    if !rescore && room == 0 {
        // Week already full: no ranking call (it cost ~$0.13 a refresh).
        return fetch_kevin_matches_for_user(&state, user.id, None).await;
    }

    // Both sides need all four criteria before Kevin matches them (Nick,
    // 2027-01-01). Until then no ranking and no outside search; matches they
    // already have stay. The dashboard's next step and Kevin ask for the rest.
    if !rescore && !crate::match_criteria::gaps(&state, user.id, role).await.map_err(internal)?.is_empty() {
        return fetch_kevin_matches_for_user(&state, user.id, None).await;
    }

    let gemini_key = std::env::var("GEMINI_API_KEY")
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "GEMINI_API_KEY not set".to_string()))?;

    let own: Side;
    let (user_context, candidates_json, candidate_info, match_type) = if role == "STARTUP" {
        // Paid founders: investors Kevin finds outside metatron fill their
        // weekly matches (in the background; they join the next refresh).
        if !rescore && (user.is_basic || user.is_pro) {
            crate::outside_investors::spawn_discover(state.clone(), user.id);
        }
        let profile: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> =
            sqlx::query_as(
                "SELECT company_name, one_liner, stage, sector, country, deck_text FROM profiles WHERE user_id = $1",
            )
            .bind(user.id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;

        let (company, one_liner, stage, sector, founder_country, deck_text) =
            profile.unwrap_or((None, None, None, None, None, None));
        // Kevin reads every founder's deck (all plans since 2026-12-08), so
        // the deck can stand in for profile fields the founder hasn't filled.
        let deck_excerpt: Option<String> = deck_text
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.chars().take(1500).collect());
        // Gate: a complete profile, or a deck Kevin has read.
        let profile_complete = company.is_some() && one_liner.is_some() && stage.is_some() && sector.is_some();
        if !profile_complete && deck_excerpt.is_none() {
            return Ok(vec![]);
        }
        let company = company.unwrap_or_else(|| "(see deck)".into());
        let one_liner = one_liner.unwrap_or_else(|| "(see deck)".into());
        let stage = stage.unwrap_or_else(|| "(see deck)".into());
        let sector = sector.unwrap_or_else(|| "(see deck)".into());

        // Enrich context with pitch detail if available
        let pitch: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> =
            sqlx::query_as(
                "SELECT problem, solution, traction, market_size, funding_ask FROM pitches WHERE created_by = $1 ORDER BY created_at DESC LIMIT 1",
            )
            .bind(user.id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;

        let founder_ask = pitch.as_ref().and_then(|p| p.4.clone());
        let founder_raise = founder_ask.as_deref().and_then(raise_amount);
        let ctx = if let Some((problem, solution, traction, market_size, funding_ask)) = pitch {
            let mut parts = vec![format!(
                "Founder: {}, {}, Stage: {}, Sector: {}, Country: {}",
                company,
                one_liner,
                stage,
                sector,
                founder_country.as_deref().unwrap_or("not specified")
            )];
            if let Some(ref v) = problem {
                if !v.trim().is_empty() {
                    let t: String = v.chars().take(200).collect();
                    parts.push(format!("Problem: {t}"));
                }
            }
            if let Some(ref v) = solution {
                if !v.trim().is_empty() {
                    let t: String = v.chars().take(200).collect();
                    parts.push(format!("Solution: {t}"));
                }
            }
            if let Some(ref v) = traction {
                if !v.trim().is_empty() {
                    let t: String = v.chars().take(150).collect();
                    parts.push(format!("Traction: {t}"));
                }
            }
            if let Some(ref v) = market_size {
                if !v.trim().is_empty() {
                    let t: String = v.chars().take(100).collect();
                    parts.push(format!("Market: {t}"));
                }
            }
            if let Some(ref v) = funding_ask {
                if !v.trim().is_empty() {
                    parts.push(format!("Raising: {v}"));
                }
            }
            parts.join(". ")
        } else {
            format!(
                "Founder: {}, {}, Stage: {}, Sector: {}, Country: {}",
                company,
                one_liner,
                stage,
                sector,
                founder_country.as_deref().unwrap_or("not specified")
            )
        };
        let ctx = match deck_excerpt {
            Some(d) => format!("{ctx}. Pitch deck (excerpt): {d}"),
            None => ctx,
        };

        let given = |v: &str| (v != "(see deck)").then(|| v.to_string());
        own = Side::Startup(criteria::Startup {
            sectors: given(&sector).into_iter().collect(),
            stage: given(&stage),
            country: founder_country.clone(),
            raise: founder_ask,
            text: ctx.clone(),
        });

        // Registered investors
        #[derive(sqlx::FromRow, Serialize)]
        struct InvCandidate {
            user_id: Uuid,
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
            background: Option<String>,
        }
        let registered: Vec<InvCandidate> = sqlx::query_as(
            r#"SELECT ip.user_id, ip.firm_name, ip.bio, ip.investment_thesis, ip.sectors, ip.stages,
                      ip.ticket_size_min, ip.ticket_size_max, ip.country, ip.countries, ip.geographies, le.summary AS background
                 FROM investor_profiles ip
                 JOIN users u ON u.id = ip.user_id
                 LEFT JOIN linkedin_enrichment le ON le.user_id = ip.user_id
                 WHERE CASE WHEN $4 THEN ip.user_id IN (
                     SELECT matched_user_id FROM kevin_matches
                     WHERE for_user_id = $3 AND matched_user_id IS NOT NULL AND match_type <> 'own_contact'
                   ) ELSE (ip.sectors IS NULL OR ip.sectors = '{}'::text[] OR $1::text IS NULL OR EXISTS (
                         SELECT 1 FROM unnest(string_to_array($1, ',')) AS fsec
                         CROSS JOIN unnest(ip.sectors) AS isec
                         WHERE TRIM(LOWER(fsec)) = TRIM(LOWER(isec))
                       ))
                   AND (ip.stages IS NULL OR ip.stages = '{}'::text[] OR $2::text IS NULL OR LOWER($2) = ANY(SELECT LOWER(s) FROM unnest(ip.stages) AS s))
                   AND ip.user_id NOT IN (
                     SELECT matched_user_id FROM kevin_matches
                     WHERE for_user_id = $3 AND matched_user_id IS NOT NULL
                   ) AND NOT users_connected($3, ip.user_id)
                   -- Only investors who filled in all four criteria.
                   AND cardinality(ip.sectors) > 0 AND cardinality(ip.stages) > 0 AND cardinality(ip.geographies) > 0
                   AND GREATEST(ip.ticket_size_min, ip.ticket_size_max) > 0 END
                   AND NOT COALESCE(u.is_suspended, false)
                   AND u.role::text = 'INVESTOR'
                 ORDER BY RANDOM() LIMIT $5"#,
        )
        .bind(&sector)
        .bind(&stage)
        .bind(user.id)
        .bind(rescore)
        .bind(if rescore { 1000_i64 } else { 30 })
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;

        // Connector network investors (metatron connect + all connectors).
        // Only contacts owned by connector accounts: founders' and investors'
        // own networks (My Network, 2026-12-21) never feed other people's matches.
        #[derive(sqlx::FromRow)]
        struct ContactCandidate {
            id: Uuid,
            name: String,
            firm_or_company: Option<String>,
            one_liner: Option<String>,
            sector_focus: Option<String>,
            stage_focus: Option<String>,
            geography: Option<String>,
            ticket_size: Option<String>,
        }
        let contacts: Vec<ContactCandidate> = sqlx::query_as(
            r#"SELECT id, name, firm_or_company, one_liner, sector_focus, stage_focus, geography, ticket_size
                 FROM connector_network_contacts
                 WHERE role = 'investor' AND is_archived = false
                   AND connector_user_id IN (SELECT id FROM users WHERE role = 'INTERMEDIARY')
                   AND NOT contact_unreachable(id)
                   AND CASE WHEN $2 THEN id IN (
                     SELECT contact_id FROM kevin_matches
                     WHERE for_user_id = $1 AND contact_id IS NOT NULL
                   ) ELSE id NOT IN (
                     SELECT contact_id FROM kevin_matches
                     WHERE for_user_id = $1 AND contact_id IS NOT NULL
                   ) END
                 ORDER BY (found_for IS NOT DISTINCT FROM $1) DESC, RANDOM() LIMIT $3"#,
        )
        .bind(user.id)
        .bind(rescore)
        .bind(if rescore { 1000_i64 } else { 40 })
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;

        let mut info: HashMap<String, CandidateInfo> = HashMap::new();
        let mut all: Vec<Value> = vec![];

        for inv in &registered {
            let id = inv.user_id.to_string();
            let fit = ticket_fit(founder_raise, inv.ticket_size_min, inv.ticket_size_max);
            info.insert(id.clone(), CandidateInfo {
                source: "user",
                display_name: inv.firm_name.clone(),
                display_one_liner: None,
                display_sector: None,
                display_stage: None,
                display_country: inv.country.clone(),
                ticket_fit: fit,
                side: Side::Investor(criteria::Investor {
                    sectors: inv.sectors.clone().unwrap_or_default(),
                    stages: inv.stages.clone().unwrap_or_default(),
                    places: inv.geographies.clone().unwrap_or_default(),
                    min: inv.ticket_size_min,
                    max: inv.ticket_size_max,
                    sign: None,
                }),
            });
            all.push(serde_json::json!({
                "id": id,
                "source": "user",
                "name": inv.firm_name,
                "bio": inv.bio,
                "thesis": inv.investment_thesis,
                "sectors": inv.sectors,
                "stages": inv.stages,
                "ticket_min": inv.ticket_size_min,
                "ticket_max": inv.ticket_size_max,
                "ticket_fit": fit.label(),
                "based_in": crate::countries::names(&inv.countries),
                "regions": inv.geographies,
                "background": inv.background,
            }));
        }

        for c in contacts.iter().take(if rescore { usize::MAX } else { 20 }) {
            let id = c.id.to_string();
            let display_name = repair_double_encoded_utf8(contact_label(c.firm_or_company.as_deref(), &c.name));
            // Truncate long fields to keep prompt compact
            let cut = |s: &Option<String>, max: usize| s.as_deref().map(|s| s.chars().take(max).collect::<String>());
            let sector = cut(&c.sector_focus, 200);
            let stage = cut(&c.stage_focus, 80);
            let (min, max) = c.ticket_size.as_deref().map(criteria::cheques).unwrap_or_default();
            let fit = ticket_fit(founder_raise, min, max);
            info.insert(id.clone(), CandidateInfo {
                source: "contact",
                display_name: Some(display_name.clone()),
                display_one_liner: c.one_liner.clone(),
                display_sector: c.sector_focus.clone(),
                display_stage: c.stage_focus.clone(),
                display_country: c.geography.clone(),
                ticket_fit: fit,
                side: Side::Investor(crate::match_criteria::outside_investor(c.sector_focus.as_deref(), c.stage_focus.as_deref(), c.geography.as_deref(), c.ticket_size.as_deref())),
            });
            all.push(serde_json::json!({
                "id": id,
                "name": display_name,
                "ticket_min": min,
                "ticket_max": max,
                "ticket_fit": fit.label(),
                "one_liner": c.one_liner,
                "sector": sector,
                "stage": stage,
                "country": c.geography,
            }));
        }

        let json = serde_json::to_string(&all).unwrap_or_default();
        (ctx, json, info, "founder_investor")
    } else {
        // Investor → find founders: founders on metatron, plus startups
        // Kevin found outside it (paid investors look for a few new ones in
        // the background; they join the next refresh).
        if !rescore && (user.is_basic || user.is_pro) {
            crate::outside_founders::spawn_discover(state.clone(), user.id);
        }
        // Everything the four parts are scored on: without the ticket range
        // and regions the model guessed full marks (2026-12-14).
        #[derive(sqlx::FromRow, Default)]
        struct InvSubject {
            firm_name: Option<String>,
            bio: Option<String>,
            investment_thesis: Option<String>,
            sectors: Option<Vec<String>>,
            stages: Option<Vec<String>>,
            geographies: Option<Vec<String>>,
            countries: Vec<String>,
            ticket_size_min: Option<i64>,
            ticket_size_max: Option<i64>,
        }
        let inv: InvSubject = sqlx::query_as(
            "SELECT firm_name, LEFT(bio, 400) AS bio, investment_thesis, sectors, stages, geographies, countries,
                    ticket_size_min, ticket_size_max
               FROM investor_profiles WHERE user_id = $1",
        )
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .unwrap_or_default();
        let ticket = criteria::cheque(inv.ticket_size_min, inv.ticket_size_max, "$").unwrap_or_else(|| "not stated".into());
        let regions = inv.geographies.clone().filter(|g| !g.is_empty()).map(|g| g.join(", ")).unwrap_or_else(|| "not stated".into());
        let ctx = format!(
            "Investor: {}, Based in: {}, Bio: {}, Thesis: {}, Sectors: {:?}, Stages: {:?}, Regions: {}, Ticket size: {}",
            inv.firm_name.clone().unwrap_or_default(),
            crate::countries::names(&inv.countries).unwrap_or_else(|| "not stated".into()),
            inv.bio.clone().unwrap_or_default(),
            inv.investment_thesis.clone().unwrap_or_default(),
            inv.sectors.clone().unwrap_or_default(),
            inv.stages.clone().unwrap_or_default(),
            regions,
            ticket,
        );
        own = Side::Investor(criteria::Investor {
            sectors: inv.sectors.clone().unwrap_or_default(),
            stages: inv.stages.clone().unwrap_or_default(),
            places: inv.geographies.clone().unwrap_or_default(),
            min: inv.ticket_size_min,
            max: inv.ticket_size_max,
            sign: None,
        });
        let (sectors, stages) = (inv.sectors.clone(), inv.stages.clone());
        let (inv_min, inv_max) = (inv.ticket_size_min, inv.ticket_size_max);
        let founder_fit = |f: &FounderCandidate| ticket_fit(f.raise.as_deref().and_then(raise_amount), inv_min, inv_max);

        #[derive(sqlx::FromRow, Serialize)]
        struct FounderCandidate {
            user_id: Uuid,
            company_name: Option<String>,
            one_liner: Option<String>,
            stage: Option<String>,
            sector: Option<String>,
            country: Option<String>,
            deck_excerpt: Option<String>,
            /// What they're raising, from their latest pitch.
            raise: Option<String>,
            /// The founder's LinkedIn headline and past roles, when fetched.
            founder_background: Option<String>,
        }
        let mut founders: Vec<FounderCandidate> = sqlx::query_as(
            r#"SELECT p.user_id, p.company_name, p.one_liner, p.stage, p.sector, p.country,
                      NULLIF(LEFT(TRIM(p.deck_text), 400), '') AS deck_excerpt,
                      (SELECT COALESCE(NULLIF(TRIM(pi.funding_ask), ''), pi.target_raise::text || ' ' || COALESCE(pi.currency, ''))
                         FROM pitches pi WHERE pi.created_by = p.user_id
                         ORDER BY pi.updated_at DESC NULLS LAST LIMIT 1) AS raise,
                      le.summary AS founder_background
                 FROM profiles p
                 JOIN users u ON u.id = p.user_id
                 LEFT JOIN linkedin_enrichment le ON le.user_id = p.user_id
                 WHERE CASE WHEN $3 THEN p.user_id IN (
                     SELECT matched_user_id FROM kevin_matches
                     WHERE for_user_id = $4 AND matched_user_id IS NOT NULL AND match_type <> 'own_contact'
                   ) ELSE ($1::text[] IS NULL OR COALESCE(array_length($1, 1), 0) = 0 OR p.sector IS NULL OR EXISTS (
                         SELECT 1 FROM unnest(string_to_array(p.sector, ',')) AS fsec
                         CROSS JOIN unnest($1) AS isec
                         WHERE TRIM(LOWER(fsec)) = TRIM(LOWER(isec))
                       ))
                   AND ($2::text[] IS NULL OR COALESCE(array_length($2, 1), 0) = 0 OR p.stage IS NULL OR LOWER(p.stage) = ANY(SELECT LOWER(s) FROM unnest($2) AS s))
                   -- Only startups they aren't matched with yet, as on the founder
                   -- side (2026-12-17: the AI kept picking existing matches, so a
                   -- Free investor's weekly 1 never came).
                   AND p.user_id NOT IN (
                     SELECT matched_user_id FROM kevin_matches
                     WHERE for_user_id = $4 AND matched_user_id IS NOT NULL
                   ) AND NOT users_connected($4, p.user_id)
                   -- Only startups that filled in all four criteria (the raise below).
                   AND NULLIF(TRIM(p.sector), '') IS NOT NULL AND NULLIF(TRIM(p.stage), '') IS NOT NULL AND NULLIF(TRIM(p.country), '') IS NOT NULL
                   AND EXISTS (SELECT 1 FROM pitches pi WHERE pi.created_by = p.user_id AND (NULLIF(TRIM(pi.funding_ask), '') IS NOT NULL OR pi.target_raise IS NOT NULL)) END
                   AND NOT COALESCE(u.is_suspended, false)
                   AND u.role::text = 'STARTUP'
                   AND NULLIF(TRIM(COALESCE(p.company_name, '')), '') IS NOT NULL
                 -- Fit alone decides matches: the Angel Score neither picks the
                 -- startups nor reaches the AI (2026-12-30).
                 ORDER BY RANDOM() LIMIT $5"#,
        )
        .bind(&sectors)
        .bind(&stages)
        .bind(rescore)
        .bind(user.id)
        .bind(if rescore { 1000_i64 } else { 20 })
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;
        founders.retain(|f| rescore || f.raise.as_deref().and_then(criteria::raise).is_some());

        #[derive(sqlx::FromRow)]
        struct OutsideCandidate {
            id: Uuid,
            name: String,
            one_liner: Option<String>,
            sector_focus: Option<String>,
            stage_focus: Option<String>,
            geography: Option<String>,
        }
        let outside: Vec<OutsideCandidate> = sqlx::query_as(
            r#"SELECT id, name, one_liner, sector_focus, stage_focus, geography
                 FROM connector_network_contacts
                 WHERE role = 'founder' AND is_archived = false
                   AND connector_user_id IN (SELECT id FROM users WHERE role = 'INTERMEDIARY')
                   AND NOT contact_unreachable(id)
                   AND CASE WHEN $2 THEN id IN (
                     SELECT contact_id FROM kevin_matches
                     WHERE for_user_id = $1 AND contact_id IS NOT NULL
                   ) ELSE id NOT IN (
                     SELECT contact_id FROM kevin_matches
                     WHERE for_user_id = $1 AND contact_id IS NOT NULL
                   ) END
                 ORDER BY (found_for IS NOT DISTINCT FROM $1) DESC, created_at DESC LIMIT $3"#,
        )
        .bind(user.id)
        .bind(rescore)
        .bind(if rescore { 1000_i64 } else { 20 })
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;

        let mut info: HashMap<String, CandidateInfo> = HashMap::new();
        for f in &founders {
            let id = f.user_id.to_string();
            info.insert(id.clone(), CandidateInfo {
                source: "user",
                display_name: f.company_name.clone(),
                display_one_liner: f.one_liner.clone(),
                display_sector: f.sector.clone(),
                display_stage: f.stage.clone(),
                display_country: f.country.clone(),
                ticket_fit: founder_fit(f),
                side: Side::Startup(criteria::Startup {
                    sectors: f.sector.iter().cloned().collect(),
                    stage: f.stage.clone(),
                    country: f.country.clone(),
                    raise: f.raise.clone(),
                    text: [&f.one_liner, &f.deck_excerpt].into_iter().flatten().cloned().collect::<Vec<_>>().join(" "),
                }),
            });
        }

        let mut all: Vec<Value> = founders
            .iter()
            .map(|f| {
                let mut v = serde_json::to_value(f).unwrap_or_default();
                v["id"] = Value::String(f.user_id.to_string());
                v["ticket_fit"] = Value::String(founder_fit(f).label().into());
                v
            })
            .collect();
        for c in &outside {
            let id = c.id.to_string();
            info.insert(id.clone(), CandidateInfo {
                source: "contact",
                display_name: Some(c.name.clone()),
                display_one_liner: c.one_liner.clone(),
                display_sector: c.sector_focus.clone(),
                display_stage: c.stage_focus.clone(),
                display_country: c.geography.clone(),
                ticket_fit: TicketFit::Unknown,
                side: Side::Startup(crate::match_criteria::outside_startup(c.sector_focus.as_deref(), c.stage_focus.as_deref(), c.geography.as_deref(), c.one_liner.as_deref())),
            });
            all.push(serde_json::json!({
                "id": id,
                "ticket_fit": TicketFit::Unknown.label(),
                "company_name": c.name,
                "one_liner": c.one_liner,
                "sector": c.sector_focus,
                "stage": c.stage_focus,
                "country": c.geography,
                "not_on_metatron": true,
            }));
        }
        let json = serde_json::to_string(&all).unwrap_or_default();
        (ctx, json, info, "investor_founder")
    };

    if candidates_json == "[]" || candidate_info.is_empty() {
        return Ok(vec![]);
    }

    let mut feedback = super::kevin_feedback::matching_section(&state, user.id).await;
    if role == "STARTUP" {
        feedback = format!("{}{feedback}", super::readiness::matching_line(&state, user.id).await);
    }
    // Their own LinkedIn background, as for the candidates; only what is saved.
    let background: Option<String> = sqlx::query_scalar("SELECT NULLIF(TRIM(summary), '') FROM linkedin_enrichment WHERE user_id = $1")
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .flatten();
    let background = background.map(|b| format!(". LinkedIn background: {b}")).unwrap_or_default();
    // `reasoning` is read by the person these matches are for; `intro_reasoning`
    // goes to the other side when an intro is made.
    let (subject_label, candidates_label, reasoning_rule, intro_rule) = if match_type == "founder_investor" {
        (
            "Founder",
            "Investor candidates",
            "written TO THE FOUNDER (\"you\", \"your\") about the investor (\"they\"): why this investor suits the founder's company and round",
            "written TO THE INVESTOR (\"you\", \"your portfolio\") about the founder: why this founder suits their thesis",
        )
    } else {
        (
            "Investor",
            "Founder candidates",
            "written TO THE INVESTOR (\"you\", \"your portfolio\") about the founder (\"they\"): why this founder suits the investor's thesis",
            "written TO THE FOUNDER (\"you\", \"your\") about the investor: why this investor suits the founder's company and round",
        )
    };
    let build_prompt = |candidates_json: &str, return_rule: &str| format!(
        r#"You are Kevin, metatron's AI matchmaking engine. Score how well each candidate fits.

{subject_label}: {user_context}{background}{feedback}

{candidates_label} (JSON array):
{candidates_json}

Score each candidate on four parts:
- Sector (0-30): 30 = the founder's sector is a stated focus of the investor; 15 = adjacent; 0 = outside their focus.
- Stage (0-25): 25 = the investor invests at the founder's stage; 10 = one stage either side; 0 = otherwise.
- Region (0-25): the founder's region is where their customers and market are, not only where the company is registered (a US-registered company serving Africa counts as Africa). 25 = the investor explicitly invests in, or has portfolio companies in, the founder's country or region (a global investor counts when they state a focus or portfolio there); 10 = global or no stated region, with nothing said about the founder's region; 0 = their focus excludes it. Where the investor is based is not where they invest: never call a founder "outside your base". "Global" or "invests globally" alone is 10, not 25. Investors based only in the US who focus on US/European markets get 0 or 10 for founders in Africa, Southeast Asia, LATAM or other emerging markets unless their thesis explicitly includes those regions.
- Ticket size (0-20): each candidate has a ticket_fit worked out for you: fits = 20, unknown = 10, too_big or too_small = 0. Use it as given. An investor's cheque can be one part of a bigger round, so a $200K-$1M cheque fits a $3.5M round.
Missing information never counts as a strong fit. Use only the values listed for each part.

For each candidate, return:
- sector, stage, region, ticket: the part scores
- sector_word: when sector is 30, the investor's own word for that focus, copied exactly from their sectors; otherwise ""
- region_word: when region is 25, the place in the investor's own regions or country that covers the founder's country or market, copied exactly; otherwise ""
- reasoning: max 40 words, {reasoning_rule}
- intro_reasoning: max 40 words, {intro_rule}
intro_reasoning goes out as an introduction: say only what fits, never a gap, a doubt or a low score, also when a part scored low. Say less rather than something negative.
Both texts:
- Be specific (stage, sector, problem, region, ticket size) and use only facts in the data above. Never be generic.
- Only reasoning may mention a gap, and only when one of the four parts scored low (sector under 15, stage under 10, region under 10, ticket 0), in one plain sentence naming the actual figures (e.g. "Their smallest cheque, $2M, is larger than your $1M round."). Call the ticket size a gap only when ticket_fit is too_big or too_small; when it fits, a smaller cheque is simply part of the round. If no part scored low, mention no gap. Never invent one, never use the word "mismatch", and never follow a gap with "but" and a compliment.
- Never mention missing data, for either side (e.g. "ticket size is unstated", "region is unknown", "your thesis is not stated"): leave it out.
- Traction is revenue, users, customers or growth. Money already raised is funding, never traction ("$280K raised to date", not "$280K traction"), even when it's listed under Traction. A funding ask or round size is the raise.
- Facts only: no praise or judgement of the startup, the investor or the fit (strong, great, perfect, ideal, innovative, proven, massive, incredible).
- Always include currency symbols for amounts (e.g. $100K, $1M).

Return ONLY a valid JSON array, no markdown, no code fences:
[{{"id":"...","sector":0,"stage":0,"region":0,"ticket":0,"sector_word":"...","region_word":"...","reasoning":"...","intro_reasoning":"..."}}]

{return_rule}"#
    );

    let tier = if user.is_pro { "pro" } else if user.is_basic { "basic" } else { "free" };
    let all_candidates: Vec<Value> = serde_json::from_str(&candidates_json).unwrap_or_default();
    // A re-score covers every existing match, in batches that fit one reply.
    let (batch_size, return_rule) = if rescore {
        (15, "Return every candidate.".to_string())
    } else {
        (
            all_candidates.len().max(1),
            // Only as many as the week has room for: the rest would be dropped.
            format!("Return the top {} matches only, ranked by the sum of the four parts, highest first.", room.min(all_candidates.len().max(1) as i64)),
        )
    };
    let mut ranked: Vec<Value> = vec![];
    for batch in all_candidates.chunks(batch_size) {
        let batch_json = serde_json::to_string(batch).unwrap_or_default();
        let prompt = build_prompt(&batch_json, &return_rule);
        match rank_with_gemini(&state, &gemini_key, &prompt, user.id, role, tier).await {
            Ok(items) => ranked.extend(items),
            // A re-score keeps going: the other batches still get their new scores.
            Err((_, e)) if rescore => tracing::warn!("rescore batch failed for {}: {e}", user.id),
            Err(e) => return Err(e),
        }
    }

    // Who was matched in this run (not on a re-score).
    let mut matched: Vec<Who> = vec![];
    // The best newly-strong match of this run; at most one alert is sent.
    let mut strong: Option<StrongMatch> = None;

    // Best first, so the week's room goes to the strongest new matches.
    let total = |item: &Value| MatchFit::from_item(item).total();
    ranked.sort_by_key(|item| std::cmp::Reverse(total(item)));

    for item in &ranked {
        let id_str = item["id"].as_str().unwrap_or("");
        let Some(info) = candidate_info.get(id_str) else { continue; };
        let Ok(candidate_uuid) = Uuid::parse_str(id_str) else { continue; };
        let mut fit = MatchFit::from_item(item);
        fit.ticket = info.ticket_fit.points();
        let score = fit.total();
        let name = info.display_name.as_deref().unwrap_or_default();
        let reasoning = item["reasoning"].as_str().map(|r| crate::match_reason::tidy(r, name));
        let intro_reasoning = item["intro_reasoning"].as_str().map(|r| crate::match_reason::tidy(r, name));
        let hard_fit = fit.hard_fit();
        let word = |key: &str, full: bool| item[key].as_str().map(str::trim).filter(|w| full && !w.is_empty());
        let pointers = criteria::Pointers {
            sector: word("sector_word", fit.sector == MatchFit::SECTOR_MAX),
            region: word("region_word", fit.region == MatchFit::REGION_MAX),
        };
        let met = match (&own, &info.side) {
            (Side::Startup(s), Side::Investor(i)) | (Side::Investor(i), Side::Startup(s)) => sqlx::types::Json(criteria::check(i, s, pointers)),
            _ => continue,
        };

        let id_column = if info.source == "user" { "matched_user_id" } else { "contact_id" };
        // A startup outside metatron is only offered when the fit is good:
        // an intro to it emails a company that never signed up. A weaker one
        // is dropped (kept once an intro was asked for).
        if match_type == "investor_founder" && info.source == "contact" && score < OUTSIDE_STARTUP_MIN_FIT {
            let _ = sqlx::query(
                "DELETE FROM kevin_matches WHERE for_user_id = $1 AND contact_id = $2 AND match_type = $3 AND intro_requested_at IS NULL",
            )
            .bind(user.id)
            .bind(candidate_uuid)
            .bind(match_type)
            .execute(&state.db)
            .await;
            continue;
        }
        if rescore {
            let _ = sqlx::query(&format!(
                "UPDATE kevin_matches SET score = $1, reasoning = $2, intro_reasoning = $3, hard_fit = $4, criteria = $8, generated_at = NOW()
                  WHERE for_user_id = $5 AND {id_column} = $6 AND match_type = $7"
            ))
            .bind(score)
            .bind(&reasoning)
            .bind(&intro_reasoning)
            .bind(hard_fit)
            .bind(user.id)
            .bind(candidate_uuid)
            .bind(match_type)
            .bind(&met)
            .execute(&state.db)
            .await;
            continue;
        }
        let prev_score: Option<i32> = sqlx::query_scalar(&format!(
            "SELECT score FROM kevin_matches WHERE for_user_id = $1 AND {id_column} = $2 AND match_type = $3"
        ))
        .bind(user.id)
        .bind(candidate_uuid)
        .bind(match_type)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten();

        // A new match only while the week has room; existing ones are updated.
        if prev_score.is_none() {
            if room == 0 {
                continue;
            }
            room -= 1;
        }

        let newly_strong = hard_fit
            && score >= STRONG_MATCH_SCORE
            && prev_score.map(|p| p < STRONG_MATCH_SCORE).unwrap_or(true);
        if newly_strong && strong.as_ref().map(|s| score > s.score).unwrap_or(true) {
            strong = Some(StrongMatch {
                candidate: candidate_uuid,
                score,
                name: info.display_name.clone().unwrap_or_else(|| "a strong match".to_string()),
                reasoning: reasoning.clone(),
                criteria: criteria::view(Some(&met.0), role == "INVESTOR").map(|v| v.text).unwrap_or_default(),
            });
        }

        matched.push(if info.source == "user" { Who::User(candidate_uuid) } else { Who::Contact(candidate_uuid) });
        if info.source == "user" {
            let _ = sqlx::query(
                r#"INSERT INTO kevin_matches
                    (for_user_id, matched_user_id, contact_id, match_type, score, reasoning,
                     display_name, display_one_liner, display_sector, display_stage, display_country,
                     intro_reasoning, hard_fit, criteria)
                   VALUES ($1, $2, NULL, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                   ON CONFLICT (for_user_id, matched_user_id, match_type) WHERE matched_user_id IS NOT NULL
                   DO UPDATE SET score = EXCLUDED.score, reasoning = EXCLUDED.reasoning,
                     intro_reasoning = EXCLUDED.intro_reasoning, hard_fit = EXCLUDED.hard_fit, criteria = EXCLUDED.criteria,
                     generated_at = NOW(), display_name = EXCLUDED.display_name,
                     display_one_liner = EXCLUDED.display_one_liner,
                     weekly_email_sent_at = CASE
                       WHEN kevin_matches.weekly_email_sent_at < NOW() - INTERVAL '7 days'
                       THEN NULL ELSE kevin_matches.weekly_email_sent_at END"#,
            )
            .bind(user.id)
            .bind(candidate_uuid)
            .bind(match_type)
            .bind(score)
            .bind(&reasoning)
            .bind(info.display_name.as_deref())
            .bind(info.display_one_liner.as_deref())
            .bind(info.display_sector.as_deref())
            .bind(info.display_stage.as_deref())
            .bind(info.display_country.as_deref())
            .bind(&intro_reasoning)
            .bind(hard_fit)
            .bind(&met)
            .execute(&state.db)
            .await;
        } else {
            let _ = sqlx::query(
                r#"INSERT INTO kevin_matches
                    (for_user_id, matched_user_id, contact_id, match_type, score, reasoning,
                     display_name, display_one_liner, display_sector, display_stage, display_country,
                     intro_reasoning, hard_fit, criteria)
                   VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
                   ON CONFLICT (for_user_id, contact_id, match_type) WHERE contact_id IS NOT NULL
                   DO UPDATE SET score = EXCLUDED.score, reasoning = EXCLUDED.reasoning,
                     intro_reasoning = EXCLUDED.intro_reasoning, hard_fit = EXCLUDED.hard_fit, criteria = EXCLUDED.criteria,
                     generated_at = NOW(), display_name = EXCLUDED.display_name,
                     display_one_liner = EXCLUDED.display_one_liner,
                     weekly_email_sent_at = CASE
                       WHEN kevin_matches.weekly_email_sent_at < NOW() - INTERVAL '7 days'
                       THEN NULL ELSE kevin_matches.weekly_email_sent_at END"#,
            )
            .bind(user.id)
            .bind(candidate_uuid)
            .bind(match_type)
            .bind(score)
            .bind(&reasoning)
            .bind(info.display_name.as_deref())
            .bind(info.display_one_liner.as_deref())
            .bind(info.display_sector.as_deref())
            .bind(info.display_stage.as_deref())
            .bind(info.display_country.as_deref())
            .bind(&intro_reasoning)
            .bind(hard_fit)
            .bind(&met)
            .execute(&state.db)
            .await;
        }
    }

    // Kevin checks the people he just matched, so the card has it ready.
    crate::company_checks::spawn(state.clone(), matched);

    if let Some(m) = strong {
        if !weekly_run && (is_basic || is_pro_user) {
            send_strong_match_alert(&state, user.id, match_type, m).await;
        }
    }

    let rows = fetch_kevin_matches_for_user(&state, user.id, Some(match_type)).await?;
    Ok(rows)
}

/// Kevin's part scores for one candidate. The total and the hard-fit check
/// are worked out here, not by the model, so they always follow the guide.
struct MatchFit {
    sector: i32,
    stage: i32,
    region: i32,
    ticket: i32,
}

impl MatchFit {
    const SECTOR_MAX: i32 = 30;
    const STAGE_MAX: i32 = 25;
    const REGION_MAX: i32 = 25;
    const TICKET_MAX: i32 = 20;

    fn from_item(item: &Value) -> Self {
        let part = |key: &str, max: i32| item[key].as_i64().unwrap_or(0).clamp(0, max as i64) as i32;
        Self {
            sector: part("sector", Self::SECTOR_MAX),
            stage: part("stage", Self::STAGE_MAX),
            region: part("region", Self::REGION_MAX),
            ticket: part("ticket", Self::TICKET_MAX),
        }
    }

    fn total(&self) -> i32 {
        self.sector + self.stage + self.region + self.ticket
    }

    /// Sector, stage and region all at their best, and the ticket size not
    /// clearly outside the investor's range (unknown is fine).
    fn hard_fit(&self) -> bool {
        self.sector == Self::SECTOR_MAX
            && self.stage == Self::STAGE_MAX
            && self.region == Self::REGION_MAX
            && self.ticket >= Self::TICKET_MAX / 2
    }
}

/// Header that marks a one-off re-score; its value must be the cron secret.
pub(crate) const RESCORE_HEADER: &str = "x-kevin-rescore";

/// Sends one ranking prompt to Gemini and returns the parsed JSON array.
async fn rank_with_gemini(
    state: &AppState,
    gemini_key: &str,
    prompt: &str,
    user_id: Uuid,
    role: &str,
    tier: &str,
) -> Result<Vec<Value>, (StatusCode, String)> {
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
        state.gemini_model, gemini_key
    );
    // Gemini 3 models expect the default temperature, and take a thinking
    // level instead of a token budget.
    let payload = serde_json::json!({
        "contents": [{"role": "user", "parts": [{"text": prompt}]}],
        // A fixed seed and a little thinking keep the same pair's score
        // steady between runs (Sendar went 90 -> 65 with nothing changed).
        "generationConfig": {"maxOutputTokens": 8192, "temperature": 0, "seed": 7, "thinkingConfig": {"thinkingLevel": "low"}}
    });

    let client = reqwest::Client::new();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.post(&url).header("content-type", "application/json").json(&payload).send(),
    )
    .await
    .map_err(|_| (StatusCode::GATEWAY_TIMEOUT, "Gemini timeout".to_string()))?
    .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;

    let ok = res.status().is_success();
    let body: Value = res.json().await.map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    if !ok {
        crate::alerts::check_gemini_error(&body.to_string());
    }

    let usage = crate::ai::gemini_usage(&body);
    crate::cost::record_llm_usage(
        &state.db,
        Some(user_id),
        Some(role),
        Some(tier),
        "match_ranking",
        "gemini",
        &state.gemini_model,
        usage.input_tokens,
        usage.output_tokens,
    )
    .await;

    let text = crate::ai::gemini_text(&body);
    let text = if text.trim().is_empty() { "[]" } else { text.as_str() };
    let clean = text
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    // Extract just the [...] block in case Gemini adds preamble/postamble text
    let json_str = if let (Some(start), Some(end)) = (clean.find('['), clean.rfind(']')) {
        &clean[start..=end]
    } else {
        clean
    };
    Ok(serde_json::from_str(json_str).unwrap_or_default())
}

/// Set on the weekly refresh's call to `generate_matches` (see weekly_matches.rs).
pub(crate) const WEEKLY_RUN_HEADER: &str = "x-kevin-weekly-run";

/// A strong-match alert needs this score and `hard_fit` (stage, sector,
/// region and ticket size all fit). The scoring guide makes 90+ rare.
const STRONG_MATCH_SCORE: i32 = 90;

struct StrongMatch {
    candidate: Uuid,
    score: i32,
    name: String,
    reasoning: Option<String>,
    /// "You meet 4 of their 4 criteria".
    criteria: String,
}

/// "Kevin found a strong match": the rare, act-now nudge between weekly
/// digests. Basic/Pro only (the caller checks), at most one a week, never
/// within a day of a digest, and only for a match in the person's top 3.
/// Sent on their own channel (WhatsApp, Telegram or email).
async fn send_strong_match_alert(state: &AppState, user_id: Uuid, match_type: &str, m: StrongMatch) {
    let higher: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM kevin_matches WHERE for_user_id = $1 AND match_type = $2 AND score > $3",
    )
    .bind(user_id)
    .bind(match_type)
    .bind(m.score)
    .fetch_one(&state.db)
    .await
    .unwrap_or(i64::MAX);
    if higher >= 3 {
        return;
    }

    // The last digest went out under a day ago, or the next one is due within a day.
    let near_digest: bool = sqlx::query_scalar(
        r#"SELECT COALESCE(
               MAX(sent_at) > NOW() - INTERVAL '1 day'
               OR MAX(sent_at) BETWEEN NOW() - INTERVAL '7 days' AND NOW() - INTERVAL '6 days',
               FALSE)
             FROM email_send_log
            WHERE user_id = $1 AND email_type LIKE 'weekly_matches_%'"#,
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(true);
    if near_digest {
        return;
    }

    #[derive(sqlx::FromRow)]
    struct Recipient {
        email: String,
        role: String,
    }
    // Claims this week's alert, so two runs at once can't both send.
    let Ok(Some(r)) = sqlx::query_as::<_, Recipient>(
        r#"UPDATE users SET strong_match_alert_at = NOW()
            WHERE id = $1
              AND (strong_match_alert_at IS NULL OR strong_match_alert_at < NOW() - INTERVAL '7 days')
        RETURNING email, role::text"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    else {
        return;
    };

    let matches_href = format!(
        "{}{}",
        crate::email::frontend_url(),
        match r.role.as_str() {
            "INVESTOR" => "/investor/startups?mine=1",
            "INTERMEDIARY" => "/connector/network",
            _ => "/startup/investors?mine=1",
        }
    );
    let detail = m
        .reasoning
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("\n\n{s}"))
        .unwrap_or_default();
    // The match page: see the card, ask for the intro or pass, no sign-in.
    let page: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM kevin_matches WHERE for_user_id = $1 AND (matched_user_id = $2 OR contact_id = $2) AND match_type = $3",
    )
    .bind(user_id)
    .bind(m.candidate)
    .bind(match_type)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();
    let link = match page {
        Some(id) => crate::routes::match_page::url(state, id, user_id).await,
        None => matches_href.clone(),
    };
    let text = format!(
        "Kevin found a strong match for you: {}{}{detail}\n\nAsk for the intro or pass: {link}",
        m.name,
        if m.criteria.is_empty() { String::new() } else { format!("\n{}", m.criteria) }
    );

    let t = crate::channel::Template {
        name: "match_alert",
        params: vec![m.name.clone(), m.score.to_string(), link.clone()],
    };
    if crate::channel::alert(state, user_id, &text, Some(t)).await.is_some() {
        return;
    }

    // No messaging channel, or it failed (e.g. outside WhatsApp's 24-hour window).
    let html = crate::email::high_value_match_html(&m.name, &m.criteria, m.reasoning.as_deref(), &matches_href);
    crate::email::send_tracked_email(
        &state.http_client,
        state.resend_api_key.as_deref(),
        &state.email_from,
        &r.email,
        "Kevin found a strong match for you",
        &html,
        &state.db,
        user_id,
        "high_value_match",
    )
    .await;
}

async fn request_intro(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(match_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    request_intro_for(&state, user.id, &user.role, match_id).await.map(Json)
}

/// The owner of a match asks for the intro: from the Matches page or the
/// match page Kevin links to.
/// The contact's email failed the checks in `email_check` (malformed, a
/// domain that takes no mail, or a hard bounce).
async fn contact_email_bad(state: &AppState, contact_id: Uuid) -> bool {
    sqlx::query_scalar::<_, Option<String>>("SELECT email_status FROM connector_network_contacts WHERE id = $1")
        .bind(contact_id)
        .fetch_optional(&state.db)
        .await
        .ok()
        .flatten()
        .flatten()
        .is_some_and(|s| crate::email_check::BAD.contains(&s.as_str()))
}

/// An investor asked to meet a startup Kevin found outside metatron: Kevin
/// emails the startup's company address on the investor's behalf.
async fn intro_outside_founder(
    state: &Arc<AppState>,
    match_id: Uuid,
    contact_id: Uuid,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let contact: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT name, email FROM connector_network_contacts WHERE id = $1 AND role = 'founder'")
            .bind(contact_id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;
    let (_, email) = contact.ok_or((StatusCode::NOT_FOUND, "contact not found".to_string()))?;
    let email = email
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty())
        .ok_or((StatusCode::BAD_REQUEST, "We have no address for this startup.".to_string()))?;
    if crate::routes::unsubscribe::is_suppressed(&state.db, &email).await {
        return Err((StatusCode::CONFLICT, "This startup has asked not to be contacted.".to_string()));
    }
    if contact_email_bad(state, contact_id).await {
        return Err((StatusCode::CONFLICT, "We don't have a working email for this startup.".to_string()));
    }

    super::outside_email::not_resting(&state.db, &email).await?;

    let goes_out = super::outside_email::held_until(&state.db, &email).await;
    super::outside_email::queue(&state.db, match_id, contact_id, &email).await.map_err(internal)?;
    Ok(serde_json::json!({"ok": true, "soon": goes_out.is_none(), "goes_out": goes_out}))
}

/// "email", or "email and WhatsApp": how an intro request reached them.
fn channels_used(sent: Option<crate::channel::Sent>) -> String {
    match sent {
        Some(s) => format!("email and {}", s.app_name()),
        None => "email".to_string(),
    }
}

/// Test address that takes every investor intro instead of the real investor.
/// Unset or empty means live: intros go to the investor.
pub(crate) fn intro_test_email() -> Option<String> {
    std::env::var("INTRO_TEST_EMAIL").ok().filter(|s| !s.trim().is_empty())
}

/// Stops a second intro between two people who already have each other's
/// details, whichever of them asked the first time.
pub(crate) async fn not_connected_yet(state: &AppState, a: Uuid, b: Uuid) -> Result<(), (StatusCode, String)> {
    if connections::already_connected(&state.db, a, b).await.map_err(internal)? {
        return Err((StatusCode::CONFLICT, "You're already connected.".to_string()));
    }
    Ok(())
}

/// Asks for an intro, once: the request is claimed before anything is sent, so
/// a second tap, or the same wish from another app, can't email people twice.
/// Runs to the end even when the caller hangs up.
pub(crate) async fn request_intro_for(
    state: &Arc<AppState>,
    user_id: Uuid,
    role: &str,
    match_id: Uuid,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let (state, role) = (state.clone(), role.to_string());
    tokio::spawn(async move {
        let claimed: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
            "UPDATE kevin_matches SET intro_requested_at = NOW()
              WHERE id = $1 AND for_user_id = $2 AND intro_requested_at IS NULL RETURNING intro_requested_at",
        )
        .bind(match_id)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;
        let Some(claimed) = claimed else {
            let mine: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM kevin_matches WHERE id = $1 AND for_user_id = $2)")
                .bind(match_id)
                .bind(user_id)
                .fetch_one(&state.db)
                .await
                .map_err(internal)?;
            return Err(if mine {
                (StatusCode::CONFLICT, "introduction already requested".to_string())
            } else {
                (StatusCode::NOT_FOUND, "match not found".to_string())
            });
        };
        let sent = send_intro_request(&state, user_id, &role, match_id).await;
        if sent.is_err() {
            if let Err(e) = sqlx::query("UPDATE kevin_matches SET intro_requested_at = NULL WHERE id = $1 AND intro_requested_at = $2")
                .bind(match_id)
                .bind(claimed)
                .execute(&state.db)
                .await
            {
                tracing::error!("intro request {match_id}: could not take back the claim: {e}");
            }
        }
        sent
    })
    .await
    .map_err(internal)?
}

/// The checks and messages of an intro request already claimed above. An error
/// means nothing was sent.
async fn send_intro_request(
    state: &Arc<AppState>,
    user_id: Uuid,
    role: &str,
    match_id: Uuid,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let state = state.clone();
    struct Me { id: Uuid }
    let user = Me { id: user_id };

    if role != "STARTUP" && role != "INVESTOR" {
        return Err((StatusCode::FORBIDDEN, "founders and investors only".to_string()));
    }

    if role == "INVESTOR" {
        let row: Option<(Option<Uuid>, Option<Uuid>)> =
            sqlx::query_as(
                "SELECT matched_user_id, contact_id FROM kevin_matches WHERE id = $1 AND for_user_id = $2",
            )
            .bind(match_id)
            .bind(user.id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;

        let (matched_user_id, contact_id) =
            row.ok_or((StatusCode::NOT_FOUND, "match not found".to_string()))?;

        if let Some(other) = matched_user_id {
            not_connected_yet(&state, user.id, other).await?;
        }

        let Some(founder_id) = matched_user_id else {
            let Some(contact_id) = contact_id else {
                return Err((StatusCode::BAD_REQUEST, "This match has no one to introduce.".to_string()));
            };
            return intro_outside_founder(&state, match_id, contact_id).await;
        };

        let investor_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.db)
            .await
            .map_err(internal)?;
        let investor_name: String = sqlx::query_scalar::<_, Option<String>>(
            "SELECT firm_name FROM investor_profiles WHERE user_id = $1",
        )
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| investor_email.clone());

        let founder: Option<(String, Option<String>)> = sqlx::query_as(
            "SELECT u.email, p.company_name FROM users u LEFT JOIN profiles p ON p.user_id = u.id WHERE u.id = $1",
        )
        .bind(founder_id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;

        if let Some((founder_email, company_name)) = founder {
            let company = company_name.unwrap_or_else(|| "your company".to_string());
            let review_url = crate::routes::match_page::url(&state, match_id, founder_id).await;
            let subject = format!("{} would like an intro", investor_name);
            let html = email::intro_requested_founder_html(&investor_name, &company, &review_url);
            let msg = format!("{} would like an intro to {}. Accept or decline here: {}", investor_name, company, review_url);
            email::send_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.email_from,
                &founder_email,
                &subject,
                &html,
            )
            .await;
            let t = crate::channel::Template { name: "intro_request_update", params: vec![investor_name.clone(), review_url] };
            crate::channel::alert(&state, founder_id, &msg, Some(t)).await;
        }

        let _ = connections::upsert_connect_request(&state.db, user.id, founder_id).await;

        return Ok(serde_json::json!({"ok": true}));
    }

    // ── STARTUP PATH (original logic) ──────────────────────────────
    // Load the match (must belong to this user)
    let row: Option<(
        Uuid,
        Option<Uuid>,
        Option<Uuid>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        r#"SELECT id, contact_id, matched_user_id, reasoning, intro_reasoning
           FROM kevin_matches
           WHERE id = $1 AND for_user_id = $2"#,
    )
    .bind(match_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let (_id, contact_id, matched_user_id, founder_reasoning_opt, intro_reasoning_opt) =
        row.ok_or((StatusCode::NOT_FOUND, "match not found".to_string()))?;

    if let Some(other) = matched_user_id {
        not_connected_yet(&state, user.id, other).await?;
    }

    // `reasoning` is what Kevin tells the investor (and the connector);
    // `founder_reasoning` is the founder's own "why this investor" text.
    let founder_reasoning = founder_reasoning_opt.unwrap_or_default();
    let reasoning = intro_reasoning_opt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| founder_reasoning.clone());

    // Get founder details
    let founder_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;

    let founder_profile: Option<(
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        r#"SELECT p.company_name, p.one_liner, p.stage, p.sector,
            CASE WHEN u.is_basic = TRUE OR u.is_pro = TRUE OR p.deck_expires_at IS NULL OR p.deck_expires_at > NOW() THEN p.pitch_deck_url ELSE NULL END AS pitch_deck_url
           FROM profiles p
           JOIN users u ON u.id = p.user_id
           WHERE p.user_id = $1"#,
    )
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let (fp_company, fp_one_liner, fp_stage, fp_sector, fp_deck_url) =
        founder_profile.unwrap_or((None, None, None, None, None));

    // Block intro request if founder profile is incomplete
    if fp_company.is_none() || fp_one_liner.is_none() || fp_stage.is_none() || fp_sector.is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Please complete your founder profile (company name, description, stage and sector) before requesting an introduction.".to_string(),
        ));
    }

    let company_name = fp_company.unwrap_or_else(|| "their company".to_string());
    let founder_one_liner = fp_one_liner.unwrap_or_default();
    let founder_stage = fp_stage.unwrap_or_default();
    let founder_sector = fp_sector.unwrap_or_default();
    // The founder is sharing their deck with this investor: a signed link opens
    // it for 30 days even if the deck is hidden in the directory.
    let founder_deck_url = fp_deck_url
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|u| crate::deck_store::signed_url(&state, &u, chrono::Duration::days(30)));

    // Default investor_channels reflects what we dispatched to the investor.
    // For external-connector intros, the investor is reached via their connector (email).
    let mut investor_channels = String::from("email");
    // The day, when the email has to wait; `waiting` says so in words.
    let mut goes_out: Option<String> = None;
    let mut waiting: Option<String> = None;
    let mut investor_display_name = String::from("the investor");

    // When a branch sends the founder-side confirmation + messaging itself,
    // set this flag so the shared tail code doesn't duplicate the sends.
    let mut founder_notified_in_branch = false;

    if let Some(contact_id) = contact_id {
        // Connector network contact
        let contact: Option<(String, Option<String>, Option<String>, Uuid)> = sqlx::query_as(
            r#"SELECT name, email, firm_or_company, connector_user_id
               FROM connector_network_contacts WHERE id = $1"#,
        )
        .bind(contact_id)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?;

        let (contact_name, contact_email, contact_firm, connector_user_id) =
            contact.ok_or((StatusCode::NOT_FOUND, "contact not found".to_string()))?;

        // Is this a metatron connect contact? Check connector user's email domain
        let connector_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
            .bind(connector_user_id)
            .fetch_one(&state.db)
            .await
            .map_err(internal)?;

        // metatron's own list: Kevin emails the investor directly. Other
        // connectors pass the intro on themselves.
        let is_metatron_connect = crate::outside_founders::is_metatron_address(&connector_email);

        let investor_name: String = contact_label(contact_firm.as_deref(), &contact_name).to_string();
        investor_display_name = investor_name.clone();

        if is_metatron_connect {
            // Direct email to investor (test override via env var)
            let real_email = contact_email.clone().unwrap_or_default();
            // They asked never to be contacted (GDPR Art. 21): stop before
            // anything is sent or saved.
            if !real_email.trim().is_empty()
                && crate::routes::unsubscribe::is_suppressed(&state.db, &real_email).await
            {
                return Err((StatusCode::CONFLICT, "This investor has asked not to be contacted.".to_string()));
            }
            if real_email.trim().is_empty() || contact_email_bad(&state, contact_id).await {
                return Err((StatusCode::CONFLICT, "We don't have a working email for this investor yet.".to_string()));
            }
            super::outside_email::not_resting(&state.db, &real_email).await?;
            super::outside_email::queue(&state.db, match_id, contact_id, &real_email).await.map_err(internal)?;
            goes_out = super::outside_email::held_until(&state.db, &real_email).await;
            waiting = Some(match &goes_out {
                Some(day) => format!("goes out on {day}. I emailed them recently, and I write to them at most once a week."),
                None => "goes out in the next few minutes.".to_string(),
            });

            // The contact may have an account too. Looked up by their own
            // address: with INTRO_TEST_EMAIL set this used to find the test
            // account and message its WhatsApp.
            let mut sent = None;
            if let Some(investor_id) = crate::channel::user_by_email(&state, &real_email).await {
                let deck_line = founder_deck_url
                    .as_deref()
                    .map(|u| format!("\nDeck: {u}"))
                    .unwrap_or_default();
                let link = format!("{}/investor", state.frontend_url);
                let text = format!(
                    "New intro request via metatron\n\n{} ({}) would like to connect.\nStage: {} · Sector: {}\n\nWhy Kevin matched you:\n{}{}\n\nReply on metatron: {}",
                    company_name,
                    founder_one_liner,
                    founder_stage,
                    founder_sector,
                    reasoning,
                    deck_line,
                    link,
                );
                let t = crate::channel::Template { name: "intro_request_update", params: vec![company_name.to_string(), link] };
                sent = crate::channel::alert(&state, investor_id, &text, Some(t)).await;
            }
            investor_channels = channels_used(sent);
        } else {
            // Create connector_introduction record and notify connector
            let _ = sqlx::query(
                "INSERT INTO connector_introductions (connector_user_id, person_a_name, person_a_email, person_b_name, person_b_email, notes) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(connector_user_id)
            .bind(&company_name)
            .bind(&founder_email)
            .bind(&investor_name)
            .bind(contact_email.as_deref().unwrap_or(""))
            .bind(format!(
                "Introduction requested via Kevin Matches. Founder: {} — {}\n\nKevin's reasoning:\n{}",
                company_name, founder_one_liner, reasoning
            ))
            .execute(&state.db)
            .await;

            // Notify the connector by email
            let resend_key = std::env::var("RESEND_API_KEY").unwrap_or_default();
            let notif = serde_json::json!({
                "from": "Kevin AI <kevin@metatron.id>",
                "to": [connector_email],
                "subject": format!("New intro request: {} → {}", company_name, investor_name),
                "html": format!(
                    "<p>A founder has requested an introduction via metatron.</p>\
                    <p><strong>Founder:</strong> {} ({})<br/><strong>Investor:</strong> {}</p>\
                    <p><strong>Why Kevin matched them:</strong><br/>{}</p>\
                    <p>Please facilitate this introduction via your connector dashboard.</p>",
                    company_name, founder_email, investor_name, reasoning
                )
            });
            if let Err(e) = state
                .http_client
                .post("https://api.resend.com/emails")
                .header("Authorization", format!("Bearer {}", resend_key))
                .json(&notif)
                .send()
                .await
            {
                tracing::warn!("connector notification email send failed: {e}");
            }

            // Investor is reached through their connector.
            investor_channels = "their connector".to_string();
        }
    } else if let Some(investor_user_id) = matched_user_id {
        // Registered platform investor — look up their details directly
        let investor_email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
            .bind(investor_user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;

        if let Some(investor_email) = investor_email {
            // Pull investor display name from investor_profiles
            let investor_name: String = sqlx::query_scalar::<_, Option<String>>(
                "SELECT firm_name FROM investor_profiles WHERE user_id = $1",
            )
            .bind(investor_user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| investor_email.clone());

            let to_email = intro_test_email().unwrap_or_else(|| investor_email.clone());

            let link = crate::routes::match_page::url(&state, match_id, investor_user_id).await;
            // Investor email
            let deck_url = founder_deck_url.as_deref();
            let reasoning_str: &str = if reasoning.trim().is_empty() {
                "Strong alignment between your investment thesis and this founder's profile."
            } else {
                reasoning.as_str()
            };
            email::send_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.email_from,
                &to_email,
                &format!("{} — a founder Kevin thinks you should meet", company_name),
                &email::intro_investor_email_html(
                    &investor_name,
                    &company_name,
                    &founder_one_liner,
                    &founder_stage,
                    &founder_sector,
                    reasoning_str,
                    deck_url,
                    Some(&link),
                ),
            )
            .await;

            // With INTRO_TEST_EMAIL set, the alert goes to the test account too.
            let alert_to = match intro_test_email() {
                Some(t) => crate::channel::user_by_email(&state, &t).await,
                None => Some(investor_user_id),
            };
            let mut sent = None;
            if let Some(alert_to) = alert_to {
                let msg = format!(
                    "👋 {}, Kevin here.\n\nI've matched you with a founder I think you should meet.\n\nHere's why:\n{}\n\n🏢 {}\n💡 {}\n📍 Stage: {} · Sector: {}{}\n\nAccept or decline: {}",
                    investor_name,
                    reasoning_str,
                    company_name,
                    founder_one_liner,
                    founder_stage,
                    founder_sector,
                    deck_url.map(|u| format!("\n📄 Deck: {}", u)).unwrap_or_default(),
                    link
                );
                let t = crate::channel::Template { name: "intro_request_update", params: vec![company_name.to_string(), link] };
                sent = crate::channel::alert(&state, alert_to, &msg, Some(t)).await;
            }
            let investor_channels_local = channels_used(sent);

            // Founder confirmation — same as metatron connect path
            email::send_email(
                &state.http_client,
                state.resend_api_key.as_deref(),
                &state.email_from,
                &founder_email,
                &format!("Intro requested: {}", investor_name),
                &email::intro_founder_confirmation_html(
                    &investor_name,
                    &company_name,
                    reasoning_str,
                    &investor_channels_local,
                    None,
                ),
            )
            .await;

            // A confirmation only, so no template outside WhatsApp's window.
            let msg = format!(
                "✅ Done! I've asked {} for an intro.\n\nHere's what I told them:\n{}\n\nThey've been notified via {} and can accept or pass. I'll tell you as soon as they answer.",
                investor_name, reasoning_str, investor_channels_local
            );
            crate::channel::alert(&state, user.id, &msg, None).await;

            // Propagate for completeness (so subsequent reads reflect reality),
            // then mark the founder-side as handled so tail code skips duplicates.
            investor_display_name = investor_name;
            investor_channels = investor_channels_local;
            founder_notified_in_branch = true;
        }
    }

    if let Some(to_uid) = matched_user_id {
        let _ = connections::upsert_connect_request(&state.db, user.id, to_uid).await;
    }

    let soon = waiting.is_some() && goes_out.is_none();
    if !founder_notified_in_branch {
        // Email confirmation to founder — includes reasoning and channels used
        let confirmation_html = email::intro_founder_confirmation_html(
            &investor_display_name,
            &company_name,
            &reasoning,
            &investor_channels,
            waiting.as_ref().map(|w| format!("It {w}")).as_deref(),
        );
        email::send_email(
            &state.http_client,
            state.resend_api_key.as_deref(),
            &state.email_from,
            &founder_email,
            &format!("Intro requested: {}", investor_display_name),
            &confirmation_html,
        )
        .await;

        let kevin_msg = format!(
            "Your intro request to {} {}{}\n\nI'll let you know when they respond. Keep building!",
            investor_display_name,
            waiting.unwrap_or_else(|| format!("has been sent via {investor_channels}.")),
            // Some matches have no saved reason.
            if founder_reasoning.trim().is_empty() { String::new() } else { format!("\n\nWhy Kevin matched you:\n{founder_reasoning}") }
        );

        // A confirmation only, so no template outside WhatsApp's window.
        crate::channel::alert(&state, user.id, &kevin_msg, None).await;
    }

    Ok(serde_json::json!({"ok": true, "soon": soon, "goes_out": goes_out}))
}


// ── Kevin intro suggestions ────────────────────────────────────────────────

#[derive(Serialize, sqlx::FromRow)]
pub struct IntroSuggestion {
    pub id: Uuid,
    pub matched_user_id: Uuid,
    pub fit_score: f64,
    pub fit_reason: String,
    pub draft_message: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub firm_name: Option<String>,
    pub investor_email: String,
    pub thesis: Option<String>,
}

async fn list_suggestions(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<IntroSuggestion>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, IntroSuggestion>(
        r#"
        SELECT
            kis.id,
            kis.matched_user_id,
            kis.fit_score,
            kis.fit_reason,
            kis.draft_message,
            kis.status,
            kis.created_at,
            ip.firm_name,
            u2.email AS investor_email,
            ip.investment_thesis AS thesis
        FROM kevin_intro_suggestions kis
        JOIN users u2 ON u2.id = kis.matched_user_id
        LEFT JOIN investor_profiles ip ON ip.user_id = kis.matched_user_id
        WHERE kis.for_user_id = $1
        AND kis.status = 'pending'
        ORDER BY kis.fit_score DESC, kis.created_at DESC
        "#,
    )
    .bind(user.id)
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;

    Ok(Json(rows))
}

async fn approve_suggestion(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(suggestion_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    // Load suggestion
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT matched_user_id, draft_message FROM kevin_intro_suggestions WHERE id = $1 AND for_user_id = $2 AND status = 'pending'",
    )
    .bind(suggestion_id)
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let (investor_id, draft_note) = row.ok_or((StatusCode::NOT_FOUND, "suggestion not found".to_string()))?;

    // Check investor exists
    let investor_ok: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1 AND role = 'INVESTOR')")
        .bind(investor_id)
        .fetch_one(&state.db)
        .await
        .map_err(internal)?;

    if !investor_ok {
        return Err((StatusCode::NOT_FOUND, "investor not found".to_string()));
    }

    // Fire the intro via introductions table
    let intro_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO introductions (id, investor_user_id, startup_user_id, status, note) VALUES ($1, $2, $3, 'PENDING', $4) ON CONFLICT DO NOTHING",
    )
    .bind(intro_id)
    .bind(investor_id)
    .bind(user.id)
    .bind(&draft_note)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    // Mark kevin_match intro_requested_at if a match exists
    let _ = sqlx::query(
        "UPDATE kevin_matches SET intro_requested_at = NOW() WHERE for_user_id = $1 AND matched_user_id = $2 AND intro_requested_at IS NULL",
    )
    .bind(user.id)
    .bind(investor_id)
    .execute(&state.db)
    .await;

    // Mark suggestion approved
    sqlx::query(
        "UPDATE kevin_intro_suggestions SET status = 'approved', actioned_at = NOW() WHERE id = $1",
    )
    .bind(suggestion_id)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    // Notify investor via email
    let investor_email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1")
        .bind(investor_id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);

    let founder_fp: Option<(Option<String>, Option<String>, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT p.company_name, p.one_liner, p.stage, p.sector, p.pitch_deck_url FROM profiles p WHERE p.user_id = $1",
    )
    .bind(user.id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    if let (Some(inv_email), Some(resend_key)) = (investor_email, state.resend_api_key.as_deref()) {
        let (fp_company, fp_one_liner, fp_stage, fp_sector, fp_deck) =
            founder_fp.unwrap_or((None, None, None, None, None));
        let company = fp_company.unwrap_or_else(|| "a founder".to_string());
        let one_liner = fp_one_liner.unwrap_or_default();
        let stage = fp_stage.unwrap_or_default();
        let sector = fp_sector.unwrap_or_default();
        crate::email::send_email(
            &state.http_client,
            Some(resend_key),
            &state.email_from,
            &inv_email,
            &format!("{company} wants to connect via Kevin"),
            &crate::email::intro_investor_email_html("Investor", &company, &one_liner, &stage, &sector, &draft_note, fp_deck.as_deref(), None),
        )
        .await;
    }
    Ok(Json(serde_json::json!({"ok": true, "intro_id": intro_id})))
}

async fn decline_suggestion(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(suggestion_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;

    let updated = sqlx::query(
        "UPDATE kevin_intro_suggestions SET status = 'declined', actioned_at = NOW() WHERE id = $1 AND for_user_id = $2 AND status = 'pending'",
    )
    .bind(suggestion_id)
    .bind(user.id)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    if updated.rows_affected() == 0 {
        return Err((StatusCode::NOT_FOUND, "suggestion not found".to_string()));
    }

    Ok(Json(serde_json::json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::{raise_amount, ticket_fit, MatchFit, TicketFit};

    // Regression: several angels were all offered as "Angel Investor".
    #[test]
    fn generic_firms_show_the_person() {
        use super::contact_label;
        assert_eq!(contact_label(Some("Angel Investor"), "Ire Aderinokun"), "Ire Aderinokun");
        assert_eq!(contact_label(Some(" angel investor "), "Ire Aderinokun"), "Ire Aderinokun");
        assert_eq!(contact_label(Some(""), "Ire Aderinokun"), "Ire Aderinokun");
        assert_eq!(contact_label(None, "Ire Aderinokun"), "Ire Aderinokun");
        // Real firms with similar names.
        assert_eq!(contact_label(Some("Angel Invest"), "Jane"), "Angel Invest");
        assert_eq!(contact_label(Some("PEAK6"), "Jenny Just"), "PEAK6");
    }

    // Regression: Basic got 3 new matches every 6-hour refresh, not 3 a week.
    #[test]
    fn weekly_room_caps_new_matches() {
        assert_eq!(super::weekly_room(3, 0), 3);
        assert_eq!(super::weekly_room(3, 2), 1);
        assert_eq!(super::weekly_room(3, 6), 0);
        assert_eq!(super::weekly_room(1, 1), 0);
        assert_eq!(super::weekly_room(i64::MAX, 40), i64::MAX - 40);
    }

    #[test]
    fn ticket_fit_and_amounts() {
        assert_eq!(raise_amount("$1 Million investment via an Angel Round (SAFE)."), Some(1e6));
        assert_eq!(raise_amount("€500k"), Some(5e5));
        assert_eq!(raise_amount("Raising $3.5M seed"), Some(3.5e6));
        assert_eq!(raise_amount("1,500,000 USD"), Some(1.5e6));
        assert_eq!(raise_amount("2 founders, 18 months runway"), None);
        assert_eq!(ticket_fit(Some(1e6), Some(200_000), Some(1_000_000)), TicketFit::Fits);
        assert_eq!(ticket_fit(Some(1e6), Some(100_000), Some(300_000)), TicketFit::Fits);
        assert_eq!(ticket_fit(Some(3.5e6), Some(200_000), Some(1_000_000)), TicketFit::Fits);
        assert_eq!(ticket_fit(Some(1e6), Some(1_000_000), Some(5_000_000)), TicketFit::Fits);
        assert_eq!(ticket_fit(Some(5e5), Some(1_000_000), Some(5_000_000)), TicketFit::TooBig);
        assert_eq!(ticket_fit(Some(1e7), Some(10_000), Some(25_000)), TicketFit::TooSmall);
        assert_eq!(ticket_fit(None, Some(1), Some(2)), TicketFit::Unknown);
        assert_eq!(ticket_fit(Some(1e6), None, None), TicketFit::Unknown);
    }

    #[test]
    fn fit_totals_and_hard_fit() {
        let fit = MatchFit::from_item(&serde_json::json!({"sector": 30, "stage": 25, "region": 25, "ticket": 10}));
        assert_eq!(fit.total(), 90);
        assert!(fit.hard_fit());

        // Out-of-range parts are capped; a ticket mismatch fails the fit check.
        let fit = MatchFit::from_item(&serde_json::json!({"sector": 99, "stage": 25, "region": 25, "ticket": 0}));
        assert_eq!(fit.total(), 80);
        assert!(!fit.hard_fit());

        let fit = MatchFit::from_item(&serde_json::json!({"score": 95}));
        assert_eq!(fit.total(), 0);
        assert!(!fit.hard_fit());
    }
}
