-- Structural design: what the engineer set for a project and every design made
-- from it. Every str_ table belongs to structure-service.

CREATE TABLE str_settings (
    project_id UUID PRIMARY KEY,
    settings   JSONB NOT NULL DEFAULT '{}',   -- structural::Settings
    by         UUID NOT NULL,
    by_name    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE str_designs (
    id           UUID PRIMARY KEY,
    project_id   UUID NOT NULL,
    revision     INT NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    settings     JSONB NOT NULL,
    marks        JSONB NOT NULL,               -- fingerprints of what it was made from
    result       JSONB NOT NULL,               -- structural::Design
    ok           BOOLEAN NOT NULL,
    steel_kg     DOUBLE PRECISION NOT NULL,
    concrete_m3  DOUBLE PRECISION NOT NULL,
    by           UUID NOT NULL,
    by_name      TEXT NOT NULL,
    at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- the engineer who takes responsibility for it
    engineer     TEXT,
    registration TEXT,
    remarks      TEXT NOT NULL DEFAULT '',
    approved_by  UUID,
    approved_at  TIMESTAMPTZ,
    UNIQUE (project_id, revision),
    CHECK ((approved_at IS NULL) = (engineer IS NULL) AND (engineer IS NULL) = (registration IS NULL))
);
