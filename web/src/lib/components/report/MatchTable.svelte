<script lang="ts">
	/**
	 * Match by match: the night in the order it was played, each row linking to
	 * the match detail the rest of the archive uses.
	 */
	import { count, type MatchLine } from '$lib/report';
	import { outcomeLabel } from '$lib/format';

	let { matches }: { matches: MatchLine[] } = $props();
</script>

<div class="panel-ticks border border-line/80 bg-panel">
	<div class="overflow-x-auto">
		<table class="w-full min-w-[54rem] border-collapse text-sm">
			<thead>
				<tr class="label border-b border-line/60 text-faint">
					<th class="px-4 py-2 text-left font-normal">Time</th>
					<th class="px-2 py-2 text-left font-normal">Match</th>
					<th class="px-2 py-2 text-left font-normal">Map</th>
					<th class="px-2 py-2 text-left font-normal">Queue</th>
					<th class="px-2 py-2 text-right font-normal">Players</th>
					<th class="px-2 py-2 text-right font-normal">Sides</th>
					<th class="px-2 py-2 text-right font-normal">Mins</th>
					<th class="px-2 py-2 text-right font-normal">Kills</th>
					<th class="px-2 py-2 text-right font-normal">Healing</th>
					<th class="px-4 py-2 text-left font-normal">Outcome</th>
				</tr>
			</thead>
			<tbody>
				{#each matches as match (match.instance_id)}
					<tr class="border-t border-line/40 text-dim transition-colors hover:bg-panel-hi">
						<td class="px-4 py-2 whitespace-nowrap font-mono text-xs tabular-nums text-faint">
							{match.time}
						</td>
						<td class="px-2 py-2 whitespace-nowrap">
							<a
								href="/missions/{match.instance_id}"
								class="text-ink transition-colors hover:text-amber">#{match.instance_id}</a
							>
						</td>
						<td class="px-2 py-2">{match.map}</td>
						<td class="px-2 py-2 whitespace-nowrap text-xs text-faint" title={match.queue}>
							{match.queue_label}
						</td>
						<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{match.players}</td>
						<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">{match.sides}</td>
						<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
							{match.minutes.toFixed(1)}
						</td>
						<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{count(match.kills)}</td>
						<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">
							{count(match.healing)}
						</td>
						<td class="px-4 py-2 whitespace-nowrap {match.winning_task_force === 1
							? 'text-ember'
							: match.winning_task_force === 2
								? 'text-steel'
								: 'text-faint'}">
							{outcomeLabel(match.outcome)}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
</div>
