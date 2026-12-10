import { error } from '@sveltejs/kit';
import { apiBase } from '$lib/news/server';
import type { PvpReport, ReportIndex } from '$lib/report';

/**
 * One night's PvP report, server-rendered.
 *
 * Rendering it here rather than fetching in the browser matters: a report is the
 * kind of page people link to each other ("look at the 8th"), and the numbers
 * deserve to be in the HTML a crawler sees. It also means a date nobody played on
 * has a real 404 instead of an empty shell.
 */
export const load = async ({
	fetch,
	params
}: {
	fetch: typeof globalThis.fetch;
	params: { date: string };
}) => {
	const date = (params.date ?? '').trim();
	if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) {
		error(404, 'No report for that date');
	}

	const get = async (path: string) =>
		fetch(`${apiBase()}${path}`, { headers: { accept: 'application/json' } });

	let report: PvpReport | null = null;
	try {
		const response = await get(`/api/pvp-reports/${date}`);
		if (response.status === 404) {
			error(404, 'No PvP matches were played on that day');
		}
		if (!response.ok) {
			// The API being down is not "this night never happened": say so and let
			// the page offer the index, rather than lying about the archive.
			return { report: null, date, unavailable: true, previous: null, next: null };
		}
		report = (await response.json()) as PvpReport;
	} catch (cause) {
		if (cause && typeof cause === 'object' && 'status' in cause) throw cause;
		return { report: null, date, unavailable: true, previous: null, next: null };
	}

	// Neighbours, for the pager. The index is cached by the API, so this is one
	// cheap call for a link in each direction.
	let previous: string | null = null;
	let next: string | null = null;
	try {
		const response = await get('/api/pvp-reports');
		if (response.ok) {
			const index = (await response.json()) as ReportIndex;
			// Newest first: the older night comes after this one in the list.
			const at = index.reports.findIndex((entry) => entry.date === date);
			if (at >= 0) {
				previous = index.reports[at + 1]?.date ?? null;
				next = index.reports[at - 1]?.date ?? null;
			}
		}
	} catch {
		// A missing pager is not worth failing the page for.
	}

	return { report, date, unavailable: false, previous, next };
};
