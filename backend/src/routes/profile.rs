use std::sync::Arc;

use axum::{
    extract::State,
    routing::{get, put},
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};

use crate::identity::{require_role, require_user, AuthedUser};
use crate::ipfs_snapshot::snapshot_user_context;
use crate::state::AppState;
use uuid::Uuid;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(get_profile).put(put_profile))
        .route("/founders/all", get(list_founders))
        .route("/public-listing", put(put_public_listing))
        .route("/website-fill", axum::routing::post(super::website_fill::founder_fill))
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProfileDto {
    pub company_name: Option<String>,
    /// Registered company name, e.g. "Acme (Pty) Ltd".
    #[serde(default)]
    pub legal_name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub website: Option<String>,
    pub pitch_deck_url: Option<String>,
    pub ipfs_visibility: Option<String>,
    /// Deck shown in the directory (founder's choice); hidden decks can be requested.
    #[serde(default = "default_true")]
    pub deck_public: bool,
    /// RFC3339 timestamp when the uploaded deck link expires (deck hosting window).
    #[serde(default)]
    pub deck_expires_at: Option<String>,
    /// Number of times the founder has uploaded a deck (free tier limited to one).
    #[serde(default)]
    pub deck_upload_count: i32,
    /// IPFS gateway URL for the latest JSON context snapshot (profile + pitches + memory summary).
    #[serde(default)]
    pub context_ipfs_url: Option<String>,
    /// Public startup directory listing -- opt-out, defaults TRUE.
    #[serde(default = "default_true")]
    pub is_publicly_listed: bool,
    /// Company logo ({FRONTEND_URL}/media/<cid>); read-only here, set via /uploads/logo*.
    #[serde(default)]
    pub logo_url: Option<String>,
    /// 'website' (found automatically) or 'upload'.
    #[serde(default)]
    pub logo_source: Option<String>,
    /// Square icon for cards when the logo is wide; read-only here, set via /uploads/icon.
    #[serde(default)]
    pub icon_url: Option<String>,
}

fn default_true() -> bool {
    true
}

// Matches the `is_publicly_listed BOOLEAN NOT NULL DEFAULT TRUE` column --
// a founder with no profile row yet is opted in by default, same as one
// who has saved a profile without touching the toggle.
impl Default for ProfileDto {
    fn default() -> Self {
        ProfileDto {
            company_name: None,
            legal_name: None,
            one_liner: None,
            stage: None,
            sector: None,
            country: None,
            website: None,
            pitch_deck_url: None,
            ipfs_visibility: None,
            deck_public: true,
            deck_expires_at: None,
            deck_upload_count: 0,
            context_ipfs_url: None,
            is_publicly_listed: true,
            logo_url: None,
            logo_source: None,
            icon_url: None,
        }
    }
}

async fn get_profile(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<ProfileDto>, (axum::http::StatusCode, String)> {
    let AuthedUser { id, .. } =
        require_role(&state, bearer.token(), &["STARTUP"]).await?;
    fetch_profile(&state, id).await
}

async fn fetch_profile(
    state: &AppState,
    user_id: uuid::Uuid,
) -> Result<Json<ProfileDto>, (axum::http::StatusCode, String)> {
    let row = sqlx::query_as::<_, ProfileRow>(
        r#"
        SELECT p.company_name, p.legal_name, p.one_liner, p.stage, p.sector, p.country::text as country,
               p.website, p.pitch_deck_url, p.ipfs_visibility,
               COALESCE(p.deck_public, TRUE) AS deck_public,
               p.deck_expires_at::text as deck_expires_at,
               COALESCE(p.deck_upload_count, 0)::int as deck_upload_count,
               p.context_ipfs_url, COALESCE(p.is_publicly_listed, TRUE) as is_publicly_listed,
               u.logo_url, u.logo_source, u.icon_url
        FROM users u LEFT JOIN profiles p ON p.user_id = u.id
        WHERE u.id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(internal)?;

    let mut dto: ProfileDto = row.map(Into::into).unwrap_or_default();
    // The founder's own link opens even when the deck is hidden.
    dto.pitch_deck_url = dto
        .pitch_deck_url
        .map(|u| crate::deck_store::signed_url(state, &u, chrono::Duration::days(1)));
    Ok(Json(dto))
}

#[derive(sqlx::FromRow)]
struct ProfileRow {
    company_name: Option<String>,
    legal_name: Option<String>,
    one_liner: Option<String>,
    stage: Option<String>,
    sector: Option<String>,
    country: Option<String>,
    website: Option<String>,
    pitch_deck_url: Option<String>,
    ipfs_visibility: Option<String>,
    deck_public: bool,
    deck_expires_at: Option<String>,
    deck_upload_count: i32,
    context_ipfs_url: Option<String>,
    is_publicly_listed: bool,
    logo_url: Option<String>,
    logo_source: Option<String>,
    icon_url: Option<String>,
}

impl From<ProfileRow> for ProfileDto {
    fn from(r: ProfileRow) -> Self {
        ProfileDto {
            company_name: r.company_name,
            legal_name: r.legal_name,
            one_liner: r.one_liner,
            stage: r.stage,
            sector: r.sector,
            country: r.country,
            website: r.website,
            pitch_deck_url: r.pitch_deck_url,
            ipfs_visibility: r.ipfs_visibility,
            deck_public: r.deck_public,
            deck_expires_at: r.deck_expires_at,
            deck_upload_count: r.deck_upload_count,
            context_ipfs_url: r.context_ipfs_url,
            is_publicly_listed: r.is_publicly_listed,
            logo_url: r.logo_url,
            logo_source: r.logo_source,
            icon_url: r.icon_url,
        }
    }
}

#[derive(Deserialize)]
struct PublicListingRequest {
    is_publicly_listed: bool,
}

// Kept separate from `put_profile`'s upsert so a client that omits this
// field on a normal profile save can't silently flip it back to the
// column's DB default.
async fn put_public_listing(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<PublicListingRequest>,
) -> Result<Json<ProfileDto>, (axum::http::StatusCode, String)> {
    let AuthedUser { id, .. } = require_role(&state, bearer.token(), &["STARTUP"]).await?;

    sqlx::query(
        r#"
        INSERT INTO profiles (user_id, is_publicly_listed)
        VALUES ($1, $2)
        ON CONFLICT (user_id) DO UPDATE SET
            is_publicly_listed = EXCLUDED.is_publicly_listed,
            updated_at = now()
        "#,
    )
    .bind(id)
    .bind(body.is_publicly_listed)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    fetch_profile(&state, id).await
}

async fn put_profile(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<ProfileDto>,
) -> Result<Json<ProfileDto>, (axum::http::StatusCode, String)> {
    let AuthedUser { id, .. } =
        require_role(&state, bearer.token(), &["STARTUP"]).await?;

    let country = body.country.as_ref().and_then(|c| {
        let s: String = c
            .chars()
            .filter(|ch| ch.is_ascii_alphabetic())
            .take(2)
            .collect();
        if s.len() == 2 {
            Some(s.to_uppercase())
        } else {
            None
        }
    });

    let old: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT company_name, pitch_deck_url FROM profiles WHERE user_id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(internal)?;
    let (old_name, old_deck) = old.unwrap_or((None, None));
    // A stored deck (private file token) can only come from an upload: a
    // founder must not point their profile at someone else's private file.
    let deck_url = match body.pitch_deck_url.as_deref() {
        Some(u) if crate::deck_store::token_from_url(u).is_some() && old_deck.as_deref() != Some(u) => old_deck.clone(),
        _ => body.pitch_deck_url.clone(),
    };

    sqlx::query(
        r#"
        INSERT INTO profiles (
            user_id, company_name, one_liner, stage, sector, country, website, pitch_deck_url, legal_name
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
        ON CONFLICT (user_id) DO UPDATE SET
            company_name = EXCLUDED.company_name,
            legal_name = EXCLUDED.legal_name,
            one_liner = EXCLUDED.one_liner,
            stage = EXCLUDED.stage,
            sector = EXCLUDED.sector,
            country = EXCLUDED.country,
            website = EXCLUDED.website,
            pitch_deck_url = EXCLUDED.pitch_deck_url,
            updated_at = now()
        "#,
    )
    .bind(id)
    .bind(&body.company_name)
    .bind(&body.one_liner)
    .bind(&body.stage)
    .bind(&body.sector)
    .bind(&country)
    .bind(crate::domains::web_address(body.website.as_deref()))
    .bind(&deck_url)
    .bind(body.legal_name.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .execute(&state.db)
    .await
    .map_err(internal)?;
    sync_pitch_titles(&state.db, id, old_name.as_deref(), body.company_name.as_deref()).await;

    let out = fetch_profile(&state, id).await?;
    let snap_state = Arc::clone(&state);
    tokio::spawn(async move {
        snapshot_user_context(snap_state, id).await;
    });
    // A new or changed website: look for the company logo there (never
    // replaces a logo the founder uploaded).
    if out.logo_source.as_deref() != Some("upload") && body.website.as_deref().is_some_and(|w| !w.trim().is_empty()) {
        let logo_state = Arc::clone(&state);
        tokio::spawn(async move {
            crate::routes::uploads::refresh_logo_from_website(logo_state, id).await;
        });
    }
    Ok(out)
}

/// Pitches are titled with the startup name when they're made; when the
/// founder renames the startup, rename the pitches that still carry the old
/// name so every page (and Kevin) shows the latest one.
pub(crate) async fn sync_pitch_titles(db: &sqlx::PgPool, user_id: Uuid, old: Option<&str>, new: Option<&str>) {
    let (Some(old), Some(new)) = (old.map(str::trim), new.map(str::trim)) else {
        return;
    };
    if old.is_empty() || new.is_empty() || old == new {
        return;
    }
    if let Err(e) = sqlx::query("UPDATE pitches SET title = $3, updated_at = now() WHERE created_by = $1 AND TRIM(title) = $2")
        .bind(user_id)
        .bind(old)
        .bind(new)
        .execute(db)
        .await
    {
        tracing::error!("sync_pitch_titles: {e}");
    }
}

#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct FounderPublicDto {
    pub user_id: Uuid,
    pub company_name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub pitch_deck_url: Option<String>,
}

async fn list_founders(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<FounderPublicDto>>, (axum::http::StatusCode, String)> {
    let _u = require_user(&state, bearer.token()).await?;
    let sql = r#"
        SELECT
            p.user_id,
            p.company_name,
            p.one_liner,
            p.stage,
            p.sector,
            p.country::text AS country,
            p.pitch_deck_url
        FROM profiles p
        INNER JOIN users u ON u.id = p.user_id
        WHERE u.role = 'STARTUP'
        ORDER BY p.updated_at DESC NULLS LAST, p.created_at DESC
        "#;

    let rows = sqlx::query_as::<_, FounderPublicDto>(sql)
        .fetch_all(&state.db)
        .await
        .map_err(internal)?;

    Ok(Json(rows))
}

fn internal<E: std::fmt::Debug>(_e: E) -> (axum::http::StatusCode, String) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        "internal error".to_string(),
    )
}
