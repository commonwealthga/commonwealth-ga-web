<script lang="ts">
	import Seo from '$lib/components/Seo.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import { goto } from '$app/navigation';
	import { currentUser } from '$lib/auth';
	import {
		createEvent,
		fetchMyEvents,
		fetchOptions,
		type EventOptions,
		type MyEvent
	} from '$lib/eventDraft';

	let options = $state<EventOptions | null>(null);
	let title = $state('');
	let queueId = $state(0);
	let problem = $state('');
	let busy = $state(false);
	let mine = $state<MyEvent[]>([]);

	$effect(() => {
		currentUser().then(async (user) => {
			if (!user) {
				await goto('/login', { replaceState: true });
				return;
			}
			// A list that fails to load must not stand in the way of creating.
			fetchMyEvents()
				.then((events) => (mine = events))
				.catch(() => {});
			try {
				options = await fetchOptions();
				queueId = options.queues[0]?.queue_id ?? 0;
			} catch {
				problem = 'Events are not available right now.';
			}
		});
	});

	async function submit(event: Event) {
		event.preventDefault();
		busy = true;
		problem = '';
		try {
			const { token } = await createEvent(title, queueId);
			await goto(`/events/${token}`);
		} catch (err) {
			problem = err instanceof Error ? err.message : 'Could not create the event.';
			busy = false;
		}
	}
</script>

<Seo title="Create an event" description="Organise a captain-draft match night." />

<main class="mx-auto max-w-xl space-y-6 px-5 py-12">
	{#if mine.length}
		<Panel label="Your active events">
			<ul class="space-y-2">
				{#each mine as event (event.token)}
					<li>
						<a
							class="flex items-center gap-3 border border-line/70 px-3 py-2 hover:border-ember"
							href={`/events/${event.token}`}
						>
							<span class="min-w-0 flex-1">
								<span class="block truncate text-ink">{event.title || 'Untitled event'}</span>
								<span class="text-xs text-faint">
									{event.queue_label} · {event.players} signed up
								</span>
							</span>
							<span class="label text-dim">
								{event.state === 'picking' ? 'Drafting' : 'Signups open'}
							</span>
						</a>
					</li>
				{/each}
			</ul>
		</Panel>
	{/if}

	<Panel label="New event">
		<form onsubmit={submit} class="space-y-5">
			<label class="block">
				<span class="label text-dim">Title</span>
				<input
					class="mt-1 w-full border border-line bg-void px-3 py-2"
					maxlength="60"
					placeholder="Saturday night arena"
					bind:value={title}
				/>
			</label>
			<label class="block">
				<span class="label text-dim">Queue</span>
				<select class="mt-1 w-full border border-line bg-void px-3 py-2" bind:value={queueId}>
					{#each options?.queues ?? [] as queue (queue.queue_id)}
						<option value={queue.queue_id}>{queue.label}</option>
					{/each}
				</select>
			</label>
			<p class="text-sm text-dim">
				You will get a link to share. Only people with the link can find the event.
			</p>
			{#if problem}<p class="text-sm text-red-400">{problem}</p>{/if}
			<button
				class="border border-line-hi px-5 py-2.5 disabled:opacity-50"
				disabled={busy || !options?.queues.length}
			>
				Create event
			</button>
		</form>
	</Panel>
</main>
