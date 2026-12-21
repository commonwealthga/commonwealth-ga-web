<script lang="ts">
	/**
	 * One match as a timeline of what happened.
	 *
	 * The API has already chosen the granularity: a PvP match lists every kill, a
	 * PvE match lists its moments and draws the bot killing as a per-minute
	 * chart. This page only turns entries into sentences. A signed-in player's
	 * own moments are highlighted so they can find themselves in a long match.
	 */
	import { page } from '$app/stores';
	import BotKillChart from '$lib/components/BotKillChart.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import Seo from '$lib/components/Seo.svelte';
	import {
		clock,
		fetchTimeline,
		usersIn,
		type Actor,
		type Timeline,
		type TimelineEntry
	} from '$lib/timeline';

	const instanceId = $derived($page.params.id ?? '');

	let timeline = $state<Timeline | null>(null);
	let phase = $state<'loading' | 'ready' | 'error'>('loading');
	let problem = $state('');

	$effect(() => {
		const id = instanceId;
		let cancelled = false;
		phase = 'loading';

		fetchTimeline(id)
			.then((data) => {
				if (cancelled) return;
				timeline = data;
				phase = 'ready';
			})
			.catch((err: unknown) => {
				if (cancelled) return;
				problem = err instanceof Error ? err.message : String(err);
				phase = 'error';
			});

		return () => {
			cancelled = true;
		};
	});

	const outcomeLabel = (t: Timeline) => {
		if (t.outcome === 'STALEMATE') return 'Stalemate';
		if (t.winning_task_force === 1) return 'Attackers won';
		if (t.winning_task_force === 2) return 'Defenders won';
		if (t.outcome === 'ABANDONED') return 'Abandoned';
		return 'No result recorded';
	};

	const tone = (taskForce: number | null | undefined) =>
		taskForce === 1 ? 'text-ember' : taskForce === 2 ? 'text-steel' : 'text-ink';

	const mine = (entry: TimelineEntry, viewer: number | null) =>
		viewer !== null && usersIn(entry).includes(viewer);

	const isUser = (actor: Actor | null): actor is { user: number } =>
		actor !== null && 'user' in actor;
</script>

<svelte:head>
	<Seo
		title={timeline
			? `Timeline — ${timeline.map_label ?? timeline.map_name} — The Commonwealth`
			: 'Match timeline — The Commonwealth'}
		description="What happened in one Global Agenda mission on The Commonwealth, minute by minute."
	/>
</svelte:head>

{#snippet player(id: number | null)}
	{#if id === null}
		<span class="text-dim">someone</span>
	{:else}
		{@const ref = timeline?.players[String(id)]}
		<a
			href="/agents/{id}"
			class="{tone(ref?.task_force)} transition-colors hover:underline"
			>{ref?.name ?? 'Unknown player'}</a
		>
	{/if}
{/snippet}

{#snippet who(actor: Actor | null)}
	{#if actor === null}
		<span class="text-dim">something</span>
	{:else if isUser(actor)}
		{@render player(actor.user)}
	{:else}
		<span class="text-dim">{actor.bot}</span>
	{/if}
{/snippet}

{#snippet possessive(id: number | null)}
	{#if id === null}
		<span class="text-dim">an enemy</span>'s
	{:else}
		{@render player(id)}'s
	{/if}
{/snippet}

{#snippet using(device: string | null)}
	{#if device}<span class="text-faint"> with {device}</span>{/if}
{/snippet}

{#snippet sentence(entry: TimelineEntry)}
	{#if entry.type === 'kill'}
		{#if entry.self_kill && isUser(entry.target)}
			{@render player(entry.target.user)} killed themselves{@render using(entry.device)}
		{:else}
			{@render who(entry.actor)}
			{#if entry.pet}<span class="text-faint">'s {entry.pet}</span>{/if}
			killed {@render who(entry.target)}{@render using(entry.device)}
		{/if}
		{#if entry.assists.length > 0}
			<span class="text-faint">
				— assist:
				{#each entry.assists as id, i (id)}{#if i > 0},
					{/if}{@render player(id)}{/each}
			</span>
		{/if}
		{#if entry.carrier}
			<span class="label ml-1 border border-amber/50 px-1 text-amber">beacon carrier</span>
		{/if}
	{:else if entry.type === 'death'}
		{@render player(entry.target)} died
	{:else if entry.type === 'join'}
		{@render player(entry.actor)} <span class="text-dim">joined</span>
	{:else if entry.type === 'leave'}
		{@render player(entry.actor)} <span class="text-dim">left</span>
	{:else if entry.type === 'team_change'}
		{@render player(entry.actor)} switched to the {entry.team}
	{:else if entry.type === 'class_change'}
		{@render player(entry.actor)} switched class{#if entry.class}&nbsp;to {entry.class}{/if}
	{:else if entry.type === 'autobalance'}
		<span class="text-dim"
			>Teams auto-balanced{#if entry.moved > 0}&nbsp;— {entry.moved}
				{entry.moved === 1 ? 'player' : 'players'} moved{/if}</span
		>
	{:else if entry.type === 'objective_captured'}
		{#each entry.players as id, i (id)}{#if i > 0},
			{/if}{@render player(id)}{/each} captured an objective
	{:else if entry.type === 'beacon_destroyed'}
		{@render player(entry.actor)} destroyed {@render possessive(entry.owner)} beacon
	{:else if entry.type === 'beacon_spawn'}
		{@render player(entry.actor)} spawned at {@render possessive(entry.owner)} beacon
	{:else if entry.type === 'deployable_destroyed'}
		{@render player(entry.actor)} destroyed {@render possessive(entry.owner)}
		{entry.deployable ?? 'deployable'}
	{:else if entry.type === 'savior'}
		{@render player(entry.actor)} saved
		{#if entry.target && isUser(entry.target) && entry.target.user === entry.actor}themselves{:else}{@render who(
				entry.target
			)}{/if}{@render using(entry.device)}
	{:else if entry.type === 'cleanse'}
		{@render player(entry.actor)} cleansed {@render who(entry.target)}{@render using(entry.device)}
	{:else if entry.type === 'boost_overwrite'}
		{@render player(entry.actor)} overwrote {@render possessive(entry.owner)}
		{entry.device ?? 'boost'}
		{#if entry.wasted_seconds > 0}<span class="text-faint">({entry.wasted_seconds}s wasted)</span
			>{/if}
	{:else if entry.type === 'command'}
		{@render player(entry.actor)} used <code class="text-amber">{entry.command}</code>
		{#if entry.target}<span class="text-faint">on</span> {@render who(entry.target)}{/if}
	{/if}
{/snippet}

<p class="label">
	<a href="/missions/{instanceId}" class="text-faint transition-colors hover:text-ember"
		>← Match details</a
	>
</p>

{#if phase === 'loading'}
	<div class="mt-6 flex flex-col gap-3">
		<div class="h-8 w-2/3 animate-pulse bg-line/40"></div>
		<div class="h-4 w-1/3 animate-pulse bg-line/30"></div>
		<div class="mt-4 h-64 animate-pulse bg-line/20"></div>
	</div>
{:else if phase === 'error'}
	<Panel label="Timeline" class="mt-6">
		<p class="text-sm leading-relaxed text-dim">{problem}</p>
		<p class="mt-3">
			<a href="/missions" class="label text-ember transition-colors hover:text-amber"
				>Back to the archive →</a
			>
		</p>
	</Panel>
{:else if timeline}
	<header class="mt-4 mb-8">
		<div class="flex flex-wrap items-center gap-3">
			<span
				class="label border border-line-hi px-2 py-1 {timeline.kind === 'pvp'
					? 'text-ember'
					: 'text-steel'}">{timeline.kind === 'pvp' ? 'PvP' : 'PvE'}</span
			>
			<span class="label text-faint">match #{timeline.instance_id} · timeline</span>
		</div>
		<h1 class="heading mt-3 text-[clamp(1.9rem,4.6vw,3rem)]">
			{timeline.map_label ?? timeline.map_name}
		</h1>
		<p class="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-sm text-dim">
			{#if timeline.queue_label}<span class="text-ink">{timeline.queue_label}</span>{/if}
			<span>{outcomeLabel(timeline)}</span>
			{#if timeline.duration_seconds !== null}
				<span class="text-faint">{clock(timeline.duration_seconds)} long</span>
			{/if}
			{#if timeline.viewer !== null}
				<span class="label border-l-2 border-ember pl-2 text-faint"
					>your moments are highlighted</span
				>
			{/if}
		</p>
	</header>

	{#if timeline.bot_kills_per_minute && timeline.bot_kills_per_minute.length > 0}
		<Panel label="The fighting" class="mb-6">
			<BotKillChart buckets={timeline.bot_kills_per_minute} />
		</Panel>
	{/if}

	{#if timeline.entries.length === 0}
		<Panel label="Timeline">
			<p class="text-sm leading-relaxed text-dim">No timeline was recorded for this match.</p>
		</Panel>
	{:else}
		<ol class="border-l border-line">
			{#each timeline.entries as entry, i (i)}
				<li
					class="flex gap-4 border-l-2 py-1.5 pr-2 pl-3 text-sm leading-relaxed {mine(
						entry,
						timeline.viewer
					)
						? 'border-ember bg-ember/10'
						: 'border-transparent'}"
				>
					<span class="w-14 shrink-0 text-right font-mono text-faint tabular-nums"
						>{clock(entry.t)}</span
					>
					<span class="text-ink">{@render sentence(entry)}</span>
				</li>
			{/each}
		</ol>
		{#if timeline.kind === 'pve'}
			<p class="label mt-4 text-faint">
				Bot kills are counted in the chart above rather than listed one by one.
			</p>
		{/if}
	{/if}
{/if}
