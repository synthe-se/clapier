// The app kept for a reload without clapier: "Wake a rabbit" above all (away from home, on the
// rabbit's network), and every other page while clapier restarts (the page then says itself
// that the burrow does not answer, rather than the browser's error). Browsers run a service
// worker on HTTPS or on this very machine only: a clapier reached over plain HTTP on the LAN
// gets none, and its page lives on the browser's cache and what wake-store.ts keeps.

// the page's own files, as the browser loaded them: script, sheet, fonts
const ownFiles = () => [
	...new Set(
		performance
			.getEntriesByType('resource')
			.map((r) => new URL(r.name))
			.filter((u) => u.origin === location.origin && u.pathname.startsWith('/assets/'))
			.map((u) => u.pathname)
	)
];

/** Every page (public/sw.js at the root), with the files this page was built from. */
export async function keepShell() {
	if (!isSecureContext || !('serviceWorker' in navigator)) return;
	try {
		const reg = await navigator.serviceWorker.register('/sw.js', { scope: '/' });
		(reg.active ?? reg.waiting ?? reg.installing)?.postMessage({ keep: ownFiles() });
	} catch {
		// no worker: the browser says it when clapier does not answer
	}
}

/** Registers public/sw.js for /wake, and hands it the files this page was built from. */
export async function keepOffline() {
	if (!isSecureContext || !('serviceWorker' in navigator)) return;
	try {
		const reg = await navigator.serviceWorker.register('/sw.js', { scope: '/wake' });
		const worker = reg.active ?? (await navigator.serviceWorker.ready).active;
		worker?.postMessage({ keep: ownFiles() });
	} catch {
		// no worker: the page still works, it just will not reload without clapier
	}
}
