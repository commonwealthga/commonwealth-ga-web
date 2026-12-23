/**
 * Map maker client.
 *
 * One stream carries the full state of the user's projects, first on connect
 * and again after every change, so pages only ever draw what arrived last.
 */
import { ApiError } from '$lib/auth';

export interface JobProgress {
	/** Jobs in front of this one, while it waits for its turn. */
	ahead?: number;
	steps?: { id: string; text: string }[];
	step?: string;
	/** Server time (seconds) the step began, and how long it took last time. */
	step_at?: number;
	expected_s?: number | null;
	text?: string | null;
}

export interface Job {
	id: string;
	kind: 'prepare' | 'compare' | 'build';
	state: 'active' | 'done' | 'failed' | 'cancelled';
	name: string;
	error: string;
	detail: string;
	progress?: JobProgress;
}

export interface Version {
	id: number;
	number: number;
	file_name: string;
	summary: string;
	bytes: number;
	sha256: string;
	created_at: number;
	/** False when it changed the payload's route before route markers were kept. */
	can_continue: boolean;
}

export interface Project {
	id: number;
	name: string;
	map: string;
	map_label: string | null;
	/** The game class its maps are for. */
	game_mode: string | null;
	/** The capture points are replaced with a payload. */
	payload: boolean;
	created_at: number;
	/** `from`: the version this copy starts from; `file` is missing in kits made before it existed. */
	kit: {
		bytes: number; packages: number; package_bytes: number; route: boolean; unresolved: string[];
		file?: string | null; from?: number | null;
	} | null;
	draft: { summary: string; skipped: string[]; uploaded_at: number; items: number; excluded: number } | null;
	job: Job | null;
	versions: Version[];
	next_version: number;
}

export interface OtherMap {
	id: number;
	number: number;
	name: string;
	map: string;
	game_mode: string | null;
	by: string;
	summary: string;
	bytes: number;
	file_name: string;
	created_at: number;
}

/** A private match on a custom map, on the game server. */
export interface Playtest {
	user_id: number;
	mine: boolean;
	player: string;
	map_name: string;
	instance_id: number;
	state: 'installing' | 'starting' | 'ready' | 'failed' | 'ended';
	error: string;
	players: number;
}

export interface TestOptions {
	modes: { id: string; label: string }[];
	difficulties: { id: number; label: string }[];
}

export interface MapsState {
	now: number;
	worker_online: boolean;
	projects: Project[];
	others: OtherMap[];
	tests: Playtest[];
}

export interface BaseMap {
	map: string;
	label: string | null;
	category: { id: number; label: string };
	route: boolean;
	/** Can be turned into a payload map. */
	payload?: boolean;
	packages: number;
	package_mb: number;
}

export interface ChangeItem {
	id: string;
	kind: 'added' | 'moved' | 'resized' | 'deleted' | 'route' | 'payload';
	name: string;
	detail: string;
}

/** Follow the user's projects; onlink says whether the stream is connected. */
export function followMaps(onstate: (state: MapsState) => void, onlink: (up: boolean) => void): () => void {
	let source: EventSource;
	let retry: ReturnType<typeof setTimeout>;
	const open = () => {
		source = new EventSource('/api/maps/stream');
		source.addEventListener('state', (event) => {
			onlink(true);
			onstate(JSON.parse((event as MessageEvent<string>).data) as MapsState);
		});
		source.onerror = () => {
			onlink(false);
			// The browser reconnects by itself, except after an error answer.
			if (source.readyState === EventSource.CLOSED) retry = setTimeout(open, 3000);
		};
	};
	open();
	return () => {
		clearTimeout(retry);
		source.close();
	};
}

async function call<T>(method: string, path: string, body?: unknown): Promise<T> {
	const response = await fetch(`/api/maps/${path}`, {
		method,
		credentials: 'same-origin',
		headers: body === undefined ? {} : { 'content-type': 'application/json' },
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	const answer = await response.json().catch(() => ({}));
	if (!response.ok) throw new ApiError(response.status, answer.error ?? `request failed (${response.status})`);
	return answer as T;
}

export const fetchBases = () => call<BaseMap[]>('GET', 'bases');
export const createProject = (name: string, map: string, payload: boolean) =>
	call<{ id: number }>('POST', 'projects', { name, map, payload });
export const deleteProject = (id: number) => call('DELETE', `projects/${id}`);
export const prepareAgain = (id: number) => call('POST', `projects/${id}/prepare`);
export const continueFrom = (id: number, version: number) => call('POST', `projects/${id}/continue/${version}`);
export const fetchChanges = (id: number) =>
	call<{ items: ChangeItem[]; excluded: string[] }>('GET', `projects/${id}/changes`);
export const leaveOut = (id: number, excluded: string[]) => call('POST', `projects/${id}/changes`, { excluded });
export const buildMap = (id: number) => call('POST', `projects/${id}/build`);
export const fetchTestOptions = () => call<TestOptions>('GET', 'test-options');
export const startTest = (version: number, game_mode: string, difficulty: number, task_force: number) =>
	call('POST', `versions/${version}/test`, { game_mode, difficulty, task_force });
export const joinTest = (instance: number, task_force: number) => call('POST', `tests/${instance}/join`, { task_force });
export const stopTest = () => call('POST', 'tests/stop', {});
export const cancelJob = (id: string) => call('POST', `jobs/${id}/cancel`);

/** Upload with progress, which only XMLHttpRequest reports. */
export function uploadMap(id: number, file: File, onprogress: (sent: number) => void) {
	const request = new XMLHttpRequest();
	const done = new Promise<void>((resolve, reject) => {
		request.upload.onprogress = (event) => onprogress(event.loaded);
		request.onload = () => {
			if (request.status === 200) return resolve();
			let message = `upload failed (${request.status})`;
			try {
				message = JSON.parse(request.responseText).error ?? message;
			} catch {
				// Not from our API; keep the plain message.
			}
			reject(new ApiError(request.status, message));
		};
		request.onerror = () => reject(new ApiError(0, 'The connection was lost during the upload.'));
		request.onabort = () => reject(new ApiError(0, ''));
		request.open('POST', `/api/maps/projects/${id}/upload`);
		request.send(file);
	});
	return { done, cancel: () => request.abort() };
}

export const megabytes = (bytes: number) => `${(bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
export const message = (error: unknown) => (error instanceof Error ? error.message : 'Something went wrong.');

/** Scroll just far enough to show an element; nothing moves when it already shows. */
export function reveal(element: HTMLElement | undefined) {
	const calm = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
	element?.scrollIntoView({ block: 'nearest', behavior: calm ? 'auto' : 'smooth' });
}
