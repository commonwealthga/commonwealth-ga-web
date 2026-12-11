/**
 * PvP session reports: one UTC day of PvP play, as `/api/pvp-reports/{date}`.
 *
 * The report is computed by the Rust API from the snapshot, so every number here
 * is the server's. The page adds no arithmetic of its own beyond formatting —
 * which is why the totals, the boards and the per-player table can never
 * disagree with each other.
 */

export interface Stats {
	kills: number;
	deaths: number;
	assists: number;
	damage_dealt: number;
	damage_taken: number;
	healing: number;
	obj_points: number;
	bot_kills: number;
	beacons_destroyed: number;
	/**
	 * Deaths nobody was credited with: a hazard, a fall, or the player's own
	 * device. Comes from the match events, not from the stat rows.
	 */
	suicides: number;
}

export interface ClassPlay {
	name: string;
	games: number;
}

export interface BoardRow {
	user_id: number;
	name: string;
	value: number;
	/** Only on the overall boards: the classes this player took into the night. */
	classes?: ClassPlay[];
}

export interface Board {
	key: string;
	label: string;
	rows: BoardRow[];
}

export interface Boards {
	player_count: number;
	boards: Board[];
	kd_board: BoardRow[];
	wins_board: BoardRow[];
}

export interface ClassBoards extends Boards {
	/** Lower-case class name, used as the tab id. */
	key: string;
	label: string;
}

/**
 * A queue a night actually hosted. The label is the client's own name for it
 * (`ga_queues.name_msg_id` translated), never a list kept in the website.
 */
export interface QueueUsed {
	code: string;
	label: string;
	matches: number;
}

export interface PlayerLine extends Stats {
	user_id: number;
	name: string;
	games: number;
	wins: number;
	kd: number;
	minutes: number;
}

export interface MatchLine {
	instance_id: number;
	map: string;
	/** The queue's short code (`merc`, `1v1`, …). */
	queue: string;
	queue_label: string;
	/** `HH:MM` UTC. */
	time: string;
	started_at: number;
	minutes: number;
	players: number;
	sides: string;
	kills: number;
	healing: number;
	outcome: string | null;
	winning_task_force: number | null;
}

export interface Medic {
	user_id: number;
	name: string;
	healing: number;
	overheal: number;
	eff_pct: number | null;
	rescues: number;
	cleanses: number;
	self_cleanses: number;
	neutralized: number;
	neutralize_casts: number;
	neutralize_stacks: number;
	frenzy_damage: number;
	power_restored: number;
	power_wasted: number;
	protected: number;
	boost_reach: number;
	stomped: number;
}

export interface Loadout {
	user_id: number;
	name: string;
	device_id: number;
	device: string;
	kills: number;
	damage: number;
}

export interface WeaponMeta {
	device_id: number;
	device: string;
	kills: number;
	players: number;
}

export interface Save {
	medic_id: number;
	medic: string;
	saved_id: number;
	saved: string;
	device_id: number;
	device: string;
	n: number;
}

export interface SaveByMedic {
	user_id: number;
	name: string;
	distinct: number;
	total: number;
}

export interface Stomp {
	stomper_id: number;
	stomper: string;
	victim_id: number;
	victim: string;
	stomps: number;
	secs_lost: number;
}

export interface CastEffect {
	category: string;
	victim: string | null;
	stacks: number;
}

export interface BestCast {
	user_id: number;
	name: string;
	total: number;
	stacks: number;
	victims: number;
	device_id: number;
	device: string;
	instance_id: number;
	map: string | null;
	minute: number | null;
	effects: CastEffect[];
}

export interface BestSave {
	user_id: number;
	name: string;
	saved: number;
	targets: string[];
	device_id: number;
	device: string;
	instance_id: number;
	map: string | null;
	minute: number | null;
}

export interface Duo {
	a_id: number;
	a: string;
	b_id: number;
	b: string;
	games: number;
	wins: number;
	win_pct: number;
}

export interface Teams {
	duos: Duo[];
	/** Wins per side, e.g. `{ "1": 9, "2": 6 }`. */
	side_wins: Record<string, number>;
	decided_matches: number;
	undecided_matches: number;
	biggest_lineup: number;
}

/**
 * A highlight is prose with the player names still separable, so each one can be
 * a link. A bare string is text; an object is a player.
 */
export type HighlightSegment = string | { user_id: number; name: string };

export interface Highlight {
	segments: HighlightSegment[];
}

export interface Devices {
	medics: Medic[];
	loadouts: Loadout[];
	weapon_meta: WeaponMeta[];
	saves: Save[];
	saves_by_medic: SaveByMedic[];
	stomps: Stomp[];
	best_neutralize: BestCast | null;
	best_cure: BestCast | null;
	best_save: BestSave | null;
	medic_boards: Board[];
}

export interface PvpReport extends Boards {
	/** `YYYY-MM-DD`, UTC. */
	date: string;
	/** The queues this night hosted, with their names and match counts. */
	queues: QueueUsed[];
	candidate_matches: number;
	no_stats: boolean;
	matches: MatchLine[];
	match_count: number;
	player_count: number;
	totals: Stats;
	player_hours: number;
	first_match: string | null;
	last_match: string | null;
	class_boards: ClassBoards[];
	players: PlayerLine[];
	/** `null` when the night predates device recording. */
	devices: Devices | null;
	teams: Teams;
	highlights: Highlight[];
	/** The signed-in reader, so the page can mark their rows; `null` when signed out. */
	viewer: number | null;
}

/**
 * The pieces the leaderboard section needs: a night's boards, or the whole
 * archive's. `PvpReport` satisfies it, so the report page and the index render
 * the same component rather than two that have to be kept alike.
 */
export interface LeaderboardSet {
	player_count: number;
	boards: Board[];
	kd_board: BoardRow[];
	wins_board: BoardRow[];
	class_boards: ClassBoards[];
	/** The signed-in reader, so the page can mark their rows. */
	viewer?: number | null;
	/** The night's support boards ride on the Medic tab; the archive has none. */
	devices?: Devices | null;
}

/** The archive's boards, from the index endpoint's `all_time`. */
export interface AllTime extends LeaderboardSet {
	matches: number;
	/** The first night on record, `YYYY-MM-DD`, so the page can say what "all time" covers. */
	since: string | null;
}

export interface ReportSummary {
	date: string;
	matches: number;
	players: number;
	kills: number;
	healing: number;
	first_match: string;
	last_match: string;
	/** The queues played that night, with their names. */
	queues: QueueUsed[];
	top: BoardRow | null;
}

export interface ReportIndex {
	/** The queue the list is narrowed to, when it is. */
	queue: string | null;
	/** Every queue the reports cover, for the filter's own options. */
	queues: QueueUsed[];
	reports: ReportSummary[];
	latest: string | null;
	/** Every PvP match on record, narrowed by the same queue filter as the list. */
	all_time: AllTime | null;
}

/** "1234567" -> "1,234,567". The site's numbers are grouped, never abbreviated. */
export function count(value: number): string {
	return Math.round(value).toLocaleString('en-GB');
}

/**
 * "Sunday 8 November 2026" for a UTC day.
 *
 * Spelled out from constants rather than `Intl`: a report's date is the UTC day
 * its matches were played in, and the label is rendered on the server *and* in
 * the browser. `Intl` uses different patterns on Node and in Chromium ("Sunday,
 * 8 November" against "Sunday 8 November"), which is a hydration mismatch — and
 * a mismatch makes Svelte throw the server-rendered document away.
 */
export function nightLabel(date: string): string {
	const { weekday, day, month, year } = parts(date);
	return `${WEEKDAYS[weekday]} ${day} ${MONTHS[month - 1]} ${year}`;
}

/** "Sun 8 Nov" — the index's compact form. */
export function nightShort(date: string): string {
	const { weekday, day, month } = parts(date);
	return `${WEEKDAYS[weekday].slice(0, 3)} ${day} ${MONTHS[month - 1].slice(0, 3)}`;
}

const WEEKDAYS = [
	'Sunday',
	'Monday',
	'Tuesday',
	'Wednesday',
	'Thursday',
	'Friday',
	'Saturday'
] as const;

const MONTHS = [
	'January',
	'February',
	'March',
	'April',
	'May',
	'June',
	'July',
	'August',
	'September',
	'October',
	'November',
	'December'
] as const;

/** The parts of a `YYYY-MM-DD` day. */
function parts(date: string): { weekday: number; day: number; month: number; year: number } {
	const year = Number(date.slice(0, 4));
	const month = Number(date.slice(5, 7));
	const day = Number(date.slice(8, 10));
	// Midday UTC: no timezone can shift the weekday, and the arithmetic is the
	// same in Node and in every browser.
	const weekday = new Date(Date.UTC(year, month - 1, day, 12)).getUTCDay();
	return { weekday, day, month, year };
}

async function getJson<T>(url: string): Promise<T> {
	const response = await fetch(url, {
		headers: { accept: 'application/json' },
		credentials: 'same-origin'
	});
	if (!response.ok) {
		throw new Error(response.status === 404 ? 'not found' : `unavailable (${response.status})`);
	}
	return (await response.json()) as T;
}

export function fetchReportIndex(queue?: string | null) {
	const params = new URLSearchParams();
	if (queue) params.set('queue', queue);
	const query = params.toString();
	return getJson<ReportIndex>(`/api/pvp-reports${query ? `?${query}` : ''}`);
}

export function fetchReport(date: string) {
	return getJson<PvpReport>(`/api/pvp-reports/${encodeURIComponent(date)}`);
}
