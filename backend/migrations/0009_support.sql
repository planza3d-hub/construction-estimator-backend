-- Help center: requests of the people who use the app, the talk about them and
-- the alerts to the owner. Every hlp_ table belongs to support-service.

CREATE TABLE hlp_requests (
    id          UUID PRIMARY KEY,
    number      BIGINT GENERATED ALWAYS AS IDENTITY (START WITH 1001) UNIQUE,
    key         TEXT NOT NULL UNIQUE,          -- opens this one request without an account
    kind        TEXT NOT NULL CHECK (kind IN ('bug', 'question', 'idea', 'account')),
    area        TEXT NOT NULL DEFAULT '',      -- part of the app, as the web app calls it
    title       TEXT NOT NULL,
    impact      TEXT NOT NULL DEFAULT 'some' CHECK (impact IN ('blocked', 'some', 'small')),
    state       TEXT NOT NULL DEFAULT 'new' CHECK (state IN ('new', 'working', 'waiting', 'solved')),
    user_id     UUID,                          -- nobody: sent without signing in
    name        TEXT NOT NULL,
    email       TEXT NOT NULL DEFAULT '',
    phone       TEXT NOT NULL DEFAULT '',
    context     JSONB NOT NULL DEFAULT '{}',   -- {page, browser, screen, language, errors}: checked in rules.rs
    assignee    UUID,
    assigned_to TEXT NOT NULL DEFAULT '',
    person_at   TIMESTAMPTZ NOT NULL DEFAULT now(),  -- last words of the person
    team_at     TIMESTAMPTZ,                         -- last answer of the team
    first_at    TIMESTAMPTZ,                         -- first answer of the team
    person_seen TIMESTAMPTZ NOT NULL DEFAULT now(),
    team_seen   TIMESTAMPTZ,
    solved_at   TIMESTAMPTZ,
    stars       SMALLINT CHECK (stars BETWEEN 1 AND 5),
    stars_note  TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX hlp_requests_user_idx ON hlp_requests (user_id, updated_at DESC);
CREATE INDEX hlp_requests_state_idx ON hlp_requests (state, updated_at DESC);

CREATE TABLE hlp_messages (
    id         UUID PRIMARY KEY,
    request_id UUID NOT NULL REFERENCES hlp_requests ON DELETE CASCADE,
    by         TEXT NOT NULL CHECK (by IN ('person', 'team', 'note', 'event')),  -- note: only the team sees it
    name       TEXT NOT NULL,
    text       TEXT NOT NULL DEFAULT '',
    at         TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX hlp_messages_request_idx ON hlp_messages (request_id, at);

CREATE TABLE hlp_files (
    id         UUID PRIMARY KEY,
    message_id UUID NOT NULL REFERENCES hlp_messages ON DELETE CASCADE,
    name       TEXT NOT NULL,
    type       TEXT NOT NULL,                  -- read from the file itself, not from the browser
    size       BIGINT NOT NULL,
    path       TEXT NOT NULL
);
CREATE INDEX hlp_files_message_idx ON hlp_files (message_id);

-- What to tell whom. Written together with the request, so none is lost when
-- WhatsApp or the mail server is down.
CREATE TABLE hlp_alerts (
    id         UUID PRIMARY KEY,
    request_id UUID REFERENCES hlp_requests ON DELETE CASCADE,
    channel    TEXT NOT NULL CHECK (channel IN ('whatsapp', 'email')),
    to_whom    TEXT NOT NULL,
    event      TEXT NOT NULL,                  -- new, reply, test: to the owner; got, answer, solved: to the person
    content    JSONB NOT NULL,                 -- {subject, lines, link, button}
    state      TEXT NOT NULL CHECK (state IN ('held', 'waiting', 'sending', 'sent', 'failed')),  -- held: nothing connected yet
    tries      INT NOT NULL DEFAULT 0,
    error      TEXT NOT NULL DEFAULT '',
    next_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    sent_at    TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX hlp_alerts_due_idx ON hlp_alerts (next_at) WHERE state = 'waiting';
CREATE INDEX hlp_alerts_made_idx ON hlp_alerts (created_at DESC);

-- One row: who is told, and the connected accounts (encrypted).
CREATE TABLE hlp_settings (
    one      BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (one),
    data     JSONB NOT NULL DEFAULT '{}',
    whatsapp BYTEA,
    email    BYTEA
);
INSERT INTO hlp_settings DEFAULT VALUES;
