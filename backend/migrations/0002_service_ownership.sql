-- Each table now belongs to exactly one service:
--   identity-service → users
--   projects-service → projects, plans, files, estimates, audit_log
--   pricing-service  → rates
-- Foreign keys that crossed those borders are dropped (the user ids stay), so
-- a service's tables can later move to their own database. No data changes.
ALTER TABLE projects  DROP CONSTRAINT IF EXISTS projects_created_by_fkey;
ALTER TABLE files     DROP CONSTRAINT IF EXISTS files_uploaded_by_fkey;
ALTER TABLE estimates DROP CONSTRAINT IF EXISTS estimates_created_by_fkey;
ALTER TABLE rates     DROP CONSTRAINT IF EXISTS rates_updated_by_fkey;
ALTER TABLE audit_log DROP CONSTRAINT IF EXISTS audit_log_actor_fkey;
