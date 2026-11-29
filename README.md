# strataiq-backend

Rust control plane: Axum + Tokio + SQLx (PostgreSQL 16 with forced row-level security), Redis, S3-compatible storage.

## Run

```sh
cp .env.example .env
podman compose up -d      # Postgres 16, Redis 7, MinIO (schema loaded from db/schema.sql)
cargo run                 # GET http://localhost:8080/health
cargo test
cargo clippy -- -D warnings
```

## Layout

- `src/domain/` contract types (enums mirrored in pipeline and frontend)
- `src/db/tenant_tx.rs` tenant-scoped transaction using `set_config('app.current_tenant_id', ..., true)` (PgBouncer-safe)
- `src/api/v1/` route stubs (return 501 until implemented); handlers stay thin, logic goes in `services/`, SQL in `db/repositories/`
- `config/tenant_policy.example.yaml` AI tier, ZDR allowlist, retention and inventory authority

## Database and storage profiles

One `DATABASE_URL` and the `S3_*` variables select the backend; no vendor SDKs are used. `.env.example` has three commented profiles:

| Profile | Postgres | Object storage | `DB_DISABLE_STATEMENT_CACHE` |
|---|---|---|---|
| 1 (default) | Local Postgres 16 (Podman) | MinIO | `false` |
| 2 | Neon pooled URL (`sslmode=require`) | Cloudflare R2 | `true` |
| 3 | Supabase Supavisor `:6543` (`sslmode=require`) | Cloudflare R2 | `true` |

`DB_DISABLE_STATEMENT_CACHE=true` sets `statement_cache_capacity(0)` for transaction poolers. `TenantTx` always scopes RLS with a transaction-local `set_config('app.current_tenant_id', ..., true)`. `db/schema.sql` is plain PostgreSQL 16 and, if the Supabase `anon`/`authenticated` roles exist, revokes their table access so PostgREST cannot bypass the API. Keep `.glb`, `.ktx2` and CAD files in R2/MinIO, never in Supabase Storage.

`config/tenant_policy.example.yaml` has an `ai_design` block (`provider`: `DISABLED | GEMINI_CLI | API_GEMINI | API_LITELLM | LOCAL_VLLM`, `max_turns`, `max_tokens`, `inference_timeout_sec`; default timeout 10s for API providers and 600s for `LOCAL_VLLM`).

## Podman

Local infrastructure runs with `podman compose up -d` (or `podman-compose`). Images in `docker-compose.yml` are fully qualified so Podman never prompts for a registry; MinIO uses `cgr.dev/chainguard/minio` because the upstream MinIO image is no longer published to Docker Hub or Quay. The file stays compatible with `docker compose`.

## Lineage, MLflow and HITL feedback

`HitlOverridePatch` carries `persona_id` / `lineage_step_id` on each entry, and `ai_design_audit` adds `code_mode_enabled`, `lineage_id`, `lineage_sha256`, `mlflow_run_id`, `critic_score` and five `persona_summaries`; `hitl_override_patches` and `audit_ledger` store the lineage columns (a fresh database volume is needed to pick up `db/schema.sql` changes: `podman compose down -v`). `tests/fixtures/studio_hitl_override_patch.json` is a real patch emitted by `strataiq-studio`, parsed in the Rust tests to keep the contracts in lockstep.

`POST /api/v1/projects/{slug}/hitl-feedback` takes `{ai_generated_patch, human_approved_patch, operator_id}`; it validates the body and returns 501 until the queue forwarding to `strataiq-studio` (`strataiq:studio:hitl-feedback`) is wired.

`podman compose up -d` also starts an MLflow tracking server (SQLite + a local volume, because the upstream image has no Postgres or S3 drivers) on `${MLFLOW_PORT:-5000}`. On macOS, AirPlay Receiver owns port 5000: use `MLFLOW_PORT=5001`.
