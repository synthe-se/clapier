// The app's pages, each at its own address (served by clapier as the same shell, so any can be
// linked to and reloaded): the burrow at / (signed out on a hosted clapier, what clapier is:
// the landing, also at /about), the door at /signin and /register, "Wake a rabbit" at /wake,
// the person's account and household, and the doors a link opens (an invitation, an address to confirm, a way
// back in). A link's secret rides in the address's fragment: the browser never sends it to
// any server, nor in a Referer. Links stay real links; a plain click moves without reloading.

export const PAGES = {
	burrow: '/',
	about: '/about',
	signin: '/signin',
	register: '/register',
	wake: '/wake',
	account: '/account',
	household: '/household',
	friends: '/friends',
	join: '/join',
	verify: '/verify',
	recover: '/recover'
} as const;
export type Page = keyof typeof PAGES;

export const pageOf = (path: string): Page => {
	const p = path.replace(/\/+$/, '') || '/';
	return (Object.entries(PAGES).find(([, at]) => at === p)?.[0] as Page | undefined) ?? 'burrow';
};

class Route {
	page = $state<Page>(typeof location === 'undefined' ? 'burrow' : pageOf(location.pathname));
	/** The fragment the page was opened with (a link's token), kept once read. */
	token = $state(typeof location === 'undefined' ? '' : location.hash.slice(1));

	constructor() {
		if (typeof window === 'undefined') return;
		addEventListener('popstate', () => (this.page = pageOf(location.pathname)));
		// the token is read once, then taken out of the address bar (and of the history)
		if (this.token) history.replaceState(null, '', location.pathname + location.search);
	}

	go(page: Page) {
		if (page === this.page) return;
		history.pushState(null, '', PAGES[page]);
		this.page = page;
		scrollTo(0, 0);
		// a new page: the reader starts at its top (WCAG 2.4.3)
		queueMicrotask(() => document.getElementById('main')?.focus());
	}

	/** Somewhere else, in place of this address (the door, once the person is in). */
	replace(page: Page) {
		if (page === this.page) return;
		history.replaceState(null, '', PAGES[page]);
		this.page = page;
	}

	/** A link's click: moved here unless the person asked for a new tab or window. */
	follow(e: MouseEvent, page: Page) {
		if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
		e.preventDefault();
		this.go(page);
	}

	/** The token is used: forgotten. */
	spend() {
		this.token = '';
	}
}

export const route = new Route();
