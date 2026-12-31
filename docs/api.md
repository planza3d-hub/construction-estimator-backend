# API Contract – v1

Base URL: `http://localhost:8080/api/v1` (the gateway; see [architecture.md](architecture.md) for the services behind it) · JSON everywhere (snake_case) · Auth: `Authorization: Bearer <jwt>` on every route except `/auth/login`, `/health`, `/hooks/…`, `/shared/…`, `/paper/…`, `/tour/…` and `/builder/…` (own key).

Errors: HTTP 4xx/5xx with body `{ "error": { "code": "string", "message": "string", "details": any|null } }`.

Lengths are **metres**, areas **m²**, volumes **m³**, money is a **string decimal** in INR (e.g. `"1234567.50"`).

---

## Auth (identity service)

| Method | Path | Body | Response |
|---|---|---|---|
| POST | `/auth/login` | `{ email, password }` | `{ token, user: User }` |
| GET | `/auth/me` | – | `User` |
| GET | `/users` (admin) | – | `User[]` |
| POST | `/users` (admin) | `{ email, name, password, role }` | `User` |
| PATCH | `/users/{id}` (admin) | `{ role?, active?, password? }` | `User` |
| PUT | `/auth/password` | `{ current, new }` | 204 |

`User = { id, email, name, role: "admin" | "estimator" | "site_engineer" | "purchase" | "accounts" | "sales" | "viewer", active: bool, created_at }`

Development seed user: `ADMIN_EMAIL` / `ADMIN_PASSWORD` from `backend/.env` (change on first deploy).

## Reference data

| Method | Path | Response |
|---|---|---|
| GET | `/health` | `{ status: "ok"|"degraded", version, services: { [name]: bool } }` |
| GET | `/locations` | `{ version, reviewed, notes, states: State[] }` |
| GET | `/locations/resolve?state=MH&city=Pune` | `{ site: SiteContext, exact_match: bool }` |
| GET | `/intake/options` | choice lists – see below |
| GET | `/intake/defaults?subtype=apartment_mid_rise` | `ProjectIntake` pre-filled for the property type |
| POST | `/intake/validate` | body `{ intake, plans? }` → `Issue[]` |
| GET | `/norms` | the active norms book (coefficients, catalogue) |

`State = { code, name, kind: "state"|"union_territory", sand_unit: "m3"|"brass"|"cft"|"tonne", common_masonry: string[], cities: City[] }`
`City = { name, district, seismic_zone: 2..5, wind_speed: number, coastal: bool }`
`SiteContext = { state_code, state_name, city, seismic_zone, wind_speed, coastal, sand_unit, common_masonry, data_reviewed }`

`/intake/options` returns an object; every key holds `[{ value, label }]` (property_subtype items also have `category`):
`site_setting, exposure, property_category, property_subtype, structural_system, soil_type, foundation_type, concrete_supply, cement_type, concrete_grade, steel_grade, masonry_unit, sand_type, waterproofing, finish_package, flooring_material, interior_paint, exterior_paint, door_frame, door_shutter, window_material, rate_source, room_kind`.

`Issue = { severity: "info"|"warning"|"error", code, message, field?: string }` – `field` is a dotted intake path such as `building.typical_floor_height`.

## ProjectIntake (wizard payload)

```jsonc
{
  "location":  { "state_code": "MH", "city": "Pune", "district": null, "pincode": "411001",
                 "site_setting": "urban", "seismic_zone": null, "wind_speed": null, "coastal": null, "exposure": null },
  "property":  { "category": "residential", "subtype": "apartment_low_rise", "units": 20 },
  "building":  { "floors_above_ground": 5, "basements": 0, "stilt_parking": true,
                 "ground_floor_height": 3.0, "typical_floor_height": 3.0, "basement_height": 3.3,
                 "plinth_height": 0.45, "parapet_height": 1.0, "lifts": 1, "declared_built_up_area": null },
  "structure": { "system": "rcc_frame", "soil": "medium", "soil_report_available": false,
                 "safe_bearing_capacity": null, "foundation": "isolated", "foundation_depth": 1.5,
                 "structural_drawings_available": false, "slab_thickness": 0.125, "beam_depth": 0.45,
                 "beam_width": null, "column_width": 0.23, "column_depth": 0.45,
                 "plinth_beam_width": 0.23, "plinth_beam_depth": 0.35, "lintel_depth": 0.15, "lintel_bearing": 0.15,
                 "provide_sunshades": true, "sunshade_projection": 0.6,
                 "pile_diameter": 0.5, "pile_depth": 12, "piles_per_column": 2, "raft_thickness": 0.6, "rcc_wall_thickness": 0.15 },
  "materials": { "concrete_supply": "ready_mix", "cement_type": "opc53",
                 "grades": { "pcc": "m10", "footing": "m25", "column": "m25", "beam": "m25", "slab": "m25", "lintel": "m20" },
                 "steel_grade": "fe500_d",
                 "external_masonry": { "unit": "red_clay_brick", "size_mm": null },
                 "internal_masonry": { "unit": "red_clay_brick", "size_mm": null },
                 "partition_masonry": { "unit": "red_clay_brick", "size_mm": null },
                 "mortar_ratio": 6, "sand_type": "m_sand",
                 "plaster": { "internal_mm": 12, "internal_ratio": 6, "external_mm": 20, "external_ratio": 4,
                              "ceiling_mm": 6, "ceiling_ratio": 3, "gypsum_internal": false },
                 "waterproofing": "cementitious", "anti_termite_treatment": true },
  "finishes":  { "package": "standard", "flooring": { "bedroom": "wooden" }, "skirting_height": 0.1,
                 "toilet_dado_height": 2.1, "kitchen_dado_height": 0.6,
                 "interior_paint": null, "exterior_paint": null, "door_frame": null, "door_shutter": null,
                 "window_material": null, "window_grills": true, "false_ceiling_rooms": [], "kitchen_platform_length": 3.0 },
  "openings":  { "door_height": 2.1, "window_height": 1.2, "window_sill": 0.9,
                 "ventilator_height": 0.45, "ventilator_sill": 1.8,
                 "schedule": [ { "tag": "D1", "width": 1.0, "height": 2.1, "sill": 0 } ] },
  "services":  { "electrical": true, "plumbing": true, "fire_fighting": false, "hvac": false, "external_development": false, "interiors": true },
  "cost":      { "rate_source": "company_rates", "rate_date": null, "escalation_pct_per_year": 0,
                 "months_to_construction_midpoint": 0, "include_gst": true, "include_transport": true,
                 "contingency_pct": 3, "wastage_overrides": {} }
}
```
Note on enum spellings (serde snake_case): `m7_5, m10 … m40`, `fe500, fe500_d, fe550_d`, `opc43, opc53, ppc, psc`, `m_sand, river_sand`, `vitrified600, vitrified800`. Always take values from `/intake/options` rather than hard-coding.

## FloorPlan (geometry)

```jsonc
{
  "id": "plan_…", "name": "Typical floor", "levels": 4,
  "walls":    [ { "id": "w1", "start": {"x":0,"y":0}, "end": {"x":10,"y":0}, "thickness": 0.23,
                  "kind": "external"|"internal"|"partition", "height": null } ],
  "openings": [ { "id": "o1", "wall_id": "w1", "kind": "door"|"window"|"ventilator"|"sliding_door"|"opening",
                  "tag": "D1", "position": 2.5, "width": 1.0, "height": null, "sill": null } ],
  "rooms":    [ { "id": "r1", "name": "Bedroom 1", "kind": "bedroom", "polygon": [{"x":0.1,"y":0.1}, …] } ],
  "columns":  [ { "id": "c1", "center": {"x":0,"y":0}, "width": 0.23, "depth": 0.45 } ],
  "staircases": 1,
  "source":   { "kind": "dxf"|"dwg"|"pdf"|"image"|"manual", "file_id": "…", "file_name": "…", "detected_unit": "mm" },
  "underlay": { "file_id": "…", "metres_per_pixel": 0.01, "origin": {"x":0,"y":0}, "opacity": 0.5 },
  "north":    90   // degrees from the top of the drawing to north, clockwise; left out when not known
}
```
Plan coordinates: metres, Y axis points **up** (CAD convention) – the editor must flip Y for screen. `position` = distance from wall start to opening centre.

## Projects (projects service)

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/projects` | – | `ProjectSummary[]` |
| POST | `/projects` | `{ name, client_name?, intake? }` | `Project` |
| GET | `/projects/{id}` | – | `Project` |
| PATCH | `/projects/{id}` | `{ name?, client_name?, status? }` | `Project` |
| DELETE | `/projects/{id}` | – | 204 |
| PUT | `/projects/{id}/intake` | `ProjectIntake` | `{ project: Project, issues: Issue[] }` |
| GET | `/projects/{id}/plans` | – | `FloorPlan[]` (ordered bottom→top), each with `version` |
| POST | `/projects/{id}/plans` | `FloorPlan` (manual / empty) | `FloorPlan` |
| POST | `/projects/{id}/plans/import` | multipart: `file` (.dwg / .dxf / .pdf), `name`, `levels`, `unit?` (`mm`/`cm`/`m`/`in`/`ft`, overrides auto-detect) | `{ plan: FloorPlan, report: ImportReport }` |
| POST | `/projects/{id}/plans/underlay` | multipart `file` (png/jpg/pdf page image), `name`, `levels` | `FloorPlan` with `underlay` set, no walls |
| PUT | `/projects/{id}/plans/{plan_id}?version=` | `FloorPlan` | `FloorPlan` with its new `version`. 409 `changed` when `version` is given and someone else saved the plan since. Without `version` the plan is overwritten. |
| DELETE | `/projects/{id}/plans/{plan_id}` | – | 204 |
| PUT | `/projects/{id}/plans/order` | `{ plan_ids: string[] }` | `FloorPlan[]` |
| POST | `/geometry/detect-rooms` | `{ plan: FloorPlan }` | `{ rooms: Room[] }` |
| POST | `/geometry/analyze` | `{ plan: FloorPlan }` | `{ metrics: FloorMetrics, issues: Issue[] }` |
| GET | `/files/{file_id}` | – | raw file (underlay images) |

`Project = { id, name, client_name, status: "draft"|"in_review"|"approved"|"archived", intake: ProjectIntake, created_by, created_at, updated_at, latest_estimate: EstimateSummary|null }`
`ProjectSummary = { id, name, client_name, status, city, state_code, subtype, floors, updated_at, latest_total: string|null, latest_estimate_at: string|null }`
`ImportReport = { detected_unit, scale_to_m, walls, openings, rooms, columns, layers: { name, entities, role: "wall"|"door"|"window"|"column"|"room"|"text"|"ignored" }[], issues: Issue[] }`
`FloorMetrics = { walls: {id, kind, thickness, gross_length, net_length, deductions:{reason,length}[]}[], rooms: {id,name,kind,area,perimeter,opening_ids}[], carpet_area, wall_footprint_area, built_up_area, external_centerline, external_face_length, envelope_closed, external_thickness, openings: … }`

## Estimates (estimation + pricing + reporting services)

| Method | Path | Body | Response |
|---|---|---|---|
| POST | `/projects/{id}/estimates` | `{ label? }` | `Estimate` (computed from saved intake + plans, stored as new revision) |
| GET | `/projects/{id}/estimates` | – | `EstimateSummary[]` (newest first) |
| GET | `/estimates/{estimate_id}` | – | `Estimate` |
| GET | `/estimates/{estimate_id}/export.xlsx` | – | Excel BOQ (binary) |
| GET | `/estimates/compare?a={id}&b={id}` | – | `{ a: EstimateSummary, b: EstimateSummary, materials: { code, name, unit, qty_a, qty_b, amount_a, amount_b }[] }` |
| POST | `/estimate/preview` | `{ intake, plans }` | `Estimate` (not saved – live preview in editor) |

```jsonc
Estimate = {
  "id": "…", "project_id": "…", "revision": 3, "label": "After client changes", "created_at": "…",
  "site": SiteContext, "basis": { /* resolved spec: exposure, grades after upgrades, sand unit … */ },
  "summary": {
    "built_up_area_m2": 1234.5, "built_up_area_sqft": 13288.0, "storeys": 6,
    "material_cost": "…", "gst": "…", "transport": "…", "contingency": "…", "grand_total": "…",
    "cost_per_sqft": "…", "cost_per_m2": "…", "currency": "INR"
  },
  "materials": [                       // ← the consolidated "count of each material"
    { "code": "cement_opc53", "name": "Cement OPC 53", "category": "cement", "unit": "bag",
      "quantity": 4520, "purchase_quantity": 4520, "purchase_unit": "bag",
      "rate": "390.00", "rate_unit": "bag", "rate_source": "Company rates · Pune · 2026-12-01",
      "amount": "…", "gst_pct": 18, "gst": "…", "total": "…", "confidence": "derived",
      "breakdown": [ { "work_head": "masonry", "quantity": 812 }, … ] }
  ],
  "boq": [                              // ← work-wise bill of quantities
    { "work_head": "masonry", "title": "Brick masonry", "items": [
        { "id": "…", "description": "230 mm red clay brick masonry in CM 1:6", "floor": "Typical floor ×4",
          "quantity": 210.4, "unit": "m3", "confidence": "measured",
          "derivation": { "formula": "…", "inputs": [ {name, value, unit} ], "references": ["IS 1200 (Part 3)"] },
          "materials": [ { "code": "brick_red_clay", "quantity": 105200, "unit": "nos" } ] } ] }
  ],
  "by_floor": [ { "plan_id": "…", "name": "Typical floor", "levels": 4, "built_up_area_m2": …, "amount": "…" } ],
  "by_work_head": [ { "work_head": "masonry", "title": "Masonry", "amount": "…", "share_pct": 18.2 } ],
  "issues": Issue[],
  "missing_rates": [ { "code", "name" } ],
  "norms_version": "…", "rates_version": "…"
}
EstimateSummary = { id, project_id, revision, label, created_at, grand_total, cost_per_sqft, built_up_area_sqft }
```
`confidence` ∈ `measured | derived | estimated | indicative`.
Work heads (ordered): `earthwork, foundation, rcc_frame, masonry, plaster, flooring, waterproofing, doors_windows, painting, electrical, plumbing, interiors, external_works, miscellaneous`.

## Rates (pricing service)

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/rates?state=MH&city=Pune&source=company_rates` | – | `RateRow[]` effective today for that location (city → state → national fallback) |
| GET | `/rates/materials` | – | `MaterialCatalogItem[]` (code, name, category, default unit, hsn, gst_pct) |
| PUT | `/rates` (admin/estimator) | `RateUpsert[]` | `RateRow[]` |
| POST | `/rates/import` | multipart `file` (.csv: `code,state_code,city,unit,rate,effective_from,source`) | `{ imported, errors: {row, message}[] }` |
| GET | `/rates/export.csv?state=&city=` | – | CSV |

`RateRow = { id, code, name, category, state_code|null, city|null, unit, rate: string, gst_pct, effective_from, source: "company_rates"|"state_sor"|"cpwd_dsr", sample: bool, updated_at }`
`sample: true` marks seed rates that are placeholders and must be replaced by the client.

## Room designs (design service)

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/designs/status` | – | `{ ready, max_pictures }`; `ready` is false until a Claude key is set |
| POST | `/designs/read` | multipart `image` (0 or more), `room`, `wish?` | `DesignReply`: a design from pictures, words or both |
| POST | `/designs/revise` | multipart `wish`, `design`, `room`, `earlier?`, `image?`, `view?` | `DesignReply` with `changes`; only the parts asked for differ |
| POST | `/designs/compare` | multipart `image`, `view`, `design` | `DesignReply` with `differences`, corrected to match the pictures |

`room` is a description in words (type, size, doors, windows, what stands where), up to 8,000 characters. Besides materials and furniture, a design can hold:

| Field | Meaning |
|---|---|
| `storage` | Wall storage: where (TV, sofa, bed, free wall), side, open or closed, material, colour, light |
| `custom` | Pieces made to a wish, built from simple parts at real size or from a ready model. On a revision they are matched by name; pieces to take away are listed in the reply Claude gives as `removed` |
| `moves` | Furniture moved, turned or resized |
| `light.level` | Dim, normal or bright |

## Marketing (marketing service)

All under `/marketing`. Changing anything needs `sales`, `estimator` or `admin`; settings and connections need `admin`.

| Method | Path | Does |
|---|---|---|
| GET | `/overview?days=` | Spend, leads, sales, stages and what needs attention |
| POST | `/advice?days=` | Advice from Claude on the figures (no customer details are sent) |
| GET · PATCH | `/campaigns` · `/campaigns/{id}` | Ads with results · pause or start one |
| GET · POST | `/leads` | List · add one |
| POST | `/leads/import` | Add many from a list |
| GET · PATCH · DELETE | `/leads/{id}` | One lead with its story |
| POST | `/leads/{id}/notes` · `/messages` · `/text` · `/reply` · `/read` | Note · send WhatsApp · fill in a template · suggest a reply · mark as read |
| GET · POST | `/calls` | List · put AI calls in the queue |
| GET · PATCH · DELETE | `/calls/{id}` | One call · correct its result · take it out of the queue |
| GET | `/calls/{id}/recording` · `/assistant` | Sound · the instructions to paste into the Sarvam agent |
| GET | `/chats` | WhatsApp conversations |
| GET · POST | `/broadcasts` | List · send an approved template to many |
| GET · POST · DELETE | `/templates`, `/templates/{id}`, `/templates/{id}/submit` | Message texts · send one to WhatsApp for approval |
| POST | `/write` | Texts, translations and ad scripts from Claude |
| GET · PUT | `/settings` | Company, calling hours, automatic work |
| GET · POST · DELETE | `/connections`, `/connections/{provider}` | `meta`, `whatsapp`, `google`, `sarvam`, `youtube`, `pictures` (Google AI), `voice` (Sarvam speech) |
| POST | `/sync` | Fetch news now |
| POST · DELETE | `/example` | Sample data |

### Posts and videos ("Create")

All under `/marketing/studio`. A design is JSON (`Design` in `frontend/src/lib/studio/types.ts`); the browser draws it.

| Method | Path | Does |
|---|---|---|
| POST | `/plan` | A wish in any language → suggestions, or the scenes of a video |
| POST | `/compose` | The free design of `now`: every photo, light and word placed by Claude as lines of markup. With `pages` (drawn pictures) and `faults` (measured) Claude judges and improves it. `only`: these scenes |
| POST | `/change` | Change the open design in words; `not_possible` says what could not be done |
| POST | `/translate` · `/ideas` · `/review` | Another language · ideas for posts · reads the finished pages once more |
| GET · POST · DELETE | `/pieces`, `/pieces/{id}`, `/pieces/{id}/cover` | Saved designs |
| GET · POST · DELETE | `/media`, `/media/{id}`, `/media/{id}/small` | Photos, clips, logos, finished files |
| POST | `/picture` · `/clip` · `/voice` | AI photo · film clip · spoken text. These cost money at Google or Sarvam |
| GET | `/targets` | Which accounts can take a post, and why not |
| GET · POST | `/posts` | List · post now or at a time (`at`) |
| PATCH · DELETE | `/posts/{id}` | Another time, or post again · cancel |

`status` of a post: `waiting`, `posting`, `posted`, `failed`, `unsure`. `unsure` means the connection broke after the last step was sent; it is never sent again by itself.

Addresses for the outside services, without a user token: `/hooks/media/{id}/{key}` (Instagram fetches a picture there), `/hooks/meta`, `/hooks/google`, `/hooks/google/callback`, `/hooks/sarvam/{id}/{key}` and `/hooks/lead/{key}` (the website form).

## Plan maker (planner service)

All under `/planner`. Lengths in metres, areas in m². `Brief` is in `crates/planner/src/brief.rs`; missing fields get usual values. `built_up` is the wanted area of all floors together, open terraces not counted; rooms are sized to reach it, and a choice says so when they cannot.

| Method | Path | Body | Response |
|---|---|---|---|
| GET | `/planner/status` | – | `{ words, vastu_note }`; `words` is false without a Claude key |
| POST | `/planner/rules` | `{ state_code, city, plot_width, plot_depth, floors, facing }` | Usual setbacks for the place, with their source |
| POST | `/planner/suggest` | `{ brief: Brief, seed?, from? }` | `{ choices, setbacks, usual, sides, buildable, advice, tried, left_out? }`. `from` is the `saved` of a choice: stay close to it. No fit: `choices` is empty and `advice` says what would help |
| POST | `/planner/read` | `{ brief: Brief, words }` | `{ brief, understood, not_possible }` |

## Works (works service)

All under `/works`. `P` is `/works/projects/{id}`. Roles: see `crates/auth-token`.

| Method | Path | Does |
|---|---|---|
| GET | `/works/sites` | Every running site with what needs attention |
| GET · POST · PATCH | `P` | Site and stages · start it · customer, company and page settings |
| POST | `P/link` | New customer link; the old one stops working |
| PUT · PATCH | `P/stages` · `/works/stages/{id}` | Save the list · progress in percent |
| GET · POST | `P/photos`, `P/documents` | List · upload (multipart `file`, `shown`, and `note`, `stage_id`, `taken_on` or `kind`, `title`) |
| PATCH · DELETE | `/works/photos/{id}`, `/works/documents/{id}` | Change · delete |
| GET · POST | `P/payments` | Plan, receipts and sums · add one |
| POST | `P/payments/plan` | Spread the agreed price over the stages |
| PATCH · DELETE | `/works/payments/{id}` | Change · delete |
| POST · DELETE | `P/receipts` · `/works/receipts/{id}` | Money that came in |
| GET · POST | `P/changes` | Extra work |
| PUT · DELETE | `/works/changes/{id}` | Only drafts |
| POST | `/works/changes/{id}/{step}` | `send`, `back`, `approve`, `decline`, `start`, `done` |
| GET · POST · PUT | `/works/parties`, `/works/parties/{id}` | Contractors |
| GET · POST | `P/orders` | Work orders |
| GET · PUT · DELETE | `/works/orders/{id}` | One with items, measurements and bills |
| POST | `/works/orders/{id}/status` · `/bills` · `/retention` | Close or open · bill the new work · pay out what was held |
| POST · DELETE | `/works/items/{id}/measures` · `/works/measures/{id}` | Measured work |
| POST · DELETE | `/works/bills/{id}/{step}` · `/works/bills/{id}` | `approve`, `pay` · delete one not approved |
| GET | `/works/lists` | Ready checklists |
| GET · POST · PATCH · DELETE | `P/checks` · `/works/checks/{id}` | Checks; finishing one turns its points to fix into defects |
| GET · POST · PATCH · DELETE | `P/defects` · `/works/defects/{id}` | Defects |
| POST | `/works/defects/{id}/photo` | Photo `before` or `after` |

The customer page, without a user token. The key comes from the link:

| Method | Path | Does |
|---|---|---|
| GET | `/shared/{key}` | Everything on the page (`?look=true` does not count as a visit) |
| GET | `/shared/{key}/home` | Plans for the 3D view |
| GET | `/shared/{key}/files/{file}` | A file that is on the page |
| POST | `/shared/{key}/changes/{id}` | `{ approve, name, code, note }` |
| POST | `/shared/{key}/defects` | `{ title, place }` |

## Documents

Under `/docs`, for every role but the viewer (who may read). Papers with prices
need the right to see costs; offers and salary slips are seen by their writer and
administrators.

| Method | Path | Does |
|---|---|---|
| GET · POST | `/docs` | List (`?project=`, `?bin=true`) · new paper |
| GET · PUT · DELETE | `/docs/{id}` | One · save (`rev` of the state it was made on; 409 `changed` when someone was faster) · to the bin, and from there for good |
| POST | `/docs/{id}/restore` | Out of the bin |
| GET · POST | `/docs/{id}/versions` · `/docs/versions/{version}` | Older states · keep one with a name · one of them |
| POST | `/docs/{id}/steps/{step}` | `ask`, `back`, `approve`, `finish`, `sent`, `reopen`, `cancel` |
| POST | `/docs/{id}/share` | `{ on, phone, new_link }`: the link for the other side |
| POST · DELETE | `/docs/{id}/sign` | Sign for the company · take it back |
| GET · PUT | `/docs/company` | Letterhead, bank, numbers, approval (changed by administrators) |
| GET · POST · PUT · DELETE | `/docs/templates`, `/docs/clauses` | Own templates and clauses |
| POST · GET | `/docs/files`, `/docs/files/{id}` | Pictures on papers |
| POST | `/docs/ai/write` | A whole paper from words and files; the answer is streamed as text |
| POST | `/docs/ai/change` · `/ai/edit` · `/ai/check` | Marked text · suggestions for the paper · what is missing or risky |

The page of the other side, without sign-in:

| Method | Path | Does |
|---|---|---|
| GET | `/paper/{key}` | The paper (`?look=true` does not count as a visit) |
| GET | `/paper/{key}/files/{file}` | A picture on it |
| POST | `/paper/{key}/sign` | `{ slot, name, image, code }`; code: last 4 digits of the phone, when one is set |
| POST | `/paper/{key}/decline` | `{ name, note, code }` |

## Property visits

| Method | Path | Does |
|---|---|---|
| GET · POST | `/visits` | Homes · new one |
| GET · PUT · DELETE | `/visits/{id}` | One · save · delete with films and links |
| POST | `/visits/{id}/scans` | A new film `{ name, size, quality }`: `quick`, `good` or `best` |
| PUT | `/visits/scans/{id}/film?at=` | One piece of the film, from this byte on |
| POST | `/visits/scans/{id}/start` · `/read` | Build (again) · name the rooms with AI |
| DELETE | `/visits/scans/{id}` | Film and its 3D home |
| GET · POST | `/visits/{id}/links` | Links with their numbers · new one |
| PUT · DELETE | `/visits/links/{id}` | Change, switch off · delete |
| GET · POST | `/visits/links/{id}/live` | Walk together: hear (one JSON per line) · say |
| PUT | `/visits/notes/{id}` | A question is answered |
| GET | `/visits/builder` | Is a building machine there, how many wait |

The visitor, without sign-in: `GET /tour/{key}`, `GET /tour/{key}/files/{scan}/{name}`
(with `Range`), `POST /tour/{key}/here` (time and rooms), `POST /tour/{key}/notes`
(question, visit or like), `GET · POST /tour/{key}/live`.

A builder on a rented machine, with the header `x-builder-key`: `POST /builder/claim`,
`GET /builder/{run}/film`, `POST /builder/{run}/beat`,
`PUT /builder/{run}/files/{name}?at=&size=`, `POST /builder/{run}/end`.

## Trends (trends service)

| Method | Path | Does |
|---|---|---|
| GET | `/trends/pulse?days=7` or `30` | Counts per topic now and in the days before, weekly line, countries, newest articles (title, source, link), state of each magazine |
| GET | `/trends/rooms?days=30` | The 18 sections of real photos with their number and a few covers |
| GET | `/trends/looks` | Real photos, 40 a page: `room`, `also` (second room, such as the kitchen of a floor), `kind` (`kitchen/island`), `topic`, `country`, `colour` (one or more hex, comma), `q`, `source`, `like` (similar to this id), `ids`, `days`, `page`. With them the kinds, places, topics and countries left to choose from. Each photo names its source and links to its page |
| GET | `/trends/looks/{id}/picture` | The photo itself, passed on so a design can be read from it; not stored |
| POST | `/trends/refresh` | Read the magazines now; refused when the last round was under 15 minutes ago |

## Help center (support service)

Kinds `bug question idea account`, impact `blocked some small`, states `new working waiting solved`. Creating and answering is `multipart/form-data`: `data` (JSON) and up to 5 `file` parts of 25 MB each.

| Method | Path | Does |
|---|---|---|
| GET POST | `/help/requests` | Own requests; a new one: `{ kind, title, text, impact, area, phone, context }` |
| GET | `/help/requests/{id}` | The conversation. `?team=true` (admin) also has internal notes |
| POST | `/help/requests/{id}/messages` | `{ text }`; with `?team=true` also `note` and `solved` |
| POST | `/help/requests/{id}/solved`, `/stars` | Close it; `{ stars, note }` once it is solved |
| GET | `/help/files/{id}`, `/help/badge` | An attached file; what is unread: `{ mine, desk }` |
| GET | `/help/desk?state=open&kind=&q=` (admin) | Inbox and figures |
| GET | `/help/desk/people` (admin) | Who can take care of a request |
| PATCH DELETE | `/help/desk/{id}` (admin) | `{ state?, impact?, assignee? }`; delete with files |
| GET PUT | `/help/settings` (admin) | Who is told and when, state of the channels, last alerts |
| PUT DELETE | `/help/settings/whatsapp` (admin) | `{ token, number_id, account_id }`, tried out before it is kept |
| PUT DELETE | `/help/settings/email` (admin) | `{ host, port, user, password, from, from_name }`, tried out before it is kept |
| POST | `/help/settings/{channel}/test`, `/help/alerts/{id}/send` (admin) | A test to everyone on the list; send one alert again |
| POST | `/support/requests` | Open to all: as above with `name`, `email`. Answers with the `key` |
| GET POST | `/support/{key}`, `/messages`, `/solved`, `/stars`, `/files/{id}` | The same for whoever has the link |

## Warnings added in December 2026

`Issue.code` values the screens and the BOQ can show. None of them blocks a calculation.

| Code | Meaning |
|---|---|
| `import.balconies` | Single lines outside the walls were read as balcony edges (walls 1.0 m high) |
| `import.doors_inferred` | The drawing marks no doors; door-wide gaps were read as doors |
| `import.rooms_guessed` | The drawing names no rooms; types were guessed from size and doors (CAD files only) |
| `plan.rooms_detected` | The plan had walls but no rooms, so the calculation found them from the walls |
| `plan.area_without_rooms` | Part of the area inside the outer walls belongs to no room |
| `plan.rooms_beyond_walls` | Rooms cover more than the walls enclose (usually walls moved after rooms were made) |
| `structure.columns_missing` | Columns are drawn, but some outside corners have none |
| `structure.footings_too_big` | Separate footings do not suit the load and soil: use a raft or piles |

A saved BOQ is out of date when `project.updated_at` is later than the estimate's `created_at`. Saving unchanged plans or answers does not move `updated_at`.

## Structural design (structure service)

`{id}` is a project. Settings hold only what the engineer set; an empty value is worked out from the project and the codes. Reading needs a sign-in, everything else a role that may edit projects.

| Method | Path | Does |
|---|---|---|
| GET | `/structural/{id}` | `{ settings, design, changed, revisions, may_change }`. `changed` names what is different since the latest design |
| PUT | `/structural/{id}/settings` | Save settings, for example `confirmed` values, without designing |
| POST | `/structural/{id}/try` | Body: settings. Answers with the whole design and keeps nothing (0.05 to 0.5 s; the page calls it while a column is dragged) |
| POST | `/structural/{id}/run` | `{ settings?, note? }`. Designs and keeps a new revision when something changed |
| GET | `/structural/{id}/revisions/{n}` | An earlier design with its settings |
| PUT DELETE | `/structural/{id}/revisions/{n}/approval` | `{ engineer, registration, remarks }`; refused while a member fails, a value is not confirmed or the project changed. DELETE takes it back |

By hand: `columns: [{ x, y, bx?, by? }]` in metres (all columns, or empty for automatic), `sizes: [{ floor, x, y, along_x, width, depth }]` in mm for a beam line, `along_x: null` for a slab. A size is found again by its place, is never made larger by the app, and is named in `remarks` when it fails.

How the results are checked: `cargo test -p structural` compares the frame with a house solved by PyNiteFEA (`crates/structural/tests/reference/frame.json`), with the IITK-GSDMA example EQ26 and with SP 16, and checks on every design that all loads arrive at the soil.

## Building permit (permit service)

`{id}` is a project. Reading needs a sign-in, changes a role that may edit projects. Every change answers with the whole page.

| Method | Path | Does |
|---|---|---|
| GET | `/permits/{id}` | `{ setup, facts, problem, sets, changed, events, papers, files, state, may_build, differs, may_change }`. `facts` is everything measured on the plans of today, with the checks |
| GET | `/permits/{id}/status` | `{ state, may_build, differs }` for other pages |
| PUT | `/permits/{id}/setup` | What the plans do not say: plot, roads, people, numbers, limits of the office |
| POST | `/permits/{id}/try` | Body: a setup. Answers with `facts` and keeps nothing (used while the house is dragged) |
| POST | `/permits/{id}/sets` | `{ note }`. Freezes the drawings as set P1, P2 … |
| GET | `/permits/{id}/sets/{n}` | `{ facts, setup, line }` of a kept set: its drawings come out the same for ever |
| POST | `/permits/{id}/events` | Form with `data` and `file`: `submitted`, `query`, `replied`, `approved`, `rejected`, `started`, `plinth`, `completed`, `occupancy` |
| DELETE | `/permits/{id}/events/{event}` | Only the latest entry |
| PUT | `/permits/{id}/papers/{key}` | Form with `data` `{ state, note }` and `file` |
| GET DELETE | `/permits/{id}/files/{file}` | Up to 25 MB: PDF, picture, DWG, DXF |

`differs` names what changed in the building since the approved set. The rules of each place, with source and date, are in `crates/permit/data/local.json`; everything else is compared with the Model Building Bye-Laws 2016.
