# Match timeline — design

## Intent

The match page (`/missions/[id]`) shows only end-of-match aggregates. The game
server also records a per-event log in `ga_match_events` (kills with device and
assisters, joins/leaves, deployable and beacon destruction, rescues, cleanses,
admin commands…). Expose that log as a readable timeline on its own page, linked
from the match page, so players can see *how* a match unfolded, not just how it
ended.

PvP and PvE want different granularity:

- **PvP** is about players fighting players: every kill matters. Verbose.
- **PvE** is ~95% bot kills (a large super_agent match: ~2,200 events, ~2,100 of
  them bot kills). Listing them is noise. Show notable moments, and summarise the
  bot killing as a per-minute chart.

## Goals

- A new page `/missions/[id]/timeline`, linked from the match detail page.
- PvP: a full play-by-play of kills (with device, assisters, self/pet/beacon
  carrier flags) and every other recorded event type the site understands.
- PvE: notable moments only, plus a chart of team bot kills per minute.
- Every entry reads as a sentence with game-clock time (`12:34`), names not ids.

## Non-goals

- Filtering by player, searching, or replay/map visualisation.
- Per-damage or per-heal detail (the server doesn't record it).
- Changing what the game server records.
- Live (in-progress) timelines — sealed/archived matches only, same as the
  detail page.

## Anti-goals

- Raw event codes or ids leaking to the page (`CMD_SPAWNHENCHMAN`, `device #2110`
  as the normal case). Unknown types are dropped, unresolved names get a neutral
  fallback (`Unknown device`).
- A PvE page that is a wall of bot kills.
- Anything that reads the live DB or panics on an old snapshot lacking the table.

## Constraints (from the project)

- Reads `snapshot.db` only (`state.stats_pool()`), like `GET /api/matches/{id}`.
- Route handler thin; data access in a new typed module `crates/webapi/src/timeline.rs`
  modelled on `match_detail.rs`.
- 404 for a junk id or a match that isn't in the archive (same rule as the
  detail: `queue_id IS NOT NULL`); 503 when the snapshot is unavailable. Never an
  internal error string in the body.
- PvP vs PvE uses the existing `match_detail::is_pvp_queue` — one rule, so the
  detail and the timeline can't disagree.
- Frontend route is client-side: `export const prerender = false; export const ssr = false`.
- Fixture-DB HTTP tests for the endpoint.

## Approaches considered

1. **Server shapes the timeline** — *chosen.* `GET /api/matches/{id}/timeline`
   returns ready-to-render entries: names resolved, assists folded into kills,
   PvE filter applied, per-minute buckets computed. Follows the project's
   typed-data-function convention and puts the logic where fixture-DB tests
   can pin it.
2. Server returns raw events, page interprets — rejected: the event logic would
   live in TypeScript without the fixture tests, and the browser would download
   thousands of PvE bot kills just to count them.
3. Fold into the existing match-detail response — rejected: the user wants a
   separate page, and it would bloat every detail load.

## Data

`ga_match_events` (see `../commonwealth-ga-server/.planning/2026-06-12-match-stats-tracking-design.md`):
`instance_id, ts, game_time, event_type, actor_*, target_*, owner_*, device_id,
detail, flags`. KILL `flags`: `1` self-kill, `2` pet kill, `4` victim carried
the beacon. ASSIST `detail` = the KILL row's `id`.

Name resolution (all LEFT JOINs / lookups, with fallbacks):

| What | Source | Fallback |
|------|--------|----------|
| player | `ga_users` via user_id (same as match detail) | `Unknown player` |
| bot | `asm_data_set_bots.bot_id` → `name_msg_id` → `asm_data_set_msg_translations` | `a bot` |
| device | `asm_data_set_items.item_id` → `name_msg_id` (as in `reports.rs`) | omitted from the sentence |
| deployable | `asm_data_set_deployables.deployable_id` → `name_msg_translated` | `a deployable` |
| objective | `detail` objective id; resolve via map objective tables if a clean join exists | `an objective` |
| class | `actor_character_id` → `ga_characters.profile_id` → `CLASS_BY_PROFILE` | omitted |

Time: `game_time` (seconds since the instance started) formatted `m:ss`; if
NULL, `ts - ga_instances.started_at`. Order by time, then `id`.

## Which events appear

| event_type | PvP | PvE | Rendered as |
|---|---|---|---|
| `KILL` player victim | ✓ | ✓ | "Alice killed Bob with Plasma Rifle (assist: Carol, Dan)"; self → "Bob killed themselves with …"; pet → "…'s pet killed …"; carrier flag → badge "beacon carrier" |
| `KILL` bot victim | ✓ | ✗ (counted in buckets) | "Alice killed Minion Android with …" |
| `KILL` bot killer, player victim | ✓ | ✓ | "Elite Alchemist killed Alice" |
| `ASSIST` | folded into its KILL | folded / dropped with it | — |
| `DEATH` | ✓ | ✓ | "Alice died" |
| `JOIN` / `LEAVE` | ✓ | ✓ | "Alice joined" / "Alice left" |
| `TEAM_CHANGE` | ✓ | ✓ | "Alice switched to Defenders" |
| `CLASS_CHANGE` | ✓ | ✓ | "Alice switched to Medic" |
| `AUTOBALANCE_START/END` | ✓ | ✓ | a single "Teams auto-balanced" marker (START/END pair collapsed) |
| `OBJECTIVE_CAPTURED` | ✓ | ✓ | one row per objective+second listing all capturers |
| `BEACON_DESTROYED` | ✓ | ✓ | "Alice destroyed Bob's beacon" |
| `BEACON_SPAWN` | ✓ | ✓ | "Alice spawned at Bob's beacon" |
| `DEPLOYABLE_DESTROYED` | ✓ | only when owner is a player | "Alice destroyed Bob's Medical Station" |
| `SAVIOR` | ✓ | ✓ | "Alice saved Bob with …" |
| `CLEANSE` | ✓ | ✗ | "Alice cleansed Bob with …" |
| `BOOST_OVERWRITE` | ✓ | ✗ | "Alice's boost overwrote Bob's (12 s wasted)" |
| `CMD_*` | ✓ | ✓ | "Alice used -spawnenemy" (command name from the suffix, lower-cased) |
| `BOOST_APPLY`, `DEVICE_USED` | ✗ | ✗ | too granular |
| anything else | ✗ | ✗ | dropped silently; new types are opt-in |

PvE bot-kill buckets: KILL rows whose victim is a bot and killer a player,
grouped by `floor(time / 60)` and the killer's task force →
`[{ minute, kills: { "<task_force>": n } }]`, every minute from 0 to the last
event present (zero-filled), so the chart has no gaps.

## API

`GET /api/matches/{instance_id}/timeline` →

```jsonc
{
  "instance_id": 2837,
  "kind": "pvp",                 // or "pve"
  "map_label": "…", "queue_label": "…", "outcome": "…", "winning_task_force": 1,
  "duration_seconds": 1265,
  "players": { "2381": { "name": "Alice", "task_force": 1 } },
  "entries": [
    { "t": 69.0, "type": "kill", "actor": {"user": 2381}, "target": {"user": 4997},
      "device": "Plasma Rifle", "assists": [1607], "self": false, "pet": false, "carrier": false },
    { "t": 74.0, "type": "join", "actor": {"user": 2619} }
    // actor/target are {"user": id} or {"bot": "Minion Android"}
  ],
  "bot_kills_per_minute": null,  // array on PvE
  "viewer": 2381                  // when signed in; page highlights their rows
}
```

The exact entry shape (tagged enum, field names) is the builder's call; the
constraint is that the page renders sentences without further lookups.

A match with no events (old matches, or the table missing from an older
snapshot) returns 200 with empty `entries` — the page says so.

## Frontend

- `web/src/lib/timeline.ts`: fetch + types (pattern of `lib/match.ts`).
- `web/src/routes/missions/[id]/timeline/+page.{ts,svelte}`: header (map,
  queue, outcome, duration, "← Match details" link); for PvE the bot-kill chart
  above the list; then the entry list: time column, team-coloured names, device
  in muted text, small badges for self-kill / beacon carrier. Rows involving the
  signed-in viewer are subtly highlighted.
- Match detail page: a "Timeline →" link in the header. The detail response
  gains `has_timeline: bool` (an `EXISTS` on `ga_match_events`), and the link is
  shown only when true.
- Visual style follows the existing detail page; the chart is a simple
  bar chart in the site's existing chart idiom (see the activity chart).

## Tests (`crates/webapi/tests/match_timeline.rs`)

Fixture DB with a PvP and a PvE match:
- assists fold into their KILL; self/pet/carrier flags surface;
- PvE drops bot-victim kills and their assists, and counts them per minute per
  team, zero-filled;
- `DEVICE_USED`, `BOOST_APPLY` and an unknown type never appear;
- AUTOBALANCE START/END collapse to one entry; OBJECTIVE_CAPTURED rows group;
- junk id and non-archived match → 404; no events / no table → 200 empty;
- `has_timeline` on the detail response.

## Left to the builder

- Exact JSON shape and Rust types.
- Whether to cache via `MatchService`'s TTL cache (sealed matches never change).
- Objective naming if a clean join exists; otherwise the fallback.
- Chart component reuse vs. a small inline SVG.

## Calls made by me (not discussed)

- `CLEANSE` and `BOOST_OVERWRITE` are PvP-only; `SAVIOR` shows in both.
- Admin/chat commands (`CMD_*`) are shown in both — they explain odd matches
  (spawned enemies, possession).
- PvE keeps player-owned deployable destruction, drops bot-owned.
- Viewer highlighting included; player filtering left out.
- The timeline link is hidden when a match has no events.
