<script lang="ts">
	import { getContext, onMount } from 'svelte';
	import { fetchTestOptions, joinTest, message, startTest, stopTest, type MapsState, type TestOptions } from '$lib/maps';

	/** Start, follow and join playtests of one finished version. `mode` is the base map's own game mode. */
	let { id, file, mode }: { id: number; file: string; mode: string | null } = $props();

	const live = getContext<{ state: MapsState }>('maps');
	const name = $derived(file.replace(/\.ut3$/, ''));
	const tests = $derived(live.state.tests.filter((t) => t.map_name === name));
	const mine = $derived(live.state.tests.find((t) => t.mine && ['installing', 'starting', 'ready'].includes(t.state)));
	const button = 'border border-ember/60 bg-ember/10 px-4 py-2 text-sm text-ember hover:bg-ember/20 disabled:opacity-50';
	const field = 'mt-1 block w-full border border-line-hi bg-void px-3 py-2 text-sm text-ink';

	let options = $state<TestOptions | null>(null);
	let picked = $state('');
	let difficulty = $state(0);
	let side = $state(1);
	let busy = $state(false);
	let problem = $state('');

	onMount(async () => {
		try {
			options = await fetchTestOptions();
			picked = options.modes.some((m) => m.id === mode) ? mode! : (options.modes[0]?.id ?? '');
		} catch (e) {
			problem = message(e);
		}
	});

	async function attempt(action: () => Promise<unknown>) {
		busy = true;
		problem = '';
		try {
			await action();
		} catch (e) {
			problem = message(e);
		}
		busy = false;
	}
</script>

<div class="mt-3 border border-line/60 p-4 text-sm" aria-live="polite">
	{#each tests as t (t.instance_id + t.state + t.user_id)}
		<div class="mb-4 flex flex-wrap items-center gap-3">
			{#if t.state === 'installing' || t.state === 'starting'}
				<span class="size-2 animate-pulse rounded-full bg-ember"></span>
				<span class="flex-1">{t.state === 'installing' ? 'Installing the map on the game server…' : 'Starting the match. The invite comes when it is ready…'}</span>
			{:else if t.state === 'ready'}
				<span class="size-2 rounded-full bg-ember"></span>
				<span class="flex-1">
					{t.error || (t.mine ? 'Your match is running. Accept the invite in the game.' : `${t.player}'s match is running.`)}
					<span class="text-faint">{t.players} {t.players === 1 ? 'player' : 'players'} in it</span>
				</span>
				<button class={button} disabled={busy} onclick={() => attempt(() => joinTest(t.instance_id, side))}>{t.mine ? 'Invite me again' : 'Join'}</button>
			{:else if t.state === 'failed'}
				<span class="flex-1 text-red">{t.error}</span>
			{:else}
				<span class="flex-1 text-dim">Your last playtest has ended.</span>
			{/if}
			{#if t.mine && ['installing', 'starting', 'ready'].includes(t.state)}
				<button class="label text-dim hover:text-red disabled:opacity-50" disabled={busy} onclick={() => attempt(stopTest)}>Stop</button>
			{/if}
		</div>
	{/each}

	{#if options}
		<div class="grid gap-3 sm:grid-cols-3">
			<label class="text-dim">Game mode
				<select class={field} bind:value={picked}>
					{#each options.modes as m (m.id)}<option value={m.id}>{m.label}{m.id === mode ? ' (this map)' : ''}</option>{/each}
				</select>
			</label>
			<label class="text-dim">Difficulty
				<select class={field} bind:value={difficulty}>
					<option value={0}>Map's default</option>
					{#each options.difficulties as d (d.id)}<option value={d.id}>{d.label}</option>{/each}
				</select>
			</label>
			<label class="text-dim">Your side
				<select class={field} bind:value={side}><option value={1}>Attackers</option><option value={2}>Defenders</option></select>
			</label>
		</div>
		<div class="mt-4 flex flex-wrap items-center gap-4">
			<button class={button} disabled={busy || !!mine} onclick={() => attempt(() => startTest(id, picked, difficulty, side))}>Start playtest</button>
			<span class="min-w-0 flex-1 text-xs text-faint">
				{mine && mine.map_name !== name
					? `You're already testing ${mine.map_name}. Stop that one first.`
					: 'First save this version in your game folder, start the game and pick a character.'}
			</span>
		</div>
	{/if}
	{#if problem}<p class="mt-3 text-red" role="alert">{problem}</p>{/if}
</div>
