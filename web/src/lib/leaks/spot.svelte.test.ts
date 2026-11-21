import { describe, expect, it } from 'vitest';
import type { LeakSpot } from '#lib/api/types.ts';
import { SpotRequest } from '#lib/leaks/spot.svelte.ts';

const spotOf = (id: string): LeakSpot => ({
	place: 'prompt',
	pointer: '',
	start: 0,
	end: id.length
});

/** A request whose fetches are recorded and answered when the test says. */
function request() {
	const asked: string[] = [];
	const answers: Array<() => void> = [];
	const failures: Array<() => void> = [];
	const fetches: Array<Promise<LeakSpot>> = [];
	const r = new SpotRequest((id) => {
		const fetched = new Promise<LeakSpot>((resolve, reject) => {
			asked.push(id);
			answers.push(() => resolve(spotOf(id)));
			failures.push(() => reject(new Error('gone')));
		});
		fetches.push(fetched);
		return fetched;
	});
	/** Every fetch settled, and the request's handlers after it (they were attached first). */
	const settled = () => Promise.allSettled(fetches);
	return {
		r,
		asked,
		settled,
		answer: (i: number) => answers[i](),
		fail: (i: number) => failures[i]()
	};
}

describe('asking where a finding is', () => {
	it('asks once per finding: the reader handing the same one in again keeps what is shown', async () => {
		const { r, asked, answer, settled } = request();
		r.ask('f1');
		answer(0);
		await settled();
		r.ask('f1'); // a live update reloaded the turn and its findings
		r.ask('f1');
		expect(asked).toEqual(['f1']);
		expect(r.spot).toEqual(spotOf('f1'));
	});

	it('asks again for another finding, and keeps only the answer about the last one asked', async () => {
		const { r, asked, answer, settled } = request();
		r.ask('f1');
		r.ask('f22');
		answer(1);
		answer(0); // the first answer arrives late
		await settled();
		expect(asked).toEqual(['f1', 'f22']);
		expect(r.spot).toEqual(spotOf('f22'));
	});

	it('says so when the daemon cannot find it', async () => {
		const { r, fail, settled } = request();
		r.ask('f1');
		fail(0);
		await settled();
		expect([r.spot, r.failed]).toEqual([null, true]);
	});
});
