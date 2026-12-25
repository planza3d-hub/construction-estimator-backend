-- Construction Estimator – initial schema.
-- Each service owns its tables: identity → users; projects → projects, plans,
-- files, estimates, audit_log; pricing → rates.

CREATE TABLE users (
    id            UUID PRIMARY KEY,
    email         TEXT NOT NULL UNIQUE,
    name          TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    role          TEXT NOT NULL CHECK (role IN ('admin', 'estimator', 'viewer')),
    active        BOOLEAN NOT NULL DEFAULT TRUE,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE projects (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL,
    client_name TEXT,
    status      TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'in_review', 'approved', 'archived')),
    intake      JSONB NOT NULL,
    created_by  UUID REFERENCES users(id),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX projects_updated_idx ON projects (updated_at DESC);

CREATE TABLE files (
    id           UUID PRIMARY KEY,
    project_id   UUID REFERENCES projects(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,
    file_name    TEXT NOT NULL,
    content_type TEXT NOT NULL,
    size_bytes   BIGINT NOT NULL,
    sha256       TEXT NOT NULL,
    storage_path TEXT NOT NULL,
    uploaded_by  UUID REFERENCES users(id),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE plans (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    position   INT NOT NULL,
    data       JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX plans_project_idx ON plans (project_id, position);

CREATE TABLE estimates (
    id               UUID PRIMARY KEY,
    project_id       UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    revision         INT NOT NULL,
    label            TEXT,
    basis            JSONB NOT NULL,
    result           JSONB NOT NULL,
    grand_total      NUMERIC(16, 2) NOT NULL,
    built_up_area_m2 NUMERIC(14, 3) NOT NULL,
    created_by       UUID REFERENCES users(id),
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, revision)
);

CREATE TABLE rates (
    id             UUID PRIMARY KEY,
    code           TEXT NOT NULL,
    state_code     TEXT,
    city           TEXT,
    unit           TEXT NOT NULL,
    rate           NUMERIC(14, 2) NOT NULL CHECK (rate >= 0),
    effective_from DATE NOT NULL,
    source         TEXT NOT NULL,
    sample         BOOLEAN NOT NULL DEFAULT FALSE,
    updated_by     UUID REFERENCES users(id),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX rates_key_idx ON rates (code, COALESCE(state_code, ''), COALESCE(city, ''), effective_from, source);
CREATE INDEX rates_lookup_idx ON rates (code, state_code, city);

CREATE TABLE audit_log (
    id        BIGSERIAL PRIMARY KEY,
    actor     UUID REFERENCES users(id),
    action    TEXT NOT NULL,
    entity    TEXT NOT NULL,
    entity_id TEXT,
    detail    JSONB,
    at        TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX audit_entity_idx ON audit_log (entity, entity_id);
