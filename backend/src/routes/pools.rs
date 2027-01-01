use std::sync::Arc;

use axum::{
    extract::State,
    routing::post,
    Json, Router,
};
use axum_extra::{
    headers::{authorization::Bearer, Authorization},
    TypedHeader,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::state::AppState;

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", post(create_pool).get(list_pools))
}

#[derive(Deserialize)]
pub struct CreatePoolRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Serialize)]
pub struct PoolResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
}

async fn create_pool(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
    Json(body): Json<CreatePoolRequest>,
) -> Result<Json<PoolResponse>, (axum::http::StatusCode, String)> {
    let user_id = crate::identity::require_user(&state, bearer.token()).await?.id;

    let pool_id = Uuid::new_v4();

    sqlx::query(
        r#"
        INSERT INTO funding_pools (id, name, description, created_by)
        VALUES ($1, $2, $3, $4)
        "#,
    )
    .bind(pool_id)
    .bind(&body.name)
    .bind(&body.description)
    .bind(user_id)
    .execute(&state.db)
    .await
    .map_err(internal)?;

    Ok(Json(PoolResponse {
        id: pool_id,
        name: body.name,
        description: body.description,
    }))
}

async fn list_pools(
    State(state): State<Arc<AppState>>,
    TypedHeader(Authorization(bearer)): TypedHeader<Authorization<Bearer>>,
) -> Result<Json<Vec<PoolResponse>>, (axum::http::StatusCode, String)> {
    crate::identity::require_user(&state, bearer.token()).await?;

    let rows = sqlx::query(
        r#"
        SELECT id, name, description
        FROM funding_pools
        ORDER BY created_at DESC
        "#,
    )
    .fetch_all(&state.db)
    .await
    .map_err(internal)?;

    let items = rows
        .into_iter()
        .map(|r| {
            Ok(PoolResponse {
                id: r.try_get::<Uuid, _>("id").map_err(internal)?,
                name: r.try_get::<String, _>("name").map_err(internal)?,
                description: r
                    .try_get::<Option<String>, _>("description")
                    .map_err(internal)?,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(items))
}

fn internal<E>(_err: E) -> (axum::http::StatusCode, String) {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        "internal error".to_string(),
    )
}

