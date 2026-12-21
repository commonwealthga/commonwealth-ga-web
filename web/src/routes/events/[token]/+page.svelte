<script lang="ts">
	import Seo from '$lib/components/Seo.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import { page } from '$app/state';
	import { currentUser } from '$lib/auth';
	import {
		CLASSES,
		act,
		captainSlot,
		classesOf,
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
	let notice = $state('');
	let missing = $state(false);

	// Signup form (pre-filled from the account's saved choices).
	let mask = $state(0);
	let tank = $state(false);
	let pain = $state(false);

	// Organizer form.
	let cap1 = $state(0);
	let cap2 = $state(0);
	let firstPick = $state<1 | 2>(1);

	const organizer = $derived(event ? isOrganizer(event, me) : false);
	const mySlot = $derived(event ? captainSlot(event, me) : 0);
	const mine = $derived(event?.players.find((p) => p.user_id === me));
	const live = $derived(event?.state !== 'ended');
	const byName = (a: EventPlayer, b: EventPlayer) => a.username.localeCompare(b.username);
	const bucket = (slot: Bucket) => (event?.players ?? []).filter((p) => p.slot === slot).sort(byName);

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
				fetchOptions().then((o) => (options = o)).catch(() => {});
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

	const move = (user: number, to: Bucket) => run('move', { target_user_id: user, bucket: to });
	const toggleBit = (bit: number) => (mask ^= 1 << bit);

	function drop(e: DragEvent, to: Bucket) {
		e.preventDefault();
		const id = Number(e.dataTransfer?.getData('text/plain'));
		if (id) move(id, to);
	}

	function toggleMap(id: number) {
		if (!event) return;
		const next = event.maps.includes(id) ? event.maps.filter((m) => m !== id) : [...event.maps, id];
		run('settings', { maps: next });
	}

	const link = $derived(typeof location === 'undefined' ? '' : location.href);
	const canMove = (p: EventPlayer) => organizer || (mySlot !== 0 && p.user_id !== me);
	const teamName = (slot: 1 | 2) => {
		const cap = event?.players.find((p) => p.user_id === event?.captains[slot]);
		return cap ? `Team ${cap.username}` : `Team ${slot}`;
	};
</script>

<Seo title={event?.title ?? 'Event'} description="Captain draft event." />

<main class="mx-auto max-w-6xl space-y-6 px-5 py-10">
	{#if missing}
		<Panel label="Event"><p>This event doesn't exist.</p></Panel>
	{:else if !event}
		<p class="text-dim">Loading…</p>
	{:else}
		<header class="flex flex-wrap items-baseline gap-4">
			<h1 class="text-2xl">{event.title}</h1>
			<span class="label text-dim">{event.queue_label ?? ''}</span>
			<span class="label ml-auto text-faint">
				{event.state === 'ended' ? `Ended (${event.ended_reason})` : event.state === 'picking' ? 'Drafting' : 'Signups open'}
			</span>
		</header>
		<p class="text-sm text-dim">Share this link: <code>{link}</code></p>
		{#if problem}<p class="text-red-400" role="alert">{problem}</p>{/if}

		{#if event.state === 'picking' && event.turn}
			<p class="border border-line-hi px-4 py-2">
				Pick: <strong>{teamName(event.turn)}</strong>{mySlot === event.turn ? ' — your turn' : ''}
			</p>
		{/if}

		{#if live && me !== null && !mine?.slot}
			<Panel label={mine ? 'Your signup' : 'Sign up'}>
				<div class="flex flex-wrap items-center gap-4">
					{#each CLASSES as name, bit (name)}
						<label><input type="checkbox" checked={!!(mask & (1 << bit))} onchange={() => toggleBit(bit)} /> {name}</label>
					{/each}
					<label><input type="checkbox" bind:checked={tank} /> Point tank</label>
					<label><input type="checkbox" bind:checked={pain} /> Paingunner</label>
					<button class="border border-line-hi px-4 py-1.5" onclick={() => run('signup', { classes_mask: mask, point_tank: tank, paingunner: pain })}>
						{mine ? 'Update' : 'Sign up'}
					</button>
					{#if mine && !mine.slot}
						<button class="text-dim underline" onclick={() => run('withdraw')}>Withdraw</button>
					{/if}
				</div>
			</Panel>
		{:else if live && me === null}
			<p><a class="underline" href="/login">Sign in</a> to sign up.</p>
		{/if}

		<div class="grid gap-4 md:grid-cols-2">
			{#each [1, 2] as const as slot (slot)}
				<Panel label={teamName(slot)} meta={`MMR ${event.team_mmr[slot]} · ${bucket(slot).length}/${event.team_cap || '∞'}`}>
					<ul class="min-h-16 space-y-1" ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, slot)} role="list">
						{#each bucket(slot) as p (p.user_id)}
							{@render row(p)}
						{/each}
					</ul>
				</Panel>
			{/each}
		</div>

		<div class="grid gap-4 md:grid-cols-2">
			<Panel label="Unpicked" meta={`${bucket(0).length}`}>
				<ul class="min-h-16 space-y-1" ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, 0)} role="list">
					{#each bucket(0) as p (p.user_id)}{@render row(p)}{/each}
				</ul>
			</Panel>
			<Panel label="Sitting out" meta={`${bucket(3).length}`}>
				<ul class="min-h-16 space-y-1" ondragover={(e) => e.preventDefault()} ondrop={(e) => drop(e, 3)} role="list">
					{#each bucket(3) as p (p.user_id)}{@render row(p)}{/each}
				</ul>
			</Panel>
		</div>

		{#if organizer && live}
			<Panel label="Organizer">
				<div class="space-y-5">
					<div class="flex flex-wrap items-end gap-3">
						<label>Captain 1
							<select class="block border border-line bg-void px-2 py-1" bind:value={cap1}>
								<option value={0}>—</option>
								{#each event.players as p (p.user_id)}<option value={p.user_id}>{p.username}</option>{/each}
							</select>
						</label>
						<label>Captain 2
							<select class="block border border-line bg-void px-2 py-1" bind:value={cap2}>
								<option value={0}>—</option>
								{#each event.players as p (p.user_id)}<option value={p.user_id}>{p.username}</option>{/each}
							</select>
						</label>
						<label>First pick
							<select class="block border border-line bg-void px-2 py-1" bind:value={firstPick}>
								<option value={1}>Captain 1</option><option value={2}>Captain 2</option>
							</select>
						</label>
						<button class="border border-line-hi px-4 py-1.5" disabled={!cap1 || !cap2 || cap1 === cap2}
							onclick={() => run('captains', { captain1: cap1, captain2: cap2, first_pick: firstPick })}>Set captains</button>
						<button class="px-3 py-1.5 underline" onclick={() => run('reset', { what: 'picks' })}>Reset picks</button>
						<button class="px-3 py-1.5 underline" onclick={() => run('reset', { what: 'captains' })}>Reset captains</button>
					</div>

					<div class="flex flex-wrap items-center gap-3">
						<span class="label text-dim">Maps</span>
						<select class="border border-line bg-void px-2 py-1" value={event.map_mode} onchange={(e) => run('settings', { map_mode: e.currentTarget.value })}>
							<option value="rotation">In order</option><option value="random">Random</option>
						</select>
						{#if options && options.queues.length > 1}
							<select class="border border-line bg-void px-2 py-1" value={event.queue_id} onchange={(e) => run('settings', { queue_id: Number(e.currentTarget.value) })}>
								{#each options.queues as q (q.queue_id)}<option value={q.queue_id}>{q.label}</option>{/each}
							</select>
						{/if}
					</div>
					{#each options?.map_groups ?? [] as group (group.id)}
						<details>
							<summary>{group.label} ({group.maps.filter((m) => event?.maps.includes(m.map_game_id)).length}/{group.maps.length})</summary>
							<div class="flex flex-wrap gap-3 py-2">
								{#each group.maps as m (m.map_game_id)}
									<label><input type="checkbox" checked={event.maps.includes(m.map_game_id)} onchange={() => toggleMap(m.map_game_id)} /> {m.label}</label>
								{/each}
							</div>
						</details>
					{/each}
					{#if event.map_details.length}
						<p class="text-sm text-dim">
							Playing:
							{#each event.map_details as m (m.map_game_id)}
								<button class="mx-1 underline" title="Play this next" onclick={() => run('settings', { pin_map: m.map_game_id })}>
									{m.label}{event.pinned_map_game_id === m.map_game_id ? ' (next)' : ''}
								</button>
							{/each}
						</p>
					{/if}
					<button class="border border-line px-4 py-1.5" onclick={() => confirm('End this event?') && run('end')}>End event</button>
				</div>
			</Panel>
		{/if}

		{#if event.matches.length}
			<p class="text-sm text-dim">Games played: {event.matches.length}</p>
		{/if}
	{/if}
</main>

{#snippet row(p: EventPlayer)}
	<li
		class="flex flex-wrap items-center gap-2 border border-line/60 px-3 py-1.5"
		draggable={canMove(p) && live && p.slot !== undefined}
		ondragstart={(e) => e.dataTransfer?.setData('text/plain', String(p.user_id))}
	>
		<span class={p.online ? 'text-ember' : ''} title={p.online ? 'online' : 'offline'}>●</span>
		<a class="underline" href={`/agents/${p.user_id}`}>{p.username}</a>
		{#if event?.captains['1'] === p.user_id || event?.captains['2'] === p.user_id}<span class="label text-amber">captain</span>{/if}
		<span class="text-xs text-dim">{classesOf(p.classes_mask).join(' · ')}{p.point_tank ? ' · tank' : ''}{p.paingunner ? ' · pain' : ''}</span>
		<span class="ml-auto text-xs" title={Object.entries(p.mmr).map(([c, v]) => `${c} ${v}`).join(', ')}>{p.mmr_effective}</span>
		{#if live && canMove(p) && event?.captains['1'] !== p.user_id && event?.captains['2'] !== p.user_id}
			{#each [1, 2, 0, 3] as const as to (to)}
				{#if to !== p.slot && (organizer || to === mySlot || to === 3 || to === 0)}
					<button class="text-xs underline" onclick={() => move(p.user_id, to)}>{to === 0 ? 'pool' : to === 3 ? 'bench' : `T${to}`}</button>
				{/if}
			{/each}
		{/if}
	</li>
{/snippet}
