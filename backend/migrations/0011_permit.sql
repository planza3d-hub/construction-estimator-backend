-- Building permission: what was entered about the plot, every drawing set that
-- was kept, and what happened at the office. Every per_ table belongs to
-- permit-service.

CREATE TABLE per_setup (
    project_id UUID PRIMARY KEY,
    setup      JSONB NOT NULL DEFAULT '{}',    -- permit::Setup
    by         UUID NOT NULL,
    by_name    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- a drawing set as it was handed in; it never changes afterwards
CREATE TABLE per_sets (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL,
    revision   INT NOT NULL,
    note       TEXT NOT NULL DEFAULT '',
    setup      JSONB NOT NULL,
    marks      JSONB NOT NULL,                 -- fingerprints of what it was made from
    facts      JSONB NOT NULL,                 -- permit::Facts
    against    INT NOT NULL,                   -- rules it did not meet
    by         UUID NOT NULL,
    by_name    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, revision)
);

CREATE TABLE per_events (
    id          UUID PRIMARY KEY,
    project_id  UUID NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('submitted', 'query', 'replied', 'approved', 'rejected', 'started', 'plinth', 'completed', 'occupancy')),
    revision    INT,                           -- the drawing set it is about
    on_date     DATE NOT NULL,
    number      TEXT NOT NULL DEFAULT '',      -- file or permit number
    office      TEXT NOT NULL DEFAULT '',
    text        TEXT NOT NULL DEFAULT '',
    valid_until DATE,
    by          UUID NOT NULL,
    by_name     TEXT NOT NULL,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    FOREIGN KEY (project_id, revision) REFERENCES per_sets (project_id, revision),
    CHECK (kind NOT IN ('submitted', 'approved') OR revision IS NOT NULL)
);
CREATE INDEX per_events_project ON per_events (project_id, on_date, at);

CREATE TABLE per_papers (
    project_id UUID NOT NULL,
    paper      TEXT NOT NULL,                  -- "deed", "tax", "noc_fire" …
    state      TEXT NOT NULL CHECK (state IN ('todo', 'ready', 'not_needed')),
    note       TEXT NOT NULL DEFAULT '',
    by_name    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, paper)
);

CREATE TABLE per_files (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL,
    event_id   UUID REFERENCES per_events (id) ON DELETE CASCADE,
    paper      TEXT,
    name       TEXT NOT NULL,
    type       TEXT NOT NULL,
    size       BIGINT NOT NULL,
    path       TEXT NOT NULL,
    by_name    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((event_id IS NULL) <> (paper IS NULL))
);
CREATE INDEX per_files_project ON per_files (project_id);
