<script lang="ts">
	import Seo from '$lib/components/Seo.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import Leaderboards from '$lib/components/report/Leaderboards.svelte';
	import MatchTable from '$lib/components/report/MatchTable.svelte';
	import ReportHighlights from '$lib/components/report/ReportHighlights.svelte';
	import SupportPanels from '$lib/components/report/SupportPanels.svelte';
	import TeamPanels from '$lib/components/report/TeamPanels.svelte';
	import Toc from '$lib/components/Toc.svelte';
	import { count, nightLabel, type PvpReport } from '$lib/report';

	/**
	 * One night of PvP play, in full.
	 *
	 * Everything on this page comes from one server-computed report, so the strip
	 * at the top, the boards, the per-player table and the match list cannot
	 * disagree about a single number. The page only formats and links.
	 *
	 * The `<Seo>` takes computed props rather than being chosen inside the head:
	 * a block inside `<svelte:head>` renders a different node tree on the server
	 * and in the browser, and the resulting hydration mismatch makes the client
	 * throw away the server-rendered document — stylesheet included.
	 */
	let {
		data
	}: {
		data: {
			report: PvpReport | null;
			date: string;
			unavailable: boolean;
			previous: string | null;
			next: string | null;
		};
	} = $props();

	const report = $derived(data.report);

	const hours = (minutes: number) => (minutes / 60).toFixed(1);

	/**
	 * The night at a glance. Player-hours rather than wall-clock: two people who
	 * played the whole evening are four player-hours, and that is the number that
	 * says how much play happened.
	 */
	const strip = $derived(
		report
			? [
					{ label: 'Matches', value: count(report.match_count) },
					{ label: 'Players', value: count(report.player_count) },
					{ label: 'Kills', value: count(report.totals.kills) },
					{ label: 'Deaths', value: count(report.totals.deaths) },
					{ label: 'Healing', value: count(report.totals.healing) },
					{ label: 'Damage dealt', value: count(report.totals.damage_dealt) },
					{ label: 'Player-hours', value: report.player_hours.toFixed(1) },
					{
						label: 'Session (UTC)',
						value:
							report.first_match && report.last_match
								? `${report.first_match}–${report.last_match}`
								: '—'
					}
				]
			: []
	);
</script>

<svelte:head>
	<Seo
		title={report
			? `PvP report, ${nightLabel(report.date)} | The Commonwealth`
			: 'PvP report | The Commonwealth'}
		description={report
			? `${report.match_count} PvP matches and ${report.player_count} agents on ${nightLabel(
					report.date
				)} — leaderboards, medics, weapons and the night's records.`
			: 'Session reports for PvP nights on The Commonwealth: leaderboards, medics, weapons and the records worth retelling.'}
	/>
</svelte:head>

<Toc levels="h2">
	<header class="mb-8">
		<p class="label text-ember">PvP report</p>
		<h1 class="heading mt-3 text-[clamp(1.9rem,4.6vw,3rem)]">
			{#if report}
				{nightLabel(report.date)}
			{:else}
				{data.date}
			{/if}
		</h1>
		{#if report}
			<p class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-dim">
				<span class="text-ink">
					{report.match_count} {report.match_count === 1 ? 'match' : 'matches'}
				</span>
				<span class="text-faint">{report.player_count} agents</span>
				{#if report.first_match && report.last_match}
					<span class="text-faint">{report.first_match}–{report.last_match} UTC</span>
				{/if}
				{#each report.queues as queue (queue.code)}
					<span class="label border border-line-hi px-1.5 text-steel">
						{queue.label}
						<span class="text-faint/80">{queue.matches}</span>
					</span>
				{/each}
			</p>
		{/if}
		<p class="mt-3">
			<a href="/pvp-reports" class="label text-ember transition-colors hover:text-amber"
				>← all reports</a
			>
		</p>
	</header>

	{#if !report}
		<Panel label="Report unavailable">
			<p class="text-sm leading-relaxed text-dim">
				{data.unavailable
					? 'The report service is not answering right now. The archive and the match pages still work, and this night will be back as soon as the API is.'
					: 'There is no report for that date.'}
			</p>
		</Panel>
	{:else if report.no_stats}
		<Panel label="Nothing recorded">
			<p class="text-sm leading-relaxed text-dim">
				{report.candidate_matches} PvP {report.candidate_matches === 1 ? 'match was' : 'matches were'}
				played on {nightLabel(report.date)}, but no per-player statistics were recorded for
				{report.candidate_matches === 1 ? 'it' : 'them'} — so there is nothing to report on. This
				affects older matches, from before the statistics sync began capturing them.
			</p>
		</Panel>
	{:else}
		<div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
			{#each strip as cell (cell.label)}
				<div class="panel-ticks border border-line/80 bg-panel p-4">
					<p class="label text-faint">{cell.label}</p>
					<p class="heading mt-2 text-2xl tabular-nums text-ink">{cell.value}</p>
				</div>
			{/each}
		</div>

		<section class="mt-10">
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Leaderboards</h2>
			<Leaderboards {report} />
		</section>

		<section class="mt-10">
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Every player</h2>
			<div class="panel-ticks border border-line/80 bg-panel">
				<div class="overflow-x-auto">
					<table class="w-full min-w-[52rem] border-collapse text-sm">
						<thead>
							<tr class="label border-b border-line/60 text-faint">
								<th class="px-4 py-2 text-left font-normal">Player</th>
								<th class="px-2 py-2 text-right font-normal">Games</th>
								<th class="px-2 py-2 text-right font-normal">W</th>
								<th class="px-2 py-2 text-right font-normal">Kills</th>
								<th class="px-2 py-2 text-right font-normal">Deaths</th>
								<th class="px-2 py-2 text-right font-normal">K/D</th>
								<th class="px-2 py-2 text-right font-normal">Assists</th>
								<th class="px-2 py-2 text-right font-normal">Damage</th>
								<th class="px-2 py-2 text-right font-normal">Taken</th>
								<th class="px-2 py-2 text-right font-normal">Healing</th>
								<th class="px-2 py-2 text-right font-normal">Obj</th>
								<th class="px-2 py-2 text-right font-normal">Bots</th>
								<th class="px-4 py-2 text-right font-normal">Time</th>
							</tr>
						</thead>
						<tbody>
							{#each report.players as player (player.user_id)}
								{@const mine = player.user_id === report.viewer}
								<tr
									class="border-t border-line/40 {mine ? 'bg-ember/10 text-ink' : 'text-dim'}"
								>
									<td class="px-4 py-2 whitespace-nowrap">
										<a
											href="/agents/{player.user_id}"
											class="text-amber transition-colors hover:text-ember hover:underline"
											>{player.name}</a
										>
										{#if mine}
											<span class="label ml-2 text-amber">you</span>
										{/if}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{player.games}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-amber">{player.wins}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{count(player.kills)}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{count(player.deaths)}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{player.kd.toFixed(2)}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
										{count(player.assists)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{count(player.damage_dealt)}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
										{count(player.damage_taken)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">{count(player.healing)}</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
										{count(player.obj_points)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
										{count(player.bot_kills)}
									</td>
									<td class="px-4 py-2 text-right font-mono tabular-nums text-faint">
										{hours(player.minutes)}h
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			</div>
		</section>

		{#if report.devices}
			<section class="mt-10">
				<SupportPanels devices={report.devices} viewer={report.viewer} />
			</section>
		{/if}

		<section class="mt-10">
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Teams</h2>
			<TeamPanels teams={report.teams} viewer={report.viewer} />
		</section>

		<section class="mt-10">
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Match by match</h2>
			<MatchTable matches={report.matches} />
		</section>

		{#if report.highlights.length > 0}
			<section class="mt-10">
				<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Highlights</h2>
				<ReportHighlights highlights={report.highlights} viewer={report.viewer} />
			</section>
		{/if}

		<div class="mt-8 flex items-center justify-between gap-3 border-t border-line/60 pt-4">
			{#if data.previous}
				<a
					href="/pvp-reports/{data.previous}"
					class="label border border-line-hi px-2.5 py-1.5 text-dim transition-colors hover:text-ink"
				>
					← older
				</a>
			{:else}
				<span></span>
			{/if}
			<a href="/pvp-reports" class="label text-faint transition-colors hover:text-dim">all reports</a>
			{#if data.next}
				<a
					href="/pvp-reports/{data.next}"
					class="label border border-line-hi px-2.5 py-1.5 text-dim transition-colors hover:text-ink"
				>
					newer →
				</a>
			{:else}
				<span></span>
			{/if}
		</div>

		<p class="mt-6 max-w-3xl text-sm leading-relaxed text-faint">
			{report.match_count} PvP {report.match_count === 1 ? 'match' : 'matches'} ·
			{report.player_hours.toFixed(1)} player-hours · roster deduplicated: all-zero rows dropped, and a
			reconnect is summed into the one match it was part of. Times are UTC, because that is what the
			game server records.
		</p>
	{/if}
</Toc>
