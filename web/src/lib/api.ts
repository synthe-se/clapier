// The burrow's JSON (crates/clapier/src/lib.rs): one status answer, three gestures. A refusal
// carries a code the app words itself (errors.ts).

export interface Rabbit {
	mac: string | null;
	/** What the person called it (kept in its burrow); null until named. */
	name: string | null;
	ip: string;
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
}

/** A firmware image the burrow holds for its rabbits. */
export interface Firmware {
	name: string;
	bytes: number;
}

export interface Hit {
	ago_ms: number;
	peer: string;
	method: string;
	uri: string;
	status: number;
	bytes: number;
	rabbit: boolean;
}

export interface Status {
	version: string;
	uptime_s: number;
	serving: string;
	tagged: { ip: string; seen_s: number | null } | null;
	rabbits: Rabbit[];
	chors: string[];
	firmwares: Firmware[];
	/** The MP3s a rabbit can stream, as /vl paths. */
	sounds: string[];
	journal: Hit[];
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
}

export interface Reply {
	reply: string | null;
	bytes?: number;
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

async function call<T>(path: string, init?: RequestInit): Promise<T> {
	let res: Response;
	try {
		res = await fetch(`${BASE}/${path}`, init);
	} catch {
		throw new ApiError('unreachable');
	}
	if (!res.ok) {
		const body = await res.json().catch(() => null);
		throw new ApiError(typeof body?.code === 'string' ? body.code : 'unreachable', body?.detail);
	}
	return res.status === 202 || res.status === 204 ? (undefined as T) : res.json();
}

const post = <T>(path: string, body: unknown) =>
	call<T>(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });

export const api = {
	status: () => call<Status>('status'),
	/** A verb to a rabbit: by its MAC when known (rabbits behind one router share an address), the burrow picks the road. */
	ctl: (ip: string, cmd: string, mac: string | null = null) => post<Reply>('ctl', { ip, mac, cmd }),
	dance: (mac: string, ip: string, cdl: string) => post<Reply>('dance', { mac, ip, cdl }),
	name: (mac: string, name: string) => post<void>('name', { mac, name }),
	/** Tells the burrow what the rabbit's `ears` read with both ears up. */
	earsUp: (mac: string, up: [number, number]) => post<void>('ears', { mac, up }),
	/** Hands a rabbit one of the burrow's images: to check it only, or to flash it. */
	firmware: (ip: string, name: string, flash: boolean, mac: string | null = null) => post<Reply>('firmware', { ip, mac, name, flash }),
	/** What the "Wake a rabbit" page needs: lapin, and the address to give the rabbit. */
	wake: () => call<Wake>('wake'),
	/** The newest lapin, as the rabbit's update page takes it (a .sim). */
	lapinSim: async (): Promise<Uint8Array> => {
		let res: Response;
		try {
			res = await fetch(`${BASE}/wake/lapin.sim`, { cache: 'no-cache' });
		} catch {
			throw new ApiError('unreachable');
		}
		if (!res.ok) throw new ApiError(res.status === 404 ? 'no_lapin' : 'unreachable');
		return new Uint8Array(await res.arrayBuffer());
	},
	/** Keeps an MP3 in the burrow; answers the /vl path it is served at. */
	keepSound: (file: File) =>
		call<Reply>(`sound/${encodeURIComponent(file.name)}`, { method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: file }),
	/** Keeps a .sim (or a raw image) in the burrow; answers the name it is kept under. */
	keepFirmware: (file: File) =>
		call<Reply>(`firmware/${encodeURIComponent(file.name)}`, { method: 'PUT', headers: { 'content-type': 'application/octet-stream' }, body: file })
};
