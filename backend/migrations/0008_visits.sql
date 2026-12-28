-- Property visits: a filmed house becomes a place to walk through, opened with
-- a link. Every vst_ table belongs to visits-service.

CREATE TABLE vst_homes (
    id         UUID PRIMARY KEY,
    project_id UUID,
    title      TEXT NOT NULL,
    purpose    TEXT NOT NULL DEFAULT 'sale' CHECK (purpose IN ('sale', 'client')),
    data       JSONB NOT NULL DEFAULT '{}',   -- {place, price, about, facts, contact, look, rooms, tags, start}: checked in rules.rs
    own_key    TEXT NOT NULL UNIQUE,          -- the company's own look at it; never counted
    created_by UUID NOT NULL,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX vst_homes_project_idx ON vst_homes (project_id);

-- One film of the house and what was made of it.
CREATE TABLE vst_scans (
    id         UUID PRIMARY KEY,
    home_id    UUID NOT NULL REFERENCES vst_homes ON DELETE CASCADE,
    name       TEXT NOT NULL,
    ext        TEXT NOT NULL,
    size       BIGINT NOT NULL,               -- of the whole film
    got        BIGINT NOT NULL DEFAULT 0,     -- how much has arrived
    quality    TEXT NOT NULL DEFAULT 'good' CHECK (quality IN ('quick', 'good', 'best')),
    state      TEXT NOT NULL DEFAULT 'uploading' CHECK (state IN ('uploading', 'waiting', 'working', 'ready', 'failed')),
    step       TEXT NOT NULL DEFAULT '',
    progress   REAL NOT NULL DEFAULT 0,       -- 0 to 1, of the whole work
    message    TEXT NOT NULL DEFAULT '',      -- why it failed, or what to know about the result
    result     JSONB,                         -- {parts: [{file, count, path, ...}], film, stills}
    run        UUID,                          -- of the builder that works on it
    beat_at    TIMESTAMPTZ,                   -- last sign of life from it
    started_at TIMESTAMPTZ,
    done_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX vst_scans_home_idx ON vst_scans (home_id);

CREATE TABLE vst_links (
    id         UUID PRIMARY KEY,
    home_id    UUID NOT NULL REFERENCES vst_homes ON DELETE CASCADE,
    key        TEXT NOT NULL UNIQUE,
    for_name   TEXT NOT NULL,
    for_phone  TEXT NOT NULL DEFAULT '',
    is_on      BOOLEAN NOT NULL DEFAULT TRUE,
    ends_at    TIMESTAMPTZ,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX vst_links_home_idx ON vst_links (home_id);

-- One opening of a link.
CREATE TABLE vst_sittings (
    id       UUID PRIMARY KEY,
    link_id  UUID NOT NULL REFERENCES vst_links ON DELETE CASCADE,
    device   TEXT NOT NULL DEFAULT '',
    seconds  INT NOT NULL DEFAULT 0,
    rooms    JSONB NOT NULL DEFAULT '{}',     -- room id: seconds
    at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX vst_sittings_link_idx ON vst_sittings (link_id, at DESC);

-- What the visitor says: a question about a place, a wish to come, a yes.
CREATE TABLE vst_notes (
    id         UUID PRIMARY KEY,
    link_id    UUID NOT NULL REFERENCES vst_links ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('question', 'visit', 'like')),
    text       TEXT NOT NULL DEFAULT '',
    room       TEXT NOT NULL DEFAULT '',
    place      JSONB,                         -- where they stood and what they looked at
    name       TEXT NOT NULL DEFAULT '',
    phone      TEXT NOT NULL DEFAULT '',
    on_day     DATE,
    answer     TEXT NOT NULL DEFAULT '',
    answered_by TEXT NOT NULL DEFAULT '',
    done       BOOLEAN NOT NULL DEFAULT FALSE,
    at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX vst_notes_link_idx ON vst_notes (link_id, at DESC);
