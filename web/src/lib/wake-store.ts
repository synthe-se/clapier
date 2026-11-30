// What the "Wake a rabbit" page keeps across a reload: on the rabbit's network there is no
// clapier to load anything from again, and a phone may reload a tab it put in the background.
// The flow's state in localStorage, lapin itself in IndexedDB (a quarter of a megabyte). Both
// may be refused (private browsing): the page then keeps them for the visit only.

import { keep, resume, type State } from '#lib/wake.ts';

const STATE_KEY = 'clapier-wake';
const DB = 'clapier-wake';
const STORE = 'images';

export function loadState(): State | null {
	try {
		const raw = localStorage.getItem(STATE_KEY);
		return raw ? resume(JSON.parse(raw)) : null;
	} catch {
		return null;
	}
}

export function saveState(s: State) {
	try {
		localStorage.setItem(STATE_KEY, keep(s));
	} catch {
		// private mode, or full: the flow lasts as long as the page
	}
}

export function forgetState() {
	try {
		localStorage.removeItem(STATE_KEY);
	} catch {
		// nothing kept, nothing to forget
	}
}

function open(): Promise<IDBDatabase> {
	return new Promise((resolve, reject) => {
		const req = indexedDB.open(DB, 1);
		req.onupgradeneeded = () => req.result.createObjectStore(STORE);
		req.onsuccess = () => resolve(req.result);
		req.onerror = () => reject(req.error);
	});
}

async function run<T>(mode: IDBTransactionMode, work: (store: IDBObjectStore) => IDBRequest<T>): Promise<T> {
	const db = await open();
	try {
		return await new Promise<T>((resolve, reject) => {
			const req = work(db.transaction(STORE, mode).objectStore(STORE));
			req.onsuccess = () => resolve(req.result);
			req.onerror = () => reject(req.error);
		});
	} finally {
		db.close();
	}
}

export interface Kept {
	sim: Uint8Array;
	version: string | null;
}

/** lapin as this page carries it; false when the browser would not keep it. */
export async function keepImage(kept: Kept): Promise<boolean> {
	try {
		await run('readwrite', (s) => s.put({ sim: kept.sim, version: kept.version }, 'lapin'));
		return true;
	} catch {
		return false;
	}
}

export async function loadImage(): Promise<Kept | null> {
	try {
		const got = (await run('readonly', (s) => s.get('lapin'))) as Kept | undefined;
		return got && got.sim instanceof Uint8Array ? got : null;
	} catch {
		return null;
	}
}
