<script lang="ts">
	import type { SignedInUser } from '$lib/auth';

	/** Header account control; the menu around it knows who is signed in. */
	let { user }: { user: SignedInUser | null } = $props();
</script>

{#if user}
	<a
		href="/me"
		class="label flex items-center gap-2 whitespace-nowrap border border-ember/50 bg-ember/10 px-2.5 py-1.5 text-ember transition-colors hover:bg-ember/20"
		title="Your player page"
	>
		<span class="size-1 rounded-full bg-ember"></span>
		{user.username}
	</a>
{:else}
	<a
		href="/login"
		class="label whitespace-nowrap border border-line-hi px-2.5 py-1.5 text-dim transition-colors hover:border-ember/60 hover:text-ink"
	>
		Sign in
	</a>
{/if}
