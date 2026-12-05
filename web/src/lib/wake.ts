// "Wake a rabbit": the flow that writes lapin into a rabbit through its own setup mode, then
// gives it the home Wi-Fi and this clapier's address. Pure: the state, what moves it, and the
// requests the rabbit understands. The browser side is in wake-rabbit.ts (the rabbit),
// wake-store.ts (what survives a reload) and wake.svelte.ts (the page's controller).
//
// What the rabbit is, seen from a browser: in setup mode (button held at power-on, blue
// lights) an open access point, NabaztagXX, serving HTTP at 192.168.0.1. A POST of a .sim to
// /c flashes it: the rabbit scans the body for the -violet- frame, never answers a file it
// takes (it writes and restarts, the connection falls), and answers a page for one it
// refuses. A GET of /b.htm with its setup form's fields saves them and restarts it. The
// browser reads none of its answers (no CORS): only whether one came.

/** Where every rabbit in setup mode answers, on its own network. */
export const RABBIT = 'http://192.168.0.1';

export const STEPS = ['prepare', 'setup', 'join', 'flash', 'wifi', 'welcome'] as const;
export type Step = (typeof STEPS)[number];

/** How the page reaches the rabbit: by fetch from here, or by forms sent from a new tab. */
export type Road = 'direct' | 'form';

/** The setup form's security choice (`m`), lapin's values (mtl/boot/boot.0.0.0.13.mtl). */
export const SECURITY = { wpa2: 64, wpa: 32, wep: 16, open: 0 } as const;
export type Security = keyof typeof SECURITY;

export type Probe = 'idle' | 'looking' | 'found' | 'missing';
export type Flash = 'ready' | 'sending' | 'checking' | 'done' | 'refused' | 'unsure' | 'interrupted' | 'away' | 'blocked';
export type Wifi = 'waiting' | 'form' | 'sending' | 'sent' | 'away';

/**
 * What lapin 0.2's setup page takes to trust this clapier (nabgcc's docs/lapin-natives.md):
 * the pin of its line's TLS key, 64 hex digits, and the program key that signs its garenne
 * and its firmware images, 130 hex digits (04, x, y). From `/api/wake`'s `trust`.
 */
export interface Keys {
	pin: string;
	key: string;
}

/** Keys as the rabbit reads them; anything else is not sent (lapin would refuse the form). */
export function keysOk(k: Keys | null | undefined): k is Keys {
	return !!k && /^[0-9a-fA-F]{64}$/.test(k.pin) && /^04[0-9a-fA-F]{128}$/.test(k.key);
}

/** Whether lapin `version` has the keys card on its setup page: 0.2 and later. */
export function takesKeys(version: string | null): boolean {
	if (!version) return false;
	const [major = 0, minor = 0] = version.split('.').map((n) => Number.parseInt(n, 10) || 0);
	return major > 0 || minor >= 2;
}

export interface Image {
	/** lapin's build, `0.1`; null when the image does not say. */
	version: string | null;
	/** The .sim's size in bytes. */
	bytes: number;
}

export interface State {
	v: 1;
	step: Step;
	road: Road;
	/** The last "is the rabbit there?" of the current step. */
	probe: Probe;
	flash: Flash;
	wifi: Wifi;
	/** The image carried, once it is in the page. */
	image: Image | null;
	/** The server field the rabbit will be given: `IP[:PORT]/vl`. */
	server: string;
	/** The MACs the burrow knew when the flow began: the new rabbit is the one not among them. */
	known: string[];
	/** When the Wi-Fi was handed over (ms since the epoch); a rabbit started after is the one. */
	sentAt: number | null;
	/** The network's name and security, kept across a reload (never its password). */
	ssid: string;
	security: Security;
	/** The new rabbit, once the burrow heard it. */
	rabbit: string | null;
	/**
	 * The claim token asked at the first step (`POST /api/claim/token`): it rides in the server
	 * field the rabbit is given, and the rabbit that calls with it is the person's. Null where
	 * none was given (a clapier at home whose field has no room for it).
	 */
	claim: string | null;
	/** What the rabbit is given to trust this clapier, carried from home with the image. */
	keys: Keys | null;
}

export const fresh = (road: Road = 'direct'): State => ({
	v: 1,
	step: 'prepare',
	road,
	probe: 'idle',
	flash: 'ready',
	wifi: 'waiting',
	image: null,
	server: '',
	known: [],
	sentAt: null,
	ssid: '',
	security: 'wpa2',
	rabbit: null,
	claim: null,
	keys: null
});

export type Event =
	| { type: 'carried'; image: Image }
	| { type: 'server'; server: string }
	| { type: 'keys'; keys: Keys }
	| { type: 'begin'; known: string[]; claim?: string | null }
	| { type: 'next' }
	| { type: 'back' }
	| { type: 'road'; road: Road }
	| { type: 'probe' }
	| { type: 'probed'; there: boolean }
	| { type: 'lost' }
	| { type: 'flash' }
	| { type: 'posted' }
	| { type: 'flashed'; outcome: 'done' | 'refused' | 'unsure' | 'blocked' }
	| { type: 'formSent' }
	| { type: 'told'; took: boolean; at: number }
	| { type: 'wifi'; ssid: string; security: Security }
	| { type: 'wifiSent'; at: number }
	| { type: 'wifiFailed' }
	| { type: 'skipWifi'; at: number }
	| { type: 'met'; mac: string }
	| { type: 'again' };

const at = (s: Step) => STEPS.indexOf(s);

/** Moves the flow. An event that makes no sense where the flow stands leaves it as it is. */
export function next(s: State, e: Event): State {
	switch (e.type) {
		case 'carried':
			return { ...s, image: e.image };
		case 'server':
			return { ...s, server: e.server };
		case 'keys':
			return keysOk(e.keys) ? { ...s, keys: { pin: e.keys.pin, key: e.keys.key } } : s;
		case 'begin':
			// the image is in the page and the address is one a rabbit can use: off we go
			if (s.step !== 'prepare' || !s.image || !serverOk(s.server)) return s;
			return { ...s, step: 'setup', known: e.known, probe: 'idle', claim: e.claim ?? null };
		case 'next':
			if (s.step === 'setup') return { ...s, step: 'join', probe: 'idle' };
			if (s.step === 'flash' && s.flash === 'done') return { ...s, step: 'wifi', wifi: 'waiting', probe: 'idle' };
			return s;
		case 'back': {
			// back one step, never into the middle of a gesture
			const i = at(s.step);
			if (i === 0 || s.flash === 'sending' || s.flash === 'checking' || s.wifi === 'sending') return s;
			return { ...s, step: STEPS[i - 1], probe: 'idle' };
		}
		case 'road':
			// a flash the browser kept from leaving is tried again by the other road
			return { ...s, road: e.road, flash: s.flash === 'blocked' ? 'ready' : s.flash };
		case 'probe':
			if (s.step !== 'join' && s.step !== 'wifi') return s;
			return { ...s, probe: 'looking' };
		case 'probed':
			if (s.probe !== 'looking') return s;
			if (!e.there) return { ...s, probe: 'missing' };
			if (s.step === 'join') return { ...s, probe: 'found', step: 'flash', flash: 'ready' };
			return { ...s, probe: 'found', wifi: 'form' };
		case 'lost':
			// the rabbit was not there when a gesture began: back to joining its network
			if (s.step === 'flash' && !['sending', 'checking', 'done'].includes(s.flash)) return { ...s, step: 'join', probe: 'missing' };
			if (s.step === 'wifi' && s.wifi === 'form') return { ...s, probe: 'missing' };
			return s;
		case 'flash':
			if (s.step !== 'flash' || s.flash === 'sending' || s.flash === 'checking' || s.flash === 'done') return s;
			return { ...s, flash: 'sending' };
		case 'posted':
			return s.flash === 'sending' ? { ...s, flash: 'checking' } : s;
		case 'flashed':
			if (s.flash !== 'sending' && s.flash !== 'checking') return s;
			return { ...s, flash: e.outcome };
		case 'formSent':
			// a form sent from a new tab: what it showed is for the person to say
			if (s.step === 'flash') return { ...s, flash: 'away' };
			if (s.step === 'wifi') return { ...s, wifi: 'away' };
			return s;
		case 'told':
			// what the person saw: on the flash step, whether the rabbit took lapin; on the
			// Wi-Fi step, whether it said "Saved"
			if (s.step === 'flash' && (s.flash === 'away' || s.flash === 'unsure' || s.flash === 'interrupted'))
				return e.took ? { ...s, flash: 'done' } : { ...s, flash: 'ready' };
			if (s.step === 'wifi' && s.wifi === 'away')
				return e.took ? { ...s, wifi: 'sent', step: 'welcome', sentAt: e.at, rabbit: null } : { ...s, wifi: 'form' };
			return s;
		case 'wifi':
			if (s.step !== 'wifi' || s.wifi !== 'form') return s;
			return { ...s, wifi: 'sending', ssid: e.ssid, security: e.security };
		case 'wifiSent':
			if (s.wifi !== 'sending') return s;
			return { ...s, wifi: 'sent', step: 'welcome', sentAt: e.at, rabbit: null };
		case 'wifiFailed':
			return s.wifi === 'sending' ? { ...s, wifi: 'form', probe: 'missing' } : s;
		case 'skipWifi':
			// a rabbit that already knew the home Wi-Fi and this clapier comes back by itself
			if (s.step !== 'wifi') return s;
			return { ...s, step: 'welcome', sentAt: e.at, rabbit: null };
		case 'met':
			return s.step === 'welcome' ? { ...s, rabbit: e.mac } : s;
		case 'again':
			// a new rabbit, a new token: the last one served the last rabbit
			return { ...fresh(s.road), server: s.server, image: s.image, keys: s.keys };
	}
}

/**
 * A state read back after a reload: whatever it was, it is a state again, and a gesture that
 * was under way when the page went is not pretended to go on: the person is asked.
 */
export function resume(raw: unknown): State | null {
	if (!raw || typeof raw !== 'object' || (raw as State).v !== 1) return null;
	const s = { ...fresh(), ...(raw as Partial<State>) } as State;
	if (!STEPS.includes(s.step) || !(s.security in SECURITY) || (s.road !== 'direct' && s.road !== 'form')) return null;
	if (!Array.isArray(s.known) || !s.known.every((k) => typeof k === 'string')) s.known = [];
	if (typeof s.claim !== 'string') s.claim = null;
	if (!keysOk(s.keys)) s.keys = null;
	if (s.probe === 'looking') s.probe = 'idle';
	if (s.flash === 'sending' || s.flash === 'checking') s.flash = 'interrupted';
	if (s.wifi === 'sending') s.wifi = 'form';
	return s;
}

/** What is kept of a state: all of it (it holds no password). */
export const keep = (s: State): string => JSON.stringify(s);

/**
 * How the rabbit said it, from what the browser could see: whether its answer to the POST
 * came (it only answers a file it refuses), and whether it still answers afterwards (a rabbit
 * that took lapin is writing it, then restarting: its network goes).
 */
export function flashOutcome(answered: boolean, stillThere: boolean): 'done' | 'refused' | 'unsure' {
	if (answered) return 'refused';
	return stillThere ? 'unsure' : 'done';
}

/**
 * The road that applies here. A page served over plain HTTP (clapier at home) may fetch the
 * rabbit directly. Over HTTPS a browser lets it through only by Local Network Access, when
 * the person allows it (`local`: granted, or still to be asked); refused, or in a browser
 * without it, the page cannot reach the rabbit at all, and the person goes to the rabbit's
 * own pages in a new tab.
 */
export function road(protocol: string, local: 'granted' | 'prompt' | 'denied' | 'unknown'): Road {
	return protocol === 'http:' || local === 'granted' || local === 'prompt' ? 'direct' : 'form';
}

/**
 * The server field as the rabbit's setup page keeps it: lapin's boot writes at most 39
 * characters of it, then its end (`confSetstr CONF_SERVERURL val 40`, mtl/boot/boot.0.0.0.13.mtl).
 * A 40th character would be cut off, and the rabbit would call an address nobody gave it.
 */
export const FIELD_MAX = 39;

/** A host name the rabbit resolves (garenne/net/dns.mtl): DNS labels, not all digits, not `.local`. */
function hostNameOk(host: string): boolean {
	return (
		host.length <= 253 &&
		host.split('.').every((l) => /^[A-Za-z0-9_-]{1,63}$/.test(l)) &&
		!/^[\d.]+$/.test(host) &&
		!/\.local$/i.test(host) &&
		host.toLowerCase() !== 'localhost'
	);
}

/** `HOST[:PORT][/PATH]` in 39 characters, HOST a dotted IPv4 or a name: what the rabbit's setup page keeps, and garenne reads. */
export function serverOk(server: string): boolean {
	const m = /^([^:/]+)(?::(\d{1,5}))?(\/[\x21-\x7e]*)?$/.exec(server);
	if (!m || server.length > FIELD_MAX) return false;
	const port = m[2] === undefined ? 80 : Number(m[2]);
	if (!(port > 0 && port < 65536)) return false;
	const quad = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(m[1]);
	if (quad) {
		const octets = quad.slice(1, 5).map(Number);
		return octets.every((o) => o <= 255) && octets.some((o) => o > 0);
	}
	return hostNameOk(m[1]);
}

/**
 * The server field carrying a claim token: `HOST[:PORT]/vl/c/TOKEN`, the rabbit then fetches and
 * calls under it (crates/clapier/src/claim_token.rs). Null when the field is not one rabbits ask
 * under `/vl`, or the token leaves it past the setup page's 39 characters.
 */
export function claimField(server: string, token: string): string | null {
	const base = server.replace(/\/+$/, '');
	const field = `${base}/c/${token}`;
	return base.endsWith('/vl') && serverOk(field) ? field : null;
}

/** The field the rabbit is given at step 5: the claim's when there is one, else the server's. */
export function fieldOf(s: Pick<State, 'server' | 'claim'>): string {
	return (s.claim && claimField(s.server, s.claim)) || s.server;
}

/** What the person typed as a server, made a server field: `192.168.1.10:8080` → `192.168.1.10:8080/vl`. */
export function serverField(typed: string): string {
	const t = typed.trim().replace(/^http:\/\//, '').replace(/\/+$/, '');
	return t.includes('/') ? t : `${t}/vl`;
}

const utf8 = (s: string) => new TextEncoder().encode(s).length;

export type WifiProblem = 'ssid_empty' | 'ssid_long' | 'key_short' | 'key_long' | 'key_wep' | 'server';

/** What keeps the rabbit from joining with these, said before the phone leaves the rabbit. */
export function wifiProblems(ssid: string, key: string, security: Security, server: string): WifiProblem[] {
	const out: WifiProblem[] = [];
	if (!ssid.trim()) out.push('ssid_empty');
	else if (utf8(ssid) > 32) out.push('ssid_long');
	if (security === 'wpa2' || security === 'wpa') {
		// a passphrase of 8 to 63 characters, or the 64 hex digits of a raw key
		if (/^[0-9a-fA-F]{64}$/.test(key)) {
			/* a raw key */
		} else if (key.length < 8) out.push('key_short');
		else if (utf8(key) > 63) out.push('key_long');
	} else if (security === 'wep') {
		if (![5, 13].includes(key.length) && !/^([0-9a-fA-F]{10}|[0-9a-fA-F]{26})$/.test(key)) out.push('key_wep');
	}
	if (!serverOk(server)) out.push('server');
	return out;
}

/**
 * The fields of lapin's setup form, in the order the rabbit applies them (b.htm): the network
 * (`k`), its security (`m`) and key (`n`), the server (`a`), an address from the network's
 * DHCP (`f=1`) and no proxy (`c=0`), then `z=1`, "save and start". A key left empty keeps the
 * one the rabbit had, so an open network sends none. To lapin 0.2 and later (`trust` given),
 * also its keys card (lapin/boot.patch): the server key pin (`x`) and the program key (`y`).
 */
export function setupFields(ssid: string, key: string, security: Security, server: string, trust: Keys | null = null): [string, string][] {
	return [
		['k', ssid.trim()],
		['m', String(SECURITY[security])],
		['n', security === 'open' ? '' : key],
		['a', server],
		['f', '1'],
		['c', '0'],
		...(keysOk(trust)
			? ([
					['x', trust.pin],
					['y', trust.key]
				] as [string, string][])
			: []),
		['z', '1']
	];
}

/** The keys to send with the setup form: those carried, to a lapin that takes them. */
export function keysToSend(s: State): Keys | null {
	return takesKeys(s.image?.version ?? null) && keysOk(s.keys) ? s.keys : null;
}

/** The setup form as one address: the rabbit decodes `%XX` and `+`, byte by byte. */
export function setupUrl(base: string, fields: [string, string][]): string {
	return `${base}/b.htm?${fields.map(([k, v]) => `${k}=${encodeURIComponent(v)}`).join('&')}`;
}

const VIOLET = new TextEncoder().encode('-violet-');
const startsWith = (b: Uint8Array, p: Uint8Array, at = 0) => p.every((x, i) => b[at + i] === x);

/** A whole .sim: the frame, eight hex digits of length, that many hex digits, the frame. */
export function isSim(sim: Uint8Array): boolean {
	if (sim.length < 24 || !startsWith(sim, VIOLET) || !startsWith(sim, VIOLET, sim.length - 8)) return false;
	const len = Number.parseInt(new TextDecoder().decode(sim.subarray(8, 16)), 16);
	return len === sim.length - 24 && len % 2 === 0;
}

/**
 * The raw image inside a .sim (the Violet cipher, as clapier's firmware.rs decodes it): what
 * lapin's rescue program takes, should an update stop half-way.
 */
export function decodeSim(sim: Uint8Array): Uint8Array {
	if (!isSim(sim)) throw new Error('not a .sim');
	const hex = new TextDecoder().decode(sim.subarray(16, sim.length - 8));
	const out = new Uint8Array(hex.length / 2);
	let key = 0x47;
	for (let i = 0; i < out.length; i++) {
		const byte = Number.parseInt(hex.slice(2 * i, 2 * i + 2), 16);
		const plain = (((byte - 47) & 0xff) * key) & 0xff;
		out[i] = plain;
		key = (2 * plain + 1) & 0xff;
	}
	return out;
}

export interface Seen {
	mac: string | null;
	boot_s: number | null;
}

/**
 * The rabbit this flow woke, among those the burrow lists: one it did not know when the flow
 * began, or one that started after the Wi-Fi was handed over (an old friend, flashed again).
 */
export function newcomer(rabbits: Seen[], known: string[], sentAt: number | null, now: number): string | null {
	const since = sentAt === null ? null : (now - sentAt) / 1000;
	const fresh = rabbits.filter((r) => r.mac && (!known.includes(r.mac) || (since !== null && r.boot_s !== null && r.boot_s <= since)));
	// the one heard most recently starting, then any
	fresh.sort((a, b) => (a.boot_s ?? Infinity) - (b.boot_s ?? Infinity));
	return fresh[0]?.mac ?? null;
}
