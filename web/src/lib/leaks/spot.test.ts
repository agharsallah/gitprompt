import { describe, expect, it } from 'vitest';
import type { LeakSpot } from '#lib/api/types.ts';
import { excerpt, fieldPath, spotSentence, spotText } from '#lib/leaks/spot.ts';
import { event } from '#lib/testing/builders.ts';

const bash = event({
	id: 7,
	raw: {
		tool_name: 'Bash',
		tool_input: { command: 'cat .env' },
		tool_response: { stdout: 'A=1\nKEY=sk-x' }
	}
});
const turn = { prompt: 'deploy with sk-y', events: [bash] };
const inOutput: LeakSpot = {
	place: 'tool_output',
	event: 7,
	tool: 'Bash',
	pointer: '/tool_response/stdout',
	start: 8,
	end: 12
};

describe('where a possible leak is in its turn', () => {
	it('reads the text the spot points at from the turn the page has', () => {
		expect(spotText(inOutput, turn)).toEqual({ text: 'A=1\nKEY=sk-x', event: bash });
		const inPrompt: LeakSpot = { place: 'prompt', pointer: '', start: 12, end: 16 };
		expect(spotText(inPrompt, turn)).toEqual({ text: 'deploy with sk-y' });
	});

	it('has nothing when the turn no longer holds that text', () => {
		expect(spotText({ ...inOutput, event: 99 }, turn)).toBeNull();
		expect(spotText({ ...inOutput, pointer: '/tool_response' }, turn)).toBeNull();
		expect(
			spotText({ place: 'prompt', pointer: '', start: 0, end: 1 }, { ...turn, prompt: null })
		).toBeNull();
	});

	it('sets the value apart from the text around it, marking where that was cut', () => {
		expect(excerpt('A=1\nKEY=sk-x', 8, 12)).toEqual({
			before: 'A=1\nKEY=',
			value: 'sk-x',
			after: ''
		});
		expect(excerpt('0123456789', 4, 6, 2)).toEqual({ before: '…23', value: '45', after: '67…' });
	});

	it('says how the value got there: which tool, its command or file, input or output', () => {
		expect(spotSentence(inOutput, bash)).toBe('Bash returned it to the agent · cat .env');
		const read = event({ raw: { tool_name: 'Read', tool_input: { file_path: '/app/.env' } } });
		expect(spotSentence({ ...inOutput, place: 'tool_input', tool: 'Read' }, read)).toBe(
			'The agent gave it to Read · /app/.env'
		);
		expect(spotSentence({ place: 'prompt', pointer: '', start: 0, end: 1 })).toBe(
			'You sent it in your prompt'
		);
		expect(spotSentence({ ...inOutput, tool: undefined })).toBe('A tool returned it to the agent');
	});

	it('names the field inside the event', () => {
		expect(fieldPath('/tool_response/stdout')).toBe('tool_response › stdout');
	});
});
