<script lang="ts">
	/**
	 * The night's highlights: a handful of lines worth retelling.
	 *
	 * The API composes the prose and hands back segments, so the numbers are
	 * formatted server-side and the player names stay typed — each becomes a link
	 * to that agent, and no HTML crosses the wire.
	 */
	import type { Highlight } from '$lib/report';

	let {
		highlights,
		viewer = null
	}: {
		highlights: Highlight[];
		/** The signed-in reader, whose name is marked wherever it appears. */
		viewer?: number | null;
	} = $props();

	const isPlayer = (
		segment: Highlight['segments'][number]
	): segment is { user_id: number; name: string } => typeof segment !== 'string';
</script>

{#if highlights.length > 0}
	<ul class="space-y-2">
		{#each highlights as highlight, index (index)}
			<li
				class="border-l-2 border-ember/60 py-2 pl-4 pr-1 text-sm leading-relaxed text-dim"
			>
				{#each highlight.segments as segment, part (part)}
					{#if isPlayer(segment)}
						<a
							href="/agents/{segment.user_id}"
							class="text-amber transition-colors hover:text-ember hover:underline {segment.user_id ===
							viewer
								? 'font-semibold'
								: ''}">{segment.name}</a
						>
					{:else}
						{segment}
					{/if}
				{/each}
			</li>
		{/each}
	</ul>
{/if}
