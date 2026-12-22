<script lang="ts">
	import Seo from '$lib/components/Seo.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import PlayerCard from '$lib/components/events/PlayerCard.svelte';
	import MapPicker from '$lib/components/events/MapPicker.svelte';
	import { page } from '$app/state';
	import { currentUser } from '$lib/auth';
	import {
		CLASSES,
		act,
		captainSlot,
		fetchEvent,
		fetchOptions,
		fetchPrefs,
		isOrganizer,
		watch,
		type Bucket,
		type EventOptions,
		type EventPlayer,
		type EventSnapshot
	} from '$lib/eventDraft';

	const token = page.params.token ?? '';

	let event = $state<EventSnapshot | null>(null);
	let me = $state<number | null>(null);
	let options = $state<EventOptions | null>(null);
	let problem = $state('');
	let missing = $state(false);
	let copied = $state(false);

	// Signup form (pre-filled from the account's saved choices).
	let mask = $state(0);
	let tank = $state(false);
	let pain = $state(false);

	// Drag state: who is being dragged and which drop zone is under the pointer.
	let dragUser = $state<number | null>(null);
	let hover = $state('');

	const organizer = $derived(event ? isOrganizer(event, me) : false);
	const mySlot = $derived(event ? captainSlot(event, me) : 0);
	const mine = $derived(event?.players.find((p) => p.user_id === me));
	const live = $derived(event?.state !== 'ended');
	const canManage = $derived(live && (organizer || mySlot !== 0));
	const byName = (a: EventPlayer, b: EventPlayer) => a.username.localeCompare(b.username);
	const members = (slot: Bucket) =>
		(event?.players ?? [])
			.filter((p) => p.slot === slot && !isCaptain(p))
			.sort(slot === 1 || slot === 2 ? (a, b) => a.pick_seq - b.pick_seq : byName);
	const player = (id: number | null) => event?.players.find((p) => p.user_id === id);
	const isCaptain = (p: EventPlayer) =>
		event?.captains['1'] === p.user_id || event?.captains['2'] === p.user_id;
	const dragged = $derived(player(dragUser));

	const teamName = (slot: 1 | 2) => {
		const cap = player(event?.captains[slot] ?? null);
		return cap ? `Team ${cap.username}` : `Team ${slot}`;
	};
	const diff = $derived(
		event ? Math.round((event.team_mmr['1'] - event.team_mmr['2']) * 10) / 10 : 0
	);
	const lastPick = $derived.by(() => {
		const lp = event?.last_pick;
		if (!lp) return null;
		const picked = player(lp.user_id);
		if (!picked) return null;
		return { picked, by: player(lp.by), slot: lp.slot };
	});

	$effect(() => {
		let stop = () => {};
		let cancelled = false;
		(async () => {
			me = (await currentUser())?.id ?? null;
			try {
				event = await fetchEvent(token);
			} catch {
				missing = true;
				return;
			}
			if (cancelled) return;
			// Never let an older frame overwrite a newer snapshot (stream vs. action reply).
			stop = watch(token, (snapshot) => {
				if (!event || snapshot.rev >= event.rev) event = snapshot;
			});
			if (me !== null) {
				fetchPrefs()
					.then((p) => {
						mask = p.classes_mask;
						tank = p.point_tank;
						pain = p.paingunner;
					})
					.catch(() => {});
				fetchOptions()
					.then((o) => (options = o))
					.catch(() => {});
			}
		})();
		return () => {
			cancelled = true;
			stop();
		};
	});

	async function run(action: string, body: Record<string, unknown> = {}) {
		problem = '';
		try {
			event = await act(token, action, body);
		} catch (err) {
			problem = err instanceof Error ? err.message : 'Something went wrong.';
		}
	}

	const toggleBit = (bit: number) => (mask ^= 1 << bit);
	const bucketOfZone = (zone: string): Bucket =>
		zone === 'team1' ? 1 : zone === 'team2' ? 2 : zone === 'bench' ? 3 : 0;

	/** May this player be picked up by the viewer? The server still has the last word. */
	function canDrag(p: EventPlayer): boolean {
		if (!live) return false;
		if (organizer) return true;
		if (mySlot === 0 || isCaptain(p)) return false;
		return p.slot === 0 || p.slot === 3 || p.slot === mySlot;
	}

	/** The card's class slots are clickable only when this returns a handler. */
	function assigner(p: EventPlayer) {
		if (!live || !(organizer || (mySlot !== 0 && p.slot === mySlot))) return undefined;
		return (assigned_class: number) =>
			run('assign', { target_user_id: p.user_id, assigned_class });
	}

	/** Would the dragged player be accepted in this zone? */
	function accepts(zone: string): boolean {
		const p = dragged;
		if (!p) return false;
		if (zone === 'cap1' || zone === 'cap2') return organizer;
		if (isCaptain(p)) return organizer && (zone === 'pool' || zone === 'bench');
		if (organizer) return true;
		return zone === 'pool' || zone === 'bench' || bucketOfZone(zone) === mySlot;
	}

	function startDrag(e: DragEvent, p: EventPlayer) {
		dragUser = p.user_id;
		e.dataTransfer?.setData('text/plain', `player:${p.user_id}`);
		if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
	}
	function endDrag() {
		dragUser = null;
		hover = '';
	}
	function over(e: DragEvent, zone: string) {
		if (!accepts(zone)) return;
		e.preventDefault();
		hover = zone;
	}
	async function drop(e: DragEvent, zone: string) {
		e.preventDefault();
		const p = dragged;
		const ok = accepts(zone);
		endDrag();
		if (!p || !ok) return;
		if (zone === 'cap1' || zone === 'cap2') {
			await run('captain', { slot: zone === 'cap1' ? 1 : 2, captain: p.user_id });
			return;
		}
		const bucket = bucketOfZone(zone);
		if (isCaptain(p)) {
			// A captain dragged out of the captain slot steps down.
			const slot = event?.captains['1'] === p.user_id ? 1 : 2;
			await run('captain', { slot, captain: 0 });
			if (bucket === 3) await run('move', { target_user_id: p.user_id, bucket });
			return;
		}
		if (p.slot !== bucket) await run('move', { target_user_id: p.user_id, bucket });
	}

	function zoneClass(zone: string): string {
		if (dragUser === null || !accepts(zone)) return 'border-line/60';
		return hover === zone
			? 'border-ember bg-ember/10'
			: 'border-dashed border-ember/50 bg-ember/[0.03]';
	}

	async function copyLink() {
		try {
			await navigator.clipboard.writeText(location.href);
			copied = true;
			setTimeout(() => (copied = false), 1800);
		} catch {
			/* the address bar still has it */
		}
	}
</script>

<Seo title={event?.title ?? 'Event'} description="Captain draft event." />

<main class="mx-auto max-w-6xl space-y-6 px-5 py-10">
	{#if missing}
		<Panel label="Event"><p>This event doesn't exist.</p></Panel>
	{:else if !event}
		<p class="text-dim">Loading…</p>
	{:else}
		<header class="space-y-3">
			<div class="flex flex-wrap items-center gap-3">
				<h1 class="heading text-[clamp(1.6rem,4vw,2.4rem)]">{event.title}</h1>
				<span class="label border border-line px-2 py-1 text-dim">{event.queue_label ?? ''}</span>
				<span
					class="label ml-auto border px-2 py-1 {event.state === 'ended'
						? 'border-line text-faint'
						: event.state === 'picking'
							? 'border-ember text-ember'
							: 'border-steel/60 text-steel'}"
				>
					{event.state === 'ended'
						? `Ended · ${event.ended_reason}`
						: event.state === 'picking'
							? 'Drafting'
							: 'Signups open'}
				</span>
			</div>
			<div class="flex flex-wrap items-center gap-3 text-sm text-dim">
				<span>Share this link so players can sign up:</span>
				<button
					class="border border-line px-3 py-1 text-ink hover:border-ember hover:text-ember"
					onclick={copyLink}
				>
					{copied ? 'Copied ✓' : 'Copy event link'}
				</button>
			</div>
		</header>

		{#if problem}
			<p class="border border-red/60 bg-red/10 px-4 py-2 text-red" role="alert">{problem}</p>
		{/if}

		{#if lastPick}
			<div
				class="flex flex-wrap items-center gap-x-3 gap-y-1 border px-4 py-3 {lastPick.slot === 1
					? 'border-ember/60 bg-ember/10'
					: 'border-steel/60 bg-steel/10'}"
			>
				<span class="label text-faint">Last pick</span>
				<span class="text-ink">
					<strong>{lastPick.by?.username ?? teamName(lastPick.slot)}</strong>
					picked
					<strong>{lastPick.picked.username}</strong>
				</span>
				<span class="label text-dim">→ {teamName(lastPick.slot)}</span>
			</div>
		{:else if event.state === 'picking'}
			<div class="border border-line/60 px-4 py-3 text-sm text-faint">
				Captains pick in any order. The latest pick shows up here.
			</div>
		{/if}

		{#if live && me !== null && !(mine && mine.slot !== 0 && mine.slot !== 3)}
			<Panel label={mine ? 'Your signup' : 'Sign up for this event'}>
				<div class="space-y-4">
					<div>
						<p class="label mb-2 text-faint">Classes you're willing to play</p>
						<div class="flex flex-wrap gap-2">
							{#each CLASSES as name, bit (name)}
								<button
									class="border px-4 py-2 transition {mask & (1 << bit)
										? 'border-ember bg-ember/15 text-ink'
										: 'border-line text-dim hover:border-line-hi'}"
									aria-pressed={!!(mask & (1 << bit))}
									onclick={() => toggleBit(bit)}
								>
									{mask & (1 << bit) ? '✓ ' : ''}{name}
								</button>
							{/each}
						</div>
					</div>
					<div class="flex flex-wrap gap-2">
						<button
							class="border px-4 py-2 transition {tank
								? 'border-steel bg-steel/15 text-ink'
								: 'border-line text-dim hover:border-line-hi'}"
							aria-pressed={tank}
							onclick={() => (tank = !tank)}>{tank ? '✓ ' : ''}Point tank</button
						>
						<button
							class="border px-4 py-2 transition {pain
								? 'border-red bg-red/15 text-ink'
								: 'border-line text-dim hover:border-line-hi'}"
							aria-pressed={pain}
							onclick={() => (pain = !pain)}>{pain ? '✓ ' : ''}Paingunner</button
						>
					</div>
					<div class="flex flex-wrap items-center gap-4">
						<button
							class="border border-ember bg-ember/20 px-6 py-2 text-ink hover:bg-ember/30 disabled:opacity-40"
							disabled={mask === 0}
							onclick={() => run('signup', { classes_mask: mask, point_tank: tank, paingunner: pain })}
						>
							{mine ? 'Update signup' : 'Sign up'}
						</button>
						{#if mine}
							<button class="text-dim underline hover:text-ember" onclick={() => run('withdraw')}>Withdraw</button>
						{/if}
						<span class="text-xs text-faint">Your choices are remembered for next time.</span>
					</div>
				</div>
			</Panel>
		{:else if live && me === null}
			<p class="border border-line/60 px-4 py-3">
				<a class="underline" href="/login">Sign in</a> to sign up for this event.
			</p>
		{/if}

		{#if canManage}
			<p class="flex items-center gap-2 border border-ember/40 bg-ember/5 px-4 py-2 text-sm text-dim">
				<span class="text-ember" aria-hidden="true">⠿</span>
				{#if organizer}
					Drag players between the lists. Drop a player on a team's <strong class="text-ink">Captain</strong>
					slot to make them captain.
				{:else}
					Drag players from <strong class="text-ink">Unpicked</strong> into your team to pick them.
				{/if}
				Click a class on a player's card to assign it; click again to clear.
			</p>
		{/if}

		<!-- Teams -->
		<section aria-label="Teams" class="grid gap-4 md:grid-cols-2">
			{#each [1, 2] as const as slot (slot)}
				{@const captain = player(event.captains[slot])}
				<div class="border border-line/80 bg-panel">
					<header
						class="flex flex-wrap items-baseline gap-3 border-b border-line/60 px-5 py-3 {slot === 1
							? 'border-t-2 border-t-ember'
							: 'border-t-2 border-t-steel'}"
					>
						<h2 class="heading text-lg">{teamName(slot)}</h2>
						<span class="label ml-auto text-faint">
							{members(slot).length + (captain ? 1 : 0)}/{event.team_cap || '∞'} players
						</span>
						<span class="w-full text-sm text-dim">
							Team MMR
							<strong class="text-lg tabular-nums {slot === 1 ? 'text-ember' : 'text-steel'}">
								{event.team_mmr[slot]}
							</strong>
						</span>
					</header>
					<div class="space-y-2 p-3">
						<!-- Captain slot -->
						<div
							role="group"
							aria-label={`Team ${slot} captain`}
							class="min-h-[4.25rem] border-2 p-1 transition {zoneClass(`cap${slot}`)}"
							ondragover={(e) => over(e, `cap${slot}`)}
							ondragleave={() => (hover = '')}
							ondrop={(e) => drop(e, `cap${slot}`)}
						>
							{#if captain}
								<ul>
									<PlayerCard
										player={captain}
										captain
										onassign={assigner(captain)}
										draggable={canDrag(captain)}
										ondragstart={(e) => startDrag(e, captain)}
										ondragend={endDrag}
									/>
								</ul>
							{:else}
								<div class="flex min-h-14 items-center justify-center px-3 text-center text-sm text-faint">
									{organizer
										? 'Captain — drag a player here'
										: 'No captain yet'}
								</div>
							{/if}
						</div>

						<!-- Members -->
						<div
							role="group"
							aria-label={`Team ${slot} members`}
							class="min-h-32 border p-2 transition {zoneClass(`team${slot}`)}"
							ondragover={(e) => over(e, `team${slot}`)}
							ondragleave={() => (hover = '')}
							ondrop={(e) => drop(e, `team${slot}`)}
						>
							<ul class="space-y-1.5">
								{#each members(slot) as p, i (p.user_id)}
									<PlayerCard
										player={p}
										onassign={assigner(p)}
										order={i + 1}
										draggable={canDrag(p)}
										ondragstart={(e) => startDrag(e, p)}
										ondragend={endDrag}
									>
										{@render fallback(p)}
									</PlayerCard>
								{/each}
							</ul>
							{#if members(slot).length === 0}
								<p class="px-2 py-6 text-center text-sm text-faint">
									{canManage ? 'Drop picked players here' : 'No players picked yet'}
								</p>
							{/if}
						</div>
					</div>
				</div>
			{/each}
		</section>

		{#if members(1).length + members(2).length + (event.captains['1'] ? 1 : 0) + (event.captains['2'] ? 1 : 0) > 0}
			<p class="text-center text-sm text-dim">
				MMR difference:
				<strong class="tabular-nums text-ink">{Math.abs(diff)}</strong>
				{#if diff !== 0}
					in favour of <strong class="text-ink">{teamName(diff > 0 ? 1 : 2)}</strong>
				{:else}
					— perfectly even
				{/if}
			</p>
		{/if}

		<!-- Pool and bench -->
		<section aria-label="Unpicked players" class="grid gap-4 md:grid-cols-3">
			<div class="md:col-span-2">
				<div
					role="group"
					aria-label="Unpicked players"
					class="border bg-panel transition {zoneClass('pool')}"
					ondragover={(e) => over(e, 'pool')}
					ondragleave={() => (hover = '')}
					ondrop={(e) => drop(e, 'pool')}
				>
					<header class="flex items-baseline gap-3 border-b border-line/60 px-5 py-3">
						<h2 class="label text-dim">Unpicked</h2>
						<span class="label ml-auto text-faint">{members(0).length}</span>
					</header>
					<ul class="grid min-h-24 gap-1.5 p-3 lg:grid-cols-2">
						{#each members(0) as p (p.user_id)}
							<PlayerCard
								player={p}
								onassign={assigner(p)}
								draggable={canDrag(p)}
								ondragstart={(e) => startDrag(e, p)}
								ondragend={endDrag}
							>
								{@render fallback(p)}
							</PlayerCard>
						{/each}
					</ul>
					{#if members(0).length === 0}
						<p class="px-5 pb-6 text-center text-sm text-faint">
							{event.players.length === 0 ? 'Nobody has signed up yet.' : 'Everyone has been picked.'}
						</p>
					{/if}
				</div>
			</div>
			<div
				role="group"
				aria-label="Sitting out"
				class="border bg-panel transition {zoneClass('bench')}"
				ondragover={(e) => over(e, 'bench')}
				ondragleave={() => (hover = '')}
				ondrop={(e) => drop(e, 'bench')}
			>
				<header class="flex items-baseline gap-3 border-b border-line/60 px-5 py-3">
					<h2 class="label text-dim">Sitting out</h2>
					<span class="label ml-auto text-faint">{members(3).length}</span>
				</header>
				<ul class="min-h-24 space-y-1.5 p-3">
					{#each members(3) as p (p.user_id)}
						<PlayerCard
							player={p}
							onassign={assigner(p)}
							draggable={canDrag(p)}
							ondragstart={(e) => startDrag(e, p)}
							ondragend={endDrag}
						>
							{@render fallback(p)}
						</PlayerCard>
					{/each}
				</ul>
				{#if members(3).length === 0}
					<p class="px-5 pb-6 text-center text-sm text-faint">Extra players can wait here.</p>
				{/if}
			</div>
		</section>

		<!-- Maps -->
		{#if organizer && live}
			<Panel label="Maps and queue">
				<div class="space-y-5">
					<div class="flex flex-wrap items-center gap-3">
						<label class="flex items-center gap-2 text-sm text-dim">
							Order
							<select
								class="border border-line bg-void px-2 py-1.5 text-ink"
								value={event.map_mode}
								onchange={(e) => run('settings', { map_mode: e.currentTarget.value })}
							>
								<option value="rotation">In the listed order</option>
								<option value="random">Random</option>
							</select>
						</label>
						{#if options && options.queues.length > 1}
							<label class="flex items-center gap-2 text-sm text-dim">
								Queue
								<select
									class="border border-line bg-void px-2 py-1.5 text-ink"
									value={event.queue_id}
									onchange={(e) => run('settings', { queue_id: Number(e.currentTarget.value) })}
								>
									{#each options.queues as q (q.queue_id)}<option value={q.queue_id}>{q.label}</option>{/each}
								</select>
							</label>
						{/if}
					</div>
					<MapPicker
						{event}
						{options}
						editable
						onchange={(maps) => run('settings', { maps })}
						onpin={(map) => run('settings', { pin_map: map })}
					/>
				</div>
			</Panel>
		{:else}
			<Panel label="Maps" meta={event.map_mode === 'random' ? 'Random' : 'In order'}>
				<MapPicker {event} {options} editable={false} onchange={() => {}} onpin={() => {}} />
			</Panel>
		{/if}

		{#if organizer && live}
			<Panel label="Organizer tools">
				<div class="flex flex-wrap gap-3">
					<button
						class="border border-line px-4 py-2 text-dim hover:border-ember hover:text-ember"
						onclick={() => confirm('Send everyone but the captains back to Unpicked?') && run('reset', { what: 'picks' })}
					>
						Reset picks
					</button>
					<button
						class="border border-line px-4 py-2 text-dim hover:border-ember hover:text-ember"
						onclick={() => confirm('Remove both captains and every pick?') && run('reset', { what: 'captains' })}
					>
						Reset captains
					</button>
					<button
						class="ml-auto border border-red/60 px-4 py-2 text-red hover:bg-red/10"
						onclick={() => confirm('End this event? Teams stop being kept together in game.') && run('end')}
					>
						End event
					</button>
				</div>
			</Panel>
		{/if}

		{#if event.matches.length}
			<p class="text-sm text-dim">Games played: {event.matches.length}</p>
		{/if}
	{/if}
</main>

<!-- Touch screens cannot drag: a "move to" menu stands in. -->
{#snippet fallback(p: EventPlayer)}
	{#if canDrag(p)}
		<select
			class="hidden border border-line bg-void px-1 py-1 text-xs text-dim [@media(hover:none)]:block"
			aria-label={`Move ${p.username}`}
			onchange={(e) => {
				const bucket = Number(e.currentTarget.value) as Bucket;
				e.currentTarget.value = '';
				run('move', { target_user_id: p.user_id, bucket });
			}}
		>
			<option value="">Move…</option>
			{#each [1, 2, 0, 3] as const as to (to)}
				{#if to !== p.slot && (organizer || to === mySlot || to === 0 || to === 3)}
					<option value={to}>{to === 0 ? 'Unpicked' : to === 3 ? 'Sitting out' : teamName(to)}</option>
				{/if}
			{/each}
		</select>
	{/if}
{/snippet}
