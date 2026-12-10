<script lang="ts">
	/**
	 * The night's team facts: who won which side, and who kept winning together.
	 *
	 * A side comes from each player's longest stint in a match, so somebody who
	 * registered a few seconds on one side before settling on the other is not
	 * counted on both. Matches with no recorded winner still count for who played
	 * — they just cannot decide a side, which is why decided matches are counted
	 * separately. There is no per-player record table: every number it would show
	 * is already on the per-player table above it.
	 */
	import type { Teams } from '$lib/report';

	let {
		teams,
		viewer = null
	}: {
		teams: Teams;
		/** The signed-in reader, whose name is marked wherever it appears. */
		viewer?: number | null;
	} = $props();

	/** The signed-in reader's own name, marked the way the rest of the site does. */
	const mine = (user_id: number) => user_id === viewer;

	const sideWins = $derived(
		Object.entries(teams.side_wins)
			.map(([side, wins]) => ({
				side: side === '1' ? 'Attackers' : side === '2' ? 'Defenders' : `Side ${side}`,
				wins
			}))
			.sort((a, b) => b.wins - a.wins)
	);
</script>

<div class="space-y-4">
	<div class="grid gap-3 sm:grid-cols-3">
		<div class="panel-ticks border border-line/80 bg-panel p-4">
			<p class="label text-faint">Decided matches</p>
			<p class="mt-1.5 font-mono text-2xl tabular-nums text-ink">{teams.decided_matches}</p>
			<p class="mt-1 text-xs text-faint">
				{#if teams.undecided_matches > 0}
					plus {teams.undecided_matches} with no winner recorded
				{:else}
					every match had a winner
				{/if}
			</p>
		</div>
		<div class="panel-ticks border border-line/80 bg-panel p-4">
			<p class="label text-faint">Side wins</p>
			<p class="mt-1.5 font-mono text-2xl tabular-nums text-ink">
				{#if sideWins.length > 0}
					{sideWins[0].wins}–{sideWins.length > 1 ? sideWins[1].wins : 0}
				{:else}
					—
				{/if}
			</p>
			<p class="mt-1 text-xs text-faint">
				{#if sideWins.length > 0}
					{sideWins[0].side.toLowerCase()} took the night
				{:else}
					no side won a match
				{/if}
			</p>
		</div>
		<div class="panel-ticks border border-line/80 bg-panel p-4">
			<p class="label text-faint">Biggest lineup</p>
			<p class="mt-1.5 font-mono text-2xl tabular-nums text-ink">{teams.biggest_lineup}</p>
			<p class="mt-1 text-xs text-faint">on one side in one match</p>
		</div>
	</div>

	<div class="grid gap-3">
		<div class="panel-ticks border border-line/80 bg-panel">
			<header class="border-b border-line/60 px-3.5 py-2.5">
				<h3 class="text-[0.9375rem] font-medium text-amber">Partnerships</h3>
			</header>
			{#if teams.duos.length === 0}
				<p class="px-3.5 py-3 text-sm text-faint">
					Nobody shared a side more than once tonight — which is what a free-for-all of whoever
					turned up looks like.
				</p>
			{:else}
				<ul class="px-3.5 py-2">
					{#each teams.duos as duo (duo.a_id + '-' + duo.b_id)}
						<li
							class="-mx-1 flex items-baseline gap-1.5 rounded px-1 py-1 text-sm text-dim {mine(
								duo.a_id
							) || mine(duo.b_id)
								? 'bg-ember/10 text-ink'
								: ''}"
						>
							<a
								href="/agents/{duo.a_id}"
								class="text-amber transition-colors hover:text-ember {mine(duo.a_id)
									? 'font-semibold'
									: ''}">{duo.a}</a
							>
							<span class="text-faint">+</span>
							<a
								href="/agents/{duo.b_id}"
								class="text-amber transition-colors hover:text-ember {mine(duo.b_id)
									? 'font-semibold'
									: ''}">{duo.b}</a
							>
							<span class="ml-auto shrink-0 font-mono text-xs tabular-nums text-faint">
								{duo.wins}–{duo.games - duo.wins}
								<span class="text-dim">{duo.win_pct}%</span>
							</span>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	</div>
</div>
