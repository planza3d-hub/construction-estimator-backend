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
                           ├─ design      :8106    (stores nothing) ── Claude API
                           ├─ marketing   :8107 ── mkt_* tables ── Meta, WhatsApp, Google Ads, YouTube, Google AI, Sarvam, Claude API
                           ├─ works       :8108 ── wrk_* tables
                           ├─ planner     :8109    (stores nothing) ── Claude API
                           ├─ documents   :8110 ── doc_* tables ── Claude API
                           ├─ visits      :8111 ── vst_* tables, films and 3D homes ── Claude API
                           │       ↑ asks for work
                           │  visit-builder (no port, wants a graphics card) ── ffmpeg, COLMAP, Brush
                           ├─ trends      :8112 ── two files ── 13 design magazines, Pexels
                           ├─ support     :8113 ── hlp_* tables, attached files ── WhatsApp, a mail server
                           ├─ structure   :8114 ── str_* tables ── projects (plans, requirements, audit)
                           └─ permit      :8115 ── per_* tables, files ── projects (plans, requirements, audit)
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
| `marketing-service` | Ads and their results, leads, WhatsApp chats and templates, AI calls, follow-ups | projects (audit), Meta, Google Ads, Sarvam, Claude API |
| `works-service` | Work after the order: stages, photos, payments, extra work, contractors, quality, the customer page | projects (files, plans for the 3D home, audit) |
| `planner-service` | Plan maker: suggests complete house plans for a plot and a wish list, and changes them on request | Claude API (only for wishes written in words) |
| `documents-service` | Quotations, orders, agreements, bills and letters: papers with versions, numbers, approval, signatures and the link for the other side, letterhead, own templates and clauses, writing and checking with AI | Claude API (only for the assistant) |
| `visits-service` | Property visits: the company's films, the finished 3D homes, rooms and labels, the links for customers, questions, visits together | marketing (a lead), Claude API (only to name the rooms) |
| `trends-service` | Reads the public news feeds of design magazines every 6 hours, measures which colours, materials, rooms and countries they write about, collects links to photos of real homes and sorts them by what they show | the magazines, Pexels (only with `PEXELS_API_KEY`) |
| `support-service` | Help center: requests from people with and without an account, the conversation, the team's inbox, alerts to the owner by WhatsApp and email | WhatsApp (Meta) and a mail server, once an admin connected them; projects (audit) |
| `permit-service` | Building permit: plot and site plan, checks against the rules of the place, kept drawing sets, papers, and what the office answered. Measuring and rules are the crate `permit`; the drawings are made in the browser (`frontend/src/lib/permit`) | projects |
| `structure-service` | Structural design: columns, beams, slabs, stairs and footings from the plans to the Indian codes, live changes by hand, revisions and the engineer's approval. The calculation is the crate `structural`; sheets, report and CAD files are drawn in the browser from its answer | projects |
| `visit-builder` | Turns a film into a 3D home, one after the other. Listens to nobody: it asks visits for work | visits |

## Rules

1. **One owner per table.** Only the owning service reads or writes it; others
   ask over HTTP. No foreign keys cross services.
2. **Public paths** are under `/api/v1` and need the user's token. **Internal
   paths** are under `/internal`, need `INTERNAL_KEY`, and are never routed by
   the gateway. The customer page (`/api/v1/shared/{key}`) and a sent
   document (`/api/v1/paper/{key}`) and a property visit (`/api/v1/tour/{key}`) are the
   only parts of the app without a user token: the key in the link opens one
   project, one paper or one home. A builder on a rented machine uses
   `/api/v1/builder` with `BUILDER_KEY`, which opens nothing else.
3. **Calculation lives in libraries** (`backend/crates`), not in services. A
   service is a thin program that links only the libraries it needs.
4. **No built-in secrets.** A service will not start without `JWT_SECRET` and
   `INTERNAL_KEY`.

All seven database-owning services use one PostgreSQL database today and share
`backend/migrations`. Each also accepts its own URL (`PRICING_DATABASE_URL`…).
To really split one off, give it its own migrations folder first. A service built
before a new migration refuses to start after it: release all seven together.

## Adding a feature

**A new service**

1. Create `backend/services/<name>-service` with `service-kit` as a dependency
   and add it to `members` in `backend/Cargo.toml`.
2. In `main`: `service_kit::init()`, build a `Router`, call
   `service_kit::serve("<name>", "<NAME>_PORT", 81xx, app)`. Health check,
   logging, errors and token checks come with the kit.
3. In `services/gateway/src/main.rs` add it to `Service` and its paths to
   `route`, and add the paths to the routing test.
4. Add it to `scripts/dev.ps1`, `docker-compose.yml` and `.railway/railway.ts`.

Likely next one: notifications.

## Plan maker

- The plans come from `crates/planner`, not from Claude. It tries hundreds of
  layouts in a few seconds and gives out only those that pass its own checks (room sizes,
  daylight, doors, plumbing, stairs, setbacks). Same brief and `seed`: same start of the search.
- Claude only turns the client's own words into settings of the `Brief`.
- Setbacks per place, room sizes and vastu rules are data in that crate, each with
  its source. They are starting values: the local authority decides.
- `FloorPlan.north` says how far north is turned; the compass, the side names and the
  vastu zones all follow from it.
- The form asks for the size of the home right after the plot and suggests three sizes, rooms and parking for it (`homeSizes`, `roomsFor` in `frontend/src/lib/planner.ts`). What the user sets by hand is kept.
- `cargo run --release -p planner --example size -- E` tries many plots facing east, compares the area asked for with the area given, and names rooms that came out far too large.
- `cargo run --release -p planner --example changes -- 30 40 2 3` (width, depth, floors, bedrooms) tries every "bigger" and "move".

## Marketing

- `work.rs` runs the background round: fetch ads and leads, start calls that are
  due, send automatic messages, read call results. Run **one copy** of the service.
- News arrives twice on purpose: at once through `/api/v1/hooks/…` (needs a public
  address) and again by asking. The same lead, message or call is stored once.
- `/api/v1/hooks/…` is the only path besides sign-in and health without a user
  token. Each hook checks its own signature or secret.
- Keys of connected accounts are stored encrypted with `INTERNAL_KEY` (`vault.rs`)
  and never sent to the browser.
- `rules.rs` decides who may be called or messaged and when. Everything that sends
  goes through it; automatic sending is off until an admin turns it on.
- All outside addresses can be replaced (`META_API_URL`, `GOOGLE_ADS_URL`,
  `SARVAM_URL`, …) to test without real accounts.
- **Create (posts and videos).** `director.rs` asks Claude for words, looks and
  scenes; `studio.rs` keeps designs and files and makes AI photos, clips and voices;
  `channels.rs` talks to Facebook, Instagram and YouTube; `publish.rs` is the queue.
- All words on a picture are drawn as real text in the browser
  (`frontend/src/lib/studio/draw.ts`), never by a picture AI. So every script is
  correct and every word can be changed. Fonts: Anek and Noto Serif.
- **Free designs.** `/plan` understands the wish (purpose, sender, everything that
  must be in it) and writes words and ideas. `/compose` (`art.rs`, with the handbook
  and worked examples) places every element. The browser draws it (`art.ts`,
  `effects.ts`), measures contrast, overlaps and cut words (`inspect`), and sends the
  picture and the faults back to be improved (`artist.ts`). One request per scene, so
  none runs into the time limit. If it fails, the ready-made layouts remain.
- Videos are made in the browser: `film.ts` (H.264 and AAC with WebCodecs),
  `mp4.ts` (file format), `sound.ts` (our own music). No video program is needed.
- A post is sent once. Before the step that makes it public, `last_step` is stored;
  if the answer never comes, the post becomes `unsure` and a person decides.
- Instagram fetches pictures itself, so they need `PUBLIC_API_URL`. Videos are sent directly.
- AI photos, clips and voices carry a label, on the picture and at the network.
- `example.rs` holds the sample data shown before anything is connected. Samples are
  never called or messaged and leave with the first real lead or campaign.

## Roles

`crates/auth-token` holds the one table of who may do what (`Role::may(Do::…)`).
A handler starts with `u.require(Do::…)?`; the web app keeps a copy
(`lib/auth.tsx`) only to hide what would be refused. Roles without `SeeCost`
(the site engineer) get no money figures at all, also not inside other answers.

## Works

- Sums are worked out on the server; the browser sends quantities and rates.
- Extra work follows fixed steps: draft, sent, approved or declined, started,
  done. It cannot start before the approval, and an approved price cannot change.
- An approval on the customer page also needs the last 4 digits of the customer's
  phone number. Five wrong tries close it for 15 minutes.
- A payment is due when its stage is finished or its date has come.
- Bills are made from measured work that is not billed yet, once. Paid bills
  cannot be changed or deleted. The app records payments; it moves no money.
- Photos and papers are stored by the projects service. The customer page can open
  only files marked as shown.
- A project with money entered cannot be deleted.
- `lists.json` holds the ready checklists.

## Trends

- **What is measured:** titles and summaries in the magazines' own public feeds
  (`services/trends-service/src/feeds.rs`), counted per topic (`topics.rs`)
  against the days before. Their pictures are not copied: an article is shown as
  a headline with its source and a link.
- **The designs are ours:** each is an ordinary `RoomDesign` or front look in
  `frontend/src/lib/trends/designs.ts`, so it can be put into any plan, copied
  exactly (`useExactCopy`) or listed as a build sheet. Heat is worked out in the
  browser (`heat.ts`) from the counts of the topics a design is tagged with.
- **Floors, ceilings and paints** (`part`) change only that part of a room.
- **Real photos** come from the feeds of about 30 magazines (`collect.rs`), read
  once a day, one request at a time per site, only where `robots.txt` allows it
  (`robots.rs`). A photo is never copied: its address, page, caption and colours
  are kept in `wall.json`, and the browser loads it from its own site with the
  source beside it. A vision model (OpenAI CLIP, MIT; 345 MB, fetched once into
  `STORAGE_DIR/trends`, loaded only while collecting) decides which room it
  shows, drops portraits, products and building sites, and finds similar ones
  (`eye.rs`). What it looks for is in `words.json`; run `tools/words.py` and `tools/fit.py` after a
  change. `TRENDS_VISION=off` sorts by captions instead.
- **From photo to property**: the nearest of our own designs is built in the
  colours of the photo (`frontend/src/lib/trends/looks.ts`); with a Claude key
  the photo is also attached in the studio.
- **Pictures of our designs** in `frontend/public/trends` are made with the app's own Real photo.
  A new design needs `<id>-640.webp`, `-1280` and `-1920`.
- **No prices** are shown there on purpose: they depend on the place and the maker.
- A new floor needs a line in the enum `FlooringMaterial`, `norms`,
  `pricing/data`, `takeoff/src/finishes.rs`, `design-service/src/words.rs` and
  `plan3d/floor-patterns.ts`; tests fail when one is missing.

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

## Documents

A paper is stored as the JSON of its editor (`data`: content, page, fields). The
web app draws it in three places from the same parts: the editor, the small
pictures and the page behind the link (`frontend/src/components/documents`). Page
breaks are measured in the browser, so PDF and print are what one sees. Word files
are written and read in the browser too (`src/lib/documents/docx-*.ts`), without
an outside service. Sums, taxes and amounts in words are worked out by code
(`smart.ts`), never by the assistant. The assistant only suggests: a change goes
on the paper when the user takes it. Bank details never reach it.

A number is given when a paper is finished, in the same transaction, so none is
missing or used twice. After that the text is locked; opening it again makes a new
revision. A paper the other side has signed cannot be opened again.

## Property visits

A film of the real house becomes a cloud of a million or more small soft blobs of
colour ("Gaussian splats") that can be looked at from any side. `visit-builder`:

1. picks the sharpest pictures of the film (ffmpeg),
2. works out where the camera stood in each (COLMAP). Places the film does not
   join become parts of their own, linked by "doors" in the viewer,
3. sets the home upright and to size. The size comes from the height a phone is
   held at; one measured length in the app corrects it,
4. trains the blobs on the graphics card (Brush) and packs them (`.spz`).
5. keeps the film's own pictures in two sizes (`s-`, `l-….jpg`) and works out from
   the blobs how far away everything in each picture is (`d-….deep`).

What the visitor sees are those pictures, bent into 3D by their distances
(`photos.ts`): sharp as the film. The blobs only fill what no picture reaches.
Whoever stands still glides the last bit to where the picture was taken. Homes
built before this have no pictures: they show the blobs alone until built again.

The browser draws them with Spark on three.js (`frontend/src/components/visits`).
A visitor can go only where the film went, because nothing else was seen.

Films come in pieces and go on after a broken connection. A job is held by a sign
of life every few seconds; after three silent minutes it goes back into the queue.

**Building on a rented machine.** Only the builder needs a graphics card. Set
`BUILDER_KEY` (32 characters or more) on `visits`, and on the rented machine:
`BUILDER_KEY`, `VISITS_URL=https://<web address>`, `COLMAP`, `BRUSH`, `FFMPEG`,
`FFPROBE`, `BUILDER_DIR`. It never gets the database, `INTERNAL_KEY` or `JWT_SECRET`,
and opens no port. More than one builder can work at the same time.

## Help center

- **Who sees what.** A person sees only their own requests. Every admin is in
  the team: sees all, answers, writes internal notes (never sent to the person
  or in an alert). Without an account a request is opened by the secret key in
  its link, `/support/{key}`; the open form takes 8 requests per 10 minutes
  from one address.
- **Alerts** are written into `hlp_alerts` in the same transaction as the
  message and sent afterwards by a loop in the service, so a slow mail server
  never holds up the person. A failed one is tried again after 1, 5, 30, 120
  and 480 minutes when that can help. While a channel is not connected they are
  kept as `held` and shown under Help center > Alerts; "Send now" sends one.
- **WhatsApp** lets a business write first only with an approved text. On
  connecting, the service hands in `help_request_alert` by itself; alerts wait
  until Meta approves it. **Email** goes by SMTP, always encrypted.
- Token and password are encrypted with `INTERNAL_KEY`, never sent to the
  browser. After a change of that key both must be connected again.
- The app notes the page, browser and the last failed requests in the tab and
  sends them only along with a request (`frontend/src/lib/help/trail.ts`).
- Guides are plain text in `frontend/src/lib/help/guides.ts`. They quote the
  labels on the screens: change both together.
