-- Company papers: quotations, orders, agreements, invoices, letters. Every doc_
-- table belongs to documents-service.

-- One row: letterhead, bank, numbering, approval.
CREATE TABLE doc_company (
    id         INT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    data       JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE doc_documents (
    id           UUID PRIMARY KEY,
    kind         TEXT NOT NULL,
    guard        TEXT NOT NULL CHECK (guard IN ('open', 'money', 'people')), -- who may read it
    title        TEXT NOT NULL,
    number       TEXT UNIQUE,                 -- given when it is finished, never used twice
    revision     INT NOT NULL DEFAULT 0,      -- counts up when a finished paper is opened again
    project_id   UUID,
    project_name TEXT NOT NULL DEFAULT '',
    party        TEXT NOT NULL DEFAULT '',    -- customer, supplier or contractor
    amount       NUMERIC(16, 2),
    due_on       DATE,                        -- valid until, or to be paid by
    status       TEXT NOT NULL DEFAULT 'draft'
                 CHECK (status IN ('draft', 'review', 'final', 'sent', 'signed', 'declined', 'cancelled')),
    data         JSONB NOT NULL,              -- {content, page, fields, notes}: as the editor keeps it
    preview      JSONB NOT NULL,              -- the first page or so, for the gallery
    rev          INT NOT NULL DEFAULT 1,      -- goes up with every save; stops two people overwriting each other
    share_key    TEXT UNIQUE,
    share_on     BOOLEAN NOT NULL DEFAULT FALSE,
    share_phone  TEXT NOT NULL DEFAULT '',    -- its last four digits confirm a signature
    seen_count   INT NOT NULL DEFAULT 0,
    seen_at      TIMESTAMPTZ,
    wrong_codes  INT NOT NULL DEFAULT 0,
    locked_until TIMESTAMPTZ,
    created_by   UUID NOT NULL,
    by_name      TEXT NOT NULL,
    updated_by   TEXT NOT NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at   TIMESTAMPTZ
);
CREATE INDEX doc_documents_idx ON doc_documents (updated_at DESC) WHERE deleted_at IS NULL;
CREATE INDEX doc_documents_project_idx ON doc_documents (project_id);

CREATE TABLE doc_series (
    key  TEXT PRIMARY KEY,                    -- kind and financial year
    last INT NOT NULL
);

CREATE TABLE doc_versions (
    id          UUID PRIMARY KEY,
    document_id UUID NOT NULL REFERENCES doc_documents ON DELETE CASCADE,
    name        TEXT NOT NULL DEFAULT '',
    title       TEXT NOT NULL,
    data        JSONB NOT NULL,
    by_name     TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX doc_versions_idx ON doc_versions (document_id, created_at DESC);

CREATE TABLE doc_events (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    document_id UUID NOT NULL REFERENCES doc_documents ON DELETE CASCADE,
    what        TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    by_name     TEXT NOT NULL,
    at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX doc_events_idx ON doc_events (document_id, id DESC);

CREATE TABLE doc_signs (
    document_id UUID NOT NULL REFERENCES doc_documents ON DELETE CASCADE,
    slot        TEXT NOT NULL,
    name        TEXT NOT NULL,
    image       TEXT NOT NULL,                -- PNG as a data address
    how         TEXT NOT NULL CHECK (how IN ('office', 'link')),
    code_ok     BOOLEAN NOT NULL DEFAULT FALSE,
    print       TEXT NOT NULL,                -- SHA-256 of the paper as it was signed
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (document_id, slot)
);

CREATE TABLE doc_templates (
    id         UUID PRIMARY KEY,
    kind       TEXT NOT NULL,
    guard      TEXT NOT NULL CHECK (guard IN ('open', 'money', 'people')),
    name       TEXT NOT NULL,
    about      TEXT NOT NULL DEFAULT '',
    data       JSONB NOT NULL,
    created_by UUID NOT NULL,
    by_name    TEXT NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE doc_clauses (
    id         UUID PRIMARY KEY,
    topic      TEXT NOT NULL DEFAULT '',
    name       TEXT NOT NULL,
    content    JSONB NOT NULL,
    created_by UUID NOT NULL,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE doc_files (
    id         UUID PRIMARY KEY,
    mime       TEXT NOT NULL,
    data       BYTEA NOT NULL,
    created_by UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
ALTER TABLE doc_files ALTER COLUMN data SET STORAGE EXTERNAL;
