// Two pages, two addresses: the burrow at /, "Wake a rabbit" at /wake (served by clapier as
// the same shell, so either can be linked to and reloaded). Links stay real links; a plain
// click moves without reloading, as the burrow's state is already here.

export const PAGES = { burrow: '/', wake: '/wake' } as const;
export type Page = keyof typeof PAGES;

const pageOf = (path: string): Page => (path.replace(/\/+$/, '') === PAGES.wake ? 'wake' : 'burrow');

class Route {
	page = $state<Page>(typeof location === 'undefined' ? 'burrow' : pageOf(location.pathname));

	constructor() {
		if (typeof window !== 'undefined') addEventListener('popstate', () => (this.page = pageOf(location.pathname)));
	}

	go(page: Page) {
		if (page === this.page) return;
		history.pushState(null, '', PAGES[page]);
		this.page = page;
		scrollTo(0, 0);
		// a new page: the reader starts at its top (WCAG 2.4.3)
		queueMicrotask(() => document.getElementById('main')?.focus());
	}

	/** A link's click: moved here unless the person asked for a new tab or window. */
	follow(e: MouseEvent, page: Page) {
		if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
		e.preventDefault();
		this.go(page);
	}
}

export const route = new Route();
