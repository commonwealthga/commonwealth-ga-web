# Match Timeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `/missions/[id]/timeline` page, fed by `GET /api/matches/{id}/timeline`, that renders `ga_match_events` as a readable timeline — verbose for PvP, notable moments plus a per-minute bot-kill chart for PvE.

**Architecture:** A new `crates/webapi/src/timeline.rs` loads the match header and participants through `match_detail::load`, reads that instance's events from the snapshot, resolves names, folds ASSIST rows into their KILL, applies the PvP/PvE filter, and builds PvE buckets. A thin handler in `routes/matches.rs` serves it. The SvelteKit page renders entries as sentences.

**Tech Stack:** Rust (axum, sqlx/SQLite, serde), SvelteKit + Tailwind v4.

**Spec:** `docs/superpowers/specs/2026-12-21-match-timeline-design.md`

## Global Constraints

- Reads the snapshot pool (`state.stats_pool()`) only; 503 when absent, 404 for a junk id or a match `match_detail::load` returns `None` for.
- No internal error strings in responses; no panics on missing tables (`ga_match_events`, `asm_data_set_bots`, `asm_data_set_items`, `asm_data_set_deployables` may be absent in an old snapshot / fixture → treat as empty / unnamed).
- PvP vs PvE: `match_detail::is_pvp_queue` (via `MatchDetail.kind`) — never a second rule.
- Never emit raw event codes or `#id` names in entries; unknown event types are dropped.
- Frontend route: `export const prerender = false; export const ssr = false;`
- `cargo fmt --all --check && cargo clippy --all-targets -- -D warnings` and `cargo test` pass; `cd web && npm run build && npm run check` pass.

## Review Focus

1. A player who appears in events but has no `ga_match_player_stats` row (joined, left before stats flush) → still named via `ga_users`, task_force from the event row. Test in Task 1.
2. KILL whose victim *and* killer are bots (henchmen, possessed bots) → dropped in both modes, not rendered as "a bot killed a bot", and not counted in PvE buckets. Test in Task 2.
3. `game_time` NULL on a row → time falls back to `ts - started_at`, ordering still stable. Test in Task 1.
4. Snapshot without `ga_match_events` (old DB) → 200 with empty entries, detail's `has_timeline` false. Tests in Tasks 1 and 3.
5. ASSIST whose KILL row was dropped (PvE bot kill) → no orphan entry. Test in Task 2.

---

## File Structure

- Create `crates/webapi/src/timeline.rs` — types + `load()`; all event logic.
- Modify `crates/webapi/src/lib.rs` — `pub mod timeline;`
- Modify `crates/webapi/src/routes/matches.rs` — `timeline` handler.
- Modify `crates/webapi/src/routes/mod.rs:95` — register `/matches/{instance_id}/timeline`.
- Modify `crates/webapi/src/match_detail.rs` — `has_timeline: bool` on `MatchDetail`.
- Create `crates/webapi/tests/match_timeline.rs` — fixture-DB HTTP tests (copy the `Harness`/`get` shape from `tests/match_detail.rs`, adding `ga_match_events`, `asm_data_set_bots`, `asm_data_set_items`, `asm_data_set_deployables` tables).
- Create `web/src/lib/timeline.ts` — types + `fetchTimeline`.
- Create `web/src/routes/missions/[id]/timeline/+page.ts`, `+page.svelte`.
- Create `web/src/lib/components/BotKillChart.svelte` — small inline-SVG stacked bar chart.
- Modify `web/src/lib/match.ts` (`has_timeline`), `web/src/routes/missions/[id]/+page.svelte` (link).

---

### Task 1: Timeline core — PvP entries, names, assists, routing

**Files:**
- Create: `crates/webapi/src/timeline.rs`, `crates/webapi/tests/match_timeline.rs`
- Modify: `crates/webapi/src/lib.rs`, `crates/webapi/src/routes/matches.rs`, `crates/webapi/src/routes/mod.rs`

**Interfaces:**
- Produces:
  ```rust
  pub async fn load(pool: &SqlitePool, instance_id: i64, viewer: Option<i64>)
      -> Result<Option<Timeline>, sqlx::Error>;
  pub async fn has_events(pool: &SqlitePool, instance_id: i64) -> Result<bool, sqlx::Error>;

  #[derive(Serialize)] pub struct Timeline {
      instance_id: i64, kind: &'static str, map_name: String, map_label: Option<String>,
      queue_label: Option<String>, outcome: Option<String>, winning_task_force: Option<i64>,
      duration_seconds: Option<i64>,
      players: BTreeMap<i64, PlayerRef>,           // serialised with string keys
      entries: Vec<Entry>,
      bot_kills_per_minute: Option<Vec<MinuteBucket>>,  // Some only on PvE (Task 2)
      viewer: Option<i64>,
  }
  #[derive(Serialize)] pub struct PlayerRef { name: String, task_force: Option<i64> }
  #[derive(Serialize)] pub struct Entry { t: f64, #[serde(flatten)] event: Event }
  #[derive(Serialize)] #[serde(rename_all = "lowercase")]
  pub enum Actor { User(i64), Bot(String) }      // {"user":7} | {"bot":"Minion Android"}
  #[derive(Serialize)] #[serde(tag = "type", rename_all = "snake_case")]
  pub enum Event {
      Kill { actor: Option<Actor>, target: Actor, device: Option<String>, assists: Vec<i64>,
             self_kill: bool, pet: Option<String>, carrier: bool },
      Death { target: i64 },
      Join { actor: i64 }, Leave { actor: i64 },
      TeamChange { actor: i64, team: &'static str },        // match_detail::team_label(detail)
      ClassChange { actor: i64, class: Option<String> },    // detail = new character id → profile → class
      Autobalance { moved: i64 },                           // START detail; END dropped
      ObjectiveCaptured { players: Vec<i64> },              // grouped: same detail, same whole second
      BeaconDestroyed { actor: i64, owner: Option<i64> },
      BeaconSpawn { actor: i64, owner: Option<i64> },
      DeployableDestroyed { actor: i64, owner: Option<i64>, deployable: Option<String> },
      Savior { actor: i64, target: Option<Actor>, device: Option<String> },
      Cleanse { actor: i64, target: Option<Actor>, device: Option<String> },
      BoostOverwrite { actor: i64, owner: Option<i64>, device: Option<String>, wasted_seconds: i64 },
      Command { actor: i64, command: String, target: Option<Actor> },  // "-spawnenemy"
  }
  ```
  `kind`, header fields, and player names/teams come from `match_detail::load(pool, id, None)`; event users missing from its participants are looked up in `ga_users` (fallback name `Unknown player`, task_force from the event row's `*_task_force`).

Rules (`KILL`): `flags & 1` → `self_kill`, `flags & 2` → `pet` = bot name of `detail` (fallback `"pet"`), `flags & 4` → `carrier`. Actor: `actor_user_id` → `User`, else `actor_bot_id` → `Bot(name)`, else `None`. Target likewise; a KILL with no player on either side is dropped. `ASSIST` rows attach their `actor_user_id` to the KILL whose `id == detail`, in row order; never emitted alone. Dropped entirely: `DEVICE_USED`, `BOOST_APPLY`, `AUTOBALANCE_END`, `ASSIST` (standalone), any unrecognised type. `CMD_*` → `command = "-" + suffix.to_lowercase()`.

Name lookups (each skipped if its table is absent): bots `asm_data_set_bots.bot_id → name_msg_id → asm_data_set_msg_translations.message` (fallback `"a bot"`); devices `asm_data_set_items.item_id → name_msg_id → translations` using `MIN(message)` (fallback `None`); deployables `asm_data_set_deployables.deployable_id → name_msg_translated` (fallback `None`); class via `ga_characters.profile_id` + `match_detail::class_name` (but `None` instead of the `#id` fallback).

Time: `t = game_time`, else `ts - started_at` (as f64). Sort by `(t, id)`.

- [ ] **Step 1: Write failing tests** in `tests/match_timeline.rs`. Fixture: PvP instance 2002 (queue `merc`) with users 7 "Seven" (tf 1), 8 "Eight" (tf 2), 9 "Nine" (in `ga_users`, *no* stats row); bot 1300 "Minion Android"; item 2110 "Plasma Rifle"; deployable 61 "Medical Station". Events (id, game_time, type, …):
  1 (2.0, JOIN, actor 7); 2 (3.0, JOIN, actor 9, actor_task_force 2); 3 (69.0, KILL, actor 7 → target 8, device 2110, flags 4); 4 (69.0, ASSIST, actor 9, target 8, detail 3); 5 (NULL game_time, ts = started_at+80, KILL actor 8 → target 8, flags 1); 6 (90.0, DEVICE_USED actor 7); 7 (91.0, WEIRD_NEW_TYPE); 8 (95.0, DEPLOYABLE_DESTROYED actor 7, owner 8, detail 61); 9 (100.0, CMD_SPAWNENEMY actor 7); 10 (101.0, AUTOBALANCE_START detail 2); 11 (101.0, AUTOBALANCE_END detail 2); 12 (101.0, TEAM_CHANGE actor 9 detail 1).

  ```rust
  #[tokio::test] async fn a_pvp_timeline_reads_as_a_play_by_play()
  // 200; kind=="pvp"; entry types in order ==
  //   ["join","join","kill","kill","deployable_destroyed","command","autobalance","team_change"]
  // entries[2]: actor=={"user":7}, target=={"user":8}, device=="Plasma Rifle", assists==[9], carrier==true, self_kill==false
  // entries[3]: t==80.0, self_kill==true
  // entries[4].deployable=="Medical Station"; entries[5].command=="-spawnenemy"
  // entries[6].moved==2; entries[7].team=="Attackers"
  // players["9"].name=="Nine", players["9"].task_force==2; players["7"].name=="Seven"
  // bot_kills_per_minute is null; serialized body never contains "DEVICE_USED" or "WEIRD_NEW_TYPE"

  #[tokio::test] async fn an_unknown_match_or_junk_id_is_a_404()   // /api/matches/999999/timeline, /api/matches/abc/timeline
  #[tokio::test] async fn a_snapshot_without_events_gives_an_empty_timeline()
  // harness variant that skips creating ga_match_events: 200, entries==[]
  ```

- [ ] **Step 2: Run** `cargo test -p webapi --test match_timeline` — Expected: FAIL (404 for the route / module missing).

- [ ] **Step 3: Implement** `timeline.rs` per Interfaces; reuse `table_exists`-style check (local helper: `SELECT 1 FROM sqlite_master WHERE type='table' AND name=?`). Add `pub async fn timeline(...)` to `routes/matches.rs` mirroring `detail` exactly (snapshot pool, parse id → 404, `current_session` for viewer, `Internal` on sqlx error), and `.route("/matches/{instance_id}/timeline", get(matches::timeline))` next to line 95 of `routes/mod.rs`. Module doc comment in the style of `match_detail.rs` explaining the PvP/PvE split.

- [ ] **Step 4: Run** `cargo test -p webapi --test match_timeline` — Expected: PASS.

- [ ] **Step 5: Commit** `feat(timeline): match timeline API for PvP`.

### Task 2: PvE filter and bot-kill buckets

**Files:** Modify `crates/webapi/src/timeline.rs`, `crates/webapi/tests/match_timeline.rs`

**Interfaces:**
- Consumes: Task 1's `Timeline`, `Event`.
- Produces: `#[derive(Serialize)] pub struct MinuteBucket { minute: i64, kills: BTreeMap<i64, i64> }` (task_force → count; string keys in JSON).

PvE rules on top of Task 1: drop KILLs whose target is a bot (and therefore their assists); drop `Cleanse` and `BoostOverwrite`; drop `DeployableDestroyed` when `owner_user_id` is NULL. Buckets count KILLs with a player killer (`actor_user_id` set) and bot victim (`target_user_id` NULL, `target_bot_id` set), keyed by `floor(t/60)` and `actor_task_force` (missing → 0); minutes 0..=max minute over *all* events (not only kills), zero-filled with an empty map. PvP leaves `bot_kills_per_minute: None` and keeps bot kills as entries.

- [ ] **Step 1: Failing test** — fixture PvE instance 2001 (queue `umax`), users 7 (tf 1), 8 (tf 1). Events: 20 (5.0 JOIN 7); 21 (10.0 KILL 7 → bot 1300); 22 (10.0 ASSIST 8 detail 21); 23 (70.0 KILL 8 → bot 1300); 24 (75.0 KILL bot 1300 → user 7); 25 (130.0 KILL 7 → bot 1300); 26 (131.0 KILL bot 1300 → bot 1300); 27 (140.0 CLEANSE actor 8 target 7); 28 (150.0 DEPLOYABLE_DESTROYED actor 7, owner NULL, detail 61); 29 (190.0 LEAVE 8).
  ```rust
  #[tokio::test] async fn a_pve_timeline_keeps_the_moments_and_counts_the_bots()
  // kind=="pve"; entry types == ["join","kill","leave"]
  // entries[1].actor=={"bot":"Minion Android"}, target=={"user":7}
  // bot_kills_per_minute == [{"minute":0,"kills":{"1":1}},{"minute":1,"kills":{"1":1}},
  //                          {"minute":2,"kills":{"1":1}},{"minute":3,"kills":{}}]
  ```
  And extend the PvP test fixture with event 13 (110.0 KILL 7 → bot 1300) and 14 (111.0 KILL bot → bot): PvP keeps 13 as a kill with `target=={"bot":"Minion Android"}`, drops 14.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the PvE filter and `bucket_bot_kills(events, max_t) -> Vec<MinuteBucket>`.
- [ ] **Step 4: Run** `cargo test -p webapi --test match_timeline` — PASS.
- [ ] **Step 5: Commit** `feat(timeline): PvE filter and per-minute bot kills`.

### Task 3: `has_timeline` on match detail

**Files:** Modify `crates/webapi/src/match_detail.rs`, `crates/webapi/tests/match_timeline.rs`

**Interfaces:** Consumes `timeline::has_events`. Produces `MatchDetail.has_timeline: bool` (false when the table is absent).

- [ ] **Step 1: Failing test** `the_match_page_knows_whether_a_timeline_exists`: `/api/matches/2002` → `has_timeline == true`; in the no-events-table harness → `false`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** — `has_events` = table check + `SELECT EXISTS(SELECT 1 FROM ga_match_events WHERE instance_id = ? AND event_type NOT IN ('DEVICE_USED','BOOST_APPLY'))`; set in `match_detail::load`. Check `tests/match_detail.rs` still passes (its fixture has no events table → false).
- [ ] **Step 4: Run** `cargo test` — all PASS.
- [ ] **Step 5: Commit** `feat(timeline): flag matches that have a timeline`.

### Task 4: Frontend page and link

**Files:** Create `web/src/lib/timeline.ts`, `web/src/lib/components/BotKillChart.svelte`, `web/src/routes/missions/[id]/timeline/+page.ts`, `+page.svelte`; modify `web/src/lib/match.ts`, `web/src/routes/missions/[id]/+page.svelte`.

**Interfaces:** Consumes the JSON of Tasks 1–3. Produces `fetchTimeline(id: string | number): Promise<Timeline>` (pattern of `fetchMatchDetail`, throwing the same way on 404/503).

- [ ] **Step 1:** `timeline.ts`: TS types mirroring the Rust shapes (discriminated union on `type`; `Actor = { user: number } | { bot: string }`) and `fetchTimeline`.
- [ ] **Step 2:** `+page.ts` with `prerender = false; ssr = false`. `+page.svelte` modelled on `missions/[id]/+page.svelte`: loading/error/ready phases; "← Match details" link to `/missions/{id}`; header (PvP/PvE tag, map, queue, outcome via `outcomeLabel`, duration `m:ss`); for PvE a `BotKillChart` above the list; an ordered list with a monospace `m:ss` column and one sentence per entry. Player names link to `/agents/{user_id}` and are coloured by team (Attackers vs Defenders, use the tones the scoreboards use). Bots in `text-dim`, devices in `text-faint` ("with Plasma Rifle"). Badges: `self_kill` → "killed themselves", `carrier` → "beacon carrier", `pet` → "via {pet}". Any entry whose actor, target, owner, assists or players include `timeline.viewer` gets a highlight (left ember border + faint ember background) and the page header shows "Your moments are highlighted" when signed in. Empty `entries` → "No timeline was recorded for this match." SEO title "Timeline — {map}".
- [ ] **Step 3:** `BotKillChart.svelte`: inline SVG stacked bars per minute, one colour per task force, minute axis labels every 5 min, `aria-label` summarising total bot kills. Look at `ActivityChart.svelte` for tokens and sizing.
- [ ] **Step 4:** `match.ts` gains `has_timeline: boolean`; detail page header gets `Timeline →` (`/missions/{id}/timeline`) when true.
- [ ] **Step 5: Run** `cd web && npm run build && npm run check` — Expected: 0 errors. If host Node < 20, run inside the dev container.
- [ ] **Step 6: Commit** `feat(timeline): match timeline page`.

### Task 5: Full verification and review

- [ ] **Step 1:** `cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test` — all clean.
- [ ] **Step 2:** Smoke against real data: run the backend with `WEB_DB_LIVE` pointed at a copy of `../commonwealth-ga-server/server-backup.db` (copy into the scratchpad; never the original), `curl` `/api/matches/2837/timeline` (merc) and a super_agent match; check sizes and sentences are sensible, no raw codes.
- [ ] **Step 3:** Final whole-branch review by an Opus reviewer; fix findings; commit.
