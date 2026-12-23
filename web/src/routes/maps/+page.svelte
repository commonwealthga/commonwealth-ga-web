<script lang="ts">
	import { getContext, onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import Playtest from '$lib/components/maps/Playtest.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import Seo from '$lib/components/Seo.svelte';
	import { createProject, fetchBases, megabytes, message, type BaseMap, type MapsState, type Project } from '$lib/maps';

	const live = getContext<{ state: MapsState; now: number }>('maps');
	let bases = $state<BaseMap[]>([]);
	let name = $state('');
	let map = $state('');
	let payload = $state(false);
	let busy = $state(false);
	let problem = $state('');

	/** "PVP- Breach Merc" names a queue; here only the mode matters. */
	const short = (mode: string) => mode.replace(/^PVP- /, '').replace(/ Merc$/, '');
	const groups = $derived(
		[...new Map(bases.map((b) => [b.category.id, short(b.category.label)]))].sort(([a], [b]) => a - b)
	);
	const chosen = $derived(bases.find((b) => b.map === map));
	const doing = { prepare: 'Preparing', compare: 'Reading upload', build: 'Building' };

	function status(p: Project): string {
		if (p.job?.state === 'active') return `${doing[p.job.kind]}…`;
		if (p.job?.state === 'failed') return 'Needs attention';
		if (p.versions.length) return `v${p.versions[0].number} ready`;
		return p.draft ? 'Ready to build' : p.kit ? 'Ready to edit' : 'New';
	}

	onMount(() => {
		fetchBases().then((b) => (bases = b), (e) => (problem = message(e)));
	});

	async function submit(event: Event) {
		event.preventDefault();
		busy = true;
		problem = '';
		try {
			const { id } = await createProject(name.trim(), map, !!chosen?.payload && payload);
			await goto(`/maps/${id}`);
		} catch (e) {
			problem = message(e);
			busy = false;
		}
	}

	/** Versions whose playtest box is open. */
	let testing = $state<Record<number, boolean>>({});
</script>

<Seo title="Maps" description="Make your own Global Agenda maps." noindex />

<h1 class="heading text-[clamp(2rem,5vw,3.25rem)]">Maps</h1>
<p class="mt-3 max-w-2xl text-dim">
	Take a map from the game, change it in the UDK editor, and get back a map the game can play.
</p>

<div class="mt-10 grid items-start gap-6 lg:grid-cols-[1.4fr_1fr]">
	<Panel label="Your projects">
		{#each live.state.projects as p (p.id)}
			<a class="flex items-center gap-4 border-b border-line/50 py-3 last:border-0 hover:text-ember" href="/maps/{p.id}">
				<span class="min-w-0 flex-1">
					<span class="block truncate">{p.name}</span>
					<span class="text-xs text-faint">from {p.map_label ?? p.map}{p.payload ? ', as a payload map' : ''}</span>
				</span>
				<span class="label {p.job?.state === 'active' ? 'animate-pulse text-ember' : p.job?.state === 'failed' ? 'text-red' : 'text-dim'}">
					{status(p)}
				</span>
			</a>
		{:else}
			<p class="text-sm text-dim">No projects yet. Pick a map to start from.</p>
		{/each}
	</Panel>

	<Panel label="New project">
		<form onsubmit={submit} class="space-y-5">
			<label class="block">
				<span class="label text-dim">Start from</span>
				<select class="mt-1 w-full border border-line bg-void px-3 py-2" bind:value={map} required>
					<option value="" disabled>Choose a map</option>
					{#each groups as [id, label] (id)}
						<optgroup {label}>
							{#each bases.filter((b) => b.category.id === id) as b (b.map)}
								<option value={b.map}>{b.label ? `${b.label} (${b.map})` : b.map}</option>
							{/each}
						</optgroup>
					{/each}
				</select>
				{#if chosen}
					<span class="mt-1 block text-xs text-faint">
						Needs {chosen.package_mb} MB of space in UDK.{chosen.route ? " You can also change the payload's route." : ''}
					</span>
				{/if}
			</label>
			{#if chosen?.payload}
				<label class="flex items-baseline gap-3">
					<input type="checkbox" class="accent-ember" bind:checked={payload} />
					<span>
						<span class="block text-sm">Turn it into a payload map</span>
						<span class="block text-xs text-faint">
							A payload replaces the three capture points. You draw its route in UDK, starting from a rough draft. This can't be changed later.
						</span>
					</span>
				</label>
			{/if}
			<label class="block">
				<span class="label text-dim">Name</span>
				<input
					class="mt-1 w-full border border-line bg-void px-3 py-2"
					bind:value={name}
					required
					minlength="3"
					maxlength="30"
					pattern="[A-Za-z0-9_]+"
					title="Letters, digits and _"
					placeholder="Snowy_Ravine"
				/>
				<span class="mt-1 block text-xs text-faint">Letters, digits and _. This can't be changed later.</span>
			</label>
			{#if problem}<p class="text-sm text-red">{problem}</p>{/if}
			<button class="border border-ember/60 bg-ember/10 px-5 py-2.5 text-ember hover:bg-ember/20 disabled:opacity-50" disabled={busy || !map}>
				{busy ? 'Creating…' : 'Create project'}
			</button>
		</form>
	</Panel>
</div>

{#if live.state.others.length}
	<Panel label="From other mapmakers" class="mt-6">
		{#each live.state.others as v (v.id)}
			<div class="flex flex-wrap items-center gap-4 border-b border-line/50 py-3 last:border-0">
				<span class="min-w-0 flex-1">
					<span class="block truncate">{v.name} v{v.number}</span>
					<span class="text-xs text-faint">by {v.by}, from {v.map} · {v.summary}</span>
				</span>
				<a class="border border-ember/60 bg-ember/10 px-4 py-2 text-sm text-ember hover:bg-ember/20" href="/api/maps/versions/{v.id}/download" download>
					Download ({megabytes(v.bytes)})
				</a>
				<details class="basis-full" ontoggle={(e) => (testing[v.id] = e.currentTarget.open)}>
					<summary class="cursor-pointer text-sm text-ember">Playtest</summary>
					{#if testing[v.id]}<Playtest id={v.id} file={v.file_name} mode={v.game_mode} />{/if}
				</details>
			</div>
		{/each}
	</Panel>
{/if}
