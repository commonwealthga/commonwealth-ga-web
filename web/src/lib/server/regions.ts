/**
 * The region list, as the *server* sees it.
 *
 * The pages that name the regions (the home page's facts, the server page's
 * region panel) render on the server, so the names have to be in the HTML: a
 * crawler, or anyone whose JavaScript did not run, should still read that games
 * are played in Europe and NA West.
 *
 * Unlike the browser client this cannot call a relative path — the frontend is
 * its own Node process and has no `/api` of its own — so it goes to the API by
 * its configured origin, exactly as `status.ts` does.
 */
import { env } from '$env/dynamic/private';

export interface ServerRegion {
	id: number;
	label: string;
	default: boolean;
}

const apiBase = () => (env.API_ORIGIN ?? 'http://127.0.0.1:8080').replace(/\/$/, '');

/** The regions change only when an operator edits the site table. */
const TTL_MS = 60_000;

let cached: { at: number; value: ServerRegion[] } | null = null;

/**
 * Enabled regions in preference order; empty when the API cannot answer.
 *
 * An empty list is not an error state here: the copy that lists the regions is
 * simply left out, and the page renders the rest.
 */
export async function regions(fetcher: typeof globalThis.fetch): Promise<ServerRegion[]> {
	if (cached && Date.now() - cached.at < TTL_MS) return cached.value;

	try {
		const response = await fetcher(`${apiBase()}/api/regions`, {
			headers: { accept: 'application/json' }
		});
		if (!response.ok) return [];

		const body = (await response.json()) as { regions?: ServerRegion[] };
		const value = Array.isArray(body.regions) ? body.regions : [];
		cached = { at: Date.now(), value };
		return value;
	} catch {
		return [];
	}
}

/** `Europe · NA West` — or an empty string when there is nothing to name. */
export function regionNames(regions: readonly ServerRegion[]): string {
	return regions.map((region) => region.label).join(' · ');
}
