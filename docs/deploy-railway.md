# Hosting on Railway

Everything is described in [`.railway/railway.ts`](../.railway/railway.ts): one
PostgreSQL database, the 14 backend services, the web app and three disks for uploads.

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

1. **Plan:** Hobby or higher. The trial allows 5 services in a project and the
   Free plan 3; this needs 16.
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

Pushing to `main` updates Railway: the backend repository rebuilds the backend
services, the frontend repository rebuilds `web`. For changes to `railway.ts`,
run `plan` and `apply` again. To undo a bad update, open the service on Railway >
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
