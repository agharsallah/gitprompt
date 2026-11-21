/**
 * Where a possible leak sits in its turn, as the reader shows it. The daemon says where the value
 * is (`GET /api/leaks/{id}/spot`: the event, the string, the range), never the value; the text is
 * read here from the turn the page already has. Pure, tested in spot.test.ts.
 */
import type { Event, LeakSpot, PromptDetail } from '#lib/api/types.ts';
import { toolDetail } from '#lib/insights/timeline.ts';
import { follow, pointerSteps } from '#lib/shared/json.ts';

/** Characters shown on each side of the value. */
export const AROUND = 160;

/** The text that holds the value, with its event (none: the prompt's own text). */
export type SpotText = { text: string; event?: Event };

/** The text a spot points at in this turn; null when the turn the page has does not hold it. */
export function spotText(
	spot: LeakSpot,
	turn: Pick<PromptDetail, 'prompt' | 'events'>
): SpotText | null {
	if (spot.event === undefined) return turn.prompt == null ? null : { text: turn.prompt };
	const event = turn.events.find((e) => e.id === spot.event);
	const text = event && follow(event.raw, spot.pointer);
	return event && typeof text === 'string' ? { text, event } : null;
}

/** The value apart from the text around it, `…` where the text was cut. */
export type Excerpt = { before: string; value: string; after: string };

/** The value at `start`..`end` of `text` (UTF-16 indexes), with up to `around` characters each side. */
export function excerpt(text: string, start: number, end: number, around = AROUND): Excerpt {
	const from = Math.max(0, start - around);
	const to = Math.min(text.length, end + around);
	return {
		before: `${from > 0 ? '…' : ''}${text.slice(from, start)}`,
		value: text.slice(start, end),
		after: `${text.slice(end, to)}${to < text.length ? '…' : ''}`
	};
}

/**
 * How the value got into the turn, in words: "you sent it in your prompt", "Bash returned it ·
 * cat .env", "it was given to Read · /app/.env".
 */
export function spotSentence(spot: LeakSpot, event?: Event): string {
	if (spot.place === 'prompt') return 'You sent it in your prompt';
	const tool = spot.tool ?? 'A tool';
	const detail = event ? toolDetail(event.raw.tool_input) : '';
	const said =
		spot.place === 'tool_input'
			? `The agent gave it to ${tool}`
			: `${tool} returned it to the agent`;
	return detail ? `${said} · ${detail}` : said;
}

/** The field inside the event, in words: `/tool_response/stdout` -> `tool_response › stdout`. */
export const fieldPath = (pointer: string) => pointerSteps(pointer).join(' › ');
