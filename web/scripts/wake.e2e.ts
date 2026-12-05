// `just wake-e2e`: the "Wake a rabbit" page, whole, in a real Chrome, against a real clapier
// and a stand-in rabbit. Not in CI: it needs Chrome and a release build of the server.
//
//   bun scripts/wake.e2e.ts <clapier binary> <lapin .sim> [refuse]
//
// The stand-in plays a rabbit in setup mode on 127.0.0.1 (the page is pointed at it with
// ?rabbit=, and Chrome is told to bypass the policy that keeps the page to 192.168.0.1):
// it answers /u.htm, takes a POST to /c and checks the -violet- frame inside is lapin whole,
// signed as clapier hands every image (the image, then its 72-byte LFWR trailer), then goes
// away (it took it) or answers a page (it refused, with `refuse`); it comes back in setup
// mode, takes /b.htm, says "Saved" and goes away; then it calls clapier as a rabbit would,
// under the server field it was given (bc.jsp with its MAC and its build, its line as garenne
// opens it, a pulse, a control port that answers). The test checks what the rabbit was sent
// (to lapin 0.2 and later, the keys card's fields too: the line's pin and the program key),
// and what the page showed at each step (screenshots beside the script's output directory,
// WAKE_SHOTS, if set).
//
// The person first makes the burrow's first account with a passkey (Chrome's virtual
// authenticator stands in for the phone's), keeps their recovery codes, and the page asks a
// claim token at the first step: the field the rabbit is given carries it, and the rabbit that
// calls its line with it is claimed for her, its key handed over that line (docs/accounts.md,
// "Proof of presence"). At the end they sign out and back in with the same passkey.

import { mkdtempSync, mkdirSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createHash } from 'node:crypto';
import { createSocket } from 'node:dgram';
import { connect } from 'node:net';
import type { Socket } from 'bun';
import { decodeSim, isSim, takesKeys } from '../src/lib/wake.ts';

const [binaryArg, simArg, mode] = Bun.argv.slice(2);
if (!binaryArg || !simArg) {
	console.error('usage: bun scripts/wake.e2e.ts <clapier binary> <lapin .sim> [refuse]');
	process.exit(2);
}
const [binary, simPath] = [resolve(binaryArg), resolve(simArg)];
const refuse = mode === 'refuse';
const sim = readFileSync(simPath);
// the image itself, and the build it names itself by (`lapin0.2`), as clapier reads them
const image = Buffer.from(isSim(sim) ? decodeSim(sim) : sim);
const build = /lapin(\d+\.\d+)/.exec(image.toString('latin1'))?.[1] ?? null;
const MAC = '0019db0a0b0c';
const shots = process.env.WAKE_SHOTS;
const chrome =
	process.env.CHROME ??
	['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome', '/usr/bin/chromium'].find((p) => Bun.file(p).size > 0);
if (!chrome) throw new Error('no Chrome found: set CHROME');

const free = () => {
	const s = Bun.listen({ hostname: '127.0.0.1', port: 0, socket: { data() {} } });
	const port = s.port;
	s.stop(true);
	return port;
};
const [CLAPIER, RABBIT, PULSE, DEVTOOLS] = [free(), free(), free(), free()];
const work = mkdtempSync(join(tmpdir(), 'wake-e2e-'));
mkdirSync(join(work, 'overlay'));

// ── clapier, with lapin given at start ──
const server = Bun.spawn(
	[
		binary,
		'--bind',
		`127.0.0.1:${CLAPIER}`,
		'--overlay',
		join(work, 'overlay'),
		'--lapin',
		simPath,
		'--pulse-port',
		String(PULSE),
		'--poll-secs',
		'0',
		'--advertise',
		`192.168.1.10:${CLAPIER}`,
		'--public-origin',
		`http://localhost:${CLAPIER}`
	],
	{ cwd: work, stdout: 'ignore', stderr: 'ignore' }
);

// ── the stand-in rabbit ──
const log: string[] = [];
let posted: Buffer | null = null;
let setup: URLSearchParams | null = null;
type Conn = { buf: Buffer };
let rabbit: ReturnType<typeof Bun.listen<Conn>> | null = null;

function answer(s: Socket<Conn>, body: string) {
	s.write(`HTTP/1.0 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n${body}`);
	s.end();
}

function up() {
	rabbit = Bun.listen<Conn>({
		hostname: '127.0.0.1',
		port: RABBIT,
		socket: {
			open(s) {
				s.data = { buf: Buffer.alloc(0) };
			},
			data(s, chunk) {
				s.data.buf = Buffer.concat([s.data.buf, chunk]);
				const end = s.data.buf.indexOf('\r\n\r\n');
				if (end < 0) return;
				const head = s.data.buf.subarray(0, end).toString();
				const [line] = head.split('\r\n');
				const [method, target] = line.split(' ');
				if (method === 'POST') {
					const len = Number(/content-length:\s*(\d+)/i.exec(head)?.[1] ?? 0);
					const body = s.data.buf.subarray(end + 4);
					if (body.length < len) return;
					posted = body;
					log.push(`POST ${target} ${len} bytes`);
					// the frame, then the image in it: lapin whole, its signature after it
					const i = body.indexOf('-violet-');
					const hexLen = i >= 0 ? Number.parseInt(body.subarray(i + 8, i + 16).toString(), 16) : NaN;
					const frame = Number.isNaN(hexLen) ? null : new Uint8Array(body.subarray(i, i + 24 + hexLen));
					const got = frame && isSim(frame) ? Buffer.from(decodeSim(frame)) : null;
					const whole =
						got !== null &&
						got.length === image.length + 72 &&
						got.subarray(0, image.length).equals(image) &&
						got.subarray(got.length - 4).toString() === 'LFWR';
					if (whole && !refuse) {
						// it writes and restarts: no answer, the network goes, then setup mode again
						s.end();
						down(3000);
					} else answer(s, '<html>Oooops, something went wrong !</html>');
					return;
				}
				log.push(`${method} ${target}`);
				if (target.startsWith('/b.htm?')) {
					setup = new URLSearchParams(target.slice(7));
					answer(s, '<html><h1>Saved</h1></html>');
					down(0, true);
					return;
				}
				answer(s, '<html>Nabaztag setup</html>');
			}
		}
	});
}

function down(backAfter: number, home = false) {
	setTimeout(() => {
		rabbit?.stop(true);
		rabbit = null;
		if (home) setTimeout(callHome, 2000);
		else setTimeout(up, backAfter);
	}, 50);
}

// at home: it asks clapier for its bytecode and opens its line, both under the server field it
// was given (the boot appends /bc.jsp to it, garenne /line when it carries a claim token), pulses,
// and answers its control port
const ctl = createSocket('udp4');
const ctlHeard: string[] = [];
const lineHeard: string[] = [];
let keyed = false;
function frame(type: number, seq: number, refn: number, body: Buffer): Buffer {
	const h = Buffer.alloc(8);
	h.writeUInt8(type, 0);
	h.writeUInt8(0, 1);
	h.writeUInt16BE(body.length, 2);
	h.writeUInt16BE(seq, 4);
	h.writeUInt16BE(refn, 6);
	return Buffer.concat([h, body]);
}
function openLine(path: string) {
	const sock = connect(CLAPIER, '127.0.0.1');
	let buf = Buffer.alloc(0);
	let upgraded = false;
	let seq = 0;
	const say = (type: number, refn: number, body: string | Buffer) => sock.write(frame(type, ++seq, refn, Buffer.from(body)));
	sock.on('connect', () =>
		sock.write(`GET ${path}?m=${MAC}&v=0.16.0&n=0011223344556677&k=0 HTTP/1.1\r\nHost: 192.168.1.10\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n`)
	);
	sock.on('error', () => {});
	sock.on('data', (chunk) => {
		buf = Buffer.concat([buf, chunk]);
		if (!upgraded) {
			const end = buf.indexOf('\r\n\r\n');
			if (end < 0) return;
			upgraded = buf.subarray(0, 12).toString() === 'HTTP/1.1 101';
			buf = buf.subarray(end + 4);
			if (!upgraded) return sock.destroy();
		}
		while (buf.length >= 8 && buf.length >= 8 + buf.readUInt16BE(2)) {
			const [type, len, fseq] = [buf.readUInt8(0), buf.readUInt16BE(2), buf.readUInt16BE(4)];
			const body = buf.subarray(8, 8 + len);
			buf = buf.subarray(8 + len);
			if (type === 1) say(2, 0, 'garenne 0.16.0'); // WELCOME: our HELLO
			else if (type === 3) {
				// an ORDER: done, as garenne answers
				lineHeard.push(body.toString());
				say(4, fseq, 'ok');
			} else if (type === 9) {
				// its KEY: kept, said so
				const id = createHash('sha256').update(body).digest('hex').slice(0, 8);
				lineHeard.push(`key ${id}`);
				keyed = true;
				say(4, fseq, `ok key ${id}`);
			}
		}
	});
}
async function callHome() {
	const field = setup?.get('a') ?? '';
	const path = field.slice(field.indexOf('/'));
	await fetch(`http://127.0.0.1:${CLAPIER}${path}/bc.jsp?v=0.0.0.13&m=${MAC}&b=lapin${build ?? '0.1'}`).catch(() => {});
	openLine(`${path}/line`);
	const pulse = createSocket('udp4');
	const beat = () => pulse.send(`garenne 0.15.0 up=3s link=1 mac=${MAC}`, PULSE, '127.0.0.1');
	beat();
	setInterval(beat, 2000);
}
ctl.on('message', (msg, from) => {
	ctlHeard.push(msg.toString());
	ctl.send('ok', from.port, from.address);
});

// ── Chrome, driven through its DevTools ──
const profile = join(work, 'chrome');
const browser = Bun.spawn([chrome, '--headless=new', `--remote-debugging-port=${DEVTOOLS}`, `--user-data-dir=${profile}`, '--no-first-run', '--no-default-browser-check', 'about:blank'], {
	stdout: 'ignore',
	stderr: 'ignore'
});

let ok = false;
try {
	await new Promise<void>((r) => ctl.bind(9998, '127.0.0.1', () => r()));
	up();
	let tabs: { type: string; webSocketDebuggerUrl: string }[] = [];
	for (let i = 0; i < 50 && !tabs.length; i++) {
		await Bun.sleep(200);
		tabs = await fetch(`http://127.0.0.1:${DEVTOOLS}/json`)
			.then((r) => r.json())
			.catch(() => []);
		tabs = tabs.filter((t) => t.type === 'page');
	}
	const ws = new WebSocket(tabs[0].webSocketDebuggerUrl);
	await new Promise((r) => (ws.onopen = r));
	let id = 0;
	const pending = new Map<number, (v: { result?: unknown }) => void>();
	ws.onmessage = (m) => {
		const msg = JSON.parse(String(m.data));
		if (msg.id) pending.get(msg.id)?.(msg);
	};
	const send = <T = unknown>(method: string, params: object = {}) =>
		new Promise<T>((resolve) => {
			pending.set(++id, (msg) => resolve(msg.result as T));
			ws.send(JSON.stringify({ id, method, params }));
		});
	const js = async <T = unknown>(expression: string): Promise<T> =>
		(await send<{ result: { value: T } }>('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true, userGesture: true })).result.value;
	let n = 0;
	const shot = async (name: string) => {
		if (!shots) return;
		const s = await send<{ data: string }>('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true });
		await Bun.write(join(shots, `wake-${String(++n).padStart(2, '0')}-${name}.png`), Buffer.from(s.data, 'base64'));
	};
	// the step shown now, and its text
	const step = () => js<string>(`document.querySelector('.step.now h2')?.id ?? ''`);
	const text = () => js<string>(`document.querySelector('.step.now')?.innerText ?? ''`);
	const click = (label: string) =>
		js<boolean>(`(() => { const b = [...document.querySelectorAll('.step.now button, .step.now a')].find(b => b.innerText.trim().includes(${JSON.stringify(label)})); if (!b || b.disabled) return false; b.click(); return true; })()`);
	const waitFor = async (what: () => Promise<boolean>, ms: number, label: string) => {
		for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(250)) if (await what()) return;
		throw new Error(`timed out: ${label}\n${await text()}`);
	};
	const expect = (cond: unknown, label: string) => {
		if (!cond) throw new Error(`failed: ${label}`);
		console.log(`  ok  ${label}`);
	};

	await send('Page.enable');
	await send('Page.setBypassCSP', { enabled: true });
	await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
	await send('Page.addScriptToEvaluateOnNewDocument', { source: `localStorage.setItem('clapier-locale', 'en')` });
	// the phone's passkeys: a platform authenticator that verifies its user
	await send('WebAuthn.enable');
	await send('WebAuthn.addVirtualAuthenticator', {
		options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true }
	});
	await send('Page.navigate', { url: `http://localhost:${CLAPIER}/wake?rabbit=127.0.0.1:${RABBIT}` });
	const page = () => js<string>(`document.querySelector('main')?.innerText ?? ''`);
	const press = (label: string) =>
		js<boolean>(`(() => { const b = [...document.querySelectorAll('main button, main a')].find(b => b.innerText.trim().includes(${JSON.stringify(label)})); if (!b || b.disabled) return false; b.click(); return true; })()`);

	console.log('wake e2e');
	// a burrow without accounts: its first, with a passkey
	await waitFor(async () => js<boolean>(`!!document.getElementById('door-login')`), 10_000, 'the first-launch door');
	expect((await page()).includes('Welcome to your clapier'), 'the first visitor is asked for the first account');
	await shot('door');
	await js(`(() => { const el = document.getElementById('door-login'); el.value = 'Léa'; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
	expect(await press('Create with a passkey'), 'create the account with a passkey');
	await waitFor(async () => (await page()).includes('Your recovery codes'), 10_000, 'recovery codes');
	const codes = await js<number>(`document.querySelectorAll('.codes li').length`);
	expect(codes === 10, 'ten recovery codes, shown once');
	await shot('codes');
	await js(`document.querySelector('.check input').click()`);
	expect(await press('Continue'), 'the codes are kept');
	await waitFor(async () => (await text()).includes('is in this page'), 10_000, 'lapin carried');
	const first = await text();
	expect(/lapin 0\.\d+ is in this page/.test(first), 'step 1 names the lapin it carries');
	// what the page carries to give the rabbit to trust this clapier (lapin 0.2 and later)
	const trust = await js<{ line_pin: string; bytecode_key: string } | null>(
		`fetch('/api/wake', { credentials: 'same-origin' }).then((r) => r.json()).then((w) => w.trust ?? null).catch(() => null)`
	);
	expect(trust !== null, 'the burrow says what the rabbit is to trust');
	expect(first.includes(`192.168.1.10:${CLAPIER}/vl`), 'step 1 shows the address the rabbit will be given');
	await shot('prepare');
	expect(await click('I am ready'), 'step 1 → 2');
	await waitFor(async () => (await step()) === 'wake-setup', 3000, 'setup step');
	await shot('setup');
	expect(await click('Its lights are blue'), 'step 2 → 3');
	await waitFor(async () => (await step()) === 'wake-join', 3000, 'join step');
	await shot('join');
	expect(await click('Find my rabbit'), 'step 3: find the rabbit');
	await waitFor(async () => (await step()) === 'wake-flash', 8000, 'rabbit found');
	await shot('flash');

	// a reload here: the flow and lapin come back, from the page's own keeping
	await send('Page.reload');
	await waitFor(async () => (await step()) === 'wake-flash', 8000, 'flash step after a reload');
	expect(true, 'a reload comes back to the flash step');

	expect(await click('Flash lapin'), 'step 4: flash');
	await Bun.sleep(1000);
	await shot('flashing');
	if (refuse) {
		await waitFor(async () => (await text()).includes('did not take the file'), 15_000, 'refusal said');
		expect(true, 'a refused file is said as such');
		await shot('refused');
		ok = true;
	} else {
		await waitFor(async () => (await text()).includes('took lapin and is restarting'), 30_000, 'flash done');
		expect(posted !== null, 'the rabbit received lapin whole, signed');
		await shot('flashed');
		expect(await click('Next: its Wi-Fi'), 'step 4 → 5');
		await waitFor(async () => (await step()) === 'wake-wifi', 3000, 'wifi step');
		await Bun.sleep(3500); // the stand-in back in setup mode
		expect(await click('Find my rabbit'), 'step 5: find the rabbit again');
		await waitFor(async () => js<boolean>(`!!document.getElementById('wake-ssid')`), 8000, 'wifi form');
		await js(`(() => {
			const set = (id, v) => { const el = document.getElementById(id); el.value = v; el.dispatchEvent(new Event('input', { bubbles: true })); };
			set('wake-ssid', 'Maison Lapin'); set('wake-key', 'carotte+42&=');
		})()`);
		await shot('wifi');
		expect(await click('Send to the rabbit'), 'step 5: send the Wi-Fi');
		await waitFor(async () => (await step()) === 'wake-welcome', 10_000, 'welcome step');
		const q = setup as URLSearchParams | null;
		expect(q?.get('k') === 'Maison Lapin', 'the rabbit got the Wi-Fi name');
		expect(q?.get('n') === 'carotte+42&=', 'the rabbit got the password, whole');
		expect(q?.get('m') === '64', 'WPA2 / WPA3 (m=64)');
		const field = q?.get('a') ?? '';
		expect(new RegExp(`^192\\.168\\.1\\.10:${CLAPIER}/vl/c/[a-z2-7]{14}$`).test(field), `the server, with a claim token in it, filled in by the page (${field})`);
		expect(field.length <= 39, 'in the 39 characters the setup page keeps');
		expect(q?.get('z') === '1', 'save and start (z=1)');
		if (takesKeys(build)) {
			expect(q?.get('x') === trust?.line_pin && /^[0-9a-f]{64}$/.test(q?.get('x') ?? ''), `lapin ${build}: the line's pin (x)`);
			expect(q?.get('y') === trust?.bytecode_key && /^04[0-9a-f]{128}$/.test(q?.get('y') ?? ''), `lapin ${build}: the program key (y)`);
		} else expect(!q?.has('x') && !q?.has('y'), `lapin ${build}: no keys card, no keys`);
		await shot('waiting');
		await waitFor(async () => (await text()).includes('Ask it for a sign'), 30_000, 'the new rabbit met');
		expect(true, 'step 6 meets the rabbit that called with the token, claimed for her');
		expect(keyed, 'its key came over the line it called with the token');
		expect(lineHeard.every((o) => !o.startsWith('led ')), 'no lights to read, no button to press');
		await js(`(() => { const el = document.getElementById('wake-name'); el.value = 'Garen'; el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
		expect(await click('Keep'), 'step 6: name it');
		await waitFor(async () => (await text()).includes('Garen is home'), 8000, 'named');
		expect(await click('Salute'), 'step 6: ask it for a sign');
		await waitFor(async () => ctlHeard.some((c) => c.includes('dance')), 8000, 'salute sent');
		expect(true, 'the rabbit was asked to salute');
		await shot('welcome');

		// out, and back in with the same passkey
		await send('Page.navigate', { url: `http://localhost:${CLAPIER}/` });
		await waitFor(async () => (await page()).includes('Garen'), 10_000, 'the burrow shows Garen');
		expect(true, 'the burrow, signed in, shows the rabbit as hers');
		await js(`fetch('/api/session', { method: 'DELETE' })`);
		await send('Page.reload');
		await waitFor(async () => (await page()).includes('Into the clapier'), 10_000, 'signed out');
		await shot('signin');
		expect(await press('Sign in with a passkey'), 'sign in with the passkey');
		await waitFor(async () => (await page()).includes('Garen'), 10_000, 'back in');
		expect(true, 'the same passkey lets her back in');
		ok = true;
	}
	ws.close();
} catch (e) {
	console.error(String(e instanceof Error ? e.message : e));
	console.error('rabbit saw:', log.join(' | '));
	console.error('its control port heard:', ctlHeard.join(' | '));
} finally {
	browser.kill();
	server.kill();
	rabbit?.stop(true);
	ctl.close();
}
console.log(ok ? 'wake e2e: passed' : 'wake e2e: FAILED');
process.exit(ok ? 0 : 1);
