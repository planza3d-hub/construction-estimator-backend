-- Making pictures and videos for social media, and posting them.
-- Every table here belongs to marketing-service.

ALTER TABLE mkt_connections DROP CONSTRAINT mkt_connections_provider_check;
ALTER TABLE mkt_connections ADD CONSTRAINT mkt_connections_provider_check
    CHECK (provider IN ('meta', 'google', 'whatsapp', 'sarvam', 'pictures', 'voice', 'youtube'));

-- Photos, film clips, voices, and the finished files that are posted.
CREATE TABLE mkt_media (
    id         UUID PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('image', 'video', 'audio')),
    origin     TEXT NOT NULL CHECK (origin IN ('upload', 'logo', 'ai', 'made')), -- made: a finished design
    name       TEXT NOT NULL DEFAULT '',
    mime       TEXT NOT NULL DEFAULT '',
    data       BYTEA,
    small      BYTEA,              -- at most 1024 px, for lists and for Claude
    width      INT NOT NULL DEFAULT 0,
    height     INT NOT NULL DEFAULT 0,
    seconds    DOUBLE PRECISION,
    status     TEXT NOT NULL DEFAULT 'ready' CHECK (status IN ('making', 'ready', 'failed')),
    error      TEXT,
    prompt     TEXT,               -- what an AI picture was asked to show
    hook_key   TEXT NOT NULL,      -- part of the address under which Instagram fetches it
    created_by TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
-- photos and films are compressed already
ALTER TABLE mkt_media ALTER COLUMN data SET STORAGE EXTERNAL;
ALTER TABLE mkt_media ALTER COLUMN small SET STORAGE EXTERNAL;
CREATE INDEX mkt_media_created_idx ON mkt_media (created_at DESC);

CREATE TABLE mkt_pieces (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('image', 'carousel', 'video')),
    data       JSONB NOT NULL,     -- the design, as the web app draws it
    cover      BYTEA,
    created_by TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mkt_posts (
    id         UUID PRIMARY KEY,
    piece_id   UUID REFERENCES mkt_pieces(id) ON DELETE SET NULL,
    channel    TEXT NOT NULL CHECK (channel IN ('facebook', 'instagram', 'youtube')),
    form       TEXT NOT NULL CHECK (form IN ('text', 'photo', 'carousel', 'story', 'video')),
    media      UUID[] NOT NULL DEFAULT '{}',
    title      TEXT NOT NULL DEFAULT '',
    caption    TEXT NOT NULL DEFAULT '',
    alt_text   TEXT NOT NULL DEFAULT '',
    ai         BOOLEAN NOT NULL DEFAULT FALSE,
    due_at     TIMESTAMPTZ NOT NULL,
    status     TEXT NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting', 'posting', 'posted', 'failed', 'unsure', 'cancelled')),
    last_step  BOOLEAN NOT NULL DEFAULT FALSE, -- the call that makes it public was started
    tries      INT NOT NULL DEFAULT 0,
    error      TEXT,
    link       TEXT,
    created_by TEXT,
    posted_at  TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX mkt_posts_due_idx ON mkt_posts (due_at) WHERE status IN ('waiting', 'posting');
