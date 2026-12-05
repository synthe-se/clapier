// The burrow's JSON (crates/clapier/src/lib.rs, accounts.rs, households.rs, claim.rs): who is
// signed in, their rabbits and what they may do with them. A refusal carries a code the app
// words itself (errors.ts). Every request that changes something carries the session's CSRF
// token; an answer that says the session is gone sends the page back to its door.

export interface Rabbit {
	mac: string;
	/** The household it belongs to. */
	household: string;
	/** What the person called it (kept in its burrow); null until named. */
	name: string | null;
	/** Where it was last heard; null when not since clapier started. */
	ip: string | null;
	version: string | null;
	boot_s: number | null;
	pulse_s: number | null;
	status_s: number | null;
	uptime_s: number | null;
	link: number | null;
	rssi: number | null;
	ears: string | null;
	/** What `ears` reads when both ears are up, once the person said so; null until then. */
	ears_up: [number, number] | null;
	audio: string | null;
	choreo: string | null;
	reassoc: number | null;
	tcp_retx: number | null;
	/** The nabgcc build it runs on; null when its firmware does not say. */
	firmware: string | null;
	/** How its last firmware fetch ended, in its own words; null before the first one. */
	fw_last: string | null;
	/** Its line to the burrow, while it holds one open (docs/line.md). */
	line: Line | null;
}

export interface Line {
	/** Seconds the line has been up. */
	up_s: number;
	/** Both sides proved the rabbit's key at this call. */
	keyed: boolean;
	/** It runs inside TLS: the rabbit was given this clapier's pin at its setup. */
	tls: boolean;
	said: string | null;
	said_s: number | null;
}

/**
 * One of the household's own rabbits calls on its line but can no longer prove its key (its
 * setup page forgot it, or it was claimed elsewhere meanwhile): a press on its head pairs it
 * again.
 */
export const needsPairing = (r: Pick<Rabbit, 'line'>): boolean => !!r.line && !r.line.keyed;

/**
 * A rabbit calls in plain a clapier that takes lines inside TLS: it was never given this
 * clapier's pin (set up by hand, or on a firmware older than lapin 0.2). Only its setup mode
 * can give it: the "Wake a rabbit" page does.
 */
export const callsInPlain = (r: Pick<Rabbit, 'line'>, status: Pick<Status, 'line_tls'> | null): boolean => !!status?.line_tls && !!r.line && !r.line.tls;

/** A rabbit nobody owns, near this browser: to claim. */
export interface Nearby {
	mac: string;
	boot_s: number | null;
	pulse_s: number | null;
	/** Clapier hears its log channel: it can be claimed by a press on its head. */
	button: boolean;
}

/** A firmware image a rabbit can be handed: the tribe's (household null) or a household's. */
export interface Firmware {
	name: string;
	bytes: number;
	household: string | null;
}

/** An MP3 a rabbit can stream, as a /vl path: the tribe's (household null) or a household's. */
export interface Sound {
	path: string;
	household: string | null;
}

export interface Hit {
	ago_ms: number;
	peer: string;
	method: string;
	uri: string;
	status: number;
	bytes: number;
	/** Signed by one of the person's rabbits. */
	rabbit: boolean;
}

export interface Status {
	version: string;
	uptime_s: number;
	/** Where the burrow serves from (to the one running it). */
	serving: string | null;
	tagged: { ip: string; seen_s: number | null } | null;
	rabbits: Rabbit[];
	nearby: Nearby[];
	chors: string[];
	firmwares: Firmware[];
	sounds: Sound[];
	journal: Hit[];
	/** This clapier takes the rabbits' lines inside TLS. */
	line_tls: boolean;
}

/** What the "Wake a rabbit" page carries away before the phone leaves home (`/api/wake`). */
export interface Wake {
	/** The newest lapin of the burrow; null when it holds none. */
	lapin: { name: string; version: string | null; bytes: number } | null;
	/** The server field a new rabbit is given (`IP[:PORT]/vl`); null when clapier cannot tell. */
	server: string | null;
	/** Where `server` comes from: clapier's `--advertise`, the address the browser used, or the route to it. */
	server_from: 'flag' | 'host' | 'route' | null;
	/** The burrow keeps images (it runs with an overlay). */
	overlay: boolean;
	/** A new rabbit gets garenne at its first call. */
	adoption: boolean;
	/**
	 * What a rabbit on lapin 0.2 is given to trust this clapier (docs/line.md): the pin of the
	 * line's TLS key (64 hex), the port of the line over TLS (null while it is off), and the
	 * program key that signs its garenne and firmware images (130 hex, 04 ‖ x ‖ y).
	 */
	trust: { line_pin: string; line_tls_port: number | null; bytecode_key: string };
	/**
	 * A clapier on the internet: a rabbit is claimed by the token its server field carries, and
	 * by nothing else (docs/accounts.md, "Proof of presence").
	 */
	hosted: boolean;
}

/** A claim token: the secret the rabbit's setup page is given, in its server field. */
export interface ClaimToken {
	token: string;
	/** The server field to type into the rabbit's setup page; null when clapier cannot tell it, or the token does not fit. */
	field: string | null;
	expires_s: number;
}

/** Where a token's rabbit stands (crates/clapier/src/claim_token.rs). */
export interface ClaimTokenState {
	state: 'waiting' | 'booted' | 'press' | 'claimed' | 'keyed' | 'taken' | 'expired';
	/** The rabbit that called with it. */
	mac: string | null;
	expires_s: number;
}

// ── what a rabbit does by itself (crates/clapier/src/services) ──

export type Lang = 'fr' | 'en';
export type Sky = 'sun' | 'clouds' | 'fog' | 'rain' | 'snow' | 'storm';
/** One weekday: when it wakes, when it goes to sleep (`HH:MM`; a bedtime not after waking is the next morning's). */
export interface Day {
	wake: string;
	sleep: string;
}
/** Monday first. */
export interface Week {
	days: Day[];
}
export interface Place {
	name: string;
	lat: number;
	lon: number;
}
export interface WeatherSettings {
	place: Place;
	/** Said aloud once a day at this hour (`HH:MM`), when the burrow has a voice. */
	speak_at?: string;
}
export interface Credit {
	lang: Lang;
	voice: string;
	from: string | null;
	link: string | null;
	licence: string | null;
}
export interface Services {
	tz: string;
	lang: Lang;
	/** The household never said where and how the rabbit speaks. */
	clock_set: boolean;
	/** The languages the burrow's voice speaks: none, no voice here. */
	voice: Lang[];
	credits: Credit[];
	weather_ready: boolean;
	asleep: boolean;
	/** A hand on it ("sleep now", "wake now"), until a time (seconds) or the next gesture. */
	hold: { asleep: boolean; until: number | null } | null;
	/** The week's next change. */
	next: { at: number; asleep: boolean } | null;
	sleep: { enabled: boolean; settings: Week };
	weather: { enabled: boolean; settings: WeatherSettings | null };
	clock: { enabled: boolean };
	report: { now: { sky: Sky; celsius: number; day: boolean } | null; age_s: number | null; failed: boolean } | null;
}
export interface Found {
	name: string;
	region: string;
	lat: number;
	lon: number;
	tz: string | null;
}
export interface Tried {
	said: string | null;
	sky: Sky | null;
	celsius: number | null;
}

export interface Reply {
	reply: string | null;
	bytes?: number;
}

export type Role = 'owner' | 'member';

export interface Clapier {
	hosted: boolean;
	/** Passwords are a way in here. */
	passwords: boolean;
	/** The origin passkeys work at; null when they do not. */
	passkeys: string | null;
	registration: 'open' | 'invite';
	/** Mail can be sent: address checks, recovery links, invitations by mail. */
	mail: boolean;
	email_required: boolean;
	/** The first account needs the code clapier printed when it started. */
	setup_code: boolean;
	/** The first account may be made from where this page is. */
	setup_here: boolean;
	/** What this clapier offers beyond every clapier's gestures (`sleep`, `weather`, `voice`, `pairing`); absent from an older one. */
	features?: string[];
}

export interface PasskeyInfo {
	id: string;
	name: string;
	added: number;
	used: number | null;
	synced: boolean;
}

export interface Account {
	id: string;
	login: string;
	admin: boolean;
	created: number;
	locale: string;
	email: { address: string; verified: boolean; since: number } | null;
	password: boolean;
	passkeys: PasskeyInfo[];
	recovery_left: number;
	sessions: number;
}

export interface Invitation {
	id: string;
	created: number;
	expires: number;
}

export interface Household {
	id: string;
	name: string;
	role: Role;
	members: { id: string; login: string; role: Role; since: number }[];
	invitations: Invitation[];
	rabbits: number;
}

export interface Session {
	state: 'setup' | 'signed_out' | 'signed_in' | 'recovering';
	clapier: Clapier;
	account?: Account;
	households?: Household[];
	clapier_invitations?: Invitation[];
	csrf?: string;
}

export interface Invited {
	id: string;
	token: string;
	expires: number;
	mailed: boolean;
}

export interface ClaimStart {
	proof: 'colours' | 'button';
	round?: number;
	rounds?: number;
	expires_s: number;
	palette?: string[];
}

/** A refusal from the burrow (`code`), or `unreachable` when it did not answer at all. */
export class ApiError extends Error {
	constructor(
		readonly code: string,
		readonly detail?: string
	) {
		super(detail ? `${code}: ${detail}` : code);
	}
}

const BASE = '/api';

/** The session's CSRF token, and what to do when the session is gone (session.svelte.ts). */
export const wire = {
	csrf: '' as string,
	gone: (() => {}) as (code: string) => void
};

export async function call<T>(path: string, init: RequestInit = {}): Promise<T> {
	let res: Response;
	const headers = new Headers(init.headers);
	if (init.method && init.method !== 'GET' && wire.csrf) headers.set('x-clapier-csrf', wire.csrf);
	try {
		res = await fetch(`${BASE}/${path}`, { ...init, headers, credentials: 'same-origin' });
	} catch {
		throw new ApiError('unreachable');
	}
	if (!res.ok) {
		const body = await res.json().catch(() => null);
		const code = typeof body?.code === 'string' ? body.code : 'unreachable';
		if (res.status === 401 && (code === 'signed_out' || code === 'recovering')) wire.gone(code);
		throw new ApiError(code, body?.detail);
	}
	if (res.status === 202 || res.status === 204) return undefined as T;
	return res.json();
}

export const send = <T>(method: string, path: string, body: unknown = {}) =>
	call<T>(path, { method, headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
const post = <T>(path: string, body: unknown = {}) => send<T>('POST', path, body);
const q = (household: string) => `household=${encodeURIComponent(household)}`;

/** One recovery code list, shown once. */
export interface Codes {
	recovery_codes: string[];
}

export const api = {
	session: () => call<Session>('session'),
	status: () => call<Status>('status'),
	ctl: (mac: string, cmd: string) => post<Reply>('ctl', { mac, cmd }),
	dance: (mac: string, cdl: string) => post<Reply>('dance', { mac, cdl }),
	name: (mac: string, name: string) => post<void>('name', { mac, name }),
	/** Tells the burrow what the rabbit's `ears` read with both ears up. */
	earsUp: (mac: string, up: [number, number]) => post<void>('ears', { mac, up }),
	/** Hands a rabbit one of the burrow's images: to check it only, or to flash it. */
	firmware: (mac: string, name: string, flash: boolean) => post<Reply>('firmware', { mac, name, flash }),
	/** Lets a rabbit go: nobody's until someone claims it again. */
	release: (mac: string) => post<void>(`rabbits/${mac}/release`),
	/** What the "Wake a rabbit" page needs: lapin, and the address to give the rabbit. */
	wake: () => call<Wake>('wake'),
	/** The newest lapin, as the rabbit's update page takes it (a .sim). */
	lapinSim: async (): Promise<Uint8Array> => {
		let res: Response;
		try {
			res = await fetch(`${BASE}/wake/lapin.sim`, { cache: 'no-cache', credentials: 'same-origin' });
		} catch {
			throw new ApiError('unreachable');
		}
		if (!res.ok) throw new ApiError(res.status === 404 ? 'no_lapin' : res.status === 401 ? 'signed_out' : 'unreachable');
		return new Uint8Array(await res.arrayBuffer());
	},
	/** Keeps an MP3 in a household; answers the /vl path it is served at. */
	keepSound: (file: File, household: string) =>
		call<Reply>(`sound/${encodeURIComponent(file.name)}?${q(household)}`, { method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: file }),
	removeSound: (name: string, household: string) => send<void>('DELETE', `sound/${encodeURIComponent(name)}?${q(household)}`),
	/** Keeps a .sim (or a raw image) in a household; answers the name it is kept under. */
	keepFirmware: (file: File, household: string) =>
		call<Reply>(`firmware/${encodeURIComponent(file.name)}?${q(household)}`, { method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: file }),

	// ── what it does by itself ──
	services: (mac: string) => call<Services>(`rabbits/${mac}/services`),
	setClock: (mac: string, tz: string, lang: Lang) => send<void>('PUT', `rabbits/${mac}/clock`, { tz, lang }),
	setService: (mac: string, kind: 'sleep' | 'weather' | 'clock', enabled: boolean, settings: unknown = {}) =>
		send<void>('PUT', `rabbits/${mac}/services/${kind}`, { enabled, settings }),
	/** "Sleep now" (true) or "wake now" (false): until its week agrees. */
	sleep: (mac: string, asleep: boolean) => post<void>(`rabbits/${mac}/sleep`, { asleep }),
	/** A service right now, with settings not kept yet if given. */
	tryService: (mac: string, kind: 'weather' | 'clock', settings?: unknown) => post<Tried>(`rabbits/${mac}/try/${kind}`, { settings }),
	say: (mac: string, text: string) => post<Tried>(`rabbits/${mac}/say`, { text }),
	places: (q: string, lang: Lang) => call<Found[]>(`places?q=${encodeURIComponent(q)}&lang=${lang}`),

	// ── getting in ──
	setup: (login: string, password: string, locale: string, code?: string, email?: string) => post<Codes>('setup', { login, password, locale, code, email }),
	register: (login: string, password: string, locale: string, invitation?: string, email?: string) => post<Codes>('register', { login, password, locale, invitation, email }),
	signIn: (login: string, password: string) => post<void>('signin', { login, password }),
	signInCode: (login: string, code: string) => post<void>('signin/code', { login, code }),
	signOut: () => send<void>('DELETE', 'session'),
	signOutEverywhere: () => post<void>('account/signout-everywhere'),
	password: (password: string, current?: string) => post<void>('account/password', { password, current }),
	locale: (locale: string) => post<void>('account/locale', { locale }),
	recoveryCodes: () => post<Codes>('account/recovery-codes'),
	email: (address: string | null) => post<void>('account/email', { address }),
	verify: (token: string) => post<void>('email/verify', { token }),
	recover: (address: string) => post<void>('recover', { address }),
	recoverOpen: (token: string) => post<void>('recover/open', { token }),
	registerStart: (body: { why: 'setup' | 'register'; login: string; locale: string; invitation?: string; email?: string; code?: string }) =>
		post<{ ceremony: string; options: unknown }>('passkeys/register/start', body),
	addStart: (why: 'add' | 'recover') => post<{ ceremony: string; options: unknown }>('passkeys/add/start', { why }),
	registerFinish: (ceremony: string, credential: unknown, name: string) => post<Partial<Codes> | undefined>('passkeys/register/finish', { ceremony, credential, name }),
	signInStart: () => post<{ ceremony: string; options: unknown }>('passkeys/signin/start'),
	signInFinish: (ceremony: string, credential: unknown) => post<void>('passkeys/signin/finish', { ceremony, credential }),
	renamePasskey: (id: string, name: string) => post<void>(`passkeys/${id}`, { name }),
	removePasskey: (id: string) => send<void>('DELETE', `passkeys/${id}`),
	deleteAccount: (confirm: string, password?: string) => post<void>('account/delete', { confirm, password }),

	// ── households ──
	renameHousehold: (id: string, name: string) => post<void>(`households/${id}`, { name }),
	invite: (household: string, email?: string, locale?: string) => post<Invited>(`households/${household}/invitations`, { email, locale }),
	revoke: (household: string, invitation: string) => send<void>('DELETE', `households/${household}/invitations/${invitation}`),
	setRole: (household: string, account: string, role: Role) => post<void>(`households/${household}/members/${account}`, { role }),
	removeMember: (household: string, account: string) => send<void>('DELETE', `households/${household}/members/${account}`),
	peek: (token: string) => post<{ household: string | null; by: string; expires: number }>('join/peek', { token }),
	join: (token: string) => post<{ household: string }>('join', { token }),
	inviteClapier: (email?: string, locale?: string) => post<Invited>('clapier/invitations', { email, locale }),
	revokeClapier: (invitation: string) => send<void>('DELETE', `clapier/invitations/${invitation}`),

	// ── claiming ──
	claim: (mac: string, proof: 'colours' | 'button', household?: string) => post<ClaimStart>('claim', { mac, proof, household }),
	answer: (mac: string, colours: [number, number, number]) => post<{ round: number | null; claimed: boolean }>('claim/answer', { mac, colours }),
	cancelClaim: (mac: string) => send<void>('DELETE', `claim/${mac}`),
	/** A claim token, for the rabbit the person sets up next (its setup page's server field carries it). */
	claimToken: (household?: string) => post<ClaimToken>('claim/token', { household }),
	claimTokenState: (token: string) => post<ClaimTokenState>('claim/token/state', { token })
};
