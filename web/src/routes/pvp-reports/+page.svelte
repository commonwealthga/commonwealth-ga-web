<script lang="ts">
	import Seo from '$lib/components/Seo.svelte';
	import Leaderboards from '$lib/components/report/Leaderboards.svelte';
	import Toc from '$lib/components/Toc.svelte';
	import { count, nightLabel, nightShort, type ReportIndex } from '$lib/report';

	/**
	 * The PvP archive: the boards over every match on record, then every night
	 * that has a report, newest first.
	 *
	 * A report is a night, not a page: the rows in the list are dated, and each
	 * one says what the night held before anybody clicks it — how many matches,
	 * how many agents, and who topped the kills. The boards above them are the
	 * same cards one night gets, summed over the whole archive, which is the
	 * question a reader arrives with more often than "how did last Sunday go".
	 */
	let { data }: { data: { index: ReportIndex | null } } = $props();

	const reports = $derived(data.index?.reports ?? []);
	/** The boards over every PvP match on record, or `null` before the first one. */
	const allTime = $derived(data.index?.all_time ?? null);
	/** The queues the page can filter by, straight from the API. */
	const queues = $derived(data.index?.queues ?? []);
	const active = $derived(data.index?.queue ?? null);

	/** The queue being read, for the sentence that says what the boards cover. */
	const activeLabel = $derived(
		active ? (queues.find((queue) => queue.code === active)?.label ?? active) : null
	);

	/** A filtered list is a URL, so it can be shared and the back button works. */
	const href = (code: string | null) =>
		code ? `/pvp-reports?queue=${encodeURIComponent(code)}` : '/pvp-reports';
</script>

<svelte:head>
	<Seo
		title="PvP session reports | The Commonwealth"
		description="PvP nights on The Commonwealth, each folded into leaderboards, medics, weapons and the records worth retelling — and the boards over every match on record."
	/>
</svelte:head>

<Toc levels="h2">
	<header class="mb-8">
		<p class="label text-ember">After action</p>
		<h1 class="heading mt-3 text-[clamp(2rem,5vw,3.25rem)]">PvP reports</h1>
		<p class="mt-4 max-w-2xl text-base leading-relaxed text-dim">
			Every night of PvP play, one page each: who topped the boards, which medic held the line, what
			the weapons were, and the records that only exist because the server records device
			statistics. Whichever PvP queues the server ran that night — Mercenary, duels, beta maps — are
			the ones the page reports on, named the way the game names them.
		</p>
	</header>

	{#if queues.length > 0}
		<nav class="mb-5 flex flex-wrap items-center gap-1.5" aria-label="Filter by queue">
			<a
				href={href(null)}
				class="label border px-3 py-1.5 transition-colors {active === null
					? 'border-ember/60 text-ember'
					: 'border-line/80 text-faint hover:text-dim'}"
				aria-current={active === null ? 'page' : undefined}
			>
				All queues
			</a>
			{#each queues as queue (queue.code)}
				<a
					href={href(queue.code)}
					class="label border px-3 py-1.5 transition-colors {active === queue.code
						? 'border-ember/60 text-ember'
						: 'border-line/80 text-faint hover:text-dim'}"
					aria-current={active === queue.code ? 'page' : undefined}
				>
					{queue.label}
					<span class="ml-1.5 text-faint/80">{queue.matches}</span>
				</a>
			{/each}
		</nav>
	{/if}

	{#if allTime}
		<section>
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">
				All time leaderboards
			</h2>
			<p class="mb-4 max-w-3xl text-sm leading-relaxed text-faint">
				{count(allTime.matches)} PvP {allTime.matches === 1 ? 'match' : 'matches'} and
				{allTime.player_count} agents{#if allTime.since}, from {nightLabel(allTime.since)} onwards{/if}{#if activeLabel}
					— {activeLabel} only{/if}. The same cards a night gets, summed over everything the
				server has recorded.
			</p>
			<Leaderboards report={allTime} />
		</section>
	{/if}

	<section class="mt-10">
		<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Every night</h2>

		{#if reports.length === 0}
			<div class="panel-ticks border border-line/90 bg-panel px-5 py-6">
				<p class="text-sm leading-relaxed text-dim">
					{#if !data.index}
						The report service is not answering right now. The archive and the match pages still
						work.
					{:else if active}
						No {activeLabel} night has a report yet.
						<a href={href(null)} class="text-ember transition-colors hover:text-amber">All queues →</a>
					{:else}
						No PvP night has a report yet. The first one appears as soon as a PvP match with player
						statistics is recorded.
					{/if}
				</p>
			</div>
		{:else}
			<div class="panel-ticks border border-line/90 bg-panel">
				<div
					class="label hidden border-b border-line/80 px-4 py-2.5 text-faint sm:grid sm:grid-cols-[minmax(0,1fr)_minmax(0,11rem)_5rem_4.5rem_5.5rem_7rem] sm:gap-3"
				>
					<span>Night</span>
					<span>Queues</span>
					<span class="text-right">Matches</span>
					<span class="text-right">Agents</span>
					<span class="text-right">Kills</span>
					<span class="text-right">Top killer</span>
				</div>
				<ul>
					{#each reports as report (report.date)}
						<li class="border-b border-line/50 last:border-b-0">
							<a
								href="/pvp-reports/{report.date}"
								class="group relative grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-4 py-3 transition-colors hover:bg-panel-hi/70 sm:grid-cols-[minmax(0,1fr)_minmax(0,11rem)_5rem_4.5rem_5.5rem_7rem] sm:gap-3"
							>
								<span
									class="absolute inset-y-0 left-0 w-[2px] bg-ember opacity-0 transition-opacity group-hover:opacity-100"
								></span>
								<span class="min-w-0">
									<span class="block truncate text-sm text-ink group-hover:text-amber"
										>{nightLabel(report.date)}</span
									>
									<span class="label mt-0.5 block text-faint">
										{report.first_match}–{report.last_match} UTC
									</span>
								</span>
								<span class="hidden min-w-0 flex-wrap gap-1 sm:flex">
									{#each report.queues as queue (queue.code)}
										<span class="label border border-line-hi px-1.5 text-steel">{queue.label}</span>
									{/each}
								</span>
								<span class="label hidden text-right tabular-nums text-dim sm:block">
									{report.matches}
								</span>
								<span class="label hidden text-right tabular-nums text-dim sm:block">
									{report.players}
								</span>
								<span class="label hidden text-right tabular-nums text-dim sm:block">
									{count(report.kills)}
								</span>
								<span class="label hidden min-w-0 text-right text-faint sm:block">
									{#if report.top}
										<span class="block truncate">{report.top.name}</span>
										<span class="block tabular-nums">{count(report.top.value)}</span>
									{:else}
										—
									{/if}
								</span>
								<span class="label col-span-2 mt-0.5 block text-faint sm:hidden">
									{report.queues.map((queue) => queue.label).join(' · ')} · {report.matches} matches
									· {report.players} agents
								</span>
							</a>
						</li>
					{/each}
				</ul>
			</div>

			<p class="mt-6 max-w-3xl text-sm leading-relaxed text-faint">
				Reports are computed from the snapshot the site already reads — there is no stored copy, so
				a night's numbers are always as current as the last snapshot.
				{nightShort(reports[reports.length - 1].date)} is the oldest night on record.
			</p>
		{/if}
	</section>
</Toc>
