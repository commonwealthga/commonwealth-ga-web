<script lang="ts">
	/**
	 * PvE bot kills per minute of game time, stacked by side.
	 *
	 * The timeline does not list bot kills one by one — there are thousands —
	 * so this is where they show: when the fighting was heavy and when it let up.
	 * No chart library, same as the activity chart: rects and a few labels.
	 */
	import type { MinuteBucket } from '$lib/timeline';

	let { buckets }: { buckets: MinuteBucket[] } = $props();

	const WIDTH = 1000;
	const HEIGHT = 220;
	const PAD_TOP = 8;
	const PAD_BOTTOM = 30;

	/** Attackers ember, defenders steel, anything else neutral. */
	const SIDES = [
		{ key: '1', label: 'Attackers', fill: 'var(--color-ember)' },
		{ key: '2', label: 'Defenders', fill: 'var(--color-steel)' },
		{ key: '0', label: 'Unassigned', fill: 'var(--color-faint)' }
	];

	const totalOf = (bucket: MinuteBucket) =>
		Object.values(bucket.kills).reduce((sum, n) => sum + n, 0);

	const peak = $derived(Math.max(1, ...buckets.map(totalOf)));
	const total = $derived(buckets.reduce((sum, b) => sum + totalOf(b), 0));
	const sidesPresent = $derived(
		SIDES.filter((side) => buckets.some((b) => (b.kills[side.key] ?? 0) > 0))
	);
	const slot = $derived(WIDTH / Math.max(1, buckets.length));
	const plotHeight = HEIGHT - PAD_TOP - PAD_BOTTOM;
	const labelEvery = $derived(buckets.length > 40 ? 10 : 5);

	let hover = $state<MinuteBucket | null>(null);

	const stack = (bucket: MinuteBucket) => {
		let y = HEIGHT - PAD_BOTTOM;
		return SIDES.flatMap((side) => {
			const n = bucket.kills[side.key] ?? 0;
			if (n === 0) return [];
			const h = (n / peak) * plotHeight;
			y -= h;
			return [{ y, h, fill: side.fill }];
		});
	};
</script>

<figure aria-label="Bot kills per minute">
	<div class="flex flex-wrap items-baseline justify-between gap-2">
		<p class="label text-faint">Bot kills per minute</p>
		<p class="label text-faint tabular-nums">
			{#if hover}
				{hover.minute}:00–{hover.minute + 1}:00 · {totalOf(hover)} kills
			{:else}
				{total} in total · peak {peak} in a minute
			{/if}
		</p>
	</div>
	<svg
		viewBox="0 0 {WIDTH} {HEIGHT}"
		class="mt-2 w-full"
		role="img"
		aria-label="Bot kills per minute: {total} in total, at most {peak} in one minute"
		onmouseleave={() => (hover = null)}
	>
		<line
			x1="0"
			x2={WIDTH}
			y1={HEIGHT - PAD_BOTTOM}
			y2={HEIGHT - PAD_BOTTOM}
			stroke="var(--color-line)"
			stroke-width="1"
		/>
		{#each buckets as bucket, i (bucket.minute)}
			<g
				role="presentation"
				onmouseenter={() => (hover = bucket)}
				opacity={hover && hover !== bucket ? 0.55 : 1}
			>
				<rect x={i * slot} y={PAD_TOP} width={slot} height={plotHeight} fill="transparent" />
				{#each stack(bucket) as bar, j (j)}
					<rect
						x={i * slot + slot * 0.12}
						y={bar.y}
						width={slot * 0.76}
						height={bar.h}
						fill={bar.fill}
					/>
				{/each}
			</g>
			{#if bucket.minute % labelEvery === 0}
				<text
					x={i * slot + slot / 2}
					y={HEIGHT - 6}
					text-anchor="middle"
					font-size="20"
					fill="var(--color-faint)">{bucket.minute}m</text
				>
			{/if}
		{/each}
	</svg>
	{#if sidesPresent.length > 1}
		<div class="mt-2 flex gap-4">
			{#each sidesPresent as side (side.key)}
				<span class="label flex items-center gap-1.5 text-faint">
					<span class="inline-block h-2 w-2" style="background: {side.fill}"></span>{side.label}
				</span>
			{/each}
		</div>
	{/if}
</figure>
