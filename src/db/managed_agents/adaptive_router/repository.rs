use sqlx::PgPool;

use crate::{
    db::managed_agents::{id, now_ms},
    errors::GatewayError,
};

use super::schema::AdaptiveRouterCellRow;

/// Loads every persisted cell, used to hydrate the in-memory quality cache
/// at startup so the router remembers what it learned before a restart.
pub async fn load_all(pool: &PgPool) -> Result<Vec<AdaptiveRouterCellRow>, GatewayError> {
    sqlx::query_as::<_, AdaptiveRouterCellRow>(
        r#"SELECT * FROM "LiteLLM_AdaptiveRouterCellsTable""#,
    )
    .fetch_all(pool)
    .await
    .map_err(GatewayError::Database)
}

pub async fn upsert_cell(
    pool: &PgPool,
    router_name: &str,
    model: &str,
    request_type: &str,
    quality_mean: f64,
    samples: i32,
) -> Result<(), GatewayError> {
    sqlx::query(
        r#"
        INSERT INTO "LiteLLM_AdaptiveRouterCellsTable"
          (id, router_name, model, request_type, quality_mean, samples, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (router_name, model, request_type)
        DO UPDATE SET
          quality_mean = EXCLUDED.quality_mean,
          samples = EXCLUDED.samples,
          updated_at = EXCLUDED.updated_at
        "#,
    )
    .bind(id("arc"))
    .bind(router_name)
    .bind(model)
    .bind(request_type)
    .bind(quality_mean)
    .bind(samples)
    .bind(now_ms())
    .execute(pool)
    .await
    .map_err(GatewayError::Database)?;
    Ok(())
}
