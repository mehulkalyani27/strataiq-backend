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
- `src/api/v1/` routes: `showcases` (upload), `towers` (manifest, studio callback), `storage_files`; `projects`, `inventory` and `broker-links` are still 501 stubs except HITL feedback. Handlers stay thin, logic goes in `services/` and `domain/`
- `config/tenant_policy.example.yaml` AI tier, ZDR allowlist, retention and inventory authority

## Database profiles

One `DATABASE_URL` selects the database; no vendor SDKs are used. `.env.example` has three commented profiles:

| Profile | Postgres | `DB_DISABLE_STATEMENT_CACHE` |
|---|---|---|
| 1 (default) | Local Postgres 16 (Podman) | `false` |
| 2 | Neon pooled URL (`sslmode=require`) | `true` |
| 3 | Supabase Supavisor `:6543` (`sslmode=require`) | `true` |

`DB_DISABLE_STATEMENT_CACHE=true` sets `statement_cache_capacity(0)` for transaction poolers. `TenantTx` always scopes RLS with a transaction-local `set_config('app.current_tenant_id', ..., true)`. `db/schema.sql` is plain PostgreSQL 16 and, if the Supabase `anon`/`authenticated` roles exist, revokes their table access so PostgREST cannot bypass the API. Never store `.glb`, `.ktx2` or CAD files in a database vendor's storage.

`config/tenant_policy.example.yaml` has an `ai_design` block (`provider`: `DISABLED | CLAUDE_CLI | LOCAL_VLLM`, `max_turns`, `max_tokens`, `inference_timeout_sec`; default timeout 10s for API providers and 600s for `LOCAL_VLLM`).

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
  tenants/<tenant_id>/projects/<project_id>/bundles/tpl_<template_id>/{template_manifest.json,scene.glb,walkable_showcase.html,drawing_spec.md,...}
  tenants/<tenant_id>/projects/<project_id>/bundles/building/building_manifest.json
  workspaces/  memory/<tenant_id>/  mlflow/
```

- Uploads arrive only through `POST /api/v1/showcases` and are written into `uploads/` with a temp-file-then-rename write. They are capped at 256 MB.
- `GET /storage/tenants/<tenant>/projects/<project>/bundles/<version>/<file>` serves published bundle files (`.glb`, `.html`, `.md`, `.json`) with range support, so the frontend loads 3D assets from `http://localhost:8080/storage/...`. Only the `bundles/` subtree is reachable; uploads, workspaces, memory and MLflow data are not.
- Every path segment must match `[A-Za-z0-9._-]`, may not start with `.`, and is length-limited; `..`, NUL, backslashes and absolute paths are rejected, and resolved paths are re-checked against the root so symlinks cannot escape it. Bundles are unauthenticated for now: add signed access before exposing the server.

## Upload gate and buildings API

`src/domain/source_format.rs` is the single upload gate (mirrored by the studio and the portal): it reads magic bytes and structure, never trusts the extension, and answers `422 SOURCE_VALIDATION_FAILED` naming the exact violation.

- `.ifc`: `ISO-10303-21;` header, complete `HEADER; ... ENDSEC;` with `FILE_DESCRIPTION`, `FILE_NAME`, `FILE_SCHEMA` (`IFC2X3`, `IFC4`, `IFC4X3`, `IFC4X3_ADD1`, `IFC4X3_ADD2`), a `DATA;` section and the `END-ISO-10303-21;` terminator.
- `.dwg`: header `AC1015`-`AC1032` (AutoCAD 2000 to 2018 file formats).
- `.dxf`: ASCII group-code pairs starting with `0/SECTION`, an `ENTITIES` section and a final `0/EOF`; or binary DXF with `ENTITIES` and `EOF`.
- Anything else (`.obj`, `.fbx`, `.stl`, `.blend`, ...) and any extension that contradicts the content is rejected.

With `STUDIO_CONFORMANCE_CMD` set to the studio's `strataiq-studio` executable (`manage-services.sh` does this when the studio venv exists), `services/conformance.rs` also runs `strataiq-studio check-conformance` on the upload and answers `422 SOURCE_VALIDATION_FAILED` listing every profile violation. A check that cannot run, times out or returns an unreadable report answers `503`, so nothing unchecked passes. Unset, only the format gate runs here and the studio still enforces the profiles on the queued job.

| Method and path | Purpose |
|---|---|
| `POST /api/v1/showcases` | multipart with exactly one `file` part and nothing else. Validates it, creates the building (name from the file name, floor 1, one template), stores the upload and queues one `BUILDING_INGEST` job. Returns `202 {tower_id, template_id, status: QUEUED, source}` |
| `GET /api/v1/towers/{id}` (alias `/building-manifest`) | the building manifest: one slot per floor with derived `z_elevation_m`, `ceiling_height_m` and unit codes; also rewrites `building_manifest.json` |
| `GET /api/v1/projects/{slug}/qto` | the latest READY bundle's `qto.json` (deterministic quantity take-off), validated (no negative quantities, strict fields). `404` for another tenant's project, no READY bundle or no `qto.json`; `422` for a malformed file. A valid file also adds a `qto` summary to that template in the building manifest |
| `POST /api/v1/towers/{id}/templates/{tid}/complete` | studio callback, guarded by `X-Internal-Token` (the `HMAC_SECRET`). A READY payload must describe floors `1..N` (2-50 m each); the backend renames the building, sets the floor count, labels and heights from it and syncs one unit row per floor and unit. An invalid payload is recorded as FAILED with the reason |

There is no tower, floor-range, alignment or per-floor configuration endpoint: everything is derived from the uploaded file. All routes need `X-Tenant-Id` (placeholder for auth) and run inside `TenantTx` (`set_config(..., true)`), so row-level security applies. RLS does not apply to superusers: run the API as a non-superuser role (`NOSUPERUSER NOBYPASSRLS`). The database tests (`tests/tower_db.rs`) create such a role; run them with `TEST_DATABASE_URL=postgres://strataiq:strataiq@localhost:5432/strataiq TEST_REDIS_URL=redis://localhost:6379 cargo test` (they skip otherwise). Schema changes need a fresh volume (`podman compose down -v`) and a tenant row (`INSERT INTO tenants (id, name) VALUES ('00000000-0000-0000-0000-000000000001', 'Demo')`) for the frontend's default `VITE_TENANT_ID`. `STUDIO_JOBS_QUEUE` overrides the studio queue name.

Checks: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (runtime code has no `unwrap`/`expect`; the crate denies them), `cargo test`.

## Showcase files

Bundle files are served from `/storage/tenants/<tenant>/projects/<project>/bundles/<version>/...`. `walkable_showcase.html` gets `Content-Security-Policy: sandbox allow-scripts` (scripts run in an opaque origin, with no access to cookies or the API), every file gets `X-Content-Type-Options: nosniff`, and `drawing_spec.md` is served as `text/markdown`. The template completion callback accepts an optional `bake_status` (`REALTIME`), and the building manifest carries each template's `error` so a failed job shows its reason. Uploads whose `file` part has no filename are rejected with `BAD_REQUEST`, and uploads with any other form field are rejected because the file is the only input; storage I/O errors other than not-found are reported as `INTERNAL` instead of being treated as missing files.
