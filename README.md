# strataiq-backend

Rust control plane: Axum + Tokio + SQLx (PostgreSQL 16 with forced row-level security), Redis, local filesystem storage.

## Run

```sh
cp .env.example .env
podman compose up -d      # Postgres 16, Redis 7, MLflow (schema loaded from db/schema.sql)
cargo run                 # GET http://localhost:8080/health
cargo test
cargo clippy -- -D warnings
```

## Layout

- `src/domain/` contract types (enums mirrored in pipeline and frontend)
- `src/db/tenant_tx.rs` tenant-scoped transaction using `set_config('app.current_tenant_id', ..., true)` (PgBouncer-safe)
- `src/api/v1/` route stubs (return 501 until implemented); handlers stay thin, logic goes in `services/`, SQL in `db/repositories/`
- `config/tenant_policy.example.yaml` AI tier, ZDR allowlist, retention and inventory authority

## Database profiles

One `DATABASE_URL` selects the database; no vendor SDKs are used. `.env.example` has three commented profiles:

| Profile | Postgres | `DB_DISABLE_STATEMENT_CACHE` |
|---|---|---|
| 1 (default) | Local Postgres 16 (Podman) | `false` |
| 2 | Neon pooled URL (`sslmode=require`) | `true` |
| 3 | Supabase Supavisor `:6543` (`sslmode=require`) | `true` |

`DB_DISABLE_STATEMENT_CACHE=true` sets `statement_cache_capacity(0)` for transaction poolers. `TenantTx` always scopes RLS with a transaction-local `set_config('app.current_tenant_id', ..., true)`. `db/schema.sql` is plain PostgreSQL 16 and, if the Supabase `anon`/`authenticated` roles exist, revokes their table access so PostgREST cannot bypass the API. Never store `.glb`, `.ktx2` or CAD files in a database vendor's storage.

`config/tenant_policy.example.yaml` has an `ai_design` block (`provider`: `DISABLED | GEMINI_CLI | API_GEMINI | API_LITELLM | LOCAL_VLLM`, `max_turns`, `max_tokens`, `inference_timeout_sec`; default timeout 10s for API providers and 600s for `LOCAL_VLLM`).

## Podman

Local infrastructure runs with `podman compose up -d` (or `podman-compose`). Images in `docker-compose.yml` are fully qualified so Podman never prompts for a registry.

## Lineage, MLflow and HITL feedback

`HitlOverridePatch` carries `persona_id` / `lineage_step_id` on each entry, and `ai_design_audit` adds `code_mode_enabled`, `lineage_id`, `lineage_sha256`, `mlflow_run_id`, `critic_score` and five `persona_summaries`; `hitl_override_patches` and `audit_ledger` store the lineage columns (a fresh database volume is needed to pick up `db/schema.sql` changes: `podman compose down -v`). `tests/fixtures/studio_hitl_override_patch.json` is a real patch emitted by `strataiq-studio`, parsed in the Rust tests to keep the contracts in lockstep.

`POST /api/v1/projects/{slug}/hitl-feedback` takes `{ai_generated_patch, human_approved_patch, operator_id}`; it needs an `X-Tenant-Id` header (a placeholder until auth), validates the body, and pushes it to the `strataiq:studio:hitl-feedback` Redis list (202; 503 if Redis is unreachable). The studio worker consumes it and updates episodic and procedural memory.

`podman compose up -d` also starts an MLflow tracking server (SQLite metadata in a volume; artifacts under `${LOCAL_STORAGE_ROOT}/mlflow`, because the upstream image ships without a Postgres driver) on `${MLFLOW_PORT:-5000}`. On macOS, AirPlay Receiver owns port 5000: use `MLFLOW_PORT=5001`.

## Local filesystem storage

`LOCAL_STORAGE_ROOT` (default `/tmp/strataiq-storage`) holds everything; `StorageProvider` (`src/services/storage.rs`) is the seam where a cloud implementation can be added later, with `LocalFsStorage` as the only one today.

```text
<LOCAL_STORAGE_ROOT>/
  tenants/<tenant_id>/projects/<project_id>/uploads/<filename>
  tenants/<tenant_id>/projects/<project_id>/bundles/<version>/{scene.opt.glb,lightmap.ktx2,manifest.json,...}
  workspaces/  memory/<tenant_id>/  mlflow/
```

- `POST /api/v1/projects/upload` (multipart: `file` of `.dxf/.dwg/.ifc/.fbx`, optional `project_id`; `X-Tenant-Id` header) streams into `uploads/` with a temp-file-then-rename write and returns the sha256. Uploads are capped at 256 MB.
- `GET /storage/tenants/<tenant>/projects/<project>/bundles/<version>/<file>` serves published bundle files (`.glb`, `.ktx2`, `.png`, `manifest.json`) with range support, so the frontend loads 3D assets from `http://localhost:8080/storage/...`. Only the `bundles/` subtree is reachable; uploads, workspaces, memory and MLflow data are not.
- Every path segment must match `[A-Za-z0-9._-]`, may not start with `.`, and is length-limited; `..`, NUL, backslashes and absolute paths are rejected, and resolved paths are re-checked against the root so symlinks cannot escape it. Bundles are unauthenticated for now: add signed access before exposing the server.

## Towers API

| Method and path | Purpose |
|---|---|
| `POST /api/v1/towers` | `{name, total_floors, default_floor_height_m?, unit_prefix?}`; creates the tower and one slot per floor |
| `GET /api/v1/towers/{id}` (alias `/building-manifest`) | the building manifest: slots with derived `z_elevation_m`, `ceiling_height_m`, alignment and unit codes; also rewrites `building_manifest.json` |
| `PATCH /api/v1/towers/{id}/floors/{n}` | `label`, `floor_height_m` / `reset_floor_height`, `unit_prefix`, `unit_code_overrides`, `alignment_offset_xy` (sets `MANUAL`) / `reset_alignment` |
| `POST /api/v1/towers/{id}/floor-uploads` | multipart `file`, `scope`, `floor_start`, `floor_end?`, `label?`, `design_vibe?`, `overall_length_m?`; stores the upload, rebinds only those slots, queues the studio job |
| `POST /api/v1/towers/{id}/floors/{n}/rebake` | re-ingest just that floor's template |
| `POST /api/v1/towers/{id}/templates/{tid}/complete` | studio callback, guarded by `X-Internal-Token` (the `HMAC_SECRET`); applies alignment to `AUTO` slots and syncs unit rows |

All tower routes need `X-Tenant-Id` (placeholder for auth) and run inside `TenantTx` (`set_config(..., true)`), so row-level security applies. RLS does not apply to superusers: run the API as a non-superuser role (`NOSUPERUSER NOBYPASSRLS`). The database tests (`tests/tower_db.rs`) create such a role; run them with `TEST_DATABASE_URL=postgres://strataiq:strataiq@localhost:5432/strataiq TEST_REDIS_URL=redis://localhost:6379 cargo test` (they skip otherwise). Existing dev databases need a fresh volume to pick up the new tables, and a tenant row (`INSERT INTO tenants (id, name) VALUES ('00000000-0000-0000-0000-000000000001', 'Demo')`) for the frontend's default `VITE_TENANT_ID`. `STUDIO_JOBS_QUEUE` overrides the studio queue name.

## Showcase files

Bundle files are served from `/storage/tenants/<tenant>/projects/<project>/bundles/<version>/...`. `walkable_showcase.html` gets `Content-Security-Policy: sandbox allow-scripts` (scripts run in an opaque origin, with no access to cookies or the API), every file gets `X-Content-Type-Options: nosniff`, and `drawing_spec.md` is served as `text/markdown`. The template completion callback accepts an optional `bake_status` (`CYCLES`), and the building manifest carries each template's `error` so a failed job shows its reason. Uploads whose `file` part has no filename are rejected with `BAD_REQUEST`; storage I/O errors other than not-found are reported as `INTERNAL` instead of being treated as missing files.
