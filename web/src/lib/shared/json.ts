/**
 * Reading JSON the daemon sends as open-ended values (`unknown`): a type guard for objects, and a
 * JSON Pointer (RFC 6901) to reach one value inside.
 */

/** A JSON object (or array: both index by key), not null. */
export const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null;

/** One step of a JSON Pointer as written (`~1` is `/`, `~0` is `~`). */
const unescapeStep = (step: string) => step.replaceAll('~1', '/').replaceAll('~0', '~');

/** The steps of a JSON Pointer: `/tool_response/a~1b` -> `['tool_response', 'a/b']`; `''` -> `[]`. */
export const pointerSteps = (pointer: string): string[] =>
	pointer === '' ? [] : pointer.slice(1).split('/').map(unescapeStep);

/** The value `pointer` leads to in `value`; undefined when it leads nowhere. */
export function follow(value: unknown, pointer: string): unknown {
	let at = value;
	for (const step of pointerSteps(pointer)) {
		if (!isRecord(at) || !Object.hasOwn(at, step)) return undefined;
		at = at[step];
	}
	return at;
}
