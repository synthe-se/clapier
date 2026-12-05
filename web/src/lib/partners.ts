// Rabbits paired ("mariage d'oreilles"), the households one pairs with, and the messages sent to
// a partner (crates/clapier/src/partners.rs, relations.rs, messages.rs; docs/partners.md): their
// JSON, the live hint in words' place, a relation's code, a voice made the WAV the burrow takes.
// What is asked every few seconds lives in partners.svelte.ts.

import { call, send } from '#lib/api.ts';

/** A partner as the person may see it: one of their own rabbits by its MAC, another household's by its name only. */
export interface PartnerInfo {
	mac: string | null;
	name: string | null;
	/** The other household's name, when the pair crosses two. */
	household: string | null;
	relation: string | null;
	/** A move would reach it now. */
	awake: boolean;
	since: number;
	/** Seconds since a hand last moved its ears. */
	moved_s: number | null;
}

/** What became of a move a hand made on this rabbit's ears. */
export type Carried = 'alone' | 'echo' | 'away' | 'sent' | 'followed' | 'silent';

export interface Pair {
	mac: string;
	partner: PartnerInfo | null;
	moved_s: number | null;
	carried: Carried | null;
}

export interface Relation {
	id: string;
	/** The person's household it is seen from. */
	household: string;
	/** The other household's name, once the invitation was taken. */
	other: string | null;
	/** An invitation of this household's, not taken yet. */
	open: boolean;
	expires: number | null;
	accepted: number | null;
	/** This household's rabbit on it (its MAC). */
	offered: string | null;
	they_offered: boolean;
	their_rabbit: string | null;
	paired: boolean;
}

export interface Block {
	household: string;
	other: string;
	name: string | null;
	since: number;
}

export interface Partners {
	/** A voice can be sent (the burrow has LAME); else library sounds only. */
	voice: boolean;
	rabbits: Pair[];
	relations: Relation[];
	blocks: Block[];
}

export interface Proposed {
	id: string;
	/** Shown once: typed as is, or carried by the link `/friends#<code>`. */
	code: string;
	expires: number;
}

const rabbit = (mac: string) => `rabbits/${encodeURIComponent(mac)}`;
const household = (id: string) => `households/${encodeURIComponent(id)}`;

export const partnersApi = {
	get: () => call<Partners>('partners'),
	pair: (mac: string, partner: string) => send<void>('POST', `${rabbit(mac)}/partner`, { partner }),
	unpair: (mac: string) => send<void>('DELETE', `${rabbit(mac)}/partner`),
	propose: (h: string) => send<Proposed>('POST', `${household(h)}/relations`),
	peek: (code: string) => send<{ household: string; expires: number }>('POST', 'relations/peek', { code }),
	accept: (code: string, h: string) => send<{ id: string }>('POST', 'relations/accept', { code, household: h }),
	decline: (code: string, h: string, block: boolean) => send<void>('POST', 'relations/decline', { code, household: h, block }),
	end: (h: string, id: string, block: boolean) => send<void>('POST', `${household(h)}/relations/${encodeURIComponent(id)}/end`, { block }),
	offer: (h: string, id: string, mac: string | null) => send<{ paired: boolean }>('POST', `${household(h)}/relations/${encodeURIComponent(id)}/offer`, { mac }),
	unblock: (h: string, other: string) => send<void>('DELETE', `${household(h)}/blocks/${encodeURIComponent(other)}`),
	/** A voice, as `wav()` makes it, to the partner of `mac`. */
	voice: (mac: string, wav: Blob) => call<void>(`${rabbit(mac)}/message`, { method: 'PUT', headers: { 'content-type': 'audio/wav' }, body: wav }),
	/** A sound of the library (`/vl/sound/x.mp3`, its household, or null for the tribe's) to the partner of `mac`. */
	sound: (mac: string, path: string, h: string | null) => send<void>('POST', `${rabbit(mac)}/message`, { path, household: h })
};

// ── the live hint ──

/** How long a move stays news. */
export const HINT_S = 8;

export type Hint =
	| { kind: 'partner_moved' }
	| { kind: 'followed' }
	| { kind: 'away' }
	| { kind: 'silent' }
	| null;

/** What the rabbit page says of a pair right now: its partner's ears just moved, or its own were followed (or not). */
export function hint(p: Pair | undefined): Hint {
	if (!p?.partner) return null;
	const fresh = (s: number | null) => s !== null && s <= HINT_S;
	// the latest of the two moves speaks
	const mine = fresh(p.moved_s) ? p.moved_s! : null;
	const theirs = fresh(p.partner.moved_s) ? p.partner.moved_s! : null;
	if (theirs !== null && (mine === null || theirs <= mine)) return { kind: 'partner_moved' };
	if (mine === null) return null;
	switch (p.carried) {
		case 'followed':
		case 'sent':
			return { kind: 'followed' };
		case 'away':
			return { kind: 'away' };
		case 'silent':
			return { kind: 'silent' };
		default:
			return null;
	}
}

// ── a relation's code ──

/** As typed or carried by a link: case, spaces and dashes aside, the letters people take for digits read as them. */
export const normalizeCode = (typed: string) =>
	typed
		.toUpperCase()
		.replace(/[\s\- ]/g, '')
		.replace(/O/g, '0')
		.replace(/[IL]/g, '1');

/** Twelve characters of Crockford's base 32 once normalized. */
export const codeLooksRight = (typed: string) => /^[0-9A-HJKMNP-TV-Z]{12}$/.test(normalizeCode(typed));

// ── a voice: recorded or chosen, made the WAV the burrow turns into the rabbit's MP3 ──

/** Samples a second the burrow takes. */
export const RATE = 32000;
/** The longest voice, in seconds. */
export const VOICE_MAX_S = 20;

/** 16-bit PCM, mono, `rate`: a WAV, as the burrow reads it. */
export function wav(samples: Float32Array, rate = RATE): Blob {
	const data = new DataView(new ArrayBuffer(44 + samples.length * 2));
	const text = (at: number, s: string) => [...s].forEach((c, i) => data.setUint8(at + i, c.charCodeAt(0)));
	text(0, 'RIFF');
	data.setUint32(4, 36 + samples.length * 2, true);
	text(8, 'WAVEfmt ');
	data.setUint32(16, 16, true);
	data.setUint16(20, 1, true); // PCM
	data.setUint16(22, 1, true); // mono
	data.setUint32(24, rate, true);
	data.setUint32(28, rate * 2, true);
	data.setUint16(32, 2, true);
	data.setUint16(34, 16, true);
	text(36, 'data');
	data.setUint32(40, samples.length * 2, true);
	samples.forEach((x, i) => data.setInt16(44 + i * 2, Math.round(Math.max(-1, Math.min(1, x)) * 32767), true));
	return new Blob([data.buffer], { type: 'audio/wav' });
}

/** Any sound the browser can decode (a recording, a phone's voice memo), mono at 32 kHz, the first 20 seconds. */
export async function voiceOf(encoded: ArrayBuffer): Promise<{ samples: Float32Array; cut: boolean }> {
	const ctx = new AudioContext();
	let decoded: AudioBuffer;
	try {
		decoded = await ctx.decodeAudioData(encoded);
	} finally {
		void ctx.close();
	}
	const seconds = Math.min(decoded.duration, VOICE_MAX_S);
	const offline = new OfflineAudioContext(1, Math.max(1, Math.ceil(seconds * RATE)), RATE);
	const source = offline.createBufferSource();
	source.buffer = decoded;
	source.connect(offline.destination);
	source.start();
	const rendered = await offline.startRendering();
	return { samples: rendered.getChannelData(0), cut: decoded.duration > VOICE_MAX_S + 0.05 };
}

/** The browser may record here: a secure page (HTTPS, or this very machine) with a microphone API. */
export const canRecord = () =>
	typeof window !== 'undefined' && window.isSecureContext && !!navigator.mediaDevices?.getUserMedia && typeof MediaRecorder !== 'undefined';

/** A recording under way: `stop()` hands its sound over. */
export async function record(): Promise<{ stop: () => Promise<ArrayBuffer>; cancel: () => void }> {
	const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
	const recorder = new MediaRecorder(stream);
	const chunks: Blob[] = [];
	recorder.ondataavailable = (e) => e.data.size && chunks.push(e.data);
	const done = new Promise<ArrayBuffer>((resolve) => {
		recorder.onstop = async () => {
			stream.getTracks().forEach((t) => t.stop());
			resolve(await new Blob(chunks, { type: recorder.mimeType }).arrayBuffer());
		};
	});
	recorder.start(250);
	return {
		stop: () => {
			if (recorder.state !== 'inactive') recorder.stop();
			return done;
		},
		cancel: () => {
			if (recorder.state !== 'inactive') recorder.stop();
			stream.getTracks().forEach((t) => t.stop());
		}
	};
}
