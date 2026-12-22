/**
 * An x-axis spaced by match rather than by clock.
 *
 * Rated games mostly happen in one evening a week, so a time axis is six days
 * of flat line and a smear. Here every match gets one step, and a longer break
 * adds a fixed gap however long it lasted.
 */

/** Quiet time, in seconds, after which the next match starts a new session. */
const SESSION_BREAK = 12 * 3600;

/** Extra steps of space in front of a new session. */
const BREAK_STEPS = 2;

export interface AxisPoint {
	/** 0 for the first match, 1 for the last. */
	at: number;
	/** True for the first match and for each one that follows a break. */
	opensSession: boolean;
}

/** Places matches along the axis. `times` are unix seconds, oldest first. */
export function matchAxis(times: number[]): AxisPoint[] {
	let step = 0;
	const placed = times.map((time, i) => {
		const opensSession = i === 0 || time - times[i - 1] > SESSION_BREAK;
		if (i > 0) step += opensSession ? 1 + BREAK_STEPS : 1;
		return { step, opensSession };
	});
	const last = Math.max(1, step);
	return placed.map(({ step, opensSession }) => ({ at: step / last, opensSession }));
}
