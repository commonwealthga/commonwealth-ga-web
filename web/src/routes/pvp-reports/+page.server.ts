import { apiBase } from '$lib/news/server';
import type { ReportIndex } from '$lib/report';

/**
 * The list of PvP session nights, server-rendered.
 *
 * These are the nights the community actually remembers, so the list belongs in
 * the HTML: a crawler (or anyone with JavaScript off) should still find "8
 * November: 15 matches, 18 players". A missing API is not an error page — the
 * shell and the copy still render, and the page says the list is unavailable.
 *
 * The queue filter lives in the URL (`?queue=merc`), so a filtered list is a
 * shareable link and the server can answer it in one go. The API ignores a queue
 * it does not know, which is the same leniency the archive's filters have.
 */
export const load = async ({
	fetch,
	url
}: {
	fetch: typeof globalThis.fetch;
	url: URL;
}) => {
	const queue = (url.searchParams.get('queue') ?? '').trim();
	const params = new URLSearchParams();
	if (queue) params.set('queue', queue);
	const query = params.toString();

	try {
		const response = await fetch(`${apiBase()}/api/pvp-reports${query ? `?${query}` : ''}`, {
			headers: { accept: 'application/json' }
		});
		if (!response.ok) return { index: null };
		return { index: (await response.json()) as ReportIndex };
	} catch {
		return { index: null };
	}
};
