import { describe, expect, it } from 'vitest';
import { follow, isRecord, pointerSteps } from '#lib/shared/json.ts';

describe('reading open-ended JSON', () => {
	it('tells objects and arrays from everything else', () => {
		expect([{}, [], null, 'x', 1].map(isRecord)).toEqual([true, true, false, false, false]);
	});

	it('follows a JSON Pointer through objects and arrays, keys unescaped', () => {
		const value = { tool_response: { 'a/b': ['x', { '~k': 'deep' }] } };
		expect(pointerSteps('/tool_response/a~1b/1/~0k')).toEqual(['tool_response', 'a/b', '1', '~k']);
		expect(follow(value, '/tool_response/a~1b/1/~0k')).toBe('deep');
		expect(follow(value, '')).toBe(value);
	});

	it('leads nowhere past a leaf, a missing key, or an inherited one', () => {
		const value = { a: 'text' };
		expect([follow(value, '/a/b'), follow(value, '/b'), follow(value, '/toString')]).toEqual([
			undefined,
			undefined,
			undefined
		]);
	});
});
