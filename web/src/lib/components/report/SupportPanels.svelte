<script lang="ts">
	/**
	 * Support play: the medic table, the weapons, and the records only the device
	 * stats can tell.
	 *
	 * Everything here is absent for nights before device recording began, which is
	 * why the page only renders this component when the API says the night has
	 * device rows at all — an empty panel would read as "nobody healed".
	 *
	 * Three tiers of colour do the work: **accent** for people (a name is a link
	 * you can follow), **ink** for the numbers, **faint** for qualifiers. The
	 * leader of each card gets the accent on its value too, so the eye lands on the
	 * winner before it reads anything.
	 */
	import DeviceIcon from './DeviceIcon.svelte';
	import ReportCard from './ReportCard.svelte';
	import { count, type Devices } from '$lib/report';

	let {
		devices,
		viewer = null
	}: {
		devices: Devices;
		/** The signed-in reader, whose row is marked wherever they appear. */
		viewer?: number | null;
	} = $props();

	/**
	 * The devices behind the medic table's support columns, for the header art.
	 * Same ids the API reports for those devices elsewhere, so a column and a card
	 * name the same gear.
	 */
	const COLUMN_DEVICES: { key: string; device_id: number }[] = [
		{ key: 'healing', device_id: 2376 },
		{ key: 'rescues', device_id: 5808 },
		{ key: 'cleanses', device_id: 2376 },
		{ key: 'neutralized', device_id: 3642 },
		{ key: 'protected', device_id: 3639 },
		{ key: 'power', device_id: 4682 },
		{ key: 'frenzy', device_id: 3645 },
		{ key: 'boost_reach', device_id: 2773 }
	];
	const columnDevice = (key: string) =>
		COLUMN_DEVICES.find((column) => column.key === key)?.device_id ?? null;

	/** The signed-in reader's own name, marked the way the rest of the site does. */
	const mine = (user_id: number | null) => user_id !== null && user_id === viewer;
</script>

<div class="space-y-10">
	{#if devices.medics.length > 0}
		<section>
			<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Medics of the night</h2>
			<p class="mb-4 max-w-3xl text-sm leading-relaxed text-faint">
				Support gear only (devices that did no damage). <span class="text-dim">Eff%</span> is the
				healing that landed on missing health — ~30–52% is the live range.
				<span class="text-dim">Rescues</span> are heals delivered under 25% health, the clutch stat.
				<span class="text-dim">Cleanses</span> are debuffs cured off teammates (self-cures are not
				counted); <span class="text-dim">stripped</span> is enemy buffs torn off by the Neutralize
				Wave, one per buff however many stacks it carried. <span class="text-dim">Protected</span>
				is damage teammates absorbed inside this player's protection windows, and
				<span class="text-dim">stomped</span> is this medic's own boost being overwritten by
				somebody else — something that happened <em>to</em> them.
			</p>
			<div class="panel-ticks border border-line/80 bg-panel">
				<div class="overflow-x-auto">
					<table class="w-full min-w-[62rem] border-collapse text-sm">
						<thead>
							<tr class="border-b border-line/60">
								<th class="label px-4 py-2.5 text-left font-normal text-faint">Medic</th>
								<th class="label px-2 py-2.5 text-right font-normal text-faint">Healing</th>
								<th class="label px-2 py-2.5 text-right font-normal text-faint">Overheal</th>
								<th class="label px-2 py-2.5 text-right font-normal text-faint">Eff%</th>
								{#each [['rescues', 'Rescues'], ['cleanses', 'Cleanses'], ['neutralized', 'Stripped'], ['protected', 'Protected'], ['power', 'Power'], ['frenzy', 'Frenzy'], ['boost_reach', 'Boost reach']] as [key, label] (key)}
									<th class="label px-2 py-2.5 text-right font-normal whitespace-nowrap text-faint">
										{#if columnDevice(key)}
											<DeviceIcon deviceId={columnDevice(key) ?? 0} />
										{/if}
										{label}
									</th>
								{/each}
								<th class="label px-4 py-2.5 text-right font-normal text-faint">Stomped</th>
							</tr>
						</thead>
						<tbody>
							{#each devices.medics as medic (medic.user_id)}
								<tr
									class="border-t border-line/40 {mine(medic.user_id)
										? 'bg-ember/10'
										: ''}"
								>
									<td class="px-4 py-2 whitespace-nowrap">
										<a
											href="/agents/{medic.user_id}"
											class="text-amber transition-colors hover:text-ember">{medic.name}</a
										>
										{#if mine(medic.user_id)}
											<span class="label ml-1.5 text-amber">you</span>
										{/if}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">
										{count(medic.healing)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-faint">
										{count(medic.overheal)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-dim">
										{medic.eff_pct === null ? '—' : `${medic.eff_pct}%`}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">
										{count(medic.rescues)}
									</td>
									<td
										class="px-2 py-2 text-right font-mono tabular-nums text-ink"
										title={medic.self_cleanses > 0
											? `${medic.self_cleanses} self-cures, not counted`
											: ''}
									>
										{count(medic.cleanses)}
									</td>
									<td
										class="px-2 py-2 text-right font-mono tabular-nums text-ink"
										title={medic.neutralize_casts > 0
											? `${medic.neutralize_casts} casts, ${count(medic.neutralize_stacks)} effect stacks removed`
											: ''}
									>
										{count(medic.neutralized)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">
										{count(medic.protected)}
									</td>
									<td
										class="px-2 py-2 text-right font-mono tabular-nums text-ink"
										title={medic.power_wasted > 0
											? `${count(medic.power_wasted)} hit the cap — cast on already-full teammates`
											: ''}
									>
										{count(medic.power_restored)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-ink">
										{count(medic.frenzy_damage)}
									</td>
									<td class="px-2 py-2 text-right font-mono tabular-nums text-dim">
										{count(medic.boost_reach)}
									</td>
									<td class="px-4 py-2 text-right font-mono tabular-nums text-faint">
										{medic.stomped}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			</div>
		</section>
	{/if}

	<section>
		<h2 class="heading mb-4 border-b border-line/60 pb-2 text-2xl text-ink">Weapons &amp; support</h2>
		<div class="grid gap-3 lg:grid-cols-3">
			{#if devices.loadouts.length > 0}
				<ReportCard
					title="Deadliest loadouts"
					deviceId={devices.loadouts[0].device_id}
					meta="{devices.loadouts.length} weapons"
				>
					<ol>
						{#each devices.loadouts as loadout, index (loadout.user_id + '-' + loadout.device_id)}
							<li
								class="-mx-1.5 flex items-baseline gap-2 rounded px-1.5 py-1 text-sm {index === 0
									? 'bg-amber/[0.06]'
									: ''} {mine(loadout.user_id) ? 'bg-ember/10' : ''}"
							>
								<span
									class="w-3 shrink-0 text-right font-mono text-xs tabular-nums {index === 0
										? 'text-amber'
										: 'text-faint'}">{index + 1}</span
								>
								<a
									href="/agents/{loadout.user_id}"
									class="shrink-0 text-amber transition-colors hover:text-ember"
									>{loadout.name}</a
								>
								{#if mine(loadout.user_id)}
									<span class="label shrink-0 text-amber">you</span>
								{/if}
								<span
									class="min-w-0 flex-1 truncate text-dim"
									title="{count(loadout.damage)} damage"
								>
									<DeviceIcon deviceId={loadout.device_id} />
									{loadout.device}
								</span>
								<span
									class="shrink-0 font-mono text-sm tabular-nums {index === 0
										? 'text-amber'
										: 'text-ink'}">{count(loadout.kills)}</span
								>
							</li>
						{/each}
					</ol>
				</ReportCard>
			{/if}

			{#if devices.weapon_meta.length > 0}
				<ReportCard title="Weapon meta" deviceId={devices.weapon_meta[0].device_id}>
					<ol>
						{#each devices.weapon_meta as weapon, index (weapon.device_id)}
							<li
								class="-mx-1.5 flex items-baseline gap-2 rounded px-1.5 py-1 text-sm {index === 0
									? 'bg-amber/[0.06]'
									: ''}"
							>
								<span
									class="w-3 shrink-0 text-right font-mono text-xs tabular-nums {index === 0
										? 'text-amber'
										: 'text-faint'}">{index + 1}</span
								>
								<span class="min-w-0 flex-1 truncate text-dim">
									<DeviceIcon deviceId={weapon.device_id} />
									{weapon.device}
								</span>
								<span
									class="shrink-0 font-mono text-sm tabular-nums {index === 0
										? 'text-amber'
										: 'text-ink'}">{count(weapon.kills)}</span
								>
								<span class="w-16 shrink-0 text-right text-xs text-faint">
									{weapon.players} {weapon.players === 1 ? 'player' : 'players'}
								</span>
							</li>
						{/each}
					</ol>
				</ReportCard>
			{/if}

			{#if devices.saves.length > 0}
				<ReportCard
					title="Support saves"
					deviceId={devices.saves[0].device_id}
					meta="{devices.saves.length} saves"
				>
					<ul>
						{#each devices.saves as save (save.medic_id + '-' + save.saved_id + '-' + save.device_id)}
							<li
								class="-mx-1.5 flex items-baseline gap-1 rounded px-1.5 py-1 text-sm {mine(
									save.medic_id
								) || mine(save.saved_id)
									? 'bg-ember/10'
									: ''}"
							>
								<a
									href="/agents/{save.medic_id}"
									class="shrink-0 text-amber transition-colors hover:text-ember"
									>{save.medic}</a
								>
								<span class="shrink-0 text-dim">saved</span>
								<a
									href="/agents/{save.saved_id}"
									class="shrink-0 text-amber transition-colors hover:text-ember"
									>{save.saved}</a
								>
								{#if save.n > 1}
									<span class="shrink-0 font-mono text-xs tabular-nums text-ink"
										>×{save.n}</span
									>
								{/if}
								<span class="ml-auto shrink-0 text-xs whitespace-nowrap text-faint">
									<DeviceIcon deviceId={save.device_id} size={13} />
									{save.device}
								</span>
							</li>
						{/each}
					</ul>
				</ReportCard>
			{/if}

			{#if devices.stomps.length > 0}
				<ReportCard title="Support drama">
					<ul>
						{#each devices.stomps as stomp (stomp.stomper_id + '-' + stomp.victim_id)}
							<li
								class="-mx-1.5 flex flex-wrap items-baseline gap-x-1 rounded px-1.5 py-1 text-sm {mine(
									stomp.stomper_id
								) || mine(stomp.victim_id)
									? 'bg-ember/10'
									: ''}"
							>
								<a
									href="/agents/{stomp.stomper_id}"
									class="text-amber transition-colors hover:text-ember">{stomp.stomper}</a
								>
								<span class="text-dim">stomped</span>
								<a
									href="/agents/{stomp.victim_id}"
									class="text-amber transition-colors hover:text-ember">{stomp.victim}</a
								>
								<span class="text-dim">'s boost</span>
								<span class="font-mono text-xs tabular-nums text-ink">×{stomp.stomps}</span>
								{#if stomp.secs_lost > 0}
									<span class="text-xs text-faint">({stomp.secs_lost}s of ticks lost)</span>
								{/if}
							</li>
						{/each}
					</ul>
				</ReportCard>
			{/if}

			{#if devices.best_neutralize}
				{@const cast = devices.best_neutralize}
				<ReportCard title="Biggest {cast.device || 'strip'}" deviceId={cast.device_id}>
					<p class="mb-2 text-sm leading-relaxed text-dim">
						<a href="/agents/{cast.user_id}" class="text-amber transition-colors hover:text-ember"
							>{cast.name}</a
						>
						{#if mine(cast.user_id)}<span class="label text-amber">you</span>{/if}
						stripped <span class="font-mono tabular-nums text-ink">{cast.total}</span>
						{cast.total === 1 ? 'buff' : 'buffs'} off {cast.victims}
						{cast.victims === 1 ? 'enemy' : 'enemies'} in one wave
						<span class="text-xs text-faint">
							— {cast.map}{cast.minute !== null ? `, minute ${cast.minute}` : ''}
						</span>
					</p>
					<ul>
						{#each cast.effects as effect (effect.category + (effect.victim ?? ''))}
							<li class="flex items-baseline gap-2 py-0.5 text-sm">
								<span class="min-w-0 flex-1 truncate text-dim">{effect.category}</span>
								{#if effect.victim}
									<span class="shrink-0 text-xs text-faint">off</span>
									<span class="shrink-0 text-amber">{effect.victim}</span>
								{/if}
								{#if effect.stacks > 1}
									<span class="w-10 shrink-0 text-right font-mono text-xs tabular-nums text-faint"
										>×{effect.stacks}</span
									>
								{/if}
							</li>
						{/each}
					</ul>
				</ReportCard>
			{/if}

			{#if devices.best_cure}
				{@const cast = devices.best_cure}
				<ReportCard title="Biggest {cast.device || 'cleanse'}" deviceId={cast.device_id}>
					<p class="mb-2 text-sm leading-relaxed text-dim">
						<a href="/agents/{cast.user_id}" class="text-amber transition-colors hover:text-ember"
							>{cast.name}</a
						>
						{#if mine(cast.user_id)}<span class="label text-amber">you</span>{/if}
						cured <span class="font-mono tabular-nums text-ink">{cast.total}</span>
						{cast.total === 1 ? 'debuff' : 'debuffs'} off {cast.victims}
						{cast.victims === 1 ? 'teammate' : 'teammates'} with one {cast.device}
						<span class="text-xs text-faint">
							— {cast.map}{cast.minute !== null ? `, minute ${cast.minute}` : ''}
						</span>
					</p>
					<ul>
						{#each cast.effects as effect (effect.category + (effect.victim ?? ''))}
							<li class="flex items-baseline gap-2 py-0.5 text-sm">
								<span class="min-w-0 flex-1 truncate text-dim">{effect.category}</span>
								{#if effect.victim}
									<span class="shrink-0 text-xs text-faint">off</span>
									<span class="shrink-0 text-amber">{effect.victim}</span>
								{/if}
								{#if effect.stacks > 1}
									<span class="w-10 shrink-0 text-right font-mono text-xs tabular-nums text-faint"
										>×{effect.stacks}</span
									>
								{/if}
							</li>
						{/each}
					</ul>
				</ReportCard>
			{/if}

			{#if devices.best_save}
				{@const save = devices.best_save}
				<ReportCard title="Biggest save" deviceId={save.device_id}>
					<p class="mb-2 text-sm leading-relaxed text-dim">
						<a href="/agents/{save.user_id}" class="text-amber transition-colors hover:text-ember"
							>{save.name}</a
						>
						{#if mine(save.user_id)}<span class="label text-amber">you</span>{/if}
						pulled <span class="font-mono tabular-nums text-ink">{save.saved}</span> teammates back
						from under 25% health with one {save.device}
						<span class="text-xs text-faint">
							— {save.map}{save.minute !== null ? `, minute ${save.minute}` : ''}
						</span>
					</p>
					<ul>
						{#each save.targets as target (target)}
							<li class="py-0.5 text-sm text-amber">{target}</li>
						{/each}
					</ul>
				</ReportCard>
			{/if}
		</div>
	</section>
</div>
