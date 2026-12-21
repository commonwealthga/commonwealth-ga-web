<script lang="ts">
	import type { EventOptions, EventSnapshot } from '$lib/eventDraft';

	let {
		event,
		options,
		editable,
		onchange,
		onpin
	}: {
		event: EventSnapshot;
		options: EventOptions | null;
		editable: boolean;
		/** The new ordered list of selected map ids. */
		onchange: (maps: number[]) => void;
		/** Play this map next (0 clears the pin). */
		onpin: (map: number) => void;
	} = $props();

	type Drag = { kind: 'map' | 'group' | 'selected'; id: number } | null;
	let drag = $state<Drag>(null);
	let over = $state('');
	let open = $state<Record<number, boolean>>({});

	const selected = $derived(event.maps);
	/** The map that plays next: the rotation's position, or a one-off pick in random mode. */
	const nextId = $derived(
		event.pinned_map_game_id ??
			(event.map_mode === 'rotation' ? (selected[event.next_map_index] ?? null) : null)
	);
	const info = $derived(
		new Map(
			(options?.map_groups ?? []).flatMap((g) =>
				g.maps.map((m) => [m.map_game_id, { label: m.label, group: g.label }] as const)
			)
		)
	);
	// Selected maps keep their snapshot label even if the option list is slow to load.
	const snapLabel = $derived(new Map(event.map_details.map((m) => [m.map_game_id, m.label])));
	const nameOf = (id: number) => snapLabel.get(id) ?? info.get(id)?.label ?? `Map ${id}`;

	function start(e: DragEvent, d: NonNullable<Drag>) {
		drag = d;
		e.dataTransfer?.setData('text/plain', `map:${d.kind}:${d.id}`);
		if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
	}
	function stop() {
		drag = null;
		over = '';
	}
	function allow(e: DragEvent, zone: string) {
		if (!drag) return;
		e.preventDefault();
		over = zone;
	}

	function idsOf(d: NonNullable<Drag>): number[] {
		if (d.kind !== 'group') return [d.id];
		return options?.map_groups.find((g) => g.id === d.id)?.maps.map((m) => m.map_game_id) ?? [];
	}

	/** Put the dragged map(s) into the selected list, before `before` (null = at the end). */
	function dropOnSelected(e: DragEvent, before: number | null) {
		e.preventDefault();
		e.stopPropagation();
		const d = drag;
		stop();
		if (!d || (d.kind === 'selected' && d.id === before)) return;
		const ids = idsOf(d);
		// A group only adds what is missing; a single map is moved into place.
		const add = d.kind === 'group' ? ids.filter((i) => !selected.includes(i)) : ids;
		const rest = d.kind === 'group' ? [...selected] : selected.filter((m) => !ids.includes(m));
		let at = before === null ? rest.length : rest.indexOf(before);
		if (at < 0) at = rest.length;
		onchange([...rest.slice(0, at), ...add, ...rest.slice(at)]);
	}

	function dropOnAvailable(e: DragEvent) {
		e.preventDefault();
		const d = drag;
		stop();
		if (d?.kind === 'selected') onchange(selected.filter((m) => m !== d.id));
	}

	const addMap = (id: number) => !selected.includes(id) && onchange([...selected, id]);
	const addGroup = (ids: number[]) => onchange([...selected, ...ids.filter((i) => !selected.includes(i))]);
</script>

{#if !editable}
	{#if selected.length}
		<ol class="space-y-1">
			{#each selected as id, i (id)}
				<li class="flex items-center gap-3 border border-line/60 bg-panel-hi/40 px-3 py-1.5">
					<span class="label w-5 text-faint">{i + 1}</span>
					<span class="text-ink">{nameOf(id)}</span>
					{#if nextId === id}<span class="label ml-auto text-ember">Next</span>{/if}
				</li>
			{/each}
		</ol>
		<p class="label mt-2 text-faint">{event.map_mode === 'random' ? 'Random order' : 'Played in order'}</p>
	{:else}
		<p class="text-sm text-faint">No maps chosen yet; the queue's usual maps are used.</p>
	{/if}
{:else}
	<div class="grid gap-4 md:grid-cols-2">
		<!-- Available -->
		<div
			role="group"
			aria-label="Available maps"
			class="border p-3 transition {drag?.kind === 'selected' && over === 'available'
				? 'border-red bg-red/10'
				: 'border-line/70 bg-void/40'}"
			ondragover={(e) => allow(e, 'available')}
			ondragleave={() => (over = '')}
			ondrop={dropOnAvailable}
		>
			<div class="mb-3 flex items-baseline gap-2">
				<h3 class="label text-dim">All PvP maps</h3>
				<span class="label ml-auto text-faint">
					{drag?.kind === 'selected' ? 'Drop here to remove' : 'Drag maps or whole groups across →'}
				</span>
			</div>
			{#if !options}
				<p class="text-sm text-faint">Loading maps…</p>
			{/if}
			<div class="max-h-[28rem] space-y-2 overflow-y-auto pr-1">
				{#each options?.map_groups ?? [] as group (group.id)}
					{@const free = group.maps.filter((m) => !selected.includes(m.map_game_id))}
					<div class="border border-line/60">
						<div
							class="flex cursor-grab items-center gap-2 bg-panel-hi px-3 py-2 hover:bg-ember/10 active:cursor-grabbing"
							role="button"
							tabindex="0"
							draggable="true"
							ondragstart={(e) => start(e, { kind: 'group', id: group.id })}
							ondragend={stop}
							onclick={() => (open[group.id] = !open[group.id])}
							onkeydown={(e) => (e.key === 'Enter' || e.key === ' ') && (open[group.id] = !open[group.id])}
						>
							<span class="select-none text-faint" aria-hidden="true">⠿</span>
							<span class="font-medium text-ink">{group.label}</span>
							<span class="label text-faint">{group.maps.length - free.length}/{group.maps.length}</span>
							<button
								class="label ml-auto border border-line px-2 py-0.5 text-dim hover:border-ember hover:text-ember disabled:opacity-40"
								disabled={!free.length}
								onclick={(e) => {
									e.stopPropagation();
									addGroup(group.maps.map((m) => m.map_game_id));
								}}
							>
								Add all
							</button>
							<span class="text-faint" aria-hidden="true">{open[group.id] ? '▾' : '▸'}</span>
						</div>
						{#if open[group.id]}
							<ul class="space-y-1 p-2">
								{#each group.maps as m (m.map_game_id)}
									{@const taken = selected.includes(m.map_game_id)}
									<li
										class="flex items-center gap-2 border px-3 py-1.5 {taken
											? 'border-line/40 text-faint'
											: 'cursor-grab border-line/70 bg-panel-hi/50 hover:border-ember/70 active:cursor-grabbing'}"
										draggable={!taken}
										ondragstart={(e) => start(e, { kind: 'map', id: m.map_game_id })}
										ondragend={stop}
									>
										<span class="select-none text-faint" aria-hidden="true">{taken ? '✓' : '⠿'}</span>
										<span class="flex-1">{m.label}</span>
										{#if !taken}
											<button
												class="text-faint hover:text-ember"
												aria-label={`Add ${m.label}`}
												onclick={() => addMap(m.map_game_id)}>+</button
											>
										{/if}
									</li>
								{/each}
							</ul>
						{/if}
					</div>
				{/each}
			</div>
		</div>

		<!-- Selected -->
		<div
			role="group"
			aria-label="Selected maps"
			class="border p-3 transition {drag && drag.kind !== 'selected' && over === 'selected'
				? 'border-ember bg-ember/10'
				: 'border-line-hi bg-void/40'}"
			ondragover={(e) => allow(e, 'selected')}
			ondragleave={() => (over = '')}
			ondrop={(e) => dropOnSelected(e, null)}
		>
			<div class="mb-3 flex items-baseline gap-2">
				<h3 class="label text-ember">Played in this event</h3>
				<span class="label ml-auto text-faint">
					{selected.length ? 'Drag to reorder · ▶ plays next' : ''}
				</span>
			</div>
			{#if selected.length === 0}
				<div class="flex min-h-40 items-center justify-center border border-dashed border-line-hi px-4 text-center text-sm text-faint">
					Drop maps or whole groups here. With nothing chosen, the queue's usual maps are used.
				</div>
			{:else}
				<ol class="space-y-1">
					{#each selected as id, i (id)}
						<li
							class="group flex cursor-grab items-center gap-2 border px-3 py-1.5 transition active:cursor-grabbing
								{over === `sel:${id}` && drag
								? 'border-t-2 border-ember bg-ember/10'
								: nextId === id
									? 'border-ember/70 bg-panel-hi'
									: 'border-line/70 bg-panel-hi/50 hover:border-ember/70'}"
							draggable="true"
							ondragstart={(e) => start(e, { kind: 'selected', id })}
							ondragend={stop}
							ondragover={(e) => {
								e.stopPropagation();
								allow(e, `sel:${id}`);
							}}
							ondrop={(e) => dropOnSelected(e, id)}
						>
							<span class="select-none text-faint group-hover:text-ember" aria-hidden="true">⠿</span>
							<span class="label w-5 text-faint">{i + 1}</span>
							<span class="flex-1 text-ink">
								{nameOf(id)}
								<span class="label ml-1 text-faint">{info.get(id)?.group ?? ''}</span>
							</span>
							<button
								class="label border px-2 py-0.5 {nextId === id
									? 'border-ember text-ember'
									: 'border-line text-dim hover:border-ember hover:text-ember'}"
								title={nextId === id ? event.map_mode === 'random' ? 'Playing next (click to undo)' : 'Playing next' : 'Play this one next'}
								onclick={() => onpin(nextId === id && event.map_mode === "random" ? 0 : id)}
							>
								{nextId === id ? '▶ Next' : '▶'}
							</button>
							<button
								class="text-faint hover:text-red"
								aria-label={`Remove ${nameOf(id)}`}
								onclick={() => onchange(selected.filter((m) => m !== id))}>✕</button
							>
						</li>
					{/each}
				</ol>
				<div
					class="mt-1 h-8 border border-dashed text-center text-xs leading-8 {over === 'selected' && drag
						? 'border-ember text-ember'
						: 'border-transparent text-transparent'}"
				>
					Drop to add at the end
				</div>
			{/if}
		</div>
	</div>
{/if}
