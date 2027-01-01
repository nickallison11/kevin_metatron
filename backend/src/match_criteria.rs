//! The four criteria both sides need before Kevin matches them (Nick,
//! 2027-01-01): sector, stage, region and cheque size or raise. Also keeps the
//! criteria saved with a match up to date when either side changes its details.
//! No AI anywhere here.

use sqlx::types::Json;
use uuid::Uuid;

use crate::criteria::{self, Criterion, Gap, Investor, Startup};
use crate::state::AppState;

/// What a founder is raising: their latest pitch, as the matching reads it.
const RAISE_SQL: &str = "(SELECT COALESCE(NULLIF(TRIM(pi.funding_ask), ''), pi.target_raise::text || ' ' || COALESCE(pi.currency, ''))
    FROM pitches pi WHERE pi.created_by = p.user_id ORDER BY pi.updated_at DESC NULLS LAST LIMIT 1)";

#[derive(sqlx::FromRow, Default)]
struct StartupRow {
    sector: Option<String>,
    stage: Option<String>,
    country: Option<String>,
    raise: Option<String>,
    text: Option<String>,
}

async fn startup(state: &AppState, id: Uuid) -> Result<Startup, sqlx::Error> {
    let r: StartupRow = sqlx::query_as(&format!(
        "SELECT p.sector, p.stage, p.country::text AS country, {RAISE_SQL} AS raise,
                CONCAT_WS(' ', p.one_liner, LEFT(TRIM(p.deck_text), 1500)) AS text
           FROM profiles p WHERE p.user_id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .unwrap_or_default();
    Ok(Startup { sectors: r.sector.into_iter().collect(), stage: r.stage, country: r.country, raise: r.raise, text: r.text.unwrap_or_default() })
}

#[derive(sqlx::FromRow, Default)]
struct InvestorRow {
    sectors: Option<Vec<String>>,
    stages: Option<Vec<String>>,
    geographies: Option<Vec<String>>,
    ticket_size_min: Option<i64>,
    ticket_size_max: Option<i64>,
}

async fn investor(state: &AppState, id: Uuid) -> Result<Investor, sqlx::Error> {
    let r: InvestorRow = sqlx::query_as("SELECT sectors, stages, geographies, ticket_size_min, ticket_size_max FROM investor_profiles WHERE user_id = $1")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .unwrap_or_default();
    Ok(Investor {
        sectors: r.sectors.unwrap_or_default(),
        stages: r.stages.unwrap_or_default(),
        places: r.geographies.unwrap_or_default(),
        min: r.ticket_size_min,
        max: r.ticket_size_max,
        sign: None,
    })
}

/// What this person still has to fill in before Kevin can match them.
pub(crate) async fn gaps(state: &AppState, user_id: Uuid, role: &str) -> Result<Vec<Gap>, sqlx::Error> {
    Ok(match role {
        "STARTUP" => criteria::startup_gaps(&startup(state, user_id).await?),
        "INVESTOR" => criteria::investor_gaps(&investor(state, user_id).await?),
        _ => vec![],
    })
}

/// An investor outside metatron, from what is listed about them.
pub(crate) fn outside_investor(sector: Option<&str>, stage: Option<&str>, geography: Option<&str>, ticket: Option<&str>) -> Investor {
    let list = |v: Option<&str>| v.map(str::to_string).into_iter().collect();
    let (min, max) = ticket.map(criteria::cheques).unwrap_or_default();
    Investor { sectors: list(sector), stages: list(stage), places: list(geography), min, max, sign: ticket.map(criteria::sign) }
}

/// A startup outside metatron, from what is listed about it.
pub(crate) fn outside_startup(sector: Option<&str>, stage: Option<&str>, geography: Option<&str>, one_liner: Option<&str>) -> Startup {
    Startup {
        sectors: sector.map(str::to_string).into_iter().collect(),
        stage: stage.map(str::to_string),
        country: geography.map(str::to_string),
        raise: None,
        text: one_liner.unwrap_or_default().to_string(),
    }
}

/// Works out again the criteria of this person's matches, in both directions,
/// when either side changed its details after they were saved. Found
/// 2027-01-01: an investor added their region and eight founders kept reading
/// "You meet 2 of their 3 criteria". Errors only leave the old counts.
pub(crate) async fn refresh(state: &AppState, user_id: Uuid) {
    if let Err(e) = try_refresh(state, user_id).await {
        tracing::warn!("criteria refresh for {user_id}: {e}");
    }
}

#[derive(sqlx::FromRow)]
struct Stale {
    id: Uuid,
    for_user_id: Uuid,
    matched_user_id: Option<Uuid>,
    for_investor: bool,
    criteria: Json<Vec<Criterion>>,
    sector_focus: Option<String>,
    stage_focus: Option<String>,
    geography: Option<String>,
    ticket_size: Option<String>,
    one_liner: Option<String>,
}

async fn try_refresh(state: &AppState, user_id: Uuid) -> Result<(), sqlx::Error> {
    let stale: Vec<Stale> = sqlx::query_as(
        "SELECT km.id, km.for_user_id, km.matched_user_id, km.match_type = 'investor_founder' AS for_investor, km.criteria,
                c.sector_focus, c.stage_focus, c.geography, c.ticket_size, c.one_liner
           FROM kevin_matches km
           LEFT JOIN connector_network_contacts c ON c.id = km.contact_id
          WHERE (km.for_user_id = $1 OR km.matched_user_id = $1)
            AND km.match_type IN ('investor_founder', 'founder_investor')
            AND km.criteria IS NOT NULL
            AND (SELECT MAX(x.at) FROM (
                    SELECT updated_at AS at FROM profiles WHERE user_id IN (km.for_user_id, km.matched_user_id)
                    UNION ALL SELECT updated_at FROM investor_profiles WHERE user_id IN (km.for_user_id, km.matched_user_id)
                    UNION ALL SELECT updated_at FROM pitches WHERE created_by IN (km.for_user_id, km.matched_user_id)
                 ) x) > GREATEST(km.generated_at, km.criteria_at)",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await?;
    for m in stale {
        let (i, s) = match (m.for_investor, m.matched_user_id) {
            (true, Some(other)) => (investor(state, m.for_user_id).await?, startup(state, other).await?),
            (false, Some(other)) => (investor(state, other).await?, startup(state, m.for_user_id).await?),
            (true, None) => (
                investor(state, m.for_user_id).await?,
                outside_startup(m.sector_focus.as_deref(), m.stage_focus.as_deref(), m.geography.as_deref(), m.one_liner.as_deref()),
            ),
            (false, None) => (
                outside_investor(m.sector_focus.as_deref(), m.stage_focus.as_deref(), m.geography.as_deref(), m.ticket_size.as_deref()),
                startup(state, m.for_user_id).await?,
            ),
        };
        sqlx::query("UPDATE kevin_matches SET criteria = $2, criteria_at = now() WHERE id = $1")
            .bind(m.id)
            .bind(Json(criteria::recheck(&i, &s, &m.criteria.0)))
            .execute(&state.db)
            .await?;
    }
    Ok(())
}
