<script lang="ts">
	import { onMount } from 'svelte';
	import StepBar from './StepBar.svelte';
	import { cancelJob, message, reveal, type Job } from '$lib/maps';

	/** `follow`: the user just started this job here, so make sure all of it shows. */
	let { job, now, online, follow = false }: { job: Job; now: number; online: boolean; follow?: boolean } = $props();

	const titles = { prepare: 'Preparing your download', compare: 'Reading your map', build: 'Building your map' };
	let card: HTMLElement;
	onMount(() => {
		if (follow) reveal(card);
	});

	let problem = $state('');
	let cancelling = $state(false);

	const progress = $derived(job.progress ?? {});
	const at = $derived(progress.steps?.findIndex((s) => s.id === progress.step) ?? -1);
	const waiting = $derived(
		!online
			? 'The map builder is offline. Your job is safe and starts when it is back.'
			: progress.ahead
				? `Waiting: ${progress.ahead} ${progress.ahead === 1 ? 'job' : 'jobs'} ahead of yours`
				: at < 0
					? (progress.text ?? 'Starting…')
					: ''
	);

	async function cancel() {
		cancelling = true;
		try {
			await cancelJob(job.id);
		} catch (error) {
			problem = message(error);
			cancelling = false;
		}
	}
</script>

<section bind:this={card} class="panel-ticks scroll-mt-28 scroll-mb-6 border border-ember/50 bg-panel p-5" aria-live="polite">
	<header class="flex items-center gap-3">
		<span class="size-2 rounded-full bg-ember {online ? 'animate-pulse' : 'opacity-40'}"></span>
		<h2 class="heading text-base tracking-[0.08em] text-ink">{titles[job.kind]}</h2>
		<button class="label ml-auto text-dim hover:text-ink disabled:opacity-50" disabled={cancelling} onclick={cancel}>
			{cancelling ? 'Cancelling…' : 'Cancel'}
		</button>
	</header>

	{#if waiting}<p class="mt-3 text-sm text-dim">{waiting}</p>{/if}

	{#if progress.steps && !progress.ahead}
		<ol class="mt-4 space-y-3">
			{#each progress.steps as step, i (step.id)}
				<li class="text-sm {i === at ? 'text-ink' : i < at ? 'text-dim' : 'text-faint'}">
					<div class="flex items-baseline gap-3">
						<span class="w-4 text-center {i <= at ? 'text-ember' : ''}">{i < at ? '✓' : i === at ? '▸' : '·'}</span>
						<span>{step.text}</span>
						{#if i === at && progress.text}<span class="ml-auto text-right text-xs text-dim">{progress.text}</span>{/if}
					</div>
					{#if i === at}
						{#key `${job.id} ${step.id} ${progress.step_at}`}
							<StepBar expected={progress.expected_s} elapsed={progress.step_at ? now - progress.step_at : 0} />
						{/key}
					{/if}
				</li>
			{/each}
		</ol>
	{/if}
	{#if problem}<p class="mt-3 text-sm text-red">{problem}</p>{/if}
</section>
