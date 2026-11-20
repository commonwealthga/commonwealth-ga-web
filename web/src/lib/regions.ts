/**
 * The regions the site offers games in.
 *
 * Read from the server's own site list, so a region appears here as soon as a
 * volunteer's node is enabled and disappears when it is retired — no copy edit.
 * The list is small and changes rarely, so one fetch serves every component on
 * the page for the life of the page.
 */
import { browser } from '$app/environment';

export interface Region {
	id: number;
	/** The region's own name, e.g. `Europe` or `NA West`. */
	label: string;
	/** Where games land unless the player picks otherwise in game. */
	default: boolean;
}

export interface RegionList {
	regions: Region[];
	/** The default region's id, when there is one. */
	default: number | null;
}

const EMPTY: RegionList = { regions: [], default: null };

let pending: Promise<RegionList> | null = null;

/**
 * The region list, fetched once and shared.
 *
 * A failure resolves to an empty list rather than rejecting: every caller is
 * decoration (a filter, a line of copy), and none of them should turn a page
 * into an error. The promise is dropped on failure so a later caller retries.
 */
export function fetchRegions(): Promise<RegionList> {
	// The shared promise is per page load, not per process: on the server it
	// would outlive the request that created it and go stale.
	if (!browser) return request();
	pending ??= request().catch((error: unknown) => {
		pending = null;
		throw error;
	});
	return pending;
}

async function request(): Promise<RegionList> {
	try {
		const response = await fetch('/api/regions', { headers: { accept: 'application/json' } });
		if (!response.ok) return EMPTY;
		const body = (await response.json()) as Partial<RegionList>;
		return {
			regions: Array.isArray(body.regions) ? body.regions : [],
			default: typeof body.default === 'number' ? body.default : null
		};
	} catch {
		return EMPTY;
	}
}

/** `Europe · NA West` — the regions, in the order the server offers them. */
export function regionNames(regions: readonly Region[]): string {
	return regions.map((region) => region.label).join(' · ');
}
