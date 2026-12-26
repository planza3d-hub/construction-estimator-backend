-- Marketing: every table here belongs to marketing-service.
-- `sample` marks the example data a user can load to look around; it is never
-- called, messaged or mixed into a real account's numbers.

CREATE TABLE mkt_settings (
    id         INT PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    data       JSONB NOT NULL,
    lead_key   TEXT NOT NULL,      -- part of the address where website forms send leads
    google_key TEXT NOT NULL,      -- Google repeats it with each lead form
    meta_word  TEXT NOT NULL,      -- Meta repeats it when the address is registered
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Accounts of the company. Keys are encrypted by the service before they get here.
CREATE TABLE mkt_connections (
    provider   TEXT PRIMARY KEY CHECK (provider IN ('meta', 'google', 'whatsapp', 'sarvam')),
    config     JSONB NOT NULL DEFAULT '{}',
    secret     BYTEA,
    status     TEXT NOT NULL DEFAULT 'connected' CHECK (status IN ('pending', 'connected', 'error')),
    error      TEXT,
    synced_at  TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mkt_campaigns (
    id          UUID PRIMARY KEY,
    source      TEXT NOT NULL CHECK (source IN ('meta', 'google')),
    external_id TEXT NOT NULL,
    name        TEXT NOT NULL,
    active      BOOLEAN NOT NULL DEFAULT TRUE,
    objective   TEXT,
    sample      BOOLEAN NOT NULL DEFAULT FALSE,
    synced_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (source, external_id)
);

CREATE TABLE mkt_ad_days (
    campaign_id UUID NOT NULL REFERENCES mkt_campaigns(id) ON DELETE CASCADE,
    day         DATE NOT NULL,
    platform    TEXT NOT NULL,
    spend       NUMERIC(14, 2) NOT NULL DEFAULT 0,
    impressions BIGINT NOT NULL DEFAULT 0,
    clicks      BIGINT NOT NULL DEFAULT 0,
    views       BIGINT NOT NULL DEFAULT 0,
    leads       BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (campaign_id, day, platform)
);
CREATE INDEX mkt_ad_days_day_idx ON mkt_ad_days (day);

CREATE TABLE mkt_leads (
    id              UUID PRIMARY KEY,
    name            TEXT NOT NULL,
    phone           TEXT,          -- +91…; one lead for one number
    email           TEXT,
    city            TEXT,
    requirement     TEXT,
    budget          NUMERIC(16, 2),
    source          TEXT NOT NULL, -- facebook, instagram, youtube, google, website, whatsapp, referral, walk_in, portal, import, manual
    campaign_id     UUID REFERENCES mkt_campaigns(id) ON DELETE SET NULL,
    answers         JSONB NOT NULL DEFAULT '{}',
    stage           TEXT NOT NULL DEFAULT 'new' CHECK (stage IN ('new', 'contacted', 'qualified', 'site_visit', 'quoted', 'won', 'lost')),
    lost_reason     TEXT,
    deal_value      NUMERIC(16, 2),
    owner           TEXT,          -- a name from settings.team
    language        TEXT NOT NULL DEFAULT 'Hindi',
    enquired_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    consent         BOOLEAN NOT NULL DEFAULT FALSE, -- agreed to calls and messages beyond the enquiry itself
    do_not_contact  BOOLEAN NOT NULL DEFAULT FALSE,
    follow_up_at    TIMESTAMPTZ,
    follow_up_note  TEXT,
    site_visit_at   TIMESTAMPTZ,
    visit_reminded  BOOLEAN NOT NULL DEFAULT FALSE,
    first_contact_at TIMESTAMPTZ,
    last_contact_at TIMESTAMPTZ,
    last_reply_at   TIMESTAMPTZ,   -- last WhatsApp message from the customer
    read_at         TIMESTAMPTZ,
    sequence_step   INT NOT NULL DEFAULT 0,
    welcomed        BOOLEAN NOT NULL DEFAULT FALSE,
    project_id      UUID,
    sample          BOOLEAN NOT NULL DEFAULT FALSE,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX mkt_leads_phone_idx ON mkt_leads (phone) WHERE phone IS NOT NULL;
CREATE INDEX mkt_leads_created_idx ON mkt_leads (created_at DESC);

-- Every enquiry that arrived, also a second one of the same person.
CREATE TABLE mkt_enquiries (
    external_id TEXT PRIMARY KEY,  -- the lead's id at Meta, Google or the website
    lead_id     UUID NOT NULL REFERENCES mkt_leads(id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mkt_activities (
    id         UUID PRIMARY KEY,
    lead_id    UUID NOT NULL REFERENCES mkt_leads(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL,      -- enquiry, note, stage, call, message, follow_up, change
    text       TEXT NOT NULL,
    actor      TEXT,               -- a person's name, or null for the software
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX mkt_activities_lead_idx ON mkt_activities (lead_id, created_at DESC);

CREATE TABLE mkt_calls (
    id             UUID PRIMARY KEY,
    lead_id        UUID NOT NULL REFERENCES mkt_leads(id) ON DELETE CASCADE,
    purpose        TEXT NOT NULL DEFAULT 'enquiry', -- enquiry, follow_up, site_visit
    status         TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'dialing', 'connected', 'no_answer', 'busy', 'failed', 'cancelled')),
    try_no         INT NOT NULL DEFAULT 1,
    due_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at     TIMESTAMPTZ,
    ended_at       TIMESTAMPTZ,
    attempt_id     TEXT,
    interaction_id TEXT,
    hook_key       TEXT NOT NULL,
    seconds        INT,
    transcript     JSONB NOT NULL DEFAULT '[]',
    summary        TEXT,
    outcome        TEXT,           -- interested, site_visit, call_back, not_interested, wrong_number, do_not_call
    details        JSONB NOT NULL DEFAULT '{}',
    reason         TEXT,           -- why it failed or was cancelled
    automatic      BOOLEAN NOT NULL DEFAULT FALSE,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX mkt_calls_lead_idx ON mkt_calls (lead_id, created_at DESC);
CREATE INDEX mkt_calls_open_idx ON mkt_calls (due_at) WHERE status IN ('queued', 'dialing');

CREATE TABLE mkt_templates (
    id         UUID PRIMARY KEY,
    channel    TEXT NOT NULL CHECK (channel IN ('whatsapp', 'ad', 'post', 'video', 'email', 'sms', 'call')),
    moment     TEXT NOT NULL,      -- welcome, follow_up, site_visit, quotation, offer, festival, progress, payment, review, missed_call …
    title      TEXT NOT NULL,
    name       TEXT,               -- WhatsApp's own name for it
    language   TEXT NOT NULL DEFAULT 'en',
    category   TEXT,               -- WhatsApp: MARKETING or UTILITY
    subject    TEXT,               -- email subject, ad headline
    body       TEXT NOT NULL,      -- fields are written {{name}}, {{company}} …
    footer     TEXT,
    buttons    JSONB NOT NULL DEFAULT '[]',
    status     TEXT NOT NULL DEFAULT 'DRAFT',  -- WhatsApp's word for it once submitted
    reason     TEXT,
    remote_id  TEXT,
    starter    TEXT UNIQUE,        -- key of a template that came with the software
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mkt_broadcasts (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL,
    template_id UUID REFERENCES mkt_templates(id) ON DELETE SET NULL,
    extra       TEXT NOT NULL DEFAULT '',
    skipped     INT NOT NULL DEFAULT 0,
    created_by  TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE mkt_messages (
    id           UUID PRIMARY KEY,
    lead_id      UUID NOT NULL REFERENCES mkt_leads(id) ON DELETE CASCADE,
    broadcast_id UUID REFERENCES mkt_broadcasts(id) ON DELETE CASCADE,
    template_id  UUID REFERENCES mkt_templates(id) ON DELETE SET NULL,
    incoming     BOOLEAN NOT NULL,
    text         TEXT NOT NULL,
    fields       JSONB NOT NULL DEFAULT '[]',
    status       TEXT NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'sending', 'sent', 'delivered', 'read', 'failed', 'received')),
    error        TEXT,
    remote_id    TEXT UNIQUE,
    actor        TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX mkt_messages_lead_idx ON mkt_messages (lead_id, created_at);
CREATE INDEX mkt_messages_queue_idx ON mkt_messages (created_at) WHERE status = 'queued';
