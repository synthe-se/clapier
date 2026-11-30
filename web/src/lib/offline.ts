// The "Wake a rabbit" page, kept for a reload away from home. Browsers run a service worker
// on HTTPS or on this very machine only: a clapier reached over plain HTTP on the LAN gets
// none, and its page lives on the browser's cache and what wake-store.ts keeps.

/** Registers public/sw.js for /wake, and hands it the files this page was built from. */
export async function keepOffline() {
	if (!isSecureContext || !('serviceWorker' in navigator)) return;
	try {
		const reg = await navigator.serviceWorker.register('/sw.js', { scope: '/wake' });
		const worker = reg.active ?? (await navigator.serviceWorker.ready).active;
		// the page's own files, as the browser loaded them: script, sheet, fonts
		const files = performance
			.getEntriesByType('resource')
			.map((r) => new URL(r.name))
			.filter((u) => u.origin === location.origin && u.pathname.startsWith('/assets/'))
			.map((u) => u.pathname);
		worker?.postMessage({ keep: [...new Set(files)] });
	} catch {
		// no worker: the page still works, it just will not reload without clapier
	}
}
