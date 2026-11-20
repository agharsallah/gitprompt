import { redirect } from '@sveltejs/kit';
import { migrateSearchView, startView, withKeptRange } from '#lib/settings/views.ts';
import type { LayoutLoad } from './$types';

// Static SPA served by the local daemon: every page is a prerendered shell, data loads in the browser.
export const prerender = true;
export const ssr = false;
export const trailingSlash = 'always';

let started = false;

// Opening GitPrompt (a new tab, the desktop app) at a page with no query shows the view you last
// left it in, and every later page opened without a range gets the range you picked
// (lib/settings/views.ts). The URL is read on every run, so this runs on every navigation.
export const load: LayoutLoad = ({ route, url }) => {
	const first = !started;
	started = true;
	if (first) migrateSearchView();
	const search =
		(first ? startView(route.id, url.search) : null) ?? withKeptRange(route.id, url.search);
	if (search) redirect(307, `${url.pathname}${search}`);
};
