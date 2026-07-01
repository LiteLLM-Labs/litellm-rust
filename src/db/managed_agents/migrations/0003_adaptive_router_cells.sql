CREATE TABLE IF NOT EXISTS "LiteLLM_AdaptiveRouterCellsTable" (
  id TEXT PRIMARY KEY,
  router_name TEXT NOT NULL,
  model TEXT NOT NULL,
  request_type TEXT NOT NULL,
  quality_mean DOUBLE PRECISION NOT NULL,
  samples INTEGER NOT NULL DEFAULT 0,
  updated_at BIGINT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS "LiteLLM_AdaptiveRouterCellsTable_router_model_type_idx"
  ON "LiteLLM_AdaptiveRouterCellsTable" (router_name, model, request_type);
