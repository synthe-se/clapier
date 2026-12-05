// Talking to a rabbit in setup mode from the browser. Its answers are opaque (it sends no
// CORS headers): all that shows is whether one came. From a page served over HTTPS, only a
// browser that knows Local Network Access lets these through, after asking the person;
// `targetAddressSpace` tells it this is meant.

import { RABBIT, setupUrl } from '#lib/wake.ts';

export interface Wire {
	fetch: typeof fetch;
	sleep: (ms: number) => Promise<void>;
}

const browser: Wire = {
	fetch: (...args) => fetch(...args),
	sleep: (ms) => new Promise((r) => setTimeout(r, ms))
};

/**
 * What the browser lets this page do on the local network (Chromium's Local Network Access,
 * a permission asked at the first request): `unknown` where the browser has no such thing.
 * Denied, every request to the rabbit fails at once, exactly as a rabbit gone away would
 * look: the page must ask before believing a silence.
 */
export type Local = 'granted' | 'prompt' | 'denied' | 'unknown';

export async function localAccess(): Promise<Local> {
	if (typeof navigator === 'undefined' || !navigator.permissions) return 'unknown';
	for (const name of ['local-network-access', 'local-network']) {
		try {
			const state = (await navigator.permissions.query({ name } as never)).state;
			if (state === 'granted' || state === 'prompt' || state === 'denied') return state;
		} catch {
			// not a permission this browser knows
		}
	}
	return 'unknown';
}

/**
 * Where the rabbit answers: 192.168.0.1, always. `?rabbit=127.0.0.1:PORT` moves it for the
 * browser test's stand-in, and only to this machine (the policy keeps it out of reach
 * otherwise anyway).
 */
export function rabbitBase(search: string): string {
	const asked = new URLSearchParams(search).get('rabbit');
	return asked && /^127\.0\.0\.1:\d{1,5}$/.test(asked) ? `http://${asked}` : RABBIT;
}

/** One request to the rabbit: resolves when an answer came, rejects when none did in time. */
export async function ask(base: string, path: string, init: RequestInit = {}, ms = 0, wire = browser): Promise<void> {
	const stop = new AbortController();
	const timer = ms ? setTimeout(() => stop.abort(), ms) : undefined;
	try {
		await wire.fetch(base + path, {
			mode: 'no-cors',
			cache: 'no-store',
			credentials: 'omit',
			signal: stop.signal,
			// Chromium's Local Network Access: this request is meant for the local network
			...({ targetAddressSpace: base === RABBIT ? 'local' : 'loopback' } as RequestInit),
			...init
		});
	} finally {
		clearTimeout(timer);
	}
}

/** Whether a rabbit answers at `base` within `ms`. */
export async function present(base: string, ms = 6000, wire = browser): Promise<boolean> {
	try {
		await ask(base, '/u.htm', {}, ms, wire);
		return true;
	} catch {
		return false;
	}
}

/**
 * Sends lapin. Resolves `true` when the rabbit answered (it does so only for a file it
 * refuses), `false` when the connection fell (as it does for a file it takes).
 */
export async function postFirmware(base: string, sim: Blob, wire = browser): Promise<boolean> {
	try {
		// four minutes: a rabbit on a weak signal is slow, and a hung request must still end
		await ask(base, '/c', { method: 'POST', body: sim }, 240_000, wire);
		return true;
	} catch {
		return false;
	}
}

/**
 * Whether the rabbit is still there after a flash. Asked at once, while the phone is still on
 * the rabbit's network: a rabbit writing lapin answers nothing. Two answers in a row are
 * needed, as the phone may soon fall back on the home Wi-Fi, where a router may well answer
 * at 192.168.0.1 too.
 */
export async function stillThere(base: string, wire = browser): Promise<boolean> {
	for (let i = 0; i < 2; i++) {
		if (i) await wire.sleep(1500);
		if (!(await present(base, 2500, wire))) return false;
	}
	return true;
}

/** Hands the rabbit its Wi-Fi and server through lapin's setup form; resolves whether it answered. */
export async function sendSetup(base: string, fields: [string, string][], wire = browser): Promise<boolean> {
	try {
		await ask(base, setupUrl('', fields), {}, 15_000, wire);
		return true;
	} catch {
		return false;
	}
}
