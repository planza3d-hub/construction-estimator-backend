# Frontend (web app)

Next.js 16 (App Router, TypeScript strict) single-page-style client for the estimator API described in [`docs/api.md`](../api.md). Every screen is a client component that talks to the Rust backend directly from the browser; there is no Next.js API layer or server-side data fetching.

## Run it

```bash
cd frontend
cp .env.example .env.local   # optional – defaults work for local dev
npm install
npm run dev                  # http://localhost:3000
```

Other scripts:

| Command | What it does |
|---|---|
| `npm run build` | Production build (also type-checks) |
| `npm start` | Serve the production build (port 3000) |
| `npm run lint` | ESLint (flat config, `eslint-config-next` incl. react-hooks v7 rules) |
| `npx tsc --noEmit` | Type-check only |

Start the backend first: `./scripts/dev.ps1` from the project root runs the gateway and all services. The web app only talks to the gateway ([`docs/architecture.md`](../architecture.md)), which must allow CORS from the frontend origin (e.g. `http://localhost:3000`) for `Authorization` and `Content-Type` headers, and expose `Content-Disposition` if it wants to suggest export filenames (the frontend names files itself, so this is optional).

Dev login (from the API seed): `ADMIN_EMAIL` / `ADMIN_PASSWORD` from `backend/.env`.

## Environment variables

| Variable | Default | Purpose |
|---|---|---|
| `NEXT_PUBLIC_API_URL` | `http://localhost:8080/api/v1` | Base URL of the API, no trailing slash |
| `NEXT_PUBLIC_APP_NAME` | `Planza3D` | Product name on the public page, in the sidebar, login screen and page titles |

Both are inlined at build time (`NEXT_PUBLIC_*`), so rebuild after changing them.

## Stack

Tailwind CSS v4 (tokens in `src/app/globals.css`), hand-written shadcn-style components on Radix (`radix-ui`), lucide-react icons, @tanstack/react-query, react-hook-form + zod v4, recharts, sonner toasts, next-themes (light/dark/system), cmdk (command palette and comboboxes). Fonts: Geist / Geist Mono via `next/font`.

## Structure

```
src/
  app/
    layout.tsx               root: fonts, <Providers>
    providers.tsx            theme, react-query, auth, tooltip, toaster
    login/page.tsx           split-screen sign in
    (app)/layout.tsx         auth-guarded shell (Suspense → AppShell)
    (app)/page.tsx           dashboard
    (app)/projects/page.tsx  list (table/cards), filters, create dialog (?new=1)
    (app)/projects/[id]/
      layout.tsx             project header + tabs (hidden for the plan editor route)
      page.tsx               Overview
      requirements/page.tsx  intake wizard (?step=1..9)
      plans/page.tsx         plans list, import/underlay/blank
      plans/[planId]/page.tsx  full-height CAD editor
      estimate/page.tsx      estimate workspace (?rev=<estimate_id>)
      progress/ payments/ changes/ contractors/ quality/ customer/  the work after the order
      estimate/compare/page.tsx  revision compare (?a=&b=)
    (app)/rates/page.tsx     rates admin grid
    (app)/norms/page.tsx     read-only norms book
    (app)/marketing/         overview, leads, ads, calls, whatsapp, templates, setup
    (app)/sites/page.tsx     every running site
    customer/[key]/page.tsx  the customer's page, no sign-in
    report/                  papers to print: BOQ, work order and bill, handover
    (app)/settings/page.tsx  profile, theme, API status, users (admin)
  components/
    ui/        primitives: button, input, select, combobox, dialog, sheet, tabs, table, accordion, …
    layout/    app shell, sidebar, top bar, command search (Ctrl/⌘+K), theme toggle, user menu
    common/    status/confidence badges, issue list, stat card, page header, logo
    project/   project header/actions, tabs, overview, rename dialog
    projects/  projects table, project card, create dialog
    wizard/    intake wizard, stepper, form fields, steps/*
    plans/     plans list, add-plan dialog, DXF import report, thumbnails
    editor/    SVG plan editor (reducer, viewport, interactions, layers, panels)
    estimate/  KPIs, cost composition, breakdown chart, material table, BOQ, derivation sheet, compare
    marketing/ lead board and panel, chats, calls, ads, templates, setup
    works/     pages of a site, customer page, papers
    rates/ norms/ settings/ auth/
  hooks/
    queries.ts       react-query hooks for every resource
    use-export.ts    authenticated Excel download
  lib/
    types.ts         TypeScript mirror of docs/api.md
    api.ts           fetch client, ApiError, token storage, endpoint map
    query-keys.ts    react-query key factory
    auth.tsx         AuthProvider / useAuth
    format.ts        ₹ Indian formatting (₹12,34,567 · ₹1.23 Cr · ₹45.6 L), units, m²↔sqft, dates
    geometry.ts      pure plan geometry (wall polygons, snapping, areas, hit tests)
    works/           types, calls, hooks and words of the site pages
    intake.ts        blank intake, zod schema, field labels, issue→field/step mapping
    utils.ts         cn(), APP_NAME, ids, humanize, downloadBlob
```

## Pages

| Route | Highlights |
|---|---|
| `/login` | POST `/auth/login`; honours `?next=`; redirects away if already signed in |
| `/` | Public page, no sign-in |
| `/dashboard` | KPIs (projects, estimated this month, total value, weighted avg ₹/sqft), recent projects, "New estimate" CTA |
| `/projects` | Search, status chips with counts, city filter, sortable table or card grid; create dialog → wizard |
| `/projects/[id]` | Overview: requirement facts, plans, latest estimate, server checks (POST `/intake/validate`, click → wizard step) |
| `…/requirements` | 8-step wizard + review. Options from `/intake/options`; location resolve card with per-value override; recommended defaults per subtype; mm in UI ↔ m in API; zod validation; server issues mapped to fields via `issue.field`; 2.5 s debounced autosave, Save button, Ctrl+S, unsaved-changes guard |
| `…/plans` | Ordered plans (drag or Alt+↑/↓ to reorder → PUT `/plans/order`), "applies to N storeys", DXF import with report + unit override/re-import, image underlay, blank plan |
| `…/plans/[planId]` | SVG CAD editor: pan (space+drag, middle mouse, drag empty space), wheel zoom, fit (F), Y-up world; tools V/W/D/N/C/R/K, Del, Ctrl+Z/Y, Ctrl+S; snapping (endpoints, 0.05 m grid, Shift = orthogonal); properties panel; Detect rooms; Analyze (metrics + issues, click to select); underlay opacity + calibration; status bar |
| `…/estimate` | Revision selector, generate with optional label + staged progress, KPIs, cost-composition bar, breakdown by work head / floor (chart or table), material summary (search, category, sort, expandable work-head breakdown, purchase unit, confidence), BOQ accordion with derivation side sheet, missing-rate and issue callouts, Excel export |
| `…/estimate/compare` | Two revision pickers, total/₹ per sqft deltas, per-material quantity & amount deltas, "changed only" filter |
| `/rates` | State/city/source scope, search/category, inline edit of rate and effective date, sticky save bar (optionally save as city/state override) → PUT `/rates`; sample-rate banner; CSV import with row errors; CSV export |
| `/norms` | Generic JSON renderer: sections as cards with a sticky index; arrays of flat objects as tables |
| `/settings` | Profile (GET `/auth/me`), theme, API health, team list + add user (admins) |

## State management

- **Server state:** react-query only. Keys live in `lib/query-keys.ts` (`["projects","detail",id,…]` prefixes allow broad invalidation). Reference data (locations, options, norms) is cached for a day; estimates are immutable (`staleTime: Infinity`). Mutations update the cache directly where the response carries the new entity (project patch is optimistic with rollback; plan reorder is optimistic).
- **Auth:** JWT + user in `localStorage` (`ce.token`, `ce.user`). `api.ts` adds `Authorization: Bearer`; any 401 clears the token and navigates to `/login?next=<current path>` through a router handler registered by `AuthProvider`.
- **Errors:** non-2xx responses become `ApiError { status, code, message, details }` parsed from `{ error: { code, message, details } }`; network failures are `status 0`. Every screen renders loading skeletons, empty states with a CTA, and error states with retry.
- **Wizard:** react-hook-form holds the draft; zod validates; server issues from PUT `/projects/{id}/intake` are kept in context and shown inline by dotted path.
- **Editor:** a pure reducer (`editor-reducer.ts`) holds the plan, selection, tool and undo/redo history; viewport and pointer handling are separate hooks; geometry is in `lib/geometry.ts`.
- **UI prefs:** theme (next-themes), sidebar collapsed state and projects view mode in `localStorage`.

## Conventions

- Money from the API is a decimal string; it is only converted to `number` for display/aggregation (`toNumber`). Display uses Indian grouping (`formatINR`) or compact lakh/crore (`formatINRCompact`).
- Areas show m² with sqft alongside (1 m² = 10.7639 sqft). Units are normalised for display by `unitLabel` (`bag`→Bags, `mt`→MT, `nos`→Nos, `m3`→m³, `brass`→Brass).
- Charts follow one palette (CSS vars `--series-1..4`, validated for colour-blind separation in light and dark) and always offer a table view.
- Dynamic routes are client components using `useParams()`; the authenticated shell sits inside `<Suspense>` as required by Cache Components.

## API assumptions to confirm with the backend

1. `RateUpsert` is not defined in the contract; the frontend sends `{ code, state_code, city, unit, rate, effective_from, source }` (same columns as the CSV import), `rate` as a 2-dp string and `effective_from` as `YYYY-MM-DD`.
2. `ProjectSummary` has no area or ₹/sqft, so the dashboard's "Avg cost per sqft" fetches `GET /projects/{id}` for up to 12 most recently estimated projects. A `latest_cost_per_sqft` / `latest_built_up_area_sqft` field (or a dashboard endpoint) would remove those calls. "Estimated this month" counts projects whose `latest_estimate_at` is in the current month.
3. `POST /projects/{id}/plans` for a blank plan is sent with `id: ""` and `source.kind: "manual"`; the backend should assign the id.
4. DXF re-import with a unit override deletes the previously imported plan, then imports again with `unit` set (the import endpoint always creates a new plan).
5. Underlay `origin` is treated as the world position of the image's top-left pixel, image rows running down (−Y). `GET /files/{id}` must return a browser-decodable image (PDF pages rasterised server-side).
6. `null` means "auto / default" for: `location.seismic_zone|wind_speed|coastal|exposure`, `materials.grades.*`, `materials.*_masonry.unit`, finish material choices, `structure.beam_width`, `cost.rate_date`, `property.units`, `building.declared_built_up_area`. New openings/walls send `height`/`sill` as `null`.
7. `materials.*_masonry.size_mm` is `[length, width, height]` in mm or `null`. `finishes.flooring` keys are `room_kind` values; `false_ceiling_rooms` holds `room_kind` values. Mortar/plaster ratios are N in 1:N. SBC in kN/m², wind speed in m/s, `rate_date` as `YYYY-MM-DD`.
8. Wizard behaviour keyed on option *values*: aluminium formwork is detected by `alumin|mivan|monolithic|tunnel` (shows `rcc_wall_thickness`), pile fields by `pile`, raft fields by `raft|mat`.
9. Server validation issues may also arrive on a 4xx from PUT `/projects/{id}/intake` inside `error.details` (either `Issue[]` or `{ issues: Issue[] }`); both are displayed.
10. Analyze issues select an element when `issue.field` contains its id (e.g. `walls.w12.thickness`) or `walls[3]`-style index; otherwise ids in `message`/`code` are matched. `FloorMetrics.openings` is ignored (shape unspecified).
11. `Estimate.by_work_head[].title` may be empty; the UI falls back to built-in titles for the documented work heads.

## Saving plans

- Every plan save goes through `api.plans.update`. Saves of one plan run in order, and the plan's `version` is sent along so another person's work is never overwritten silently.
- When a save fails, the drawing is kept in the browser (`lib/plan-drafts.ts`) and `components/editor/save-problem.tsx` shows what to do: retry, keep mine / theirs / both, or save as a new floor. A kept drawing is offered again the next time the floor is opened.
- The estimate page shows a notice with "Calculate again" when the project changed after the latest BOQ (`lib/estimate-status.ts`).

An open floor also looks for changes made elsewhere (on returning to the tab and every 30 seconds). Without unsaved work it shows the newer version; otherwise saving asks which one to keep.

## Walkthrough

- Movement, route finding and the guided tour live in `components/design/walkthrough.tsx`; the on-screen controls in `walk-hud.tsx`; the two talk through `walk-nav.ts`.
- Rooms without furniture show samples while walking (`lib/design/auto-furnish.ts`). They are never saved and never reach the BOQ. Unnamed rooms stay empty.
- The view is redrawn only when the camera moves or `scene.userData.redraw` is set (`components/plan3d/realism.tsx`).
- The toolbar, room bar, room box, map and arrow buttons stay in sight; the user asked for them back after a version that hid them. The room box and the map can be folded, and the bars stay beside the concept panel.
- Light never switches at once. `RoomProbe` (`room-interior.tsx`) keeps the reflected light of six rooms, photographs the rooms around you while the view stands still (one side at a time, waiting for the graphics card), and `plan3d/light-fade.ts` blends from one to the next. `RoomLights` fades a lamp out before it moves to another room. Ask for shadows with `wantShadows(scene, lamp?)`, never through `gl.shadowMap`.
- New materials need shaders and pictures on the graphics card. Whoever adds some sets `scene.userData.prepare = true`; the last picture then stays (with "Preparing the 3D view…") until they are ready. Without it the page freezes about a second per shader.
- Shapes are joined into one mesh per material (`merge.ts`). Furniture of identical storeys is joined once (`SharedMerged`).

## Room design

- `components/design/design-panel.tsx` is the panel, `lib/design/reference-pictures.ts` prepares photos and picks the clearest video frames in the browser, `lib/design/room-design.ts` applies a design to a plan.
- A design being tried is a draft in `building-3d.tsx`; the plan changes only on "Keep this design". Pictures are kept with the project on that step.
- `room-interior.tsx` and `components/plan3d/room-surfaces.ts` draw it. Scanned materials and models are in `public/library` (Poly Haven and ambientCG, CC0), fetched by `scripts/fetch-library.py`.
- Looks and choices depend on the room: `groupOf` in `room-design.ts` gives living, bedroom or entry, and each look or item lists the groups it is for. `lib/design/auto-furnish.ts` places the furniture (`arrangeBedroom`, `arrangeEntry`).
- `public/library/materials/marble_white/veined.jpg` was painted from the scanned marble; `fetch-library.py` does not make it, so keep it when refreshing the library.
- `stone_sheet` is our own picture, made by `scripts/paint-stone-sheet.py`. Plants (`components/plan3d/greenery.ts`) are modelled leaf by leaf.
- **Room concepts** (`/concepts`, `app/(app)/concepts`) lists the rooms of a home and opens the 3D walkthrough in one of them with the panel open (`/design/<project>?concept=<room>`). A concept starts from pictures, words or a look; every further request makes a new version, and older ones stay one click away.
- With a Claude key, pictures and requests go to `POST /designs/read` and `/designs/revise`. Without one, `lib/design/wish-reader.ts` understands simple English requests about parts, colours and materials in the browser, free of charge. It must do nothing and say so rather than guess ("everything except …"). A new material or piece needs its words there too.
- Kitchens: `lib/design/arrange-kitchen.ts` places the units on the real walls (sink at a window, hob on solid wall), `components/plan3d/kitchen3d.ts` draws them. Row heights there and in `crates/takeoff/src/interiors.rs` must agree.
- Wall storage: `lib/design/arrange-storage.ts`. Pieces made to a wish and furniture that is moved, turned or resized: `lib/design/arrange-custom.ts`; `components/plan3d/built-ins.ts` draws both. If a piece fits only by standing closer than usual to a door, `applyDesign` reports it in `tight`; if it fits nowhere, in `left`. The panel shows both.
- Every room can be designed except ducts, lifts and staircases. Bathrooms, dining rooms, balconies and the like belong to the group `other`; their usual pieces are given to Claude as models (`usualPieces` in `auto-furnish.ts`).
- The niche behind the television (feature style `arch`) has its sizes in `NICHE` (`room-surfaces.ts`); the BOQ uses the same in `crates/takeoff/src/interiors.rs`.

## Public page

- The site opens on the public page, `/` (`app/page.tsx`, `components/welcome`); it needs no sign-in. The signed-in home is `/dashboard`, and `/welcome` forwards to `/`. The product name comes from `NEXT_PUBLIC_APP_NAME`. Its pictures are illustrative architecture photography, listed with their authors in `components/welcome/photos.ts`.
- The pictures are WebP files in `public/welcome/4k`, 960 to 3840 px wide, from Unsplash (free licence). Browsers keep them for 30 days, so a changed picture needs a new folder or name.
- The floor plan section is `plan.tsx`: walls are drawn from measurements, `plan-line.svg` is the furniture, `plan-*.webp` the furnished plan, and `plan/` (phones: `plan-s/`) the 72 pictures of the home standing up. All come from one Blender scene of an example home; a new plan needs all of them remade together.
- The BOQ on the page is `sample-boq.json`, from one calculation with sample rates; replace it and `TOTAL` in `boq.tsx` together.
- Motion is off when the visitor's system asks for reduced motion. Do not animate opacity on `.cube`: it flattens the 360° room.

## Test build next to the running app

`NEXT_DIST_DIR=.next-test npx next build`, then `NEXT_DIST_DIR=.next-test npx next start -p 3100`. The build adds the folder to `tsconfig.json`; undo that and delete `.next-test` afterwards.
