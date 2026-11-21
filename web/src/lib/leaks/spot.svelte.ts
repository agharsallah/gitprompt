/**
 * Asking the daemon where a finding's value is (`GET /api/leaks/{id}/spot`), once per finding. The
 * reader reloads the turn on every live update, and the findings with it: new objects with the
 * same ids, so whatever shows a spot asks again on each one. Asking again for the finding already
 * asked about does nothing, so what is shown stays put instead of blanking and coming back.
 */
import { api } from '#lib/api/client.ts';
import type { LeakSpot } from '#lib/api/types.ts';

type Fetch = (id: string) => Promise<LeakSpot>;

export class SpotRequest {
	/** Where the value is, once the daemon said. */
	spot = $state.raw<LeakSpot | null>(null);
	/** The daemon could not say (the value is no longer where it was found). */
	failed = $state(false);
	#asked: string | null = null;
	#fetch: Fetch;

	constructor(fetch: Fetch = (id) => api.leakSpot(id)) {
		this.#fetch = fetch;
	}

	/** Ask where finding `id` is, unless it is the finding asked about already. */
	ask(id: string): void {
		if (id === this.#asked) return;
		this.#asked = id;
		this.#fetch(id).then(
			(found) => this.#answer(id, found, false),
			() => this.#answer(id, null, true)
		);
	}

	/** An answer, kept only if it is about the finding asked about last. */
	#answer(id: string, spot: LeakSpot | null, failed: boolean) {
		if (id !== this.#asked) return;
		this.spot = spot;
		this.failed = failed;
	}
}
