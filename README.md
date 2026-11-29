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
