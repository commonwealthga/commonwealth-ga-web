/**
 * The rating engine a page's numbers came from.
 *
 * The game server picks one of three engines (`cs_settings.active_mmr_engine`)
 * and every endpoint that returns ratings also returns the code it read them
 * from, so a page never has to assume which is live. The names here are the
 * ones `MmrService.hpp` documents the engines with:
 *
 * - `wl`   — win/loss Elo
 * - `perf` — performance-adjusted Elo
 * - `team` — team-awarded Elo, one delta per side
 *
 * An unknown code means the server has grown an engine this build has not
 * learned a name for: say "rating engine" rather than mislabel the numbers.
 */
export function engineLabel(code: string | null | undefined): string {
	if (code === 'wl') return 'win/loss engine';
	if (code === 'perf') return 'performance engine';
	if (code === 'team') return 'team engine';
	return 'rating engine';
}
