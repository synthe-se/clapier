import { describe, expect, it } from 'vitest';
import { callsInPlain, needsPairing } from './api.ts';

describe('a rabbit that lost its key', () => {
	it('is offered pairing again only when its line is up and not keyed', () => {
		expect(needsPairing({ line: { up_s: 30, keyed: false, tls: false, said: null, said_s: null } })).toBe(true);
		expect(needsPairing({ line: { up_s: 30, keyed: true, tls: false, said: null, said_s: null } })).toBe(false);
		// no line at all (a home LAN rabbit, or away): nothing to pair over
		expect(needsPairing({ line: null })).toBe(false);
	});
});

describe('a rabbit that was never given its clapier’s key', () => {
	const line = (tls: boolean) => ({ up_s: 30, keyed: true, tls, said: null, said_s: null });
	it('is said to call in plain only where the clapier takes lines inside TLS', () => {
		expect(callsInPlain({ line: line(false) }, { line_tls: true })).toBe(true);
		expect(callsInPlain({ line: line(true) }, { line_tls: true })).toBe(false);
		// a clapier at home without the TLS port: plain is all there is
		expect(callsInPlain({ line: line(false) }, { line_tls: false })).toBe(false);
		expect(callsInPlain({ line: null }, { line_tls: true })).toBe(false);
		expect(callsInPlain({ line: line(false) }, null)).toBe(false);
	});
});
