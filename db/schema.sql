CREATE TABLE tenants (
    id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    source_retention_mode TEXT NOT NULL DEFAULT 'EPHEMERAL_AUTO_PURGE'
        CHECK (source_retention_mode IN ('RETENTION_ENABLED','EPHEMERAL_AUTO_PURGE')),
    inventory_authority_mode TEXT NOT NULL DEFAULT 'EXTERNAL_AUTHORITATIVE'
        CHECK (inventory_authority_mode IN ('EXTERNAL_AUTHORITATIVE','STRATAIQ_LEASE_MASTER')),
    ai_tier SMALLINT NOT NULL DEFAULT 0 CHECK (ai_tier BETWEEN 0 AND 3),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE projects (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    slug TEXT NOT NULL,
    lifecycle TEXT NOT NULL DEFAULT 'DRAFT'
        CHECK (lifecycle IN ('DRAFT','STAGING','PUBLISHED','ARCHIVED')),
    manifest JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (tenant_id, slug)
);

CREATE TABLE pipeline_jobs (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    stage TEXT NOT NULL DEFAULT 'QUEUED'
        CHECK (stage IN ('QUEUED','PARSING','RECONSTRUCTING','BAKING','COMPRESSING','READY','FAILED')),
    error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE units (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    external_ref TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'AVAILABLE'
        CHECK (status IN ('AVAILABLE','RESERVED','SOLD','UNAVAILABLE','SUPERSEDED')),
    logical_version BIGINT NOT NULL DEFAULT 0,
    fencing_token BIGINT NOT NULL DEFAULT 0,
    unit_seq BIGINT NOT NULL DEFAULT 0,
    pick_shell_id TEXT,
    UNIQUE (project_id, external_ref)
);

CREATE TABLE hitl_override_patches (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    base_revision TEXT NOT NULL,
    patch JSONB NOT NULL,
    lineage_id TEXT,
    lineage_sha256 TEXT,
    code_mode_enabled BOOLEAN NOT NULL DEFAULT true,
    mlflow_run_id TEXT,
    persona_audit_summaries JSONB NOT NULL DEFAULT '[]',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX hitl_override_patches_lineage_idx ON hitl_override_patches (tenant_id, lineage_id);

CREATE TABLE broker_links (
    id UUID PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    project_id UUID NOT NULL REFERENCES projects(id),
    slug TEXT NOT NULL UNIQUE,
    broker_ref TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE transactional_outbox (
    id BIGSERIAL PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    unit_id UUID NOT NULL REFERENCES units(id),
    unit_seq BIGINT NOT NULL,
    payload JSONB NOT NULL,
    published_at TIMESTAMPTZ,
    UNIQUE (unit_id, unit_seq)
);

CREATE TABLE audit_ledger (
    id BIGSERIAL PRIMARY KEY,
    tenant_id UUID NOT NULL REFERENCES tenants(id),
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    detail JSONB NOT NULL DEFAULT '{}',
    lineage_id TEXT,
    lineage_sha256 TEXT,
    mlflow_run_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

DO $$
DECLARE t TEXT;
BEGIN
    FOREACH t IN ARRAY ARRAY['projects','pipeline_jobs','units','hitl_override_patches','broker_links','transactional_outbox','audit_ledger']
    LOOP
        EXECUTE format('ALTER TABLE %I ENABLE ROW LEVEL SECURITY', t);
        EXECUTE format('ALTER TABLE %I FORCE ROW LEVEL SECURITY', t);
        EXECUTE format(
            'CREATE POLICY tenant_isolation ON %I USING (tenant_id = current_setting(''app.current_tenant_id'', true)::uuid)',
            t);
    END LOOP;
END $$;

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname IN ('anon', 'authenticated')) THEN
        REVOKE ALL ON ALL TABLES IN SCHEMA public FROM anon, authenticated;
        ALTER DEFAULT PRIVILEGES IN SCHEMA public REVOKE ALL ON TABLES FROM anon, authenticated;
    END IF;
END $$;
