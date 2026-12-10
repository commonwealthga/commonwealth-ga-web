<script lang="ts">
	/**
	 * PvP scoreboard.
	 *
	 * A PvP match is read differently from a mission: what matters is who won and
	 * which side they were on, so the table is split into winners and losers.
	 * Every per-player column the PvE archive shows is still here — nothing is
	 * dropped, the emphasis just moves.
	 *
	 * When the live rating engine rated the match, the pre-match MMR and what the
	 * match did to it are added, along with the team balance and the class
	 * matchups. A PvP match the engine did not rate (an organised 1v1, say) shows
	 * the scoreboard without that context instead of a rating from some other
	 * match.
	 */
	import type { Balance, Participant, TeamSummary } from '$lib/match';
	import { engineLabel } from '$lib/mmr';

	let {
		participants,
		teams = [],
		balance,
		winningTaskForce,
		mmrEngine
	}: {
		participants: Participant[];
		teams?: TeamSummary[];
		balance: Balance | null;
		winningTaskForce: number | null;
		mmrEngine: string | null;
	} = $props();

	const number = (value: number) =>
		Number.isInteger(value) ? value.toLocaleString('en-GB') : value.toFixed(1);
	const clock = (seconds: number) => {
		const total = Math.max(0, Math.round(seconds));
		return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
	};

	const COLUMNS: [keyof Participant, string][] = [
		['kills', 'K'],
		['deaths', 'D'],
		['assists', 'A'],
		['damage_dealt', 'Damage'],
		['damage_taken', 'Taken'],
		['healing', 'Healing'],
		['obj_points', 'Obj'],
		['bot_kills', 'Bots'],
		['beacons_destroyed', 'Beacons'],
		['time_played_seconds', 'Time']
	];

	/**
	 * How to group the table.
	 *
	 * A decided match reads as winners and losers. One without a winner — a
	 * stalemate, or a match that never resolved — has no such split, and this used
	 * to fall through to "no scoreboard recorded" while five players' stats sat in
	 * the payload: a 1v1 duel that ended STALEMATE showed nothing at all, even
	 * though it was somebody's highest-kill match on record. The stats are recorded
	 * either way, so group by side instead of by result.
	 */
	const sides = $derived.by(() => {
		if (winningTaskForce !== null) {
			return [
				{
					key: -1,
					title: 'Winning side',
					tone: 'text-ember',
					rows: participants.filter((p) => p.task_force === winningTaskForce)
				},
				{
					key: -2,
					title: 'Losing side',
					tone: 'text-steel',
					rows: participants.filter((p) => p.task_force !== winningTaskForce)
				}
			];
		}

		const bySide = teams.map((team) => ({
			key: team.task_force,
			title: team.label,
			tone: 'text-dim',
			rows: participants.filter((p) => p.task_force === team.task_force)
		}));
		const loose = participants.filter(
			(p) => p.task_force === null || p.task_force === undefined
		);
		if (loose.length > 0) {
			bySide.push({ key: 0, title: 'Unassigned', tone: 'text-dim', rows: loose });
		}
		return bySide;
	});

	/** Nothing was recorded at all — which is different from nobody winning. */
	const empty = $derived(participants.length === 0);

	/**
	 * Whether the match fed the rating chain. The API answers it by only
	 * attaching ratings when the live engine wrote rows for this match, so the
	 * panel does not have to know which queues are rated today.
	 */
	const rated = $derived(participants.some((p) => p.mmr !== null));

	// The analyst's view: pair players by class, best-rated against best-rated,
	// so a lopsided class matchup is visible as a big delta.
	const CLASS_ORDER = ['Assault', 'Medic', 'Recon', 'Robotic'];
	const matchups = $derived.by(() => {
		if (winningTaskForce === null) return [];
		const byClass = (rows: Participant[]) => (cls: string) =>
			rows
				.filter((p) => (p.mmr_class ?? p.classes[0]) === cls)
				.sort((a, b) => (b.mmr ?? 0) - (a.mmr ?? 0));

		// Only a decided match can be read as one side against the other.
		const won = participants.filter((p) => p.task_force === winningTaskForce);
		const lost = participants.filter((p) => p.task_force !== winningTaskForce);
		const winBy = byClass(won);
		const loseBy = byClass(lost);
		const pairs: { cls: string; win: Participant | null; lose: Participant | null }[] = [];

		for (const cls of CLASS_ORDER) {
			const w = winBy(cls);
			const l = loseBy(cls);
			for (let i = 0; i < Math.max(w.length, l.length); i += 1) {
				pairs.push({ cls, win: w[i] ?? null, lose: l[i] ?? null });
			}
		}
		return pairs;
	});
</script>

<div class="flex flex-col gap-5">
	{#if balance}
		<div class="panel-ticks grid gap-3 border border-line/90 bg-panel/50 p-4 sm:grid-cols-3">
			<div class="flex flex-col gap-1">
				<span class="label text-faint">rating at start</span>
				<span class="text-sm text-dim">
					<span class="text-ember tabular-nums">{balance.wt_avg}</span> winners vs
					<span class="text-steel tabular-nums">{balance.lt_avg}</span> losers
				</span>
			</div>
			<div class="flex flex-col gap-1">
				<span class="label text-faint">difference</span>
				<span class="text-sm {balance.delta >= 0 ? 'text-ember' : 'text-steel'} tabular-nums">
					{balance.delta >= 0 ? '+' : ''}{balance.delta}
				</span>
			</div>
			<div class="flex flex-col gap-1">
				<span class="label text-faint">expected win chance</span>
				<span class="text-sm text-dim tabular-nums">
					{balance.delta >= 0 ? balance.wt_prob : (100 - balance.wt_prob).toFixed(1)}%
					<span class="text-faint">{balance.delta >= 0 ? 'winners' : 'losers'} favoured</span>
				</span>
			</div>
		</div>
	{/if}

	{#if !empty}
		{#each sides as side (side.key)}
			{#if side.rows.length > 0}
				<div class="panel-ticks border border-line/90 bg-panel/50">
					<div class="flex items-center justify-between border-b border-line/80 px-4 py-2.5">
						<span class="label {side.tone}">
							{side.title}
						</span>
						<span class="label text-faint">{side.rows.length} agents</span>
					</div>
					<div class="overflow-x-auto">
						<table class="w-full min-w-[56rem] border-collapse text-sm">
							<thead>
								<tr class="label text-faint">
									<th class="px-4 py-2 text-left font-normal">Agent</th>
									<th class="px-2 py-2 text-left font-normal">Class</th>
									{#if rated}
										<th class="px-2 py-2 text-right font-normal">MMR</th>
										<th class="px-2 py-2 text-right font-normal">Δ</th>
									{/if}
									{#each COLUMNS as [key, label] (key)}
										<th class="px-2 py-2 text-right font-normal">{label}</th>
									{/each}
								</tr>
							</thead>
							<tbody>
								{#each side.rows as row (row.user_id)}
									<tr
										class="border-t border-line/50 {row.is_viewer
											? 'bg-ember/10 text-ink'
											: 'text-dim'}"
									>
										<td class="px-4 py-2 whitespace-nowrap">
											<a
												href="/agents/{row.user_id}"
												class="{row.is_viewer
													? 'text-amber'
													: 'text-ink'} transition-colors hover:text-ember hover:underline"
											>
												{row.player}
											</a>
											{#if row.is_viewer}
												<span class="label ml-2 text-amber">you</span>
											{/if}
										</td>
										<td class="px-2 py-2 whitespace-nowrap text-faint">
											{row.classes.join(', ') || '—'}
										</td>
										{#if rated}
											<td class="px-2 py-2 text-right tabular-nums">
												{row.mmr !== null ? row.mmr.toFixed(1) : '—'}
											</td>
											<td
												class="px-2 py-2 text-right tabular-nums {row.mmr_delta === null
													? 'text-faint'
													: row.mmr_delta > 0
														? 'text-ember'
														: row.mmr_delta < 0
															? 'text-steel'
															: 'text-faint'}"
											>
												{row.mmr_delta === null
													? '—'
													: `${row.mmr_delta > 0 ? '+' : ''}${row.mmr_delta.toFixed(1)}`}
											</td>
										{/if}
										{#each COLUMNS as [key, label] (key)}
											<td class="px-2 py-2 text-right tabular-nums">
												{key === 'time_played_seconds'
													? clock(row.time_played_seconds)
													: number(row[key] as number)}
											</td>
										{/each}
									</tr>
								{/each}
							</tbody>
						</table>
					</div>
				</div>
			{/if}
		{/each}
	{:else}
		<p class="label border border-line/80 bg-panel/40 px-4 py-6 text-faint">
			No scoreboard recorded for this match
		</p>
	{/if}

	{#if rated && matchups.length > 0}
		<div class="panel-ticks border border-line/90 bg-panel/50">
			<div class="flex items-center justify-between border-b border-line/80 px-4 py-2.5">
				<span class="label text-dim">Class matchups</span>
				<span class="label text-faint">
					{engineLabel(mmrEngine)} · rating before, then the change
				</span>
			</div>
			<div class="overflow-x-auto">
				<table class="w-full min-w-[40rem] border-collapse text-sm">
					<thead>
						<tr class="label text-faint">
							<th class="px-4 py-2 text-left font-normal">Winners</th>
							<th class="px-2 py-2 text-right font-normal">MMR</th>
							<th class="px-2 py-2 text-center font-normal">Δ</th>
							<th class="px-2 py-2 text-right font-normal">MMR</th>
							<th class="px-4 py-2 text-right font-normal">Losers</th>
						</tr>
					</thead>
					<tbody>
						{#each matchups as pair (pair.cls + (pair.win?.user_id ?? 0) + '-' + (pair.lose?.user_id ?? 0))}
							{@const mine = pair.win?.is_viewer === true || pair.lose?.is_viewer === true}
							<tr class="border-t border-line/50 {mine ? 'bg-ember/10' : ''}">
								<td class="px-4 py-2 whitespace-nowrap text-dim">
									{#if pair.win}
										<a
											href="/agents/{pair.win.user_id}"
											class="{pair.win.is_viewer
												? 'text-amber'
												: 'text-ink'} transition-colors hover:text-ember hover:underline"
										>
											{pair.win.player}
										</a>
										{#if pair.win.is_viewer}
											<span class="label ml-1.5 text-amber">you</span>
										{/if}
										<span class="label ml-2 text-faint">{pair.cls}</span>
									{:else}
										<span class="text-faint">—</span>
									{/if}
								</td>
								<td class="px-2 py-2 text-right tabular-nums text-dim">
									{pair.win?.mmr?.toFixed(1) ?? '—'}
									{#if pair.win?.mmr_delta !== null && pair.win?.mmr_delta !== undefined}
										<span
											class="ml-1.5 text-xs {pair.win.mmr_delta > 0
												? 'text-ember'
												: pair.win.mmr_delta < 0
													? 'text-steel'
													: 'text-faint'}"
										>
											{pair.win.mmr_delta > 0 ? '+' : ''}{pair.win.mmr_delta.toFixed(1)}
										</span>
									{/if}
								</td>
								<td
									class="px-2 py-2 text-center tabular-nums {pair.win && pair.lose
										? (pair.win.mmr ?? 0) - (pair.lose.mmr ?? 0) >= 0
											? 'text-ember'
											: 'text-steel'
										: 'text-faint'}"
								>
									{#if pair.win && pair.lose}
										{((pair.win.mmr ?? 0) - (pair.lose.mmr ?? 0)).toFixed(1)}
									{:else}
										no match
									{/if}
								</td>
								<td class="px-2 py-2 text-right tabular-nums text-dim">
									{#if pair.lose?.mmr_delta !== null && pair.lose?.mmr_delta !== undefined}
										<span
											class="mr-1.5 text-xs {pair.lose.mmr_delta > 0
												? 'text-ember'
												: pair.lose.mmr_delta < 0
													? 'text-steel'
													: 'text-faint'}"
										>
											{pair.lose.mmr_delta > 0 ? '+' : ''}{pair.lose.mmr_delta.toFixed(1)}
										</span>
									{/if}
									{pair.lose?.mmr?.toFixed(1) ?? '—'}
								</td>
								<td class="px-4 py-2 text-right whitespace-nowrap text-dim">
									{#if pair.lose}
										<span class="text-faint">{pair.cls}</span>
										<span class="ml-2">
											<a
												href="/agents/{pair.lose.user_id}"
												class="{pair.lose.is_viewer
													? 'text-amber'
													: 'text-ink'} transition-colors hover:text-ember hover:underline"
											>
												{pair.lose.player}
											</a>
										</span>
										{#if pair.lose.is_viewer}
											<span class="label ml-1.5 text-amber">you</span>
										{/if}
									{:else}
										<span class="text-faint">—</span>
									{/if}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		</div>
	{/if}
</div>
