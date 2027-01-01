use std::sync::Arc;

use axum::extract::{Multipart, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use sqlx::Error as SqlxError;
use axum::{Json, Router};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::identity::{require_admin, require_super_admin};
use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/users", get(list_users))
        .route("/users/invite", post(invite_user))
        .route("/users/:id/pro", put(set_user_pro))
        .route("/users/:id/suspend", put(toggle_user_suspend))
        .route(
            "/users/:id",
            get(get_user_detail).delete(delete_user),
        )
        .route("/prospects", get(list_prospects).post(create_prospect))
        .route("/prospects/:id", put(update_prospect).delete(delete_prospect))
        .route("/kevin/knowledge", get(list_kevin_knowledge).post(create_kevin_knowledge))
        .route("/kevin/knowledge/upload", post(upload_kevin_knowledge_file))
        .route("/kevin/knowledge/:id", delete(delete_kevin_knowledge))
        .route("/ratings/flagged", get(list_flagged_ratings))
        .route("/ratings/:id/moderate", put(moderate_rating))
        .route("/spend", get(spend_console))
        .route("/spend/refresh", post(spend_refresh))
        .route("/spend/:provider", put(spend_set_warn))
        .route("/spend/topups/:id", delete(spend_remove_topup))
}

#[derive(Deserialize)]
struct SpendQuery {
    days: Option<i32>,
}

#[derive(Serialize, sqlx::FromRow)]
struct SpendRow {
    key: String,
    cost_usd: f64,
}

#[derive(Serialize, sqlx::FromRow)]
struct SpendDay {
    day: chrono::NaiveDate,
    provider: String,
    cost_usd: f64,
}

#[derive(Serialize)]
struct SpendProviderView {
    #[serde(flatten)]
    p: crate::spend_console::Provider,
    label: &'static str,
    headroom: Option<f64>,
}

/// Kevin Spend Console: provider balances plus this environment's recorded
/// spend (llm_usage) by day, provider, model, feature and plan.
async fn spend_console(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    axum::extract::Query(q): axum::extract::Query<SpendQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;
    let days = q.days.unwrap_or(7).clamp(1, 90);
    let providers: Vec<SpendProviderView> = crate::spend_console::providers(&state.db)
        .await
        .into_iter()
        .map(|p| SpendProviderView { label: crate::spend_console::label(&p.provider), headroom: crate::spend_console::headroom(&p), p })
        .collect();
    let db = |e: SqlxError| {
        tracing::error!("admin spend: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    };
    let since = "created_at > now() - make_interval(days => $1)";
    let group = |col: &str| format!(
        "SELECT {col} AS key, COALESCE(SUM(cost_usd), 0)::float8 AS cost_usd FROM llm_usage WHERE {since} GROUP BY 1 HAVING SUM(cost_usd) > 0 ORDER BY 2 DESC"
    );
    let by_provider: Vec<SpendRow> = sqlx::query_as(&group("provider")).bind(days).fetch_all(&state.db).await.map_err(db)?;
    let by_model: Vec<SpendRow> = sqlx::query_as(&group("provider || '/' || model")).bind(days).fetch_all(&state.db).await.map_err(db)?;
    let by_feature: Vec<SpendRow> = sqlx::query_as(&group("feature")).bind(days).fetch_all(&state.db).await.map_err(db)?;
    let by_plan: Vec<SpendRow> = sqlx::query_as(&group("COALESCE(subscription_tier, 'platform')")).bind(days).fetch_all(&state.db).await.map_err(db)?;
    let by_day: Vec<SpendDay> = sqlx::query_as(&format!(
        "SELECT (created_at AT TIME ZONE 'UTC')::date AS day, provider, COALESCE(SUM(cost_usd), 0)::float8 AS cost_usd FROM llm_usage WHERE {since} GROUP BY 1, 2 ORDER BY 1, 2"
    ))
    .bind(days)
    .fetch_all(&state.db)
    .await
    .map_err(db)?;
    Ok(Json(serde_json::json!({
        "providers": providers,
        "days": days,
        "by_provider": by_provider,
        "by_model": by_model,
        "by_feature": by_feature,
        "by_plan": by_plan,
        "by_day": by_day,
        "topups": crate::spend_console::recent_topups(&state.db).await,
    })))
}

async fn spend_refresh(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;
    crate::spend_console::refresh(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn spend_remove_topup(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;
    if crate::spend_console::remove_topup(&state, id).await {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err((StatusCode::NOT_FOUND, "Top-up not found.".into()))
    }
}

#[derive(Deserialize)]
struct WarnAt {
    warn_at: f64,
}

async fn spend_set_warn(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(provider): Path<String>,
    Json(body): Json<WarnAt>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;
    if !(body.warn_at >= 0.0 && body.warn_at <= 100_000.0) {
        return Err((StatusCode::BAD_REQUEST, "Enter a number from 0.".into()));
    }
    if provider == "elevenlabs" && body.warn_at > 100.0 {
        return Err((StatusCode::BAD_REQUEST, "ElevenLabs is a percentage, 0 to 100.".into()));
    }
    let r = sqlx::query("UPDATE spend_providers SET warn_at = $2 WHERE provider = $1")
        .bind(&provider)
        .bind(body.warn_at)
        .execute(&state.db)
        .await
        .map_err(|e| {
            tracing::error!("admin spend warn: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
        })?;
    if r.rows_affected() == 0 {
        return Err((StatusCode::NOT_FOUND, "unknown provider".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminFlaggedRating {
    pub id: Uuid,
    pub startup_user_id: Uuid,
    pub tier: String,
    pub overall_stars: i16,
    pub comment: Option<String>,
    pub flag_reason: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

async fn list_flagged_ratings(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<AdminFlaggedRating>>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, AdminFlaggedRating>(
        r#"
        SELECT id, startup_user_id, tier, overall_stars, comment, flag_reason, created_at
        FROM startup_ratings
        WHERE is_flagged = TRUE
        ORDER BY created_at DESC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("admin list_flagged_ratings: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    Ok(Json(rows))
}

#[derive(Deserialize)]
struct ModerateRatingRequest {
    action: String, // "clear" | "remove"
}

async fn moderate_rating(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
    Json(body): Json<ModerateRatingRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let admin = require_admin(&state, bearer.token()).await?;

    match body.action.as_str() {
        "clear" => {
            sqlx::query(
                "UPDATE startup_ratings SET is_flagged = FALSE, moderated_at = now(), moderated_by = $1 WHERE id = $2",
            )
            .bind(admin.id)
            .bind(id)
            .execute(&state.db)
            .await
        }
        "remove" => {
            sqlx::query("DELETE FROM startup_ratings WHERE id = $1")
                .bind(id)
                .execute(&state.db)
                .await
        }
        _ => return Err((StatusCode::BAD_REQUEST, "action must be 'clear' or 'remove'".to_string())),
    }
    .map_err(|e| {
        tracing::error!("admin moderate_rating: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    Ok(StatusCode::OK)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminUserRow {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub is_basic: bool,
    pub is_pro: bool,
    pub is_admin: bool,
    pub is_super_admin: bool,
    pub telegram_id: Option<String>,
    pub created_at: String,
    pub kevin_message_count: i32,
}

async fn list_users(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<AdminUserRow>>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, AdminUserRow>(
        r#"
        SELECT
            u.id,
            u.email,
            u.role::text AS role,
            u.is_basic,
            u.is_pro,
            u.is_admin,
            u.is_super_admin,
            u.telegram_id,
            u.created_at::text AS created_at,
            COALESCE(k.message_count, 0)::int AS kevin_message_count
        FROM users u
        LEFT JOIN kevin_daily_usage k
            ON k.user_id = u.id AND k.usage_date = CURRENT_DATE
        ORDER BY u.created_at DESC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("admin list_users: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    Ok(Json(rows))
}

#[derive(Serialize)]
pub struct AdminUserDetail {
    pub user: AdminUserCore,
    pub profile: Option<AdminProfile>,
    pub pitches: Vec<AdminPitch>,
    pub kevin_usage_7d: Vec<KevinUsageDay>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminUserCore {
    pub id: Uuid,
    pub email: String,
    pub role: String,
    pub is_basic: bool,
    pub is_pro: bool,
    pub is_admin: bool,
    pub is_suspended: bool,
    pub telegram_id: Option<String>,
    pub whatsapp_number: Option<String>,
    pub subscription_tier: String,
    pub created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminProfile {
    pub company_name: Option<String>,
    pub one_liner: Option<String>,
    pub stage: Option<String>,
    pub sector: Option<String>,
    pub country: Option<String>,
    pub website: Option<String>,
    pub pitch_deck_url: Option<String>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct AdminPitch {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub created_at: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct KevinUsageDay {
    pub usage_date: String,
    pub message_count: i32,
}

async fn get_user_detail(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminUserDetail>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let user = sqlx::query_as::<_, AdminUserCore>(
        r#"
        SELECT
            id,
            email,
            role::text AS role,
            is_basic,
            is_pro,
            is_admin,
            is_suspended,
            telegram_id,
            whatsapp_number,
            subscription_tier,
            created_at::text AS created_at
        FROM users WHERE id = $1
        "#,
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?
    .ok_or((StatusCode::NOT_FOUND, "user not found".to_string()))?;

    let profile = sqlx::query_as::<_, AdminProfile>(
        r#"
        SELECT company_name, one_liner, stage, sector, country::text, website, pitch_deck_url
        FROM profiles WHERE user_id = $1
        "#,
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    let pitches = sqlx::query_as::<_, AdminPitch>(
        r#"
        SELECT id, title, description, created_at::text AS created_at
        FROM pitches WHERE created_by = $1
        ORDER BY created_at DESC
        LIMIT 50
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    let kevin_usage_7d = sqlx::query_as::<_, KevinUsageDay>(
        r#"
        SELECT usage_date::text AS usage_date, message_count::int
        FROM kevin_daily_usage
        WHERE user_id = $1 AND usage_date >= CURRENT_DATE - INTERVAL '7 days'
        ORDER BY usage_date DESC
        "#,
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    Ok(Json(AdminUserDetail {
        user,
        profile,
        pitches,
        kevin_usage_7d,
    }))
}

#[derive(Deserialize)]
pub struct SetUserProBody {
    pub is_pro: bool,
}

async fn set_user_pro(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
    Json(body): Json<SetUserProBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    sqlx::query(
        r#"
        UPDATE users SET is_pro = $1, updated_at = now() WHERE id = $2
        "#,
    )
    .bind(body.is_pro)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    Ok(StatusCode::OK)
}

#[derive(Serialize)]
pub struct SuspendToggleResponse {
    pub is_suspended: bool,
}

async fn toggle_user_suspend(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<Json<SuspendToggleResponse>, (StatusCode, String)> {
    let admin = require_super_admin(&state, bearer.token()).await?;
    if admin.id == id {
        return Err((
            StatusCode::BAD_REQUEST,
            "cannot change suspension on your own account".to_string(),
        ));
    }

    let next = sqlx::query_scalar::<_, bool>(
        r#"
        UPDATE users
        SET is_suspended = NOT is_suspended, updated_at = now()
        WHERE id = $1
        RETURNING is_suspended
        "#,
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("toggle_user_suspend: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    })?;

    let next = next.ok_or((StatusCode::NOT_FOUND, "user not found".to_string()))?;

    Ok(Json(SuspendToggleResponse {
        is_suspended: next,
    }))
}

async fn delete_user(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, String)> {
    let admin = require_super_admin(&state, bearer.token()).await?;
    if admin.id == id {
        return Err((
            StatusCode::BAD_REQUEST,
            "cannot delete your own account".to_string(),
        ));
    }

    let deck_files = crate::deck_store::user_tokens(&state, id).await;
    let db_error = |e: SqlxError| {
        tracing::error!("delete_user: {e}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "database error".to_string(),
        )
    };
    let mut tx = state.db.begin().await.map_err(db_error)?;
    crate::routes::auth::clear_before_delete(&mut tx, id).await.map_err(db_error)?;
    let r = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            if let SqlxError::Database(ref d) = e {
                if d.code().as_deref() == Some("23503") {
                    return (
                        StatusCode::CONFLICT,
                        "cannot delete user: referenced by other data".to_string(),
                    );
                }
            }
            db_error(e)
        })?;

    if r.rows_affected() == 0 {
        return Err((StatusCode::NOT_FOUND, "user not found".to_string()));
    }
    // Only once we know the user can be deleted: a cancelled subscription
    // can't be brought back.
    crate::routes::stripe_billing::cancel_all_subscriptions(&state, id)
        .await
        .map_err(|e| {
            tracing::error!("delete_user: failed cancelling subscription for {id}: {e}");
            (
                StatusCode::BAD_GATEWAY,
                "could not cancel the user's Stripe subscription, so the user was not deleted".to_string(),
            )
        })?;
    tx.commit().await.map_err(db_error)?;
    crate::deck_store::remove_all(&state, &deck_files).await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ProspectRow {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub linkedin_url: Option<String>,
    pub pitch_deck_url: Option<String>,
    pub role: Option<String>,
    pub status: String,
    pub notes: Option<String>,
    pub created_at: String,
}

async fn list_prospects(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<ProspectRow>>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, ProspectRow>(
        r#"
        SELECT id, name, email, linkedin_url, pitch_deck_url, role, status, notes, created_at::text AS created_at
        FROM prospects
        ORDER BY created_at DESC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateProspectBody {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub linkedin_url: Option<String>,
    #[serde(default)]
    pub pitch_deck_url: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

async fn create_prospect(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CreateProspectBody>,
) -> Result<Json<ProspectRow>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let status = body
        .status
        .unwrap_or_else(|| "contacted".to_string());
    if !matches!(
        status.as_str(),
        "contacted" | "responded" | "onboarded" | "declined" | "signed_up"
    ) {
        return Err((StatusCode::BAD_REQUEST, "invalid status".to_string()));
    }

    let row = sqlx::query_as::<_, ProspectRow>(
        r#"
        INSERT INTO prospects (name, email, linkedin_url, pitch_deck_url, role, status, notes)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        RETURNING id, name, email, linkedin_url, pitch_deck_url, role, status, notes, created_at::text AS created_at
        "#,
    )
    .bind(body.name.trim())
    .bind(body.email.trim())
    .bind(body.linkedin_url.as_ref().map(|s| s.trim().to_string()))
    .bind(
        body.pitch_deck_url
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    )
    .bind(body.role.as_ref().map(|s| s.trim().to_string()))
    .bind(&status)
    .bind(body.notes.as_ref().map(|s| s.trim().to_string()))
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("create_prospect: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    Ok(Json(row))
}

#[derive(Deserialize)]
pub struct UpdateProspectBody {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pitch_deck_url: Option<String>,
}

async fn update_prospect(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateProspectBody>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    if let Some(ref s) = body.status {
        if !matches!(
            s.as_str(),
            "contacted" | "responded" | "onboarded" | "declined" | "signed_up"
        ) {
            return Err((StatusCode::BAD_REQUEST, "invalid status".to_string()));
        }
    }

    sqlx::query(
        r#"
        UPDATE prospects SET
            status = COALESCE($2, status),
            notes = COALESCE($3, notes),
            pitch_deck_url = COALESCE($4, pitch_deck_url)
        WHERE id = $1
        "#,
    )
    .bind(id)
    .bind(body.status.as_ref())
    .bind(body.notes.as_ref())
    .bind(
        body.pitch_deck_url
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
    )
    .execute(&state.db)
    .await
    .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
struct InviteBody {
    email: String,
    role: String,
}

async fn invite_user(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<InviteBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let secret = std::env::var("INVITE_SECRET").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "INVITE_SECRET not set".to_string(),
        )
    })?;

    let role = match body.role.as_str() {
        "founder" | "investor" | "connector" => body.role.clone(),
        _ => return Err((StatusCode::BAD_REQUEST, "Invalid role".to_string())),
    };

    // The web app's address (FRONTEND_URL). Not PLATFORM_URL: that's the backend's
    // own internal address (http://localhost:4000) used by the Telegram bot.
    let platform_url = crate::email::frontend_url().to_string();
    let invite_link = format!(
        "{}/auth/signup?invite={}&code={}",
        platform_url.trim_end_matches('/'),
        urlencoding::encode(&role),
        urlencoding::encode(&secret)
    );

    if let Ok(resend_key) = std::env::var("RESEND_API_KEY") {
        let client = reqwest::Client::new();
        let _ = client
            .post("https://api.resend.com/emails")
            .bearer_auth(&resend_key)
            .json(&serde_json::json!({
                "from": "Kevin AI <kevin@metatron.id>",
                "to": &body.email,
                "subject": "You've been invited to metatron",
                "html": format!(r#"<div style="background:#f6f4ef;color:#15151a;font-family:'Geist',Arial,Helvetica,sans-serif;padding:40px;max-width:560px;margin:0 auto;border-radius:12px;"><img src="https://metatron.id/metatron-logo.png" alt="metatron" height="42" style="margin-bottom:32px;" /><h1 style="font-size:22px;font-weight:600;margin-bottom:16px;">You've been invited.</h1><p style="color:#66656e;font-size:15px;line-height:1.6;margin-bottom:32px;">You've been invited to join metatron as a <strong style="color:#15151a;">{}</strong>. Click below to create your account.</p><a href="{}" style="display:inline-block;background:#5a4ad4;color:#fff;padding:12px 28px;border-radius:999px;text-decoration:none;font-weight:600;font-size:15px;">Create account</a><hr style="border:none;border-top:1px solid #e3dfd6;margin:32px 0;" /><p style="color:#66656e;font-size:13px;">metatron — Eliminating information asymmetry between founders and capital, globally.</p></div>"#, role, invite_link),
            }))
            .send()
            .await;
    }

    Ok(Json(serde_json::json!({ "invited": body.email, "link": invite_link })))
}

async fn delete_prospect(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let r = sqlx::query("DELETE FROM prospects WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    if r.rows_affected() == 0 {
        return Err((StatusCode::NOT_FOUND, "not found".to_string()));
    }

    Ok(StatusCode::NO_CONTENT)
}

// ── Kevin Knowledge ──────────────────────────────────────────────────────────

#[derive(Serialize, sqlx::FromRow)]
pub struct KnowledgeRow {
    pub id: Uuid,
    pub title: String,
    pub body: String,
    pub role_target: String,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct CreateKnowledgeBody {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub role_target: Option<String>,
}

async fn list_kevin_knowledge(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<KnowledgeRow>>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let rows = sqlx::query_as::<_, KnowledgeRow>(
        r#"SELECT id, title, body, role_target, created_at::text AS created_at
           FROM kevin_knowledge ORDER BY created_at DESC"#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("list_kevin_knowledge: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    Ok(Json(rows))
}

async fn create_kevin_knowledge(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CreateKnowledgeBody>,
) -> Result<Json<KnowledgeRow>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    if body.title.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "title required".to_string()));
    }
    if body.body.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "body required".to_string()));
    }

    let role_target = body.role_target.unwrap_or_else(|| "all".to_string());
    if !matches!(role_target.as_str(), "all" | "STARTUP" | "INVESTOR" | "INTERMEDIARY") {
        return Err((StatusCode::BAD_REQUEST, "invalid role_target".to_string()));
    }

    let row = sqlx::query_as::<_, KnowledgeRow>(
        r#"INSERT INTO kevin_knowledge (title, body, role_target)
           VALUES ($1, $2, $3)
           RETURNING id, title, body, role_target, created_at::text AS created_at"#,
    )
    .bind(body.title.trim())
    .bind(body.body.trim())
    .bind(&role_target)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        tracing::error!("create_kevin_knowledge: {e}");
        (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string())
    })?;

    Ok(Json(row))
}

async fn delete_kevin_knowledge(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    let r = sqlx::query("DELETE FROM kevin_knowledge WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()))?;

    if r.rows_affected() == 0 {
        return Err((StatusCode::NOT_FOUND, "not found".to_string()));
    }

    Ok(StatusCode::NO_CONTENT)
}


async fn upload_kevin_knowledge_file(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let _ = require_admin(&state, bearer.token()).await?;

    while let Some(field) = multipart.next_field().await.map_err(|e| {
        (StatusCode::BAD_REQUEST, format!("multipart error: {e}"))
    })? {
        let name = field.name().unwrap_or("").to_string();
        if name != "file" {
            continue;
        }

        let filename = field.file_name().unwrap_or("upload.txt").to_string();
        let bytes = field.bytes().await.map_err(|e| {
            (StatusCode::BAD_REQUEST, format!("read error: {e}"))
        })?;

        let ext = filename.rsplit('.').next().unwrap_or("").to_lowercase();

        let text = match ext.as_str() {
            "txt" | "md" => String::from_utf8(bytes.to_vec())
                .map_err(|_| (StatusCode::BAD_REQUEST, "file is not valid UTF-8 text".to_string()))?,
            "pdf" => {
                let tmp_path = format!("/tmp/kevin_upload_{}.pdf", uuid::Uuid::new_v4());
                tokio::fs::write(&tmp_path, &bytes).await.map_err(|e| {
                    (StatusCode::INTERNAL_SERVER_ERROR, format!("write temp: {e}"))
                })?;
                let output = tokio::process::Command::new("pdftotext")
                    .arg(&tmp_path)
                    .arg("-")
                    .output()
                    .await;
                let _ = tokio::fs::remove_file(&tmp_path).await;
                let output = output.map_err(|e| {
                    (StatusCode::INTERNAL_SERVER_ERROR, format!("pdftotext failed: {e}"))
                })?;
                if !output.status.success() {
                    return Err((
                        StatusCode::UNPROCESSABLE_ENTITY,
                        "could not extract text from PDF".to_string(),
                    ));
                }
                String::from_utf8_lossy(&output.stdout).to_string()
            }
            other => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("unsupported file type: .{other}. Use .txt, .md, or .pdf"),
                ));
            }
        };

        return Ok(Json(serde_json::json!({ "text": text, "filename": filename })));
    }

    Err((StatusCode::BAD_REQUEST, "no file field found in upload".to_string()))
}
