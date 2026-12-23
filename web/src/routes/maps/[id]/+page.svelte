<script lang="ts">
	import { getContext, tick, untrack } from 'svelte';
	import { beforeNavigate, goto } from '$app/navigation';
	import { page } from '$app/state';
	import JobCard from '$lib/components/maps/JobCard.svelte';
	import Playtest from '$lib/components/maps/Playtest.svelte';
	import Panel from '$lib/components/Panel.svelte';
	import Seo from '$lib/components/Seo.svelte';
	import {
		buildMap, continueFrom, deleteProject, fetchChanges, leaveOut, megabytes, message, prepareAgain, reveal, uploadMap,
		type ChangeItem, type Job, type MapsState
	} from '$lib/maps';

	const live = getContext<{ state: MapsState; now: number }>('maps');
	const project = $derived(live.state.projects.find((p) => p.id === Number(page.params.id)));
	const busy = $derived(project?.job?.state === 'active');
	/** The map file inside the download; continued versions have their own. */
	const file = $derived(project?.kit?.file ?? `CM_${project?.name}.udk`);
	const button = 'border border-ember/60 bg-ember/10 px-5 py-2.5 text-ember hover:bg-ember/20 disabled:opacity-50';
	const groups = [
		['payload', 'Payload added'], ['route', 'Payload route'], ['added', 'Added'], ['moved', 'Moved'], ['resized', 'Resized'], ['deleted', 'Deleted']
	] as const;

	const strong = 'border border-ember bg-ember px-5 py-2.5 text-void hover:border-amber hover:bg-amber';

	/** What went wrong, and the step it belongs to, so it shows where the user is working. */
	let problem = $state<{ at: Job['kind'] | 'project'; text: string } | null>(null);
	/** `lastJob` is set once all bytes are sent: the bar stays until a newer job takes over. */
	let sending = $state<{ name: string; sent: number; size: number; cancel: () => void; lastJob?: string } | null>(null);
	let over = $state(false);
	/** Versions whose playtest box is open. */
	let testing = $state<Record<number, boolean>>({});
	let items = $state<ChangeItem[]>([]);
	let left = $state<string[]>([]);
	const kept = $derived(items.filter((i) => !left.includes(i.id)).length);

	let open = $state<Record<string, boolean>>({});

	/** The step the user started here; when it finishes, the page moves on to the next one. */
	let started = $state<Job['kind'] | null>(null);
	let editStep = $state<HTMLElement>();
	let uploadStep = $state<HTMLElement>();
	let changesStep = $state<HTMLElement>();
	let newestVersion = $state<HTMLElement>();

	/** Show the next step, unless the user has scrolled away from the one that finished. */
	async function moveOn(from: HTMLElement | undefined, to: () => HTMLElement | undefined) {
		started = null;
		await tick();
		const box = from?.getBoundingClientRect();
		if (box && box.bottom > 0 && box.top < window.innerHeight) reveal(to());
	}

	// Loaded again only when a new upload has been read, not on every live update.
	const draftAt = $derived(project?.draft ? `${project.id} ${project.draft.uploaded_at} ${project.draft.items}` : '');
	$effect(() => {
		if (!draftAt) return;
		let old = false;
		fetchChanges(Number(page.params.id)).then(
			(c) => {
				if (old) return;
				[items, left] = [c.items, c.excluded];
				// Long groups start closed; after that they stay as the user leaves them.
				open = Object.fromEntries(groups.map(([kind]) => [kind, c.items.filter((i) => i.kind === kind).length <= 12]));
				if (started === 'compare') moveOn(uploadStep, () => changesStep);
			},
			(e) => (problem = { at: 'build', text: message(e) })
		);
		return () => {
			old = true;
		};
	});

	/** A new editing copy is made in step 1, far above the button that asked for it. */
	async function editFrom(version: number | null) {
		if (!project) return;
		const id = project.id;
		await start('prepare', () => (version === null ? prepareAgain(id) : continueFrom(id, version)));
		if (started !== 'prepare') return;
		await tick();
		reveal(editStep);
	}

	const newest = $derived(project?.versions[0]?.id);
	$effect(() => {
		if (newest && untrack(() => started) === 'build') moveOn(changesStep, () => newestVersion);
	});

	$effect(() => {
		if (sending?.lastJob !== undefined && (project?.job?.id ?? '') !== sending.lastJob) sending = null;
	});

	beforeNavigate(({ cancel, type }) => {
		if (!sending || sending.lastJob !== undefined) return;
		if (type === 'leave') cancel();
		else if (confirm('Your map is still uploading. Leave and stop the upload?')) sending.cancel();
		else cancel();
	});

	async function attempt(at: Job['kind'] | 'project', action: () => Promise<unknown>) {
		problem = null;
		try {
			await action();
			return true;
		} catch (e) {
			problem = { at, text: message(e) };
			return false;
		}
	}

	async function start(kind: Job['kind'], action: () => Promise<unknown>) {
		started = kind;
		if (!(await attempt(kind, action))) started = null;
	}

	async function send(file: File | undefined) {
		if (!file || !project || busy || sending) return;
		problem = null;
		if (!file.name.toLowerCase().endsWith('.udk')) {
			problem = { at: 'compare', text: 'Choose the .udk file you saved in the editor.' };
			return;
		}
		const upload = uploadMap(project.id, file, (sent) => {
			if (sending) sending.sent = sent;
		});
		const lastJob = project.job?.id ?? '';
		sending = { name: file.name, sent: 0, size: file.size, cancel: upload.cancel };
		await start('compare', () => upload.done);
		if (started === 'compare' && sending) sending.lastJob = lastJob;
		else sending = null;
	}

	// Ticks are saved in the order they were made, so a slow answer can't undo a later one.
	let saving = Promise.resolve();
	function toggle(ids: string[], keep: boolean) {
		left = keep ? left.filter((x) => !ids.includes(x)) : [...new Set([...left, ...ids])];
		const now = [...left];
		saving = saving.then(async () => void (await attempt('build', () => leaveOut(project!.id, now))));
	}

	async function remove() {
		if (!project || !confirm(`Delete ${project.name}? This can't be undone.`)) return;
		await attempt('project', async () => {
			await deleteProject(project.id);
			await goto('/maps');
		});
	}
</script>

<Seo title={project ? `${project.name} · Maps` : 'Maps'} description="A map project." noindex />

<a class="label text-dim hover:text-ink" href="/maps">← All maps</a>

{#snippet progress(job: Job)}
	<JobCard {job} now={live.now} online={live.state.worker_online} follow={started === job.kind} />
{/snippet}

<!-- How the step's last job failed, or what the page itself couldn't do. -->
{#snippet trouble(at: Job['kind'] | 'project')}
	{#if project?.job?.state === 'failed' && project.job.kind === at}
		<section class="mb-5 border border-red/50 p-5" role="alert">
			<h3 class="heading text-base tracking-[0.08em] text-red">That didn't work</h3>
			<p class="mt-2 text-sm">{project.job.error}</p>
			{#if project.job.detail}<p class="mt-2 text-xs break-words text-dim">{project.job.detail}</p>{/if}
		</section>
	{/if}
	{#if problem?.at === at && problem.text}
		<p class="mb-5 border border-red/50 px-4 py-2 text-sm text-red" role="alert">{problem.text}</p>
	{/if}
{/snippet}

{#if !project}
	<p class="mt-6 text-dim">This project doesn't exist (any more).</p>
{:else}
	<header class="mt-3 flex flex-wrap items-baseline gap-4">
		<h1 class="heading text-[clamp(2rem,5vw,3.25rem)]">{project.name}</h1>
		<span class="text-dim">from {project.map_label ?? project.map}{project.payload ? ', as a payload map' : ''}</span>
	</header>

	<div class="mt-8 space-y-6">
		<div bind:this={editStep} class="scroll-mt-28 scroll-mb-6"><Panel label="1. Edit it in UDK">
			{@render trouble('prepare')}
			{#if busy && project.job?.kind === 'prepare'}
				{@render progress(project.job)}
			{:else if project.kit}
				<div class="flex flex-wrap items-center gap-4">
					<a class="{button} inline-block" href="/api/maps/projects/{project.id}/download" download>
						Download ({megabytes(project.kit.bytes)})
					</a>
					{#if project.kit.from}
						<span class="text-sm text-dim">Starts from version {project.kit.from}, with all its edits.</span>
						<button class="label text-dim hover:text-ink disabled:opacity-50" disabled={busy || !!sending} onclick={() => editFrom(null)}>
							Use the original map instead
						</button>
					{/if}
				</div>
				<ol class="mt-5 list-decimal wrap-anywhere space-y-2 pl-5 text-sm text-dim">
					<li>
						Install <a class="text-ember" target="_blank" rel="noopener noreferrer" href="https://www.nexusmods.com/xcom/mods/485?tab=files&file_id=1000003975">UDK 2011-09</a> if you don't have it.
					</li>
					<li>
						Unzip the download and run <code>setup.bat</code>, or on Linux <code>python3 setup.py</code>. It copies {project.kit.packages} packages
						({megabytes(project.kit.package_bytes)}) from your own game into UDK.
					</li>
					<li>
						Start UDK from its folder with this command:
						<code class="my-2 block w-fit">Binaries\Win64\UDK.exe <strong>editor</strong></code>
						Don't leave out <code>editor</code>, or UDK starts a game instead of the map editor.
						On Linux, <code>setup.py</code> prints the Wine settings it needs.
					</li>
					<li>Open <code>Content\Maps\GlobalAgenda\{file}</code>.</li>
					{#if project.kit.route}
						<li>
							{project.payload ? 'To give the map its payload' : project.kit.from ? "To keep or change the payload's route" : "To change the payload's route"}, use <code>File &gt; Import &gt; Into Existing Map</code> with
							<code>payload_route.t3d</code>, then drag the markers. When you save, UDK asks for a file name: choose your map, <code>{file}</code>, and let it overwrite the file.
							{#if project.payload}
								<strong class="font-normal text-ink">Without the markers the map can't be built.</strong>
								START, CHECKPOINT and END can be moved but not deleted.
								For another bend, duplicate a marker and set its <code>Tag</code> to a number in between, such as <code>Payload_021</code>.
							{/if}
						</li>
					{/if}
					<li>
						Move, resize, delete, or add static meshes, and move spawns. Don't rename anything.
						Lights, sounds and scripts can't be changed yet.
					</li>
				</ol>
				{#if project.kit.unresolved?.length}
					<p class="mt-4 text-xs text-faint">A few surfaces look wrong in UDK, because the game itself lacks their textures. That's harmless.</p>
				{/if}
			{:else}
				<button class={button} disabled={busy} onclick={() => editFrom(null)}>Prepare the download again</button>
			{/if}
		</Panel></div>

		<div bind:this={uploadStep}><Panel label="2. Upload your map">
			{#if sending}
				<div class="flex items-baseline gap-3 text-sm">
					<span class="min-w-0 flex-1 truncate">{sending.name}</span>
					{#if sending.lastJob === undefined}
						<span class="text-dim">{megabytes(sending.sent)} of {megabytes(sending.size)}</span>
						<button class="label text-dim hover:text-ink" onclick={() => sending?.cancel()}>Cancel</button>
					{:else}
						<span class="text-dim">Uploaded</span>
					{/if}
				</div>
				<div class="mt-3 h-1.5 bg-line/50">
					<div class="h-full bg-ember transition-[width]" style="width: {(sending.sent / sending.size) * 100}%"></div>
				</div>
			{:else if busy && project.job?.kind === 'compare'}
				{@render progress(project.job)}
			{:else}
				{@render trouble('compare')}
				<label
					class="block cursor-pointer border border-dashed px-6 py-8 text-center text-sm transition-colors {over ? 'border-ember bg-ember/10' : 'border-line-hi'} {busy ? 'pointer-events-none opacity-50' : 'hover:border-ember'}"
					ondragover={(e) => {
						e.preventDefault();
						over = true;
					}}
					ondragleave={() => (over = false)}
					ondrop={(e) => {
						e.preventDefault();
						over = false;
						send(e.dataTransfer?.files[0]);
					}}
				>
					Drop <code>{file}</code> here, or <span class="text-ember">choose the file</span>
					<input
						class="sr-only"
						type="file"
						accept=".udk"
						disabled={busy}
						onchange={(e) => {
							send(e.currentTarget.files?.[0]);
							e.currentTarget.value = '';
						}}
					/>
				</label>
			{/if}
		</Panel></div>

		{#if project.draft}
			<div bind:this={changesStep} class="scroll-mt-28 scroll-mb-6"><Panel label="3. Check your changes" meta="{kept} of {items.length} included">
				{#if project.draft.skipped?.length}
					<details class="mb-5 border border-amber/40 px-4 py-3 text-sm">
						<summary class="cursor-pointer text-amber">
							{project.draft.skipped.length} {project.draft.skipped.length === 1 ? 'edit' : 'edits'} can't be carried over
						</summary>
						<ul class="mt-2 space-y-1 text-xs text-dim">
							{#each project.draft.skipped as s, i (i)}<li>{s}</li>{/each}
						</ul>
					</details>
				{/if}
				{#each groups as [kind, title] (kind)}
					{@const own = items.filter((i) => i.kind === kind)}
					{#if own.length}
						{@const on = own.filter((i) => !left.includes(i.id)).length}
						<details class="border-b border-line/50 py-2 last:border-0" bind:open={open[kind]}>
							<summary class="cursor-pointer py-1 text-sm">{title} <span class="text-dim">{on === own.length ? on : `${on} of ${own.length}`}</span></summary>
							{#if kind === 'payload'}
								<p class="mt-1 text-sm text-dim">A payload replaces the capture points and follows your markers.</p>
							{:else if own.length > 1}
								<button class="label mt-1 text-dim hover:text-ink" disabled={busy} onclick={() => toggle(own.map((i) => i.id), on === 0)}>
									{on === 0 ? 'Include all' : 'Leave all out'}
								</button>
							{/if}
							<ul class="mt-1 max-h-80 overflow-y-auto">
								{#each kind === 'payload' ? [] : own as item, i (i)}
									<li>
										<label class="flex items-baseline gap-3 py-1 text-sm {left.includes(item.id) ? 'text-faint line-through' : ''}">
											<input
												type="checkbox"
												class="accent-ember"
												disabled={busy}
												checked={!left.includes(item.id)}
												onchange={(e) => toggle([item.id], e.currentTarget.checked)}
											/>
											<span class="min-w-0 truncate">{item.name}</span>
											<span class="ml-auto text-xs whitespace-nowrap text-faint">{item.detail}</span>
										</label>
									</li>
								{/each}
							</ul>
						</details>
					{/if}
				{/each}
				{#if !items.length}
					{@render trouble('build')}
				{/if}
				{#if project.draft.items === 0}
					<p class="text-sm text-dim">This upload has no changes we can use. Did you save the map in UDK?</p>
				{:else if items.length}
					<div class="mt-5">
						{#if busy && project.job?.kind === 'build'}
							{@render progress(project.job)}
						{:else}
							{@render trouble('build')}
							<button class={button} disabled={busy || !!sending || kept === 0} onclick={() => start('build', () => saving.then(() => buildMap(project.id)))}>
								Build version {project.next_version}
							</button>
						{/if}
					</div>
				{/if}
			</Panel></div>
		{/if}

		{#if project.versions.length}
			<div bind:this={newestVersion} class="scroll-mt-28 scroll-mb-6"><Panel label="Finished versions">
				{#each project.versions as v, i (v.id)}
					<div class="border-b border-line/50 py-3 last:border-0">
						<div class="flex flex-wrap items-center gap-4">
							<span class="min-w-0 flex-1">
								<span class="block">{v.file_name}</span>
								<span class="text-xs text-faint">{new Date(v.created_at * 1000).toLocaleString()} · {v.summary}</span>
							</span>
							<a class={i === 0 ? strong : button} href="/api/maps/versions/{v.id}/download" download>Download ({megabytes(v.bytes)})</a>
						</div>
						<details class="mt-2" ontoggle={(e) => (testing[v.id] = e.currentTarget.open)}>
							<summary class="cursor-pointer text-sm text-ember">Playtest</summary>
							{#if testing[v.id]}<Playtest id={v.id} file={v.file_name} mode={project.game_mode} />{/if}
						</details>
						{#if v.can_continue}
							<button class="mt-1 text-sm text-ember hover:text-amber disabled:opacity-50" disabled={busy || !!sending} onclick={() => editFrom(v.id)}>
								Edit from this version
							</button>
						{:else}
							<p class="mt-1 text-xs text-faint">
								Can't be edited further from here: its payload route was changed before we kept routes with each version.
							</p>
						{/if}
						<details class="mt-1 text-xs text-faint">
							<summary class="cursor-pointer">Checksum</summary><code class="break-all">SHA-256 {v.sha256}</code>
						</details>
					</div>
				{/each}
				<p class="mt-4 text-sm text-dim">
					Put the file in <code>tggame\CookedPC\Maps\Custom</code> in your game folder. Everyone who plays the map needs the same file.
				</p>
			</Panel></div>
		{/if}

		{@render trouble('project')}
		<button class="label text-faint hover:text-red disabled:opacity-50" disabled={busy || !!sending} onclick={remove}>Delete project</button>
	</div>
{/if}

<style>
	code {
		padding: 0.1em 0.4em;
		border: 1px solid var(--color-line);
		background: var(--color-void);
		color: var(--color-amber);
		font-size: 0.92em;
		-webkit-box-decoration-break: clone;
		box-decoration-break: clone;
	}
	code.block {
		padding: 0.5em 0.8em;
	}
	code strong {
		color: var(--color-ink);
	}
</style>
