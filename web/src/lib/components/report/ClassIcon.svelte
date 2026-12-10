<script lang="ts">
	/**
	 * A class's own icon, from the game's own art.
	 *
	 * Decoration only: the class name is always next to it in text, so a missing
	 * file (or a class the game adds tomorrow) leaves the name standing rather
	 * than a broken image — the `onerror` removes the element.
	 */
	let { name, size = 14 }: { name: string; size?: number } = $props();

	/** The client's filenames do not match its class names for Robotic. */
	const file = (name: string) =>
		({
			Assault: 'Assault',
			Medic: 'Medic',
			Recon: 'Recon',
			Robotic: 'Robotic'
		})[name] ?? null;
</script>

{#if file(name)}
	<img
		src="/ga-icons/classes/{file(name)}.png"
		alt=""
		title={name}
		width={size}
		height={size}
		class="inline-block shrink-0 object-contain align-[-2px] opacity-85"
		onerror={(event) => (event.currentTarget as HTMLImageElement).remove()}
	/>
{/if}
