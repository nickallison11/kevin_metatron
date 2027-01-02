use std::sync::Arc;

use axum::{
    extract::State,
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

use crate::angel_method as method;
use crate::identity::{require_user, AuthedUser};
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_own_score).post(update_own_score))
        .route("/rate", post(rate_by_email))
}

/// After scoring, wait this long before scoring the same founder again, so a
/// burst of edits is scored once.
const COOLDOWN_MINUTES: i32 = 10;

/// Scores per founder per day: each costs a few cents.
const SCORES_PER_DAY: i64 = 3;

/// A new deck is read within minutes; the score waits for it.
const DECK_MINUTES: i32 = 10;

const NO_PITCH: &str = "Kevin scores you once your pitch is in.";

fn internal(e: impl std::fmt::Display) -> (StatusCode, String) {
    tracing::error!("{e}");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal error".to_string(),
    )
}

const ACCOUNTS: &str = "Accounts";

#[derive(Serialize, Debug)]
pub(crate) struct Area {
    label: &'static str,
    points: i32,
    of: i32,
}

/// An unanswered question and the pitch section where it belongs.
#[derive(Serialize, Debug)]
pub(crate) struct Gap {
    label: &'static str,
    section: &'static str,
}

/// The saved score as the apps show it. Never calls the AI.
#[derive(Serialize, Debug)]
pub(crate) struct RatingView {
    /// None with too few answers.
    pub score: Option<i32>,
    answered: usize,
    needed: usize,
    questions: usize,
    /// Empty without a paid plan, and without a score.
    areas: Vec<Area>,
    /// For the founder only.
    missing: Vec<Gap>,
    generated_at: chrono::DateTime<chrono::Utc>,
    /// The points for the answers alone, without the shared accounts.
    #[serde(skip)]
    pub answer_points: Option<i32>,
}

impl RatingView {
    /// What everyone but the founder sees.
    pub(crate) fn public(mut self) -> Self {
        self.missing.clear();
        self.without_areas()
    }

    /// Points per area are part of Basic and Pro.
    fn without_areas(mut self) -> Self {
        self.areas.clear();
        self
    }

    /// The area that got the smallest part of its points: name, points, of.
    /// Shared accounts aren't one.
    pub(crate) fn weakest(&self) -> Option<(&'static str, i32, i32)> {
        self.areas.iter().filter(|a| a.label != ACCOUNTS).min_by_key(|a| a.points * 100 / a.of.max(1)).map(|a| (a.label, a.points, a.of))
    }

    /// As Kevin reads it when he talks to the founder.
    pub(crate) fn for_kevin(&self, paid: bool) -> String {
        let mut s = match self.score {
            Some(score) => format!("Angel Score: {score}/100, from what they told you in their pitch and deck (15 questions, 90 points) and the accounts they share (10 points)"),
            None => format!("Angel Score: none yet. {} of the {} questions are answered; the score starts at {}", self.answered, self.questions, self.needed),
        };
        if paid {
            for a in &self.areas {
                s.push_str(&format!("\n  {}: {}/{}", a.label, a.points, a.of));
            }
        } else if self.score.is_some() {
            s.push_str("\n  (Points per area are a Basic/Pro feature: on Free only the score and the missing answers are visible)");
        }
        if !self.missing.is_empty() {
            let gaps: Vec<&str> = self.missing.iter().map(|g| g.label).collect();
            s.push_str(&format!("\n  Not answered in the pitch or deck yet: {}", gaps.join(", ")));
        }
        s
    }
}

#[derive(sqlx::FromRow)]
struct SavedRating {
    answers: sqlx::types::Json<Vec<(String, method::Answer)>>,
    areas: sqlx::types::Json<Vec<(String, i32, i32)>>,
    answered: i32,
    links: i32,
    score: Option<i32>,
    generated_at: chrono::DateTime<chrono::Utc>,
    /// Points for the accounts shared now; `links` is what they were when rated.
    links_now: i32,
}

fn view(r: SavedRating) -> RatingView {
    let answer_points = r.score.map(|s| s - r.links);
    let mut areas: Vec<Area> = Vec::new();
    if answer_points.is_some() {
        for (key, points, of) in &r.areas.0 {
            let label = match key.as_str() {
                "team" => "Team",
                "market" => "Market",
                "product" => "Product",
                "business" => "Business",
                _ => "Traction",
            };
            areas.push(Area { label, points: *points, of: *of });
        }
        areas.push(Area { label: ACCOUNTS, points: r.links_now, of: 10 });
    }
    RatingView {
        score: answer_points.map(|p| p + r.links_now),
        answered: r.answered.max(0) as usize,
        needed: method::MIN_ANSWERS,
        questions: method::QUESTIONS.len(),
        areas,
        missing: r
            .answers
            .0
            .iter()
            .filter(|(_, a)| a.rating < 0.5)
            .filter_map(|(k, _)| method::gap(k))
            .map(|(label, section)| Gap { label, section })
            .collect(),
        generated_at: r.generated_at,
        answer_points,
    }
}

pub(crate) async fn rating_of(db: &sqlx::PgPool, user_id: Uuid) -> Result<Option<RatingView>, sqlx::Error> {
    let row: Option<SavedRating> = sqlx::query_as(
        r#"SELECT r.answers, r.areas, r.answered, r.links, r.score, r.generated_at, s.links AS links_now
             FROM angel_ratings r
             JOIN startup_scores s ON s.founder_user_id = r.founder_user_id
            WHERE r.founder_user_id = $1"#,
    )
    .bind(user_id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(view))
}

/// The founder's own score and whether it still fits what they told Kevin.
#[derive(Serialize)]
struct OwnRating {
    #[serde(flatten)]
    rating: RatingView,
    up_to_date: bool,
}

async fn own_rating(state: &AppState, user: &AuthedUser, up_to_date: bool) -> Result<Option<OwnRating>, (StatusCode, String)> {
    let rating = rating_of(&state.db, user.id).await.map_err(internal)?;
    Ok(rating.map(|r| OwnRating { rating: if user.is_basic || user.is_pro { r } else { r.without_areas() }, up_to_date }))
}

/// Whether the saved score was worked out from exactly this.
async fn is_current(state: &AppState, user_id: Uuid, material: Option<&Material>) -> Result<bool, (StatusCode, String)> {
    let Some(m) = material else { return Ok(false) };
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM angel_ratings WHERE founder_user_id = $1 AND method = $2 AND material_hash = $3)")
        .bind(user_id)
        .bind(method::METHOD)
        .bind(m.hash())
        .fetch_one(&state.db)
        .await
        .map_err(internal)
}

/// GET /angel-score — the founder's own score, or null. Never calls the AI.
async fn get_own_score(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Option<OwnRating>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    let current = is_current(&state, user.id, load_material(&state, user.id).await?.as_ref()).await?;
    own_rating(&state, &user, current).await.map(Json)
}

/// Founders being scored right now, so two open screens don't pay twice.
fn busy() -> &'static std::sync::Mutex<std::collections::HashSet<Uuid>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<Uuid>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

struct Busy(Uuid);

impl Busy {
    fn claim(user_id: Uuid) -> Option<Self> {
        busy().lock().unwrap_or_else(|e| e.into_inner()).insert(user_id).then(|| Self(user_id))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        busy().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0);
    }
}

/// The saved score while there can't be a new one yet.
async fn saved_for_now(state: &AppState, user: &AuthedUser) -> Result<Json<Option<OwnRating>>, (StatusCode, String)> {
    match own_rating(state, user, false).await? {
        Some(r) => Ok(Json(Some(r))),
        None => Err((StatusCode::UNPROCESSABLE_ENTITY, "Kevin will score you soon.".to_string())),
    }
}

/// POST /angel-score — scores the founder again when what they told Kevin
/// changed since. Otherwise, and when it's too soon, returns the saved score.
async fn update_own_score(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Option<OwnRating>>, (StatusCode, String)> {
    let user = require_user(&state, bearer.token()).await?;
    if user.role != "STARTUP" {
        return Err((StatusCode::FORBIDDEN, "The Angel Score is for founder accounts.".to_string()));
    }
    let Some(_busy) = Busy::claim(user.id) else {
        return saved_for_now(&state, &user).await;
    };
    let material = load_material(&state, user.id).await?;
    if is_current(&state, user.id, material.as_ref()).await? {
        return own_rating(&state, &user, true).await.map(Json);
    }
    let wait: bool = sqlx::query_scalar(
        "SELECT COUNT(*) >= $2 OR COALESCE(MAX(created_at) > now() - make_interval(mins => $3), FALSE) \
                OR EXISTS(SELECT 1 FROM profiles WHERE user_id = $1 AND pitch_deck_url IS NOT NULL AND NULLIF(TRIM(deck_text), '') IS NULL \
                                                   AND deck_uploaded_at > now() - make_interval(mins => $4)) \
           FROM llm_usage WHERE user_id = $1 AND feature = 'angel_score' AND created_at > now() - INTERVAL '1 day'",
    )
    .bind(user.id)
    .bind(SCORES_PER_DAY)
    .bind(COOLDOWN_MINUTES)
    .bind(DECK_MINUTES)
    .fetch_one(&state.db)
    .await
    .map_err(internal)?;
    if wait {
        return saved_for_now(&state, &user).await;
    }
    rate_founder(&state, user.id, material).await?;
    own_rating(&state, &user, true).await.map(Json)
}

/// What Kevin made of a startup's answers.
#[derive(Serialize, Debug)]
pub(crate) struct Rated {
    stage: &'static str,
    /// Per question, in the order they are asked.
    answers: Vec<(&'static str, method::Answer)>,
    /// Points and the most there are, per area.
    areas: Vec<(&'static str, i32, i32)>,
    answered: usize,
    links: i32,
    /// None with too few answers.
    score: Option<i32>,
}

/// What a founder told Kevin, ready to be rated.
struct Material {
    /// None without a stage, or past Series A.
    stage: Option<method::Stage>,
    has_stage: bool,
    told: method::Told,
    /// There's a pitch or a deck, not just a company name.
    enough: bool,
    links: i32,
    tier: String,
}

impl Material {
    /// Changes with anything the AI reads, and with nothing else.
    fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let stage = self.stage.map(method::Stage::name).unwrap_or_default();
        hex::encode(Sha256::digest(format!("{stage}\n{}", self.told.text()).as_bytes()))
    }
}

async fn load_material(state: &AppState, user_id: Uuid) -> Result<Option<Material>, (StatusCode, String)> {
    #[derive(sqlx::FromRow)]
    struct Row {
        company_name: Option<String>,
        one_liner: Option<String>,
        sector: Option<String>,
        stage: Option<String>,
        deck_text: Option<String>,
        pitch: Option<sqlx::types::Json<Value>>,
        founder_linkedin: bool,
        other_links: i32,
        tier: String,
    }
    let Some(r): Option<Row> = sqlx::query_as(
        r#"SELECT p.company_name, p.one_liner, p.sector, p.deck_text,
                  COALESCE(NULLIF(TRIM(p.stage), ''), pi.stage) AS stage, to_jsonb(pi) AS pitch,
                  NULLIF(TRIM(u.linkedin_url), '') IS NOT NULL AS founder_linkedin,
                  num_nonnulls(NULLIF(TRIM(p.website), ''), NULLIF(TRIM(p.company_linkedin_url), ''),
                               NULLIF(TRIM(p.company_x_url), ''), NULLIF(TRIM(p.company_github_url), '')) AS other_links,
                  CASE WHEN u.is_pro THEN 'pro' WHEN u.is_basic THEN 'basic' ELSE 'free' END AS tier
             FROM users u
             JOIN profiles p ON p.user_id = u.id
             LEFT JOIN LATERAL (SELECT * FROM pitches WHERE created_by = u.id ORDER BY created_at DESC LIMIT 1) pi ON true
            WHERE u.id = $1 AND u.role::text = 'STARTUP'"#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?
    else {
        return Ok(None);
    };
    let pitch = r.pitch.map(|p| p.0).unwrap_or_default();
    let field = |k: &str| pitch[k].as_str().map(str::to_string);
    let told = method::Told {
        lines: vec![
            ("Company", r.company_name),
            ("In one line", r.one_liner),
            ("Sector", r.sector),
            ("Overview", field("description")),
            ("Problem", field("problem")),
            ("Solution", field("solution")),
            ("Competitors", field("competitors")),
            ("Market", field("market_size")),
            ("Why now", field("why_now")),
            ("How it earns money", field("business_model")),
            ("Traction", field("traction")),
            ("Last 3 months", field("progress")),
            ("Raising", field("funding_ask")),
            ("Use of funds", field("use_of_funds")),
            ("What the founders did before", field("team_background")),
            ("People working on it", pitch["team_size"].as_i64().map(|n| n.to_string())),
        ],
        team: pitch["team_members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let name = m["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
                Some((name.to_string(), m["role"].as_str().unwrap_or_default().trim().to_string()))
            })
            .collect(),
        deck: r.deck_text,
    };
    let text = |k: &str| told.lines.iter().any(|(l, v)| *l == k && v.as_deref().is_some_and(|v| !v.trim().is_empty()));
    Ok(Some(Material {
        stage: r.stage.as_deref().and_then(method::Stage::parse),
        has_stage: r.stage.as_deref().is_some_and(|s| !s.trim().is_empty()),
        enough: told.deck.as_deref().is_some_and(|d| !d.trim().is_empty()) || ["Overview", "Problem", "Solution", "Traction"].into_iter().any(text),
        links: method::link_points(r.founder_linkedin, r.other_links.max(0) as usize),
        told,
        tier: r.tier,
    }))
}

/// Rates what this founder has told Kevin (their pitch and deck) and saves
/// it. Without anything to rate the founder has no score.
async fn rate_founder(state: &AppState, user_id: Uuid, material: Option<Material>) -> Result<Rated, (StatusCode, String)> {
    let problem = match &material {
        Some(m) if !m.enough => Some(NO_PITCH),
        Some(m) if !m.has_stage => Some("Add your stage to get your Angel Score."),
        Some(m) if m.stage.is_none() => Some("The Angel Score is for startups up to Series A."),
        Some(_) => None,
        None => Some(NO_PITCH),
    };
    let (Some(r), None) = (material, problem) else {
        sqlx::query("DELETE FROM angel_ratings WHERE founder_user_id = $1").bind(user_id).execute(&state.db).await.map_err(internal)?;
        return Err((StatusCode::UNPROCESSABLE_ENTITY, problem.unwrap_or(NO_PITCH).to_string()));
    };
    let Some(stage) = r.stage else { return Err((StatusCode::UNPROCESSABLE_ENTITY, NO_PITCH.to_string())) };
    let hash = r.hash();
    let Some(key) = state.ai_api_key.as_deref() else {
        return Err((StatusCode::SERVICE_UNAVAILABLE, "AI is not configured.".into()));
    };
    let (answers, usage) = method::rate(&state.http_client, key, stage, &r.told).await;
    if usage.input_tokens > 0 {
        crate::cost::record_llm_usage(
            &state.db, Some(user_id), Some("STARTUP"), Some(&r.tier), "angel_score", "gemini", method::MODEL,
            usage.input_tokens, usage.output_tokens,
        )
        .await;
    }
    let answers = answers.map_err(|e| {
        tracing::warn!("angel score {user_id}: {e}");
        (StatusCode::BAD_GATEWAY, "Kevin couldn't work out the Angel Score just now. Try again in a few minutes.".to_string())
    })?;

    let points = method::areas(stage, &answers);
    let rated = Rated {
        stage: stage.name(),
        areas: method::AREAS.iter().zip(points).zip(stage.weights()).map(|((a, p), of)| (*a, p, of)).collect(),
        answered: method::answered(&answers),
        links: r.links,
        score: method::score(stage, &answers, r.links),
        answers: method::QUESTIONS.iter().zip(answers).map(|(q, a)| (q.key, a)).collect(),
    };
    sqlx::query(
        r#"INSERT INTO angel_ratings (founder_user_id, method, stage, answers, areas, answered, links, score, material_hash)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
           ON CONFLICT (founder_user_id) DO UPDATE SET
               method = EXCLUDED.method, stage = EXCLUDED.stage, answers = EXCLUDED.answers, areas = EXCLUDED.areas,
               answered = EXCLUDED.answered, links = EXCLUDED.links, score = EXCLUDED.score,
               material_hash = EXCLUDED.material_hash, generated_at = now()"#,
    )
    .bind(user_id)
    .bind(method::METHOD)
    .bind(rated.stage)
    .bind(serde_json::to_value(&rated.answers).unwrap_or_default())
    .bind(serde_json::to_value(&rated.areas).unwrap_or_default())
    .bind(rated.answered as i32)
    .bind(rated.links)
    .bind(rated.score)
    .bind(hash)
    .execute(&state.db)
    .await
    .map_err(internal)?;
    Ok(rated)
}

#[derive(serde::Deserialize)]
struct RateRequest {
    email: String,
}

/// POST /angel-score/rate (x-cron-secret) — scores one founder now and returns
/// every rating.
async fn rate_by_email(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RateRequest>,
) -> Result<Json<Rated>, (StatusCode, String)> {
    let expected = state
        .cron_secret
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or((StatusCode::SERVICE_UNAVAILABLE, "CRON_SECRET not configured".to_string()))?;
    if headers.get("x-cron-secret").and_then(|v| v.to_str().ok()) != Some(expected) {
        return Err((StatusCode::UNAUTHORIZED, "invalid cron secret".into()));
    }
    let id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE LOWER(email) = LOWER(TRIM($1))")
        .bind(&body.email)
        .fetch_optional(&state.db)
        .await
        .map_err(internal)?
        .ok_or((StatusCode::NOT_FOUND, "no such account".to_string()))?;
    let material = load_material(&state, id).await?;
    rate_founder(&state, id, material).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(score: Option<i32>, links_now: i32) -> SavedRating {
        let answer = |rating| method::Answer { rating, said: vec![] };
        SavedRating {
            answers: sqlx::types::Json(vec![("problem".into(), answer(4.0)), ("why_now".into(), answer(0.0)), ("unit".into(), answer(0.33))]),
            areas: sqlx::types::Json(vec![("team".into(), 0, 27), ("market".into(), 12, 18)]),
            answered: 11,
            links: 2,
            score,
            generated_at: chrono::Utc::now(),
            links_now,
        }
    }

    #[test]
    fn shared_accounts_count_as_they_are_now() {
        assert_eq!(view(saved(Some(46), 2)).score, Some(46));
        assert_eq!(view(saved(Some(46), 10)).score, Some(54));
    }

    #[test]
    fn unanswered_questions_are_listed_for_the_founder_only() {
        let v = view(saved(Some(46), 2));
        assert_eq!(v.missing.iter().map(|g| g.section).collect::<Vec<_>>(), ["market", "market"]);
        let p = v.public();
        assert!(p.missing.is_empty() && p.areas.is_empty() && p.score == Some(46));
    }

    #[test]
    fn too_few_answers_give_no_score_and_no_points() {
        let v = view(saved(None, 10));
        assert!(v.score.is_none() && v.areas.is_empty() && !v.missing.is_empty());
    }

    #[test]
    fn the_weakest_area_is_the_smallest_share_of_its_points() {
        // Market 12 of 18, team 0 of 27, accounts 0 of 10.
        assert_eq!(view(saved(Some(46), 0)).weakest(), Some(("Team", 0, 27)));
        assert_eq!(view(saved(None, 10)).weakest(), None);
    }

    #[test]
    fn kevin_sees_the_areas_only_for_paid_accounts() {
        let v = view(saved(Some(46), 2));
        assert!(v.for_kevin(true).contains("Market: 12/18") && !v.for_kevin(false).contains("12/18"));
        assert!(v.for_kevin(false).contains("Not answered in the pitch or deck yet: "));
        assert!(view(saved(None, 2)).for_kevin(true).starts_with("Angel Score: none yet. 11 of the 15"));
    }

    #[test]
    fn only_what_kevin_reads_needs_a_new_score() {
        let m = |deck: &str, links, stage| Material {
            stage, has_stage: true, enough: true, links, tier: "free".into(),
            told: method::Told { deck: Some(deck.into()), ..Default::default() },
        };
        let (seed, a) = (method::Stage::parse("seed"), method::Stage::parse("series-a"));
        assert_eq!(m("x", 0, seed).hash(), m("x", 10, seed).hash());
        assert_ne!(m("x", 0, seed).hash(), m("y", 0, seed).hash());
        assert_ne!(m("x", 0, seed).hash(), m("x", 0, a).hash());
    }

    #[test]
    fn one_score_at_a_time() {
        let id = Uuid::new_v4();
        let first = Busy::claim(id);
        assert!(first.is_some() && Busy::claim(id).is_none());
        drop(first);
        assert!(Busy::claim(id).is_some());
    }
}
