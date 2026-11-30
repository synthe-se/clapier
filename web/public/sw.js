// The "Wake a rabbit" page's service worker (scope /wake, registered by src/lib/offline.ts):
// on the rabbit's network there is no clapier, and a phone may reload a tab it put in the
// background. The page and its files are kept; its data (lapin, the flow) the page keeps
// itself. Nothing but this origin's GETs is touched: the rabbit's requests pass by.
const CACHE = 'clapier-wake-1';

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
	if (e.request.mode === 'navigate') {
		// the network first, so a new clapier is seen at once; the kept page when there is none
		e.respondWith(
			fetch(e.request)
				.then((res) => {
					if (res.ok) {
						const copy = res.clone();
						caches.open(CACHE).then((c) => c.put('/wake', copy));
					}
					return res;
				})
				.catch(() => caches.match('/wake').then((kept) => kept ?? Response.error()))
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
