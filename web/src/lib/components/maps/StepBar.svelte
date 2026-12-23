<script lang="ts">
	import { onMount, untrack } from 'svelte';

	/**
	 * One step's bar. It runs on this browser's own clock from the moment it
	 * appears, so it only ever moves forward; `elapsed` just gives a page opened
	 * in the middle of a step a head start.
	 */
	let { expected, elapsed }: { expected?: number | null; elapsed: number } = $props();

	// The two clocks can differ by a little; only a real head start counts.
	const before = untrack(() => (elapsed > 2 ? elapsed : 0));
	let ran = $state(0);
	/** Nearly full at the expected time, then ever slower: never claims to be done. */
	const share = $derived(expected ? 1 - Math.exp((-2.3 * (before + ran)) / expected) : 0);

	onMount(() => {
		const start = performance.now();
		const timer = setInterval(() => (ran = (performance.now() - start) / 1000), 100);
		return () => clearInterval(timer);
	});
</script>

<div class="mt-2 ml-7 h-1 overflow-hidden bg-line/50">
	{#if expected}
		<div class="h-full bg-ember transition-[width] duration-100 ease-linear" style="width: {share * 100}%"></div>
	{:else}
		<!-- Never timed before, so there is nothing to measure against. -->
		<div class="h-full w-full animate-pulse bg-ember/40"></div>
	{/if}
</div>
