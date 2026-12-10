<script lang="ts">
	/**
	 * A grid of leaderboard cards: top five, name links through to the agent.
	 *
	 * One component for every board on the page — the eight stat cards, the K/D
	 * and wins boards, each class tab, and the support boards — because they are
	 * all the same thing with a different title.
	 */
	import ClassIcon from './ClassIcon.svelte';
	import { count, type Board, type BoardRow } from '$lib/report';

	let {
		boards,
		kd_board = [],
		wins_board = [],
		extra = [],
		viewer = null
	}: {
		boards: Board[];
		kd_board?: BoardRow[];
		wins_board?: BoardRow[];
		/** Boards that only make sense on one tab, e.g. the Medic support set. */
		extra?: Board[];
		/** The signed-in reader, whose row is marked wherever they appear. */
		viewer?: number | null;
	} = $props();

	const all = $derived([
		...boards,
		{ key: 'kd', label: 'Best K/D (3+ games)', rows: kd_board },
		{ key: 'wins', label: 'Most wins', rows: wins_board },
		...extra
	]);

	/** A K/D is always two decimals; a kill count is never. */
	function value(row: BoardRow, field: string): string {
		return field === 'kd' ? row.value.toFixed(2) : count(row.value);
	}
</script>

<div class="grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
	{#each all as board (board.key)}
		{#if board.rows.length > 0}
			<div class="panel-ticks border border-line/80 bg-panel">
				<header class="border-b border-line/60 px-3.5 py-2.5">
					<h3 class="text-[0.9375rem] font-medium text-amber">{board.label}</h3>
				</header>
				<ol class="px-3.5 py-2">
					{#each board.rows as row, index (row.user_id)}
						{@const mine = row.user_id === viewer}
						<li
							class="-mx-1.5 flex items-baseline gap-2 rounded px-1.5 py-1 text-sm {mine
								? 'bg-ember/10'
								: index === 0
									? 'bg-amber/[0.06]'
									: ''}"
						>
							<span
								class="w-3 shrink-0 text-right font-mono text-xs tabular-nums {index === 0
									? 'text-amber'
									: 'text-faint'}">{index + 1}</span
							>
							<a
								href="/agents/{row.user_id}"
								title={row.classes && row.classes.length > 0
									? row.classes.map((played) => `${played.name} (${played.games})`).join(' · ')
									: ''}
								class="min-w-0 truncate text-amber transition-colors hover:text-ember"
								>{row.name}</a
							>
							{#if mine}
								<span class="label shrink-0 text-amber">you</span>
							{/if}
							<span class="flex shrink-0 items-center gap-0.5">
								{#each row.classes ?? [] as played (played.name)}
									<ClassIcon name={played.name} />
								{/each}
							</span>
							<span
								class="ml-auto shrink-0 text-right font-mono text-sm tabular-nums {index === 0
									? 'text-amber'
									: 'text-ink'}">{value(row, board.key)}</span
							>
						</li>
					{/each}
				</ol>
			</div>
		{/if}
	{/each}
</div>
