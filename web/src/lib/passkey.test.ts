import { describe, expect, it } from 'vitest';
import type { Clapier } from './api.ts';
import { b64url, creationOptions, deviceName, passkeysHere, unb64url, ways } from './passkey.ts';

const clapier = (over: Partial<Clapier> = {}): Clapier => ({
	hosted: false,
	passwords: true,
	passkeys: null,
	registration: 'invite',
	mail: false,
	email_required: false,
	setup_code: false,
	setup_here: true,
	...over
});

describe('the ways in a page offers', () => {
	it('offers passkeys only in a secure context at the burrow’s own origin', () => {
		const c = clapier({ passkeys: 'https://clapier.example' });
		expect(passkeysHere(c, 'https://clapier.example', true, true)).toBe(true);
		expect(passkeysHere(c, 'http://192.168.1.10', false, true)).toBe(false);
		expect(passkeysHere(c, 'https://other.example', true, true)).toBe(false);
		expect(passkeysHere(c, 'https://clapier.example', true, false)).toBe(false);
		expect(passkeysHere(clapier(), 'https://clapier.example', true, true)).toBe(false);
	});

	it('never shows a dead option', () => {
		// a home clapier on plain HTTP: the password
		expect(ways(clapier(), false)).toEqual({ passkey: false, password: true, elsewhere: null });
		// hosted, passwords off, opened at the right origin: the passkey only
		expect(ways(clapier({ passwords: false, passkeys: 'https://c.example' }), true)).toEqual({ passkey: true, password: false, elsewhere: null });
		// hosted, opened elsewhere: a link to where passkeys work
		expect(ways(clapier({ passwords: false, passkeys: 'https://c.example' }), false)).toEqual({ passkey: false, password: false, elsewhere: 'https://c.example' });
	});
});

describe('WebAuthn JSON', () => {
	it('carries bytes as base64url, both ways', () => {
		const bytes = new Uint8Array([0, 1, 250, 251, 252, 253, 254, 255]);
		const text = b64url(bytes);
		expect(text).not.toMatch(/[+/=]/);
		expect([...unb64url(text)]).toEqual([...bytes]);
	});

	it('turns the burrow’s options into what the browser takes', () => {
		const o = creationOptions({
			publicKey: { challenge: b64url(new Uint8Array([1, 2, 3])), rp: { id: 'c.example', name: 'Clapier' }, user: { id: b64url(new Uint8Array([9])), name: 'lea', displayName: 'lea' }, pubKeyCredParams: [] }
		});
		expect([...new Uint8Array(o.publicKey!.challenge as ArrayBuffer)]).toEqual([1, 2, 3]);
		expect([...new Uint8Array(o.publicKey!.user.id as ArrayBuffer)]).toEqual([9]);
		expect(o.publicKey!.excludeCredentials).toEqual([]);
	});

	it('names a passkey after the device', () => {
		expect(deviceName('Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)')).toBe('iPhone');
		expect(deviceName('Mozilla/5.0 (Linux; Android 15; Pixel 9)')).toBe('Android');
		expect(deviceName('curl/8')).toBe('');
	});
});
