import { playerCount, playersSentence } from '$lib/server/status';
import { regionNames, regions } from '$lib/server/regions';

/**
 * The home page states the count in its own copy — "3 players in-game right now"
 * — so it exists in the HTML a search engine or an assistant reads, not only in
 * the panel that fills in once JavaScript connects.
 */
export const load = async ({ fetch }: { fetch: typeof globalThis.fetch }) => {
	const [count, regionList] = await Promise.all([playerCount(fetch), regions(fetch)]);
	return {
		count,
		sentence: playersSentence(count),
		regions: regionList,
		regionNames: regionNames(regionList)
	};
};
