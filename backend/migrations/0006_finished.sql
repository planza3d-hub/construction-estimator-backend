-- What a finished house really took, to check the estimate against. Owned by
-- the projects service; not part of the plan, so it never makes a BOQ outdated.
CREATE TABLE finished_figures (
    project_id UUID PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    data       JSONB NOT NULL,
    updated_by UUID,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
