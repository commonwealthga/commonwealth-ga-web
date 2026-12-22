/**
 * Shapes returned by `/api/matches/{instance_id}/timeline`.
 *
 * The server has already decided what is worth showing: PvP lists every kill,
 * PvE lists the moments and counts bot kills per minute instead
 * (`bot_kills_per_minute`). Every entry names players by user id; `players`
 * carries their names and sides, so rendering needs no further lookups.
 */

import type { MatchKind } from '$lib/match';

/** A player (named in `players`) or a bot (named inline). */
export type Actor = { user: number } | { bot: string };

export interface PlayerRef {
	name: string;
	task_force: number | null;
	/** Most-played class in the match; null without a scoreboard row. */
	class: string | null;
}

/** What one cleanse-type cast took off one pawn. */
export interface Removed {
	target: Actor | null;
	/** Effect names, e.g. `Burning`; empty when unknown. */
	removed: string[];
}

/** A device an entry names; `id` keys its icon in `/ga-icons/device-icons/`. */
export interface Device {
	id: number;
	name: string;
}

export type TimelineEvent =
	| {
			type: 'kill';
			actor: Actor | null;
			target: Actor;
			device: Device | null;
			assists: number[];
			self_kill: boolean;
			pet: string | null;
			carrier: boolean;
			/** The player a bot victim belonged to (turret, drone), when recorded. */
			owner: number | null;
	  }
	| { type: 'death'; target: number }
	| { type: 'join'; actor: number }
	| { type: 'leave'; actor: number }
	| { type: 'team_change'; actor: number; team: string }
	| { type: 'class_change'; actor: number; class: string | null }
	| { type: 'autobalance'; moved: number }
	| {
			/** Captured: it changed hands. Defended: its holders kept it. */
			type: 'objective_captured' | 'objective_defended';
			/** Empty when nobody was credited; `team` still names the side. */
			players: number[];
			team: number | null;
			/** Ready to read: `“Main Gate”`, `“Payload” (checkpoint 2)`, or `an objective` when unnamed. */
			objective: string;
	  }
	| { type: 'beacon_destroyed'; actor: number; owner: number | null }
	| { type: 'beacon_spawn'; actor: number; owner: number | null }
	| { type: 'deployable_destroyed'; actor: number; owner: number | null; deployable: string | null }
	| { type: 'savior'; actor: number; target: Actor | null; device: Device | null }
	| { type: 'cleanse'; actor: number; device: Device | null; effects: Removed[] }
	| { type: 'neutralize'; actor: number; device: Device | null; effects: Removed[] }
	| {
			type: 'boost_overwrite';
			actor: number;
			owner: number | null;
			device: Device | null;
			wasted_seconds: number;
	  }
	| { type: 'command'; actor: number; command: string; target: Actor | null };

export type TimelineEntry = {
	t: number;
	/** User id -> the class they were playing at that moment, when recorded. */
	classes?: Record<string, string>;
} & TimelineEvent;

export interface MinuteBucket {
	minute: number;
	/** Task force (as a string key) -> bot kills that minute. */
	kills: Record<string, number>;
}

export interface Timeline {
	instance_id: number;
	kind: MatchKind;
	map_name: string;
	map_label: string | null;
	queue_label: string | null;
	outcome: string | null;
	winning_task_force: number | null;
	duration_seconds: number | null;
	players: Record<string, PlayerRef>;
	entries: TimelineEntry[];
	bot_kills_per_minute: MinuteBucket[] | null;
	/** The signed-in user, when there is one. */
	viewer: number | null;
}

export async function fetchTimeline(instanceId: string | number): Promise<Timeline> {
	const response = await fetch(`/api/matches/${instanceId}/timeline`, {
		headers: { accept: 'application/json' },
		credentials: 'same-origin'
	});
	if (!response.ok) {
		throw new Error(
			response.status === 404 ? 'This match is not in the archive.' : `unavailable (${response.status})`
		);
	}
	return (await response.json()) as Timeline;
}

/** Game time as `m:ss` (or `h:mm:ss` past the hour). */
export function clock(seconds: number): string {
	const total = Math.max(0, Math.floor(seconds));
	const h = Math.floor(total / 3600);
	const m = Math.floor((total % 3600) / 60);
	const s = String(total % 60).padStart(2, '0');
	return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${s}` : `${m}:${s}`;
}

/** Every user id an entry involves — how the page finds the viewer's moments. */
export function usersIn(entry: TimelineEntry): number[] {
	const ids: number[] = [];
	const add = (value: Actor | number | null | undefined) => {
		if (typeof value === 'number') ids.push(value);
		else if (value && 'user' in value) ids.push(value.user);
	};
	if ('actor' in entry) add(entry.actor);
	if ('target' in entry) add(entry.target);
	if ('owner' in entry) add(entry.owner);
	if (entry.type === 'kill') entry.assists.forEach((id) => ids.push(id));
	if (entry.type === 'cleanse' || entry.type === 'neutralize')
		entry.effects.forEach((effect) => add(effect.target));
	if (entry.type === 'objective_captured' || entry.type === 'objective_defended')
		entry.players.forEach((id) => ids.push(id));
	return ids;
}
