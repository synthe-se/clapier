import { describe, expect, it } from 'vitest';
import { needsPairing } from './api.ts';

describe('a rabbit that lost its key', () => {
	it('is offered pairing again only when its line is up and not keyed', () => {
		expect(needsPairing({ line: { up_s: 30, keyed: false, said: null, said_s: null } })).toBe(true);
		expect(needsPairing({ line: { up_s: 30, keyed: true, said: null, said_s: null } })).toBe(false);
		// no line at all (a home LAN rabbit, or away): nothing to pair over
		expect(needsPairing({ line: null })).toBe(false);
	});
});
