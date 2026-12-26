-- Site work after the order. Every wrk_ table belongs to works-service; the
-- pictures and documents themselves are kept by projects-service (files).

ALTER TABLE users DROP CONSTRAINT IF EXISTS users_role_check;
ALTER TABLE users ADD CONSTRAINT users_role_check
    CHECK (role IN ('admin', 'estimator', 'site_engineer', 'purchase', 'accounts', 'sales', 'viewer'));

-- One row for each project whose site work has started.
CREATE TABLE wrk_sites (
    project_id     UUID PRIMARY KEY,
    name           TEXT NOT NULL,           -- the project's name when last seen
    customer_name  TEXT NOT NULL DEFAULT '',
    customer_phone TEXT NOT NULL DEFAULT '', -- its last four digits confirm an approval
    company        TEXT NOT NULL DEFAULT '',
    company_phone  TEXT NOT NULL DEFAULT '',
    pay_note       TEXT NOT NULL DEFAULT '', -- how the customer can pay
    show_home      BOOLEAN NOT NULL DEFAULT TRUE,
    show_photos    BOOLEAN NOT NULL DEFAULT TRUE,
    show_payments  BOOLEAN NOT NULL DEFAULT TRUE,
    link_on        BOOLEAN NOT NULL DEFAULT FALSE,
    link_key       TEXT NOT NULL UNIQUE,
    seen_at        TIMESTAMPTZ,             -- last visit of the customer
    wrong_codes    INT NOT NULL DEFAULT 0,
    locked_until   TIMESTAMPTZ,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE wrk_stages (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    position   INT NOT NULL,
    name       TEXT NOT NULL,
    percent    INT NOT NULL DEFAULT 0 CHECK (percent BETWEEN 0 AND 100),
    start_on   DATE,
    end_on     DATE,
    done_on    DATE
);
CREATE INDEX wrk_stages_idx ON wrk_stages (project_id, position);

CREATE TABLE wrk_photos (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    stage_id   UUID REFERENCES wrk_stages ON DELETE SET NULL,
    file_id    UUID NOT NULL,
    note       TEXT NOT NULL DEFAULT '',
    taken_on   DATE NOT NULL,
    shown      BOOLEAN NOT NULL DEFAULT TRUE, -- the customer can see it
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX wrk_photos_idx ON wrk_photos (project_id, taken_on DESC);

CREATE TABLE wrk_changes (
    id            UUID PRIMARY KEY,
    project_id    UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    number        INT NOT NULL,
    title         TEXT NOT NULL,
    reason        TEXT NOT NULL DEFAULT '',
    items         JSONB NOT NULL DEFAULT '[]', -- [{what, unit, qty, rate, amount}]
    amount        NUMERIC(16, 2) NOT NULL DEFAULT 0,
    gst_pct       NUMERIC(5, 2) NOT NULL DEFAULT 0,
    total         NUMERIC(16, 2) NOT NULL DEFAULT 0,
    extra_days    INT NOT NULL DEFAULT 0,
    status        TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'sent', 'approved', 'declined', 'started', 'done')),
    by_name       TEXT NOT NULL,
    sent_at       TIMESTAMPTZ,
    answered_at   TIMESTAMPTZ,
    answered_by   TEXT,                     -- the name the customer typed
    answered_how  TEXT CHECK (answered_how IN ('page', 'phone', 'paper', 'whatsapp')),
    recorded_by   TEXT,                     -- staff member, when not on the page
    answer_note   TEXT NOT NULL DEFAULT '',
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, number)
);

CREATE TABLE wrk_payments (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    position   INT NOT NULL,
    title      TEXT NOT NULL,
    stage_id   UUID REFERENCES wrk_stages ON DELETE SET NULL,  -- due when this stage is finished
    change_id  UUID REFERENCES wrk_changes, -- extra work it belongs to
    amount     NUMERIC(16, 2) NOT NULL,     -- with GST; below zero is a credit
    due_on     DATE,
    asked_on   DATE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX wrk_payments_idx ON wrk_payments (project_id, position);

CREATE TABLE wrk_receipts (
    id         UUID PRIMARY KEY,
    payment_id UUID NOT NULL REFERENCES wrk_payments ON DELETE RESTRICT,
    amount     NUMERIC(16, 2) NOT NULL CHECK (amount > 0),
    paid_on    DATE NOT NULL,
    method     TEXT NOT NULL,
    reference  TEXT NOT NULL DEFAULT '',
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Contractors work for the whole company, not for one project.
CREATE TABLE wrk_parties (
    id         UUID PRIMARY KEY,
    name       TEXT NOT NULL,
    trade      TEXT NOT NULL DEFAULT '',
    phone      TEXT NOT NULL DEFAULT '',
    pan        TEXT NOT NULL DEFAULT '',
    gstin      TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE wrk_orders (
    id            UUID PRIMARY KEY,
    project_id    UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    party_id      UUID NOT NULL REFERENCES wrk_parties ON DELETE RESTRICT,
    number        INT NOT NULL,
    title         TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    start_on      DATE,
    end_on        DATE,
    retention_pct NUMERIC(5, 2) NOT NULL DEFAULT 5,
    tds_pct       NUMERIC(5, 2) NOT NULL DEFAULT 0,
    gst_pct       NUMERIC(5, 2) NOT NULL DEFAULT 0,
    terms         TEXT NOT NULL DEFAULT '',
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, number)
);

CREATE TABLE wrk_items (
    id       UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES wrk_orders ON DELETE CASCADE,
    position INT NOT NULL,
    what     TEXT NOT NULL,
    unit     TEXT NOT NULL,
    qty      NUMERIC(16, 3) NOT NULL CHECK (qty > 0),
    rate     NUMERIC(14, 2) NOT NULL CHECK (rate >= 0)
);

CREATE TABLE wrk_bills (
    id          UUID PRIMARY KEY,
    order_id    UUID NOT NULL REFERENCES wrk_orders ON DELETE CASCADE,
    number      INT NOT NULL,
    kind        TEXT NOT NULL DEFAULT 'work' CHECK (kind IN ('work', 'retention')),
    lines       JSONB NOT NULL DEFAULT '[]',
    gross       NUMERIC(16, 2) NOT NULL,
    retention   NUMERIC(16, 2) NOT NULL,
    tds         NUMERIC(16, 2) NOT NULL,
    gst         NUMERIC(16, 2) NOT NULL,
    other       NUMERIC(16, 2) NOT NULL DEFAULT 0, -- advance or material taken off
    other_note  TEXT NOT NULL DEFAULT '',
    net         NUMERIC(16, 2) NOT NULL,
    status      TEXT NOT NULL DEFAULT 'made' CHECK (status IN ('made', 'approved', 'paid')),
    by_name     TEXT NOT NULL,
    approved_by TEXT,
    paid_on     DATE,
    reference   TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (order_id, number)
);

CREATE TABLE wrk_measures (
    id         UUID PRIMARY KEY,
    item_id    UUID NOT NULL REFERENCES wrk_items ON DELETE CASCADE,
    bill_id    UUID REFERENCES wrk_bills ON DELETE SET NULL,
    place      TEXT NOT NULL DEFAULT '',
    nos        NUMERIC(12, 3),
    length     NUMERIC(12, 3),
    breadth    NUMERIC(12, 3),
    height     NUMERIC(12, 3),
    qty        NUMERIC(16, 3) NOT NULL CHECK (qty <> 0),
    on_date    DATE NOT NULL,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX wrk_measures_idx ON wrk_measures (item_id);

CREATE TABLE wrk_checks (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    list       TEXT NOT NULL,               -- key of the ready list, or 'own'
    title      TEXT NOT NULL,
    place      TEXT NOT NULL DEFAULT '',
    points     JSONB NOT NULL,              -- [{text, result, note}]
    done_at    TIMESTAMPTZ,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX wrk_checks_idx ON wrk_checks (project_id);

CREATE TABLE wrk_defects (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    number     INT NOT NULL,
    title      TEXT NOT NULL,
    place      TEXT NOT NULL DEFAULT '',
    note       TEXT NOT NULL DEFAULT '',
    urgent     BOOLEAN NOT NULL DEFAULT FALSE,
    party_id   UUID REFERENCES wrk_parties ON DELETE SET NULL,
    due_on     DATE,
    status     TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'fixed', 'closed')),
    check_id   UUID REFERENCES wrk_checks ON DELETE SET NULL,
    before_id  UUID,                        -- file: the defect
    after_id   UUID,                        -- file: after the repair
    customer   BOOLEAN NOT NULL DEFAULT FALSE, -- reported on the customer's page
    by_name    TEXT NOT NULL,
    closed_by  TEXT,
    closed_at  TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, number)
);

CREATE TABLE wrk_documents (
    id         UUID PRIMARY KEY,
    project_id UUID NOT NULL REFERENCES wrk_sites ON DELETE CASCADE,
    kind       TEXT NOT NULL,
    title      TEXT NOT NULL,
    file_id    UUID NOT NULL,
    shown      BOOLEAN NOT NULL DEFAULT TRUE,
    by_name    TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
