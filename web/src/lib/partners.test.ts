import { describe, expect, it } from 'vitest';
import { codeLooksRight, hint, normalizeCode, wav, type Pair } from './partners.ts';

const pair = (p: Partial<Pair> & { partnerMoved?: number | null }): Pair => ({
	mac: '0019db000001',
	moved_s: p.moved_s ?? null,
	carried: p.carried ?? null,
	partner:
		p.partner === null
			? null
			: { mac: '0019db000003', name: 'Noisette', household: null, relation: null, awake: true, since: 0, moved_s: p.partnerMoved ?? null }
});

describe('the live hint', () => {
	it('says nothing without a partner, nor once a move is old news', () => {
		expect(hint(undefined)).toBe(null);
		expect(hint(pair({ partner: null, moved_s: 1, carried: 'alone' }))).toBe(null);
		expect(hint(pair({ moved_s: 30, carried: 'followed', partnerMoved: 40 }))).toBe(null);
	});
	it('says the partner’s ears moved, or that it followed, the latest move speaking', () => {
		expect(hint(pair({ partnerMoved: 2 }))).toEqual({ kind: 'partner_moved' });
		expect(hint(pair({ moved_s: 1, carried: 'followed' }))).toEqual({ kind: 'followed' });
		expect(hint(pair({ moved_s: 1, carried: 'sent', partnerMoved: 5 }))).toEqual({ kind: 'followed' });
		expect(hint(pair({ moved_s: 5, carried: 'followed', partnerMoved: 1 }))).toEqual({ kind: 'partner_moved' });
	});
	it('says when the partner was away or silent; an echo is no news', () => {
		expect(hint(pair({ moved_s: 0, carried: 'away' }))).toEqual({ kind: 'away' });
		expect(hint(pair({ moved_s: 0, carried: 'silent' }))).toEqual({ kind: 'silent' });
		expect(hint(pair({ moved_s: 0, carried: 'echo' }))).toBe(null);
	});
});

describe('a relation’s code', () => {
	it('reads back as typed, whatever the case, the dashes, the letters taken for digits', () => {
		expect(normalizeCode('ab1c-d2ef 3gh4')).toBe('AB1CD2EF3GH4');
		expect(normalizeCode('o0il')).toBe('0011');
		expect(codeLooksRight('7K2M-9QXR-4TVW')).toBe(true);
		expect(codeLooksRight('7k2m 9qxr 4tvw')).toBe(true);
		expect(codeLooksRight('7K2M-9QXR')).toBe(false);
		expect(codeLooksRight('7K2M-9QXR-4TVU')).toBe(false); // no U in the alphabet
	});
});

describe('a voice for the burrow', () => {
	it('is a WAV of 16-bit PCM, mono, 32 kHz, its samples clamped', async () => {
		const blob = wav(new Float32Array([0, 0.5, -1, 2]));
		const v = new DataView(await blob.arrayBuffer());
		const text = (at: number) => String.fromCharCode(...new Uint8Array(v.buffer, at, 4));
		expect([text(0), text(8), text(12), text(36)]).toEqual(['RIFF', 'WAVE', 'fmt ', 'data']);
		expect([v.getUint16(20, true), v.getUint16(22, true), v.getUint32(24, true), v.getUint16(34, true)]).toEqual([1, 1, 32000, 16]);
		expect(v.getUint32(40, true)).toBe(8);
		expect([0, 1, 2, 3].map((i) => v.getInt16(44 + i * 2, true))).toEqual([0, 16384, -32767, 32767]);
	});
});
