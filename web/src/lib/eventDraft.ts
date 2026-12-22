/** Community events (captain drafts): types and API client. */

export const CLASSES = ['Assault', 'Medic', 'Recon', 'Robotic'] as const;

/** Buckets: 0 pool, 1 / 2 teams, 3 bench. */
export type Bucket = 0 | 1 | 2 | 3;

export interface EventPlayer {
	user_id: number;
	username: string;
	classes_mask: number;
	point_tank: boolean;
	paingunner: boolean;
	slot: Bucket;
	pick_seq: number;
	/** Class bit a captain or organizer wants them on; 0 or absent = none. */
	assigned_class?: number;
	online: boolean;
	profile_id: number;
	mmr: Record<string, number>;
	mmr_effective: number;
}

export interface MapDetail {
	map_game_id: number;
	label: string;
	gameplay_type?: number;
}

export interface EventSnapshot {
	token: string;
	title: string;
	state: 'open' | 'picking' | 'ended';
	queue_id: number;
	queue_label?: string;
	rev: number;
	creator_user_id: number;
	organizers: number[];
	captains: { '1': number | null; '2': number | null };
	last_pick: { user_id: number; slot: 1 | 2; by: number | null } | null;
	map_mode: 'rotation' | 'random';
	pinned_map_game_id: number | null;
	maps: number[];
	/** Position in `maps` of the map played next in rotation. */
	next_map_index: number;
	map_details: MapDetail[];
	team_cap: number;
	team_mmr: { '1': number; '2': number };
	players: EventPlayer[];
	matches: { instance_id: number; map_game_id: number; started_at: number; ended_at: number }[];
	ended_reason: string;
}

export interface EventOptions {
	queues: { queue_id: number; label: string; kind: string; team_cap: number }[];
	map_groups: { id: number; label: string; maps: { map_game_id: number; label: string }[] }[];
	classes: string[];
}

export class EventError extends Error {
	constructor(
		public code: string,
		message: string
	) {
		super(message);
	}
}

async function json<T>(response: Response): Promise<T> {
	const body = await response.json().catch(() => ({}));
	if (!response.ok) {
		throw new EventError(body.error ?? 'error', body.message ?? 'Something went wrong.');
	}
	return body as T;
}

export const fetchOptions = () => fetch('/api/events/options').then((r) => json<EventOptions>(r));

export const fetchPrefs = () =>
	fetch('/api/me/event-prefs').then((r) =>
		json<{ classes_mask: number; point_tank: boolean; paingunner: boolean }>(r)
	);

export interface MyEvent {
	token: string;
	title: string;
	state: 'open' | 'picking';
	queue_label: string;
	players: number;
}

/** The active events the signed-in player organizes, newest first. */
export const fetchMyEvents = () =>
	fetch('/api/me/events')
		.then((r) => json<{ events: MyEvent[] }>(r))
		.then((r) => r.events);

export const createEvent = (title: string, queue_id: number) =>
	fetch('/api/events', {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify({ title, queue_id })
	}).then((r) => json<{ token: string }>(r));

export const fetchEvent = (token: string) =>
	fetch(`/api/events/${token}`).then((r) => json<EventSnapshot>(r));

/** POST an action; resolves to the fresh snapshot. */
export const act = (token: string, action: string, body: Record<string, unknown> = {}) =>
	fetch(`/api/events/${token}/${action}`, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify(body)
	})
		.then((r) => json<{ event: EventSnapshot }>(r))
		.then((r) => r.event);

/** Live updates; EventSource reconnects by itself. Returns an unsubscribe. */
export function watch(token: string, onSnapshot: (s: EventSnapshot) => void): () => void {
	const source = new EventSource(`/api/events/${token}/stream`);
	source.addEventListener('event', (e) => {
		try {
			onSnapshot(JSON.parse((e as MessageEvent).data) as EventSnapshot);
		} catch {
			/* a malformed frame is skipped; the next one carries the whole state */
		}
	});
	return () => source.close();
}

export const classesOf = (mask: number) => CLASSES.filter((_, bit) => mask & (1 << bit));

export const isOrganizer = (e: EventSnapshot, user: number | null) =>
	user !== null && e.organizers.includes(user);

export const captainSlot = (e: EventSnapshot, user: number | null): 0 | 1 | 2 =>
	user === null ? 0 : e.captains['1'] === user ? 1 : e.captains['2'] === user ? 2 : 0;

/** Class profile ids as the game reports them for a logged-in character. */
const CLASS_BY_PROFILE: Record<number, (typeof CLASSES)[number]> = {
	680: 'Assault',
	567: 'Medic',
	681: 'Recon',
	679: 'Robotic'
};

/** The class a player is on right now, or null when offline or unknown. */
export const currentClass = (p: Pick<EventPlayer, 'online' | 'profile_id'>) =>
	p.online ? (CLASS_BY_PROFILE[p.profile_id] ?? null) : null;
