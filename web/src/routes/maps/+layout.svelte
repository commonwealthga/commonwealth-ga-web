<script lang="ts">
	import { onMount, setContext } from 'svelte';
	import { goto } from '$app/navigation';
	import { currentUser } from '$lib/auth';
	import { followMaps, type MapsState } from '$lib/maps';

	let { children } = $props();

	// Shared by the list and the project pages, so moving between them keeps the
	// one stream open. `now` is the server's clock, for the progress bars.
	const live = $state<{ state: MapsState | null; up: boolean; now: number }>({ state: null, up: true, now: 0 });
	setContext('maps', live);
	let allowed = $state<boolean | null>(null);

	onMount(() => {
		let stop = () => {};
		let ahead = 0;
		let gone = false;
		currentUser().then((user) => {
			if (gone) return;
			if (!user) return goto('/login', { replaceState: true });
			allowed = user.mapmaker === true;
			if (!allowed) return;
			stop = followMaps(
				(state) => {
					ahead = state.now - Date.now() / 1000;
					live.state = state;
				},
				(up) => (live.up = up)
			);
		});
		const clock = setInterval(() => (live.now = Date.now() / 1000 + ahead), 500);
		return () => {
			gone = true;
			stop();
			clearInterval(clock);
		};
	});
</script>

{#if allowed === false}
	<h1 class="heading text-3xl">Page not found</h1>
	<p class="mt-3 text-dim">There is nothing here. <a class="text-ember" href="/">Back to the start</a></p>
{:else if live.state}
	{#if !live.up}
		<p class="mb-6 border border-amber/50 px-4 py-2 text-sm text-amber">Connection lost. Reconnecting…</p>
	{:else if !live.state.worker_online}
		<p class="mb-6 border border-amber/50 px-4 py-2 text-sm text-amber">
			The map builder is offline right now. You can still look around; new jobs wait until it is back.
		</p>
	{/if}
	{@render children()}
{:else}
	<p class="text-dim">{live.up ? 'Loading your maps…' : 'The map maker is not answering. Trying again…'}</p>
{/if}
