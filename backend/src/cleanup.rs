use std::time::Duration;

use std::sync::Arc;

use crate::state::AppState;

pub fn start_cleanup_task(state: Arc<AppState>) {
    tokio::task::spawn(async move {
        loop {
            match sqlx::query(
                "DELETE FROM kevin_memories WHERE created_at < NOW() - INTERVAL '12 months'",
            )
            .execute(&state.db)
            .await
            {
                Ok(result) => {
                    tracing::info!(
                        "cleanup: removed {} old kevin_memories rows",
                        result.rows_affected()
                    );
                }
                Err(e) => {
                    tracing::error!("cleanup: failed deleting old kevin_memories rows: {e}");
                }
            }

            match sqlx::query(
                "DELETE FROM kevin_text_memories WHERE created_at < NOW() - INTERVAL '12 months'",
            )
            .execute(&state.db)
            .await
            {
                Ok(result) => {
                    tracing::info!(
                        "cleanup: removed {} old kevin_text_memories rows",
                        result.rows_affected()
                    );
                }
                Err(e) => {
                    tracing::error!("cleanup: failed deleting old kevin_text_memories rows: {e}");
                }
            }

            match sqlx::query(
                r#"
                WITH expired AS (
                    UPDATE users
                    SET subscription_status = 'inactive',
                        is_pro = FALSE,
                        subscription_plan = 'free',
                        cancel_at_period_end = FALSE
                    WHERE cancel_at_period_end = TRUE
                    AND subscription_period_end < NOW()
                    AND subscription_status = 'active'
                    RETURNING id
                ),
                reset_investors AS (
                    UPDATE investor_profiles
                    SET investor_tier = 'free'
                    WHERE user_id IN (SELECT id FROM expired)
                )
                UPDATE connector_profiles
                SET connector_tier = 'free'
                WHERE user_id IN (SELECT id FROM expired)
                "#,
            )
            .execute(&state.db)
            .await
            {
                Ok(result) => {
                    tracing::info!(
                        "cleanup: expired {} cancelled-at-period-end subscriptions",
                        result.rows_affected()
                    );
                }
                Err(e) => {
                    tracing::error!("cleanup: failed expiring cancelled subscriptions: {e}");
                }
            }

            tokio::time::sleep(Duration::from_secs(86_400)).await;
        }
    });
}
