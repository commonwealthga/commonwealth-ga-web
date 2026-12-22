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
	import ClassIcon from '$lib/components/report/ClassIcon.svelte';
	import DeviceIcon from '$lib/components/report/DeviceIcon.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import Seo from '$lib/components/Seo.svelte';
	import {
		clock,
		fetchTimeline,
		usersIn,
		type Actor,
		type Device,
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
	type Look = { glyph: string; marker: string; row: string };

	/**
	 * How each kind of entry looks: a marker on the rail and a row style.
	 * Fighting is loud, comings and goings are quiet, and the rest sits in
	 * between, so a long match can be skimmed for the parts that mattered.
	 */
	const LOOKS: Record<TimelineEntry['type'], Look> = {
		kill: { glyph: '✕', marker: 'border-ember/70 text-ember', row: 'text-ink' },
		death: { glyph: '✝', marker: 'border-red/70 text-red', row: 'text-ink' },
		join: { glyph: '+', marker: 'border-line text-faint', row: 'text-sm text-faint' },
		leave: { glyph: '−', marker: 'border-line text-faint', row: 'text-sm text-faint' },
		team_change: { glyph: '⇄', marker: 'border-steel/60 text-steel', row: 'text-dim' },
		class_change: { glyph: '⇄', marker: 'border-steel/60 text-steel', row: 'text-dim' },
		autobalance: { glyph: '⚖', marker: 'border-steel/60 text-steel', row: 'text-dim' },
		objective_captured: {
			glyph: '◆',
			marker: 'border-amber/70 bg-amber/10 text-amber',
			row: 'text-ink'
		},
		objective_defended: { glyph: '◈', marker: 'border-steel/70 text-steel', row: 'text-ink' },
		beacon_destroyed: { glyph: '◆', marker: 'border-amber/70 text-amber', row: 'text-ink' },
		beacon_spawn: { glyph: '◇', marker: 'border-amber/50 text-amber', row: 'text-dim' },
		deployable_destroyed: { glyph: '▲', marker: 'border-line-hi text-dim', row: 'text-dim' },
		savior: { glyph: '✚', marker: 'border-steel/70 text-steel', row: 'text-ink' },
		cleanse: { glyph: '✚', marker: 'border-steel/50 text-steel', row: 'text-dim' },
		neutralize: { glyph: '⊘', marker: 'border-ember/50 text-ember', row: 'text-dim' },
		boost_overwrite: { glyph: '⤫', marker: 'border-line-hi text-faint', row: 'text-dim' },
		command: { glyph: '⌘', marker: 'border-line-hi text-faint', row: 'text-dim' }
	};

	const minuteOf = (t: number) => Math.floor(t / 60);

	/**
	 * Space before an entry, from the time since the previous one: a burst of
	 * events stays tight, a lull opens up. Square-root and capped, so the shape
	 * of the match shows without a minute of quiet becoming a page of nothing.
	 */
	const GAP_PX_PER_ROOT_SECOND = 8;
	const GAP_PX_MAX = 64;
	/** Lulls at least this long get their length written on the rail. */
	const QUIET_LABEL_SECONDS = 15;

	const gapBefore = (entries: TimelineEntry[], i: number) =>
		i === 0 ? 0 : Math.max(0, entries[i].t - entries[i - 1].t);

	const spaceFor = (gap: number) =>
		gap < 1 ? 0 : Math.min(GAP_PX_MAX, Math.round(GAP_PX_PER_ROOT_SECOND * Math.sqrt(gap)));

	/** A heading goes before the first entry of each minute, the first included. */
	const newMinute = (entries: TimelineEntry[], i: number) =>
		i === 0 || minuteOf(entries[i].t) !== minuteOf(entries[i - 1].t);
</script>

<svelte:head>
	<Seo
		title={timeline
			? `Timeline — ${timeline.map_label ?? timeline.map_name} — The Commonwealth`
			: 'Match timeline — The Commonwealth'}
		description="What happened in one Global Agenda mission on The Commonwealth, minute by minute."
	/>
</svelte:head>

{#snippet player(id: number | null, entry: TimelineEntry)}
	{#if id === null}
		<span class="text-dim">someone</span>
	{:else}
		{@const ref = timeline?.players[String(id)]}
		{@const cls = entry.classes?.[String(id)] ?? ref?.class}
		<span class="whitespace-nowrap"
			>{#if cls}<ClassIcon name={cls} size={18} />{' '}{/if}<a
				href="/agents/{id}"
				class="{tone(ref?.task_force)} transition-colors hover:underline"
				>{ref?.name ?? 'Unknown player'}</a
			></span
		>
	{/if}
{/snippet}

{#snippet who(actor: Actor | null, entry: TimelineEntry)}
	{#if actor === null}
		<span class="text-dim">something</span>
	{:else if isUser(actor)}
		{@render player(actor.user, entry)}
	{:else}
		<span class="text-dim">{actor.bot}</span>
	{/if}
{/snippet}

{#snippet possessive(id: number | null, entry: TimelineEntry)}
	{#if id === null}
		<span class="text-dim">an enemy</span>'s
	{:else}
		{@render player(id, entry)}'s
	{/if}
{/snippet}

{#snippet gear(device: Device)}
	<span class="whitespace-nowrap"
		><DeviceIcon deviceId={device.id} size={20} />{' '}{device.name}</span
	>
{/snippet}

{#snippet using(device: Device | null)}
	{#if device}{' '}<span class="text-faint">with {@render gear(device)}</span>{/if}
{/snippet}

{#snippet weapon(device: Device | null)}
	{#if device}{' '}<span
			class="ml-1 inline-flex items-center gap-1 border border-line-hi px-1.5 text-sm leading-6 text-dim"
			>{@render gear(device)}</span
		>{/if}
{/snippet}

{#snippet sentence(entry: TimelineEntry)}
	{#if entry.type === 'kill'}
		{#if entry.self_kill && isUser(entry.target)}
			{@render player(entry.target.user, entry)} killed themselves{@render weapon(entry.device)}
		{:else}
			{@render who(entry.actor, entry)}{#if entry.pet}<span class="text-faint">'s {entry.pet}</span
				>{/if}{' '}killed {#if entry.owner !== null && !isUser(entry.target)}{@render possessive(
					entry.owner,
					entry
				)}{' '}{/if}{@render who(entry.target, entry)}{@render weapon(entry.device)}
		{/if}
		{#if entry.assists.length > 0}
			{' '}<span class="text-faint"
				>— assist: {#each entry.assists as id, i (i)}{#if i > 0}{', '}{/if}{@render player(id, entry)}{/each}</span
			>
		{/if}
		{#if entry.carrier}
			{' '}<span class="label ml-1 border border-red/60 bg-red/10 px-1 text-red">beacon carrier</span>
		{/if}
	{:else if entry.type === 'death'}
		{@render player(entry.target, entry)} died
	{:else if entry.type === 'join'}
		{@render player(entry.actor, entry)} <span class="text-dim">joined</span>
	{:else if entry.type === 'leave'}
		{@render player(entry.actor, entry)} <span class="text-dim">left</span>
	{:else if entry.type === 'team_change'}
		{@render player(entry.actor, entry)} switched to the {entry.team}
	{:else if entry.type === 'class_change'}
		{@render player(entry.actor, entry)} switched class{#if entry.class}&nbsp;to {entry.class}{/if}
	{:else if entry.type === 'autobalance'}
		<span class="text-dim"
			>Teams auto-balanced{#if entry.moved > 0}&nbsp;— {entry.moved}
				{entry.moved === 1 ? 'player' : 'players'} moved{/if}</span
		>
	{:else if entry.type === 'objective_captured' || entry.type === 'objective_defended'}
		{#if entry.players.length > 0}
			{#each entry.players as id, i (i)}{#if i > 0}{', '}{/if}{@render player(id, entry)}{/each}
		{:else}
			<span class={tone(entry.team)}
				>{entry.team === 1 ? 'The attackers' : entry.team === 2 ? 'The defenders' : 'Someone'}</span
			>
		{/if}
		{entry.type === 'objective_captured' ? 'captured' : 'defended'}
		{entry.objective}
	{:else if entry.type === 'beacon_destroyed'}
		{@render player(entry.actor, entry)} destroyed {@render possessive(entry.owner, entry)} beacon
	{:else if entry.type === 'beacon_spawn'}
		{@render player(entry.actor, entry)} spawned at {@render possessive(entry.owner, entry)} beacon
	{:else if entry.type === 'deployable_destroyed'}
		{@render player(entry.actor, entry)} destroyed {@render possessive(entry.owner, entry)}
		{entry.deployable ?? 'deployable'}
	{:else if entry.type === 'savior'}
		{@render player(entry.actor, entry)} saved
		{#if entry.target && isUser(entry.target) && entry.target.user === entry.actor}themselves{:else}{@render who(entry.target, entry)}{/if}{@render using(entry.device)}
	{:else if entry.type === 'cleanse' || entry.type === 'neutralize'}
		{@render player(entry.actor, entry)}
		{entry.type === 'cleanse' ? 'cleansed' : 'stripped'}
		{#each entry.effects as effect, i (i)}{#if i > 0}{'; '}{/if}{#if entry.type === 'cleanse' && effect.target && isUser(effect.target) && effect.target.user === entry.actor}themselves{:else}{@render who(
					effect.target,
					entry
				)}{/if}{#if effect.removed.length > 0}{' '}of <span class="text-ink"
					>{effect.removed.join(', ')}</span
				>{/if}{/each}{@render weapon(entry.device)}
	{:else if entry.type === 'boost_overwrite'}
		{@render player(entry.actor, entry)} overwrote {@render possessive(entry.owner, entry)}
		{#if entry.device}{@render gear(entry.device)}{:else}boost{/if}
		{#if entry.wasted_seconds > 0}{' '}<span class="text-faint"
				>({entry.wasted_seconds}s wasted)</span
			>{/if}
	{:else if entry.type === 'command'}
		{@render player(entry.actor, entry)} used <code class="text-amber">{entry.command}</code>
		{#if entry.target}{' '}<span class="text-faint">on</span> {@render who(entry.target, entry)}{/if}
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
		<ol class="relative">
			<!-- The rail the markers sit on. -->
			<div class="absolute top-0 bottom-0 left-[5.5rem] w-px bg-line/70" aria-hidden="true"></div>
			{#each timeline.entries as entry, i (i)}
				{@const look = LOOKS[entry.type]}
				{@const gap = gapBefore(timeline.entries, i)}
				{@const space = spaceFor(gap)}
				{#if space > 0}
					<li class="relative" style="height: {space}px" aria-hidden="true">
						{#if gap >= QUIET_LABEL_SECONDS}
							<span
								class="absolute top-1/2 left-[6.5rem] -translate-y-1/2 text-xs text-faint/70 tabular-nums"
								>{Math.round(gap)}s</span
							>
						{/if}
					</li>
				{/if}
				{#if newMinute(timeline.entries, i)}
					<li class="relative z-10 flex items-center gap-4 pt-4 pb-3">
						<span class="h-px flex-1 bg-line"></span>
						<h2 class="heading px-2 text-3xl tracking-[0.08em] text-ink tabular-nums">
							{minuteOf(entry.t)}:00
						</h2>
						<span class="h-px flex-1 bg-line"></span>
					</li>
				{/if}
				<li
					class="relative flex items-start gap-3 py-0.5 pr-2 text-base leading-relaxed {mine(
						entry,
						timeline.viewer
					)
						? 'bg-ember/10 shadow-[inset_2px_0_0_var(--color-ember)]'
						: ''}"
				>
					<span class="w-16 shrink-0 pt-0.5 text-right font-mono text-sm text-faint tabular-nums"
						>{clock(entry.t)}</span
					>
					<span
						class="relative z-10 mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center border bg-void text-sm leading-none {look.marker}"
						title={entry.type.replace('_', ' ')}>{look.glyph}</span
					>
					<span class="min-w-0 {look.row}">{@render sentence(entry)}</span>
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
