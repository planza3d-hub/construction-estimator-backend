# Hosting on Railway

## Compact deployment (five Railway services)

Production uses Supabase for the application tables. The original Railway
PostgreSQL instance is retained as a point-in-time fallback. It does not
receive new writes after cutover. The storage volume remains on Railway.

### Supabase connection

Use the **session** pooler on port 5432 for both services that connect
to Postgres (`identity` and `projects`). Set `DATABASE_URL` in Railway
with a dedicated login that owns the private `planza` schema. Point both
services at the same URL. Do not put it in the web service or source code.
Keep `planza` out of the Supabase Data API's exposed schemas. Existing
service-specific database URL overrides take precedence, so check those too.

SQLx applies the existing migrations with session-level locks. The shared
database crate verifies the pooler hostname and certificate with Supabase's
public CA and sets the search path on every connection. The marketing service
uses up to four connections because two workers retain advisory locks while
running queries. The other nine pools use up to two connections each, for a
total of 22 per deployment. Update the CA before expiry or provider rotation.
The transaction pooler on 6543 cannot preserve the session used by migrations.

Check authenticated project reads and dashboard statistics after a deployment.
Before reverting to a saved database, reconcile any writes made since the
copy. Keep the same JWT and internal encryption keys.

### Railway service layout

Use this layout for the small workspace. Keep the existing database, upload
volume, and generated secrets across deployments. **Do not apply the full
infrastructure definition to a compact deployment.** It changes the service
and volume layout.

| Service | Source and health check |
|---|---|
| `Postgres` | Original Railway PostgreSQL with a persistent volume, retained during migration |
| `web` | Frontend repository, `Dockerfile`, port 3000, `/login` |
| `gateway` | Backend repository, root `/backend`, `Dockerfile`, port 8080, `/api/v1/health` |
| `identity` | Same root and Dockerfile as gateway, port 8101, `/health` |
| `projects` | Backend repository, root `/backend`, [Dockerfile.compact](../backend/Dockerfile.compact), port 8102, `/health` |

Only `web` needs a public domain. Use the HTTPS origin of that domain for
`NEXT_PUBLIC_SITE_URL`, `PUBLIC_WEB_URL` and `CORS_ORIGINS`. Set
`PUBLIC_API_URL` to that origin followed by `/api/v1`. The web server forwards
requests to `http://gateway.railway.internal:8080` via `API_INTERNAL_URL`.

- Set both `SERVICE` and `PACKAGE` to `gateway` or `identity-service` on their
  respective containers. Use `GATEWAY_BIND_ADDR=[::]`, `BEHIND_PROXY=true`
  on the gateway and `BIND_ADDR=[::]` on identity and projects.
- The gateway routes `IDENTITY_URL` to `http://identity.railway.internal:8101`.
  Point the other 14 service URLs to `http://projects.railway.internal`
  with their individual ports from the table below (8102–8115). Identity
  needs `PROJECTS_URL` and projects needs `IDENTITY_URL`.
- Reference the gateway's `JWT_SECRET` and `INTERNAL_KEY` from both identity
  and projects. Configure `DATABASE_URL` as above. Keep the initial login
  variables on identity. Generate `BUILDER_KEY` on projects.
- Mount one persistent volume at `/app/data` on projects. Its 14 processes
  share `/app/data/files`. Keep one replica. The launcher drops privileges
  after preparing the directory. It restarts each auxiliary worker independently
  with a delay of 2 to 30 seconds. If the primary projects service exits,
  the group shuts down for Railway's on-failure restart. Monitor storage
  before large uploads.
- After an update, verify the deployed commit on each affected service and
  check the **body** of `/api/v1/health`. HTTP 200 alone can mean degraded.
  All 15 checks must be true. Check login and dashboard access as well.

## Full deployment (18 Railway services)

[`.railway/railway.ts`](../.railway/railway.ts) describes PostgreSQL, the gateway,
15 separate backend services, the web app and four upload volumes.

```
visitor ── https ── web :3000 ── private network ── gateway :8080 ─┬─ identity, projects, pricing, marketing, works, documents, visits ── Postgres
                                                                   ├─ projects ── disk "uploaded-files"
                                                                   ├─ visits ── disk "visit-files"
                                                                   └─ cad, estimation, design, planner
```

Only `web` has a public address. The landing page, `/login` and `/dashboard` share
`https://planza3d.com`. Next.js forwards `/api/v1` requests to the private gateway.

| Service | Container recipe | Port | Its own variables |
|---|---|---|---|
| `web` | `Dockerfile` (frontend repository) | 3000 | `API_INTERNAL_URL`, `NEXT_PUBLIC_SITE_URL`, `NEXT_PUBLIC_APP_NAME` (all fixed at build time) |
| `gateway` | `backend/Dockerfile` | 8080 | `BEHIND_PROXY`, `GATEWAY_BIND_ADDR`, `CORS_ORIGINS`; holds `JWT_SECRET` and `INTERNAL_KEY` |
| `identity` | `backend/Dockerfile` | 8101 | `DATABASE_URL`, `ADMIN_EMAIL`, `ADMIN_PASSWORD` |
| `projects` | `backend/Dockerfile` | 8102 | `DATABASE_URL`, `STORAGE_DIR`, `RAILWAY_RUN_UID` |
| `cad` | `backend/Dockerfile.cad` | 8103 | none (the DWG converter is in the container) |
| `pricing` | `backend/Dockerfile` | 8104 | `DATABASE_URL` |
| `estimation` | `backend/Dockerfile` | 8105 | none |
| `design` | `backend/Dockerfile` | 8106 | `ANTHROPIC_API_KEY` (typed in on Railway) |
| `marketing` | `backend/Dockerfile` | 8107 | `DATABASE_URL`, `PUBLIC_API_URL`, `CORS_ORIGINS`, `ANTHROPIC_API_KEY` (typed in on Railway) |
| `works` | `backend/Dockerfile` | 8108 | `DATABASE_URL` |
| `planner` | `backend/Dockerfile` | 8109 | `ANTHROPIC_API_KEY` (typed in on Railway; only for wishes in words) |
| `documents` | `backend/Dockerfile` | 8110 | `DATABASE_URL`, `ANTHROPIC_API_KEY` (typed in on Railway) |
| `visits` | `backend/Dockerfile` | 8111 | `DATABASE_URL`, `STORAGE_DIR`, `RAILWAY_RUN_UID`, `BUILDER_KEY`; `ANTHROPIC_API_KEY` (typed in on Railway, names the rooms) |
| `trends` | `backend/Dockerfile` | 8112 | `PEXELS_API_KEY` (typed in on Railway, optional: more photos of real homes) |
| `support` | `backend/Dockerfile` | 8113 | `DATABASE_URL`, `STORAGE_DIR`, `PUBLIC_WEB_URL`, `RAILWAY_RUN_UID` (WhatsApp and email are connected in the app: Help center > Alerts) |
| `structure` | `backend/Dockerfile` | 8114 | `DATABASE_URL`, `PROJECTS_URL` |
| `permit` | `backend/Dockerfile` | 8115 | `DATABASE_URL`, `PROJECTS_URL`, `STORAGE_DIR`; volume on `/app/data` |

Every backend service also gets `JWT_SECRET`, `INTERNAL_KEY`, `BIND_ADDR`, its
port and the addresses of the others. Railway makes the secrets itself.

## First time

1. Check that the workspace permits 18 services and five volumes in one project.
2. **GitHub access:** in Railway, connect the GitHub account and allow its app to
   read both repositories.
3. **Tools** (Node 22 or newer), in the backend repository:
   ```
   npm install
   npm install -g @railway/cli
   railway login
   railway init --name construction-estimator
   ```
4. Set `ADMIN_EMAIL` at the top of `.railway/railway.ts`.
5. **Look, then create:**
   ```
   railway config plan
   railway config apply
   ```
6. Verify the [production domain](#production-domain) on the web service.
7. **Sign in** with `ADMIN_EMAIL` and the `ADMIN_PASSWORD` shown under the
   `identity` service's Variables. Change it in the app under Settings; the
   variable is only used to create the first admin.
8. **Reading photos and AI writing (optional):** add `ANTHROPIC_API_KEY` to `design`,
   `marketing`, `planner`, `documents` and `visits` > Variables.
9. **Marketing:** redeploy `marketing` once the public address exists, then connect
   the accounts in the app under Marketing > Set up. Instagram pictures work only
   with the public address. For YouTube add `https://planza3d.com/api/v1/hooks/google/callback`
   as redirect address at Google.

Check: `https://planza3d.com/api/v1/health` must say `"status":"ok"` with every
service `true`.

## Property visits: the building machine

Railway has no graphics cards, so `visit-builder` runs elsewhere: on an office PC
or a rented GPU machine (NVIDIA, 8 GB of graphics memory or more). It fetches its
work from the web address, so nothing has to reach it from outside. Copy
`BUILDER_KEY` from the `visits` service; the other variables are in
[architecture.md](architecture.md#property-visits). The machine may be switched off
when no film waits.

## Updates

Use `main` for the frontend and backend repositories. Check the branch and
autodeploy status under each service's Settings. If automatic deployments
are disabled, use **Deploy Latest Commit** for each affected service.
For full deployments only, review `railway config plan` before applying
infrastructure changes. To undo a bad update, open the service on Railway >
Deployments > the previous one > Rollback.

## Production domain

The web service maps `planza3d.com` to internal port 3000. Use the DNS records
shown for this domain in Railway and verify HTTPS before switching traffic.
Check that the public page, sign-in and dashboard stay on that host.
If support alerts already have a saved web address, update it under Help center → Alerts.
The environment variable sets the default for new configurations.

## Good to know

- **Do not run two copies of `projects`:** its disk can belong to one only, and an
  update makes uploads unavailable for a moment.
- **Do not run two copies of `marketing`:** both would do the background work.
- Photos and finished videos of Marketing are stored in Postgres. Finished files leave
  30 days after they are posted; watch the size of the database.
- Changing `INTERNAL_KEY` makes the saved marketing accounts unreadable; connect them again.
- The `DOMAIN` constant also sets the marketing callback base and default support links.
- The gateway counts sign-in attempts in memory, so keep one copy of it.
- `NEXT_PUBLIC_*` and `API_INTERNAL_URL` are built in: redeploy `web` after a change.
- Database and uploads are backed up daily and weekly by Railway. Test a restore
  before relying on it.
