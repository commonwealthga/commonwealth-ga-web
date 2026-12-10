<script lang="ts">
	/**
	 * A device's own icon, keyed by the id the game records.
	 *
	 * Decoration only, like the class icons: the device name is always beside it,
	 * and a device with no exported art (or one the server adds tomorrow) leaves
	 * the name standing instead of a broken-image square.
	 */
	let { deviceId, size = 16 }: { deviceId: number; size?: number } = $props();
</script>

<img
	src="/ga-icons/device-icons/{deviceId}.png"
	alt=""
	width={size}
	height={size}
	class="inline-block shrink-0 object-contain align-[-3px] opacity-90"
	onerror={(event) => (event.currentTarget as HTMLImageElement).remove()}
/>
