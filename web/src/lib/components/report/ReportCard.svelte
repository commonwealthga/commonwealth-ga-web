<script lang="ts">
	/**
	 * One card of a report's support section.
	 *
	 * The shell only: an accent title with the gear's own icon, a hairline under
	 * it, and roomy rows below. Three tiers of colour inside — accent for the
	 * people (a link is something you can follow), ink for the numbers, faint for
	 * the qualifiers — so a card reads at a glance instead of as a grey block.
	 */
	import type { Snippet } from 'svelte';
	import DeviceIcon from './DeviceIcon.svelte';

	let {
		title,
		deviceId = null,
		meta = '',
		children
	}: {
		title: string;
		/** The gear behind the card, for the title icon; decoration only. */
		deviceId?: number | null;
		/** A count or qualifier for the right of the header. */
		meta?: string;
		children: Snippet;
	} = $props();
</script>

<section class="panel-ticks border border-line/80 bg-panel">
	<header class="flex items-baseline gap-1.5 border-b border-line/60 px-3.5 py-2.5">
		{#if deviceId !== null}
			<span class="self-center">
				<DeviceIcon {deviceId} />
			</span>
		{/if}
		<h3 class="text-[0.9375rem] font-medium text-amber">{title}</h3>
		{#if meta}
			<span class="ml-auto text-xs text-faint">{meta}</span>
		{/if}
	</header>
	<div class="px-3.5 py-2">
		{@render children()}
	</div>
</section>
