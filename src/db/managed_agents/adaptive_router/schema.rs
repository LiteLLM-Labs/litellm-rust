use sqlx::FromRow;

#[derive(Debug, Clone, FromRow)]
pub struct AdaptiveRouterCellRow {
    pub id: String,
    pub router_name: String,
    pub model: String,
    pub request_type: String,
    pub quality_mean: f64,
    pub samples: i32,
    pub updated_at: i64,
}
