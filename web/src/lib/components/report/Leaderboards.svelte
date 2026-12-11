<script lang="ts">
	/**
	 * The leaderboards, one tab per class that was actually played.
	 *
	 * A player's night is per class as well as overall, because the classes do
	 * different things: mixing a Medic's healing into an Assault's kill board
	 * would compare jobs, not players. The Overall tab is every stat each player
	 * earned on any class; a class tab is the same treatment over only what they
	 * did on that class, and its K/D floor counts games *on that class*.
	 *
	 * It takes a `LeaderboardSet` rather than a report, because the index shows
	 * the same cards over the whole archive instead of over one night.
	 */
	import BoardGrid from './BoardGrid.svelte';
	import ClassIcon from './ClassIcon.svelte';
	import type { LeaderboardSet } from '$lib/report';

	let { report }: { report: LeaderboardSet } = $props();

	let active = $state('overall');

	const tabs = $derived([
		// Overall is not a class, so it carries no class icon.
		{ key: 'overall', label: 'Overall', players: report.player_count, className: null as string | null },
		...report.class_boards.map((group) => ({
			key: group.key,
			label: group.label,
			players: group.player_count,
			className: group.label as string | null
		}))
	]);
</script>

{#if report.class_boards.length > 0}
	<div class="mb-3 flex flex-wrap gap-1.5">
		{#each tabs as tab (tab.key)}
			<button
				type="button"
				class="label flex items-center gap-2 border px-3 py-1.5 transition-colors {active ===
				tab.key
					? 'border-ember/60 text-ember'
					: 'border-line/80 text-faint hover:text-dim'}"
				aria-pressed={active === tab.key}
				onclick={() => (active = tab.key)}
			>
				{#if tab.className}
					<ClassIcon name={tab.className} size={16} />
				{/if}
				{tab.label}
				<span class="text-faint/80">{tab.players}</span>
			</button>
		{/each}
	</div>
{/if}

<div class:hidden={active !== 'overall'}>
	<BoardGrid
		boards={report.boards}
		kd_board={report.kd_board}
		wins_board={report.wins_board}
		viewer={report.viewer}
	/>
</div>

{#each report.class_boards as group (group.key)}
	<div class:hidden={active !== group.key}>
		<BoardGrid
			boards={group.boards}
			kd_board={group.kd_board}
			wins_board={group.wins_board}
			extra={group.key === 'medic' && report.devices ? report.devices.medic_boards : []}
			viewer={report.viewer}
		/>
	</div>
{/each}
