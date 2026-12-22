<script lang="ts">
	import type { Snippet } from 'svelte';
	import ClassIcon from '$lib/components/report/ClassIcon.svelte';
	import { CLASSES, currentClass, type EventPlayer } from '$lib/eventDraft';

	let {
		player,
		draggable = false,
		captain = false,
		order = 0,
		highlight = false,
		ondragstart,
		ondragend,
		onassign,
		children
	}: {
		children?: Snippet;
		player: EventPlayer;
		draggable?: boolean;
		captain?: boolean;
		/** Pick number inside a team (0 = not shown). */
		order?: number;
		highlight?: boolean;
		ondragstart?: (e: DragEvent) => void;
		ondragend?: (e: DragEvent) => void;
		/** Set only for viewers who may assign; receives a class bit, 0 to clear. */
		onassign?: (assignedClass: number) => void;
	} = $props();

	const playing = $derived(currentClass(player));

	const slots = $derived(
		CLASSES.map((name, i) => {
			const bit = 1 << i;
			const willing = !!(player.classes_mask & bit);
			const assigned = player.assigned_class === bit;
			const title = [
				name,
				`${player.mmr[name]} MMR`,
				willing ? 'willing to play' : 'not ticked',
				assigned ? 'assigned' : '',
				onassign ? (assigned ? 'click to clear' : 'click to assign') : ''
			]
				.filter(Boolean)
				.join(' · ');
			return { name, bit, willing, assigned, title };
		})
	);
</script>

<li
	class="group flex items-center gap-3 border bg-panel-hi/60 px-3 py-2 transition
		{draggable ? 'cursor-grab hover:border-ember/70 hover:bg-panel-hi active:cursor-grabbing' : ''}
		{highlight ? 'border-ember bg-ember/10' : captain ? 'border-amber/60' : 'border-line/70'}"
	{draggable}
	{ondragstart}
	{ondragend}
>
	{#if draggable}
		<span class="select-none text-faint group-hover:text-ember" aria-hidden="true" title="Drag me">⠿</span>
	{/if}
	{#if order > 0}
		<span class="label w-6 text-center text-faint" title="Pick number">#{order}</span>
	{/if}
	<span
		class="h-2 w-2 shrink-0 rounded-full {player.online ? 'bg-ember' : 'bg-line-hi'}"
		title={player.online ? 'Online in game' : 'Offline'}
	></span>
	<div class="min-w-0 flex-1">
		<div class="flex flex-wrap items-center gap-x-2">
			<a class="truncate font-medium text-ink hover:text-ember" href={`/agents/${player.user_id}`}>
				{player.username}
			</a>
			{#if captain}<span class="label text-amber">Captain</span>{/if}
			{#if playing}
				<span
					class="inline-flex items-center gap-1 border border-ember/60 bg-ember/10 px-1.5 text-[0.7rem] leading-5 text-ember"
					title={`Playing ${playing} right now`}
				>
					<ClassIcon name={playing} size={16} />{playing}
				</span>
			{/if}
		</div>
		<div class="mt-1 flex flex-wrap gap-1">
			<span class="inline-flex flex-wrap gap-0.5">
				{#each slots as slot (slot.name)}
					{@const look = `inline-flex items-center gap-1 border px-1 text-[0.7rem] leading-5 tabular-nums ${
						slot.assigned
							? 'border-amber bg-amber font-semibold text-void'
							: slot.name === playing
								? 'border-ember/60 text-ink'
								: slot.willing
									? 'border-line-hi text-ink'
									: 'border-line/40 text-faint opacity-50'
					}`}
					{#if onassign}
						<button
							type="button"
							class="{look} cursor-pointer hover:border-amber hover:opacity-100"
							title={slot.title}
							aria-label={`${player.username}: ${slot.title}`}
							aria-pressed={slot.assigned}
							onclick={() => onassign(slot.assigned ? 0 : slot.bit)}
						>
							<ClassIcon name={slot.name} size={13} />{Math.round(player.mmr[slot.name])}
						</button>
					{:else}
						<span class={look} title={slot.title}>
							<ClassIcon name={slot.name} size={13} />{Math.round(player.mmr[slot.name])}
							<span class="sr-only">{slot.title}</span>
						</span>
					{/if}
				{/each}
			</span>
			{#if player.point_tank}
				<span class="border border-steel/60 px-1.5 text-[0.7rem] leading-5 text-steel">Point tank</span>
			{/if}
			{#if player.paingunner}
				<span class="border border-red/60 px-1.5 text-[0.7rem] leading-5 text-red">Paingunner</span>
			{/if}
		</div>
	</div>
	<span class="text-right tabular-nums">
		<span class="block text-sm text-ink">{player.mmr_effective}</span>
		<span class="label text-faint">MMR</span>
	</span>
	{@render children?.()}
</li>
