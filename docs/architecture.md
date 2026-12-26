# Architecture

The backend is a set of small services behind one gateway. The web app only
ever talks to the gateway, so services can be added, split or moved without
changing the frontend.

```
 browser ── gateway :8080 ─┬─ identity    :8101 ── users
                           ├─ projects    :8102 ── projects, plans, files, estimates, audit_log
                           ├─ cad         :8103    (stores nothing)
                           ├─ pricing     :8104 ── rates
                           ├─ estimation  :8105    (stores nothing)
                           └─ design      :8106    (stores nothing) ── Claude API
```

| Service | Does | Calls |
|---|---|---|
| `gateway` | Session check, routing, CORS, sign-in limit, combined health | identity (every request), then the owner of the path |
| `identity-service` | Sign-in, accounts, passwords | projects (audit) |
| `projects-service` | Projects, plans, uploads, saved BOQ revisions, audit log | cad (reading drawings) |
| `cad-service` | DWG / DXF / PDF → floor plans, room detection | – |
| `pricing-service` | Material catalogue, rates | projects (audit) |
| `estimation-service` | Requirements reference data, structure preview, BOQ, Excel | projects, pricing |
| `design-service` | Turns reference photos and the customer's words into a room design, changes it on request, compares the 3D room with the photos | Claude API (only with `ANTHROPIC_API_KEY`) |

## Rules

1. **One owner per table.** Only the owning service reads or writes it; others
   ask over HTTP. No foreign keys cross services.
2. **Public paths** are under `/api/v1` and need the user's token. **Internal
   paths** are under `/internal`, need `INTERNAL_KEY`, and are never routed by
   the gateway.
3. **Calculation lives in libraries** (`backend/crates`), not in services. A
   service is a thin program that links only the libraries it needs.
4. **No built-in secrets.** A service will not start without `JWT_SECRET` and
   `INTERNAL_KEY`.

All three database-owning services use one PostgreSQL database today and share
`backend/migrations`. Each also accepts its own URL (`PRICING_DATABASE_URL`…).
To really split one off, give it its own migrations folder first.

## Adding a feature

**A new service**

1. Create `backend/services/<name>-service` with `service-kit` as a dependency
   and add it to `members` in `backend/Cargo.toml`.
2. In `main`: `service_kit::init()`, build a `Router`, call
   `service_kit::serve("<name>", "<NAME>_PORT", 81xx, app)`. Health check,
   logging, errors and token checks come with the kit.
3. In `services/gateway/src/main.rs` add it to `Service` and its paths to
   `route`, and add the paths to the routing test.
4. Add it to `scripts/dev.ps1` and `docker-compose.yml`.

Likely next ones: photoreal rendering (long jobs, wants its own queue and a
graphics card) and notifications.

## Room designs

A room design (`RoomDesign` in `crates/geometry/src/design.rs`) is a list of
materials, colours, ceiling, curtains, lights and furniture. It is saved in the
plan (`designs`), drawn by the web app and measured for the BOQ in
`crates/takeoff/src/interiors.rs`. Claude only fills in that list; it never
draws. Only the pictures and the room size are sent to it. A new material or
piece has to be added in three places: `lib/design/room-design.ts` (web app),
`services/design-service/src/words.rs` (what Claude may choose) and the BOQ.

A follow-up request (`/designs/revise`) returns a whole design plus the list of
parts that were changed. The service takes over only those parts (`merge` in
`words.rs`), so a request for green cabinets cannot alter the floor.

Anything the lists do not cover is a custom piece: Claude describes it as simple
parts (box, cylinder, frame, slats and so on) with real sizes, and the web app
finds it a place (`lib/design/arrange-custom.ts`). It is measured by its front
face for the BOQ (`int_custom_piece`). Walls, doors and windows are never changed
by a design; they belong to the 2D plan.

**A new library item (furniture, site item)** needs no new code in the backend:
one line in `crates/takeoff/data/library_items.csv`, and its code and rate in
`crates/pricing/data/catalog.csv` and `sample_rates.csv`. A test fails if one
is missing.

## Run it

Development, from the project folder: `./scripts/dev.ps1`, then `npm run dev`
in `frontend`. Containers: `docker compose up --build`.
