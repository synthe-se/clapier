// The app's service worker (src/lib/offline.ts). For "Wake a rabbit" (scope /wake): on the
// rabbit's network there is no clapier, and a phone may reload a tab it put in the
// background. For every other page (scope /): a reload while clapier restarts gets the app,
// which says itself that the burrow does not answer, rather than the browser's error. Each
// page is kept under its own address, with its files; its data (lapin, the flow) the page
// keeps itself. Nothing but this origin's GETs of the app's pages and files is touched:
// the rabbit's requests, the API and downloads pass by.
const CACHE = 'clapier-wake-1';
const PAGES = ['/', '/wake', '/account', '/household', '/join', '/verify', '/recover'];

self.addEventListener('install', (e) => {
	e.waitUntil(caches.open(CACHE).then((c) => c.add('/wake')));
	self.skipWaiting();
});

self.addEventListener('activate', (e) => {
	e.waitUntil(
		caches
			.keys()
			.then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
			.then(() => self.clients.claim())
	);
});

// the page tells which files it was built from
self.addEventListener('message', (e) => {
	const keep = e.data && Array.isArray(e.data.keep) ? e.data.keep.filter((p) => typeof p === 'string' && p.startsWith('/assets/')) : [];
	if (keep.length) e.waitUntil(caches.open(CACHE).then((c) => c.addAll(keep)));
});

self.addEventListener('fetch', (e) => {
	const url = new URL(e.request.url);
	if (url.origin !== location.origin || e.request.method !== 'GET') return;
	const page = url.pathname.replace(/(.)\/+$/, '$1');
	if (e.request.mode === 'navigate' && PAGES.includes(page)) {
		// the network first, so a new clapier is seen at once; the kept page when there is none:
		// each page under its own address (a clapier may answer another page at /, a landing for
		// visitors), the app's shell kept at /wake for any page never kept itself
		e.respondWith(
			fetch(e.request)
				.then((res) => {
					if (res.ok && (res.headers.get('content-type') ?? '').startsWith('text/html')) {
						const copy = res.clone();
						caches.open(CACHE).then((c) => c.put(page, copy));
					}
					return res;
				})
				.catch(() =>
					caches
						.match(page)
						.then((kept) => kept ?? caches.match('/wake'))
						.then((kept) => kept ?? Response.error())
				)
		);
	} else if (url.pathname.startsWith('/assets/')) {
		// named after their content: a kept one is the right one
		e.respondWith(
			caches.match(e.request).then(
				(kept) =>
					kept ??
					fetch(e.request).then((res) => {
						if (res.ok) {
							const copy = res.clone();
							caches.open(CACHE).then((c) => c.put(e.request, copy));
						}
						return res;
					})
			)
		);
	}
});
