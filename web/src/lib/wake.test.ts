import { describe, expect, it } from 'vitest';
import {
	claimField,
	decodeSim,
	fieldOf,
	FIELD_MAX,
	flashOutcome,
	fresh,
	isSim,
	keysOk,
	keysToSend,
	newcomer,
	next,
	resume,
	road,
	serverField,
	serverOk,
	setupFields,
	setupUrl,
	takesKeys,
	wifiProblems,
	type Event,
	type State
} from './wake.ts';

const run = (s: State, ...events: Event[]) => events.reduce(next, s);
const image = { version: '0.1', bytes: 241200 };
// a flow standing on the flash step, the rabbit found
const atFlash = () =>
	run(
		fresh(),
		{ type: 'carried', image },
		{ type: 'server', server: '192.168.1.10/vl' },
		{ type: 'begin', known: ['0019db9c2815'] },
		{ type: 'next' },
		{ type: 'probe' },
		{ type: 'probed', there: true }
	);

describe('the flow', () => {
	it('does not leave before lapin is in the page and the address is one a rabbit can use', () => {
		expect(next(fresh(), { type: 'begin', known: [] }).step).toBe('prepare');
		const carried = next(fresh(), { type: 'carried', image });
		expect(next(carried, { type: 'begin', known: [] }).step).toBe('prepare');
		const named = run(carried, { type: 'server', server: 'clapier.local/vl' }, { type: 'begin', known: [] });
		expect(named.step).toBe('prepare');
		const off = run(carried, { type: 'server', server: '192.168.1.10/vl' }, { type: 'begin', known: ['a'] });
		expect(off.step).toBe('setup');
		expect(off.known).toEqual(['a']);
	});

	it('goes from setup mode to the rabbit’s network to the flash once the rabbit answers', () => {
		const s = atFlash();
		expect(s.step).toBe('flash');
		expect(s.flash).toBe('ready');
		const missing = run(fresh(), { type: 'carried', image }, { type: 'server', server: '10.0.0.2/vl' }, { type: 'begin', known: [] }, { type: 'next' }, { type: 'probe' }, { type: 'probed', there: false });
		expect(missing.step).toBe('join');
		expect(missing.probe).toBe('missing');
	});

	it('says what the rabbit did with lapin', () => {
		const sending = next(atFlash(), { type: 'flash' });
		expect(sending.flash).toBe('sending');
		// a second press while it runs changes nothing
		expect(next(sending, { type: 'flash' })).toEqual(sending);
		const checking = next(sending, { type: 'posted' });
		expect(checking.flash).toBe('checking');
		expect(next(checking, { type: 'flashed', outcome: 'done' }).flash).toBe('done');
		const refused = next(checking, { type: 'flashed', outcome: 'refused' });
		expect(refused.flash).toBe('refused');
		// refused: flash again
		expect(next(refused, { type: 'flash' }).flash).toBe('sending');
		// unsure: the person looks and says
		const unsure = next(checking, { type: 'flashed', outcome: 'unsure' });
		expect(next(unsure, { type: 'told', took: true, at: 1 }).flash).toBe('done');
		expect(next(unsure, { type: 'told', took: false, at: 1 }).flash).toBe('ready');
		// no going back in the middle of it
		expect(next(sending, { type: 'back' }).step).toBe('flash');
	});

	it('goes back to the rabbit’s network when the rabbit is not there for the flash', () => {
		const lost = next(atFlash(), { type: 'lost' });
		expect(lost.step).toBe('join');
		expect(lost.probe).toBe('missing');
	});

	it('by forms from a new tab, asks the person what the tab showed', () => {
		const s = run(atFlash(), { type: 'road', road: 'form' }, { type: 'formSent' });
		expect(s.flash).toBe('away');
		expect(next(s, { type: 'told', took: false, at: 1 }).flash).toBe('ready');
		const done = next(s, { type: 'told', took: true, at: 1 });
		const wifi = run(done, { type: 'next' }, { type: 'probe' }, { type: 'probed', there: true }, { type: 'formSent' });
		expect(wifi.wifi).toBe('away');
		const home = next(wifi, { type: 'told', took: true, at: 42 });
		expect(home.step).toBe('welcome');
		expect(home.sentAt).toBe(42);
	});

	it('hands the Wi-Fi over, then waits for the rabbit it brought in', () => {
		const wifi = run(next(atFlash(), { type: 'flash' }), { type: 'posted' }, { type: 'flashed', outcome: 'done' }, { type: 'next' });
		expect(wifi.step).toBe('wifi');
		expect(wifi.wifi).toBe('waiting');
		const form = run(wifi, { type: 'probe' }, { type: 'probed', there: true });
		expect(form.wifi).toBe('form');
		const sending = next(form, { type: 'wifi', ssid: 'Maison', security: 'wpa2' });
		expect(sending.ssid).toBe('Maison');
		expect(next(sending, { type: 'wifiFailed' }).wifi).toBe('form');
		const home = next(sending, { type: 'wifiSent', at: 1000 });
		expect(home.step).toBe('welcome');
		expect(home.sentAt).toBe(1000);
		const met = next(home, { type: 'met', mac: '0019db000001' });
		expect(met.rabbit).toBe('0019db000001');
		// another rabbit: from the start, lapin and the address kept, nothing of the first one
		const again = next(met, { type: 'again' });
		expect(again.step).toBe('prepare');
		expect(again.image).toEqual(image);
		expect(again.server).toBe('192.168.1.10/vl');
		expect(again.rabbit).toBeNull();
		expect(again.known).toEqual([]);
	});

	it('lets a rabbit that already knew the way skip the Wi-Fi', () => {
		const wifi = run(next(atFlash(), { type: 'flash' }), { type: 'flashed', outcome: 'done' }, { type: 'next' });
		const s = next(wifi, { type: 'skipWifi', at: 5 });
		expect(s.step).toBe('welcome');
		expect(s.sentAt).toBe(5);
	});
});

describe('a reload', () => {
	it('comes back where it stood, and never in the middle of a gesture', () => {
		const sending = next(atFlash(), { type: 'flash' });
		const back = resume(JSON.parse(JSON.stringify(sending)));
		expect(back?.step).toBe('flash');
		expect(back?.flash).toBe('interrupted');
		expect(next(back!, { type: 'told', took: true, at: 1 }).flash).toBe('done');
		expect(resume({ ...fresh(), probe: 'looking' })?.probe).toBe('idle');
		expect(resume({ ...fresh(), wifi: 'sending' })?.wifi).toBe('form');
	});

	it('takes nothing that is not a state', () => {
		expect(resume(null)).toBeNull();
		expect(resume({ v: 2 })).toBeNull();
		expect(resume({ ...fresh(), step: 'nowhere' })).toBeNull();
		expect(resume({ ...fresh(), security: 'wpa4' })).toBeNull();
		expect(resume({ ...fresh(), known: [1, 2] })?.known).toEqual([]);
	});

	it('keeps no password', () => {
		const s = run(atFlash(), { type: 'flash' }, { type: 'flashed', outcome: 'done' }, { type: 'next' }, { type: 'probe' }, { type: 'probed', there: true }, { type: 'wifi', ssid: 'Maison', security: 'wpa2' });
		expect(Object.keys(s)).not.toContain('key');
	});
});

describe('the rabbit’s verdict', () => {
	it('is read from whether it answered and whether it stayed', () => {
		expect(flashOutcome(true, true)).toBe('refused');
		expect(flashOutcome(false, false)).toBe('done');
		expect(flashOutcome(false, true)).toBe('unsure');
	});

	it('is fetched directly over HTTP and from Chromium, by forms elsewhere', () => {
		expect(road('http:', 'unknown')).toBe('direct');
		expect(road('http:', 'denied')).toBe('direct');
		expect(road('https:', 'granted')).toBe('direct');
		expect(road('https:', 'prompt')).toBe('direct');
		// refused, or a browser that has no such permission: the page cannot reach the rabbit
		expect(road('https:', 'denied')).toBe('form');
		expect(road('https:', 'unknown')).toBe('form');
	});
});

describe('the setup form', () => {
	it('sends lapin’s fields, in the order the rabbit applies them', () => {
		const fields = setupFields(' Maison ', 'p@ss word+&=', 'wpa2', '192.168.1.10/vl');
		expect(fields).toEqual([
			['k', 'Maison'],
			['m', '64'],
			['n', 'p@ss word+&='],
			['a', '192.168.1.10/vl'],
			['f', '1'],
			['c', '0'],
			['z', '1']
		]);
		expect(setupUrl('http://192.168.0.1', fields)).toBe(
			'http://192.168.0.1/b.htm?k=Maison&m=64&n=p%40ss%20word%2B%26%3D&a=192.168.1.10%2Fvl&f=1&c=0&z=1'
		);
	});

	it('sends no key for an open network, and each security as lapin numbers it', () => {
		expect(setupFields('Café', 'ignored', 'open', '10.0.0.2/vl').slice(1, 3)).toEqual([
			['m', '0'],
			['n', '']
		]);
		expect(setupFields('x', 'k', 'wep', 's')[1]).toEqual(['m', '16']);
		expect(setupFields('x', 'k', 'wpa', 's')[1]).toEqual(['m', '32']);
		// the rabbit decodes %XX byte by byte: UTF-8 comes back whole
		expect(setupUrl('', setupFields('Café', '', 'open', 's'))).toContain('k=Caf%C3%A9');
	});

	it('gives lapin 0.2 and later the keys card, and nobody else', () => {
		const keys = { pin: 'ab'.repeat(32), key: '04' + 'cd'.repeat(64) };
		const fields = setupFields('Maison', 'longenough', 'wpa2', '192.168.1.10/vl', keys);
		expect(fields.map(([k]) => k)).toEqual(['k', 'm', 'n', 'a', 'f', 'c', 'x', 'y', 'z']);
		expect(fields[6]).toEqual(['x', keys.pin]);
		expect(fields[7]).toEqual(['y', keys.key]);
		expect(setupFields('Maison', 'longenough', 'wpa2', 's', null).map(([k]) => k)).not.toContain('x');
		// keys that do not read are not sent: lapin would refuse the whole form
		expect(keysOk({ pin: 'ab', key: keys.key })).toBe(false);
		expect(keysOk({ pin: keys.pin, key: '05' + 'cd'.repeat(64) })).toBe(false);
		expect(setupFields('x', 'longenough', 'wpa2', 's', { pin: 'zz', key: 'k' }).map(([k]) => k)).not.toContain('x');
		expect([null, '0.1', '0.2', '0.10', '1.0'].map(takesKeys)).toEqual([false, false, true, true, true]);
		// carried from home with the image, through a reload, and sent to lapin 0.2 only
		const carried = run(fresh(), { type: 'carried', image: { version: '0.2', bytes: 1 } }, { type: 'keys', keys });
		expect(keysToSend(carried)).toEqual(keys);
		expect(keysToSend(resume(JSON.parse(JSON.stringify(carried)))!)).toEqual(keys);
		expect(keysToSend(run(fresh(), { type: 'carried', image }, { type: 'keys', keys }))).toBeNull();
		expect(run(carried, { type: 'again' }).keys).toEqual(keys);
	});

	it('says what keeps the rabbit from joining', () => {
		const ok = '192.168.1.10/vl';
		expect(wifiProblems('Maison', 'longenough', 'wpa2', ok)).toEqual([]);
		expect(wifiProblems(' ', 'longenough', 'wpa2', ok)).toEqual(['ssid_empty']);
		expect(wifiProblems('é'.repeat(17), 'longenough', 'wpa2', ok)).toEqual(['ssid_long']);
		expect(wifiProblems('Maison', 'short', 'wpa2', ok)).toEqual(['key_short']);
		expect(wifiProblems('Maison', 'x'.repeat(64), 'wpa2', ok)).toEqual(['key_long']);
		expect(wifiProblems('Maison', 'a'.repeat(64), 'wpa2', ok)).toEqual([]);
		expect(wifiProblems('Maison', '', 'open', ok)).toEqual([]);
		expect(wifiProblems('Maison', 'abcde', 'wep', ok)).toEqual([]);
		expect(wifiProblems('Maison', 'abcdef', 'wep', ok)).toEqual(['key_wep']);
		expect(wifiProblems('Maison', 'longenough', 'wpa2', 'clapier.local/vl')).toEqual(['server']);
	});
});

describe('the server field', () => {
	it('is an address the rabbit can use, a dotted one or a name, in 39 characters', () => {
		expect(serverOk('192.168.1.10/vl')).toBe(true);
		expect(serverOk('192.168.1.10:8080/vl')).toBe(true);
		expect(serverOk('192.168.1.10')).toBe(true);
		expect(serverOk('clapier.synthe.se/vl')).toBe(true);
		expect(serverOk('clapier.example.org:8080/vl')).toBe(true);
		expect(serverOk('clapier.local/vl')).toBe(false);
		expect(serverOk('localhost/vl')).toBe(false);
		expect(serverOk('1.2.3/vl')).toBe(false);
		expect(serverOk('clap!er/vl')).toBe(false);
		expect(serverOk('0.0.0.0/vl')).toBe(false);
		expect(serverOk('192.168.1.256/vl')).toBe(false);
		expect(serverOk('192.168.1.10:0/vl')).toBe(false);
		expect(serverOk('192.168.1.10:70000/vl')).toBe(false);
		expect(serverOk(`192.168.1.10/${'v'.repeat(30)}`)).toBe(false);
		expect(serverOk('192.168.1.10/v l')).toBe(false);
	});

	it('stops at the 39 characters the setup page keeps', () => {
		// lapin's boot writes 39 characters and its end: a 40th is cut off
		expect(FIELD_MAX).toBe(39);
		const at = (n: number) => `192.168.1.10/${'v'.repeat(n - '192.168.1.10/'.length)}`;
		expect(at(39).length).toBe(39);
		expect(serverOk(at(39))).toBe(true);
		expect(serverOk(at(40))).toBe(false);
		expect(wifiProblems('Maison', 'longenough', 'wpa2', at(40))).toEqual(['server']);
	});

	it('carries a claim token when it has room for it', () => {
		const token = 'abcdefghijklmn';
		expect(claimField('clapier.synthe.se/vl', token)).toBe('clapier.synthe.se/vl/c/abcdefghijklmn');
		expect(claimField('192.168.1.103:8080/vl/', token)).toBe('192.168.1.103:8080/vl/c/abcdefghijklmn');
		// 25 characters and the token's 17 do not fit in 39
		expect(claimField('255.255.255.255:65535/vl', token)).toBeNull();
		expect(claimField('192.168.1.10', token)).toBeNull();
		expect(fieldOf({ server: 'clapier.synthe.se/vl', claim: token })).toBe('clapier.synthe.se/vl/c/abcdefghijklmn');
		expect(fieldOf({ server: 'clapier.synthe.se/vl', claim: null })).toBe('clapier.synthe.se/vl');
		expect(fieldOf({ server: '255.255.255.255:65535/vl', claim: token })).toBe('255.255.255.255:65535/vl');
	});

	it('keeps the token the flow began with, and a new rabbit gets a new one', () => {
		const s = run(fresh(), { type: 'carried', image }, { type: 'server', server: 'clapier.synthe.se/vl' }, { type: 'begin', known: [], claim: 'abcdefghijklmn' });
		expect(s.claim).toBe('abcdefghijklmn');
		expect(fieldOf(s)).toBe('clapier.synthe.se/vl/c/abcdefghijklmn');
		expect(next(s, { type: 'again' }).claim).toBeNull();
	});

	it('is made from what the person typed', () => {
		expect(serverField(' 192.168.1.10 ')).toBe('192.168.1.10/vl');
		expect(serverField('http://192.168.1.10:8080/')).toBe('192.168.1.10:8080/vl');
		expect(serverField('192.168.1.10/vl')).toBe('192.168.1.10/vl');
	});
});

// the .sim of a few bytes, encoded as nabgcc's mkfirmware does
function sim(bin: number[]): Uint8Array {
	const inv = (k: number) => [...Array(256).keys()].find((x) => ((x * k) & 0xff) === 1)!;
	let key = 0x47;
	let hex = '';
	for (const v of bin) {
		hex += ((47 + v * inv(key)) & 0xff).toString(16).padStart(2, '0');
		key = (2 * v + 1) & 0xff;
	}
	return new TextEncoder().encode(`-violet-${hex.length.toString(16).padStart(8, '0')}${hex}-violet-`);
}

describe('a .sim', () => {
	it('is told whole, and opened back into the image lapin’s rescue page takes', () => {
		const bin = [0x18, 0xf0, 0x9f, 0xe5, 0, 255, 47, 0x47];
		const s = sim(bin);
		expect(isSim(s)).toBe(true);
		expect([...decodeSim(s)]).toEqual(bin);
		expect(isSim(s.subarray(0, s.length - 1))).toBe(false);
		expect(isSim(new TextEncoder().encode('-violet-00000004abcd-violet'))).toBe(false);
		expect(() => decodeSim(new Uint8Array(30))).toThrow();
	});
});

describe('the rabbit this flow brought in', () => {
	it('is one the burrow did not know, or one that started after the Wi-Fi was given', () => {
		const known = ['aaaaaaaaaaaa'];
		expect(newcomer([{ mac: 'aaaaaaaaaaaa', boot_s: 500 }], known, 1000, 61_000)).toBeNull();
		expect(newcomer([{ mac: 'aaaaaaaaaaaa', boot_s: 20 }], known, 1000, 61_000)).toBe('aaaaaaaaaaaa');
		expect(newcomer([{ mac: 'aaaaaaaaaaaa', boot_s: 500 }, { mac: 'bbbbbbbbbbbb', boot_s: null }], known, 1000, 61_000)).toBe('bbbbbbbbbbbb');
		expect(newcomer([{ mac: null, boot_s: 1 }], [], null, 0)).toBeNull();
		// two new ones: the one heard starting last
		expect(
			newcomer(
				[
					{ mac: 'cccccccccccc', boot_s: 40 },
					{ mac: 'dddddddddddd', boot_s: 10 }
				],
				[],
				null,
				0
			)
		).toBe('dddddddddddd');
	});
});
