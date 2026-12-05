// `just services-e2e`: the "What it does by itself" section of a rabbit's tile, in a real
// Chrome (a phone's width), against a real clapier, a stand-in rabbit and a stand-in
// Open-Meteo. Not in CI: it needs Chrome and a build of the server.
//
//   bun scripts/services.e2e.ts <clapier binary>
//
// The stand-in rabbit calls clapier as a rabbit would (bc.jsp with its MAC, a pulse every two
// seconds) and keeps every order its control port hears; the stand-in Open-Meteo answers a
// rainy Rennes. The person makes the burrow's first account (the rabbit already called, so it
// is hers), opens the section, puts the rabbit to sleep and wakes it, finds Rennes and tries
// the weather on its belly, sets its week. With PIPER and VOICES set (piper-tts and a folder
// of voices) and lame on the PATH, the talking clock and a typed sentence too: the rabbit is
// asked to play an MP3 it then fetches, and every frame of it is checked. Screenshots in
// SERVICES_SHOTS, if set.

import { mkdtempSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { createSocket } from 'node:dgram';

const [binaryArg] = Bun.argv.slice(2);
if (!binaryArg) {
	console.error('usage: bun scripts/services.e2e.ts <clapier binary>');
	process.exit(2);
}
const binary = resolve(binaryArg);
const MAC = '0019db0a0b0d';
const shots = process.env.SERVICES_SHOTS;
const voice = process.env.PIPER && process.env.VOICES ? { piper: process.env.PIPER, voices: process.env.VOICES } : null;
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
const [CLAPIER, PULSE, DEVTOOLS] = [free(), free(), free()];
const work = mkdtempSync(join(tmpdir(), 'services-e2e-'));
mkdirSync(join(work, 'overlay'));

// ── a stand-in Open-Meteo: rain in Rennes ──
const searched: string[] = [];
const meteo = Bun.serve({
	hostname: '127.0.0.1',
	port: 0,
	fetch(req) {
		const url = new URL(req.url);
		if (url.pathname === '/v1/search') {
			searched.push(url.search);
			return Response.json({
				results: [{ id: 2983990, name: 'Rennes', latitude: 48.11198, longitude: -1.67429, country: 'France', admin1: 'Bretagne', timezone: 'Europe/Paris' }]
			});
		}
		return Response.json({
			latitude: 48.12,
			longitude: -1.68,
			current_units: { temperature_2m: '°C', weather_code: 'wmo code', is_day: '' },
			current: { time: '2026-12-05T18:15', interval: 900, temperature_2m: 7.4, weather_code: 61, is_day: 1 }
		});
	}
});

// ── clapier ──
const args = [
	binary,
	'--bind',
	`127.0.0.1:${CLAPIER}`,
	'--overlay',
	join(work, 'overlay'),
	'--pulse-port',
	String(PULSE),
	'--poll-secs',
	'0',
	'--weather-url',
	`http://127.0.0.1:${meteo.port}/v1/forecast`,
	'--geocoding-url',
	`http://127.0.0.1:${meteo.port}/v1/search`,
	...(voice ? ['--piper', voice.piper, '--voices', voice.voices] : [])
];
const server = Bun.spawn(args, { cwd: work, stdout: 'ignore', stderr: 'ignore' });

// ── the stand-in rabbit: its call home, its pulse, its control port ──
const ctl = createSocket('udp4');
const heard: string[] = [];
ctl.on('message', (msg, from) => {
	heard.push(msg.toString().replace(/^grn1 /, ''));
	ctl.send('ok', from.port, from.address);
});
const pulse = createSocket('udp4');
const beat = () => pulse.send(`garenne 0.15.0 up=3s link=1 mac=${MAC}`, PULSE, '127.0.0.1');

/** Every frame MPEG-1 Layer III, 48 kbit/s, 32 kHz, mono: what the rabbit's decoder likes. */
function frames(mp3: Uint8Array): number {
	let [at, n] = [0, 0];
	while (at + 4 <= mp3.length) {
		const [a, b, c, d] = mp3.subarray(at, at + 4);
		if (a !== 0xff || (b & 0xfe) !== 0xfa || c >> 4 !== 3 || ((c >> 2) & 3) !== 2 || d >> 6 !== 3) return -1;
		at += 216 + ((c >> 1) & 1);
		n++;
	}
	return n;
}

const browser = Bun.spawn([chrome, '--headless=new', `--remote-debugging-port=${DEVTOOLS}`, `--user-data-dir=${join(work, 'chrome')}`, '--no-first-run', '--no-default-browser-check', 'about:blank'], {
	stdout: 'ignore',
	stderr: 'ignore'
});

let ok = false;
let timer: ReturnType<typeof setInterval> | undefined;
try {
	await new Promise<void>((r) => ctl.bind(9998, '127.0.0.1', () => r()));
	for (let i = 0; i < 50; i++) {
		await Bun.sleep(200);
		if (await fetch(`http://127.0.0.1:${CLAPIER}/health`).then((r) => r.ok, () => false)) break;
	}
	await fetch(`http://127.0.0.1:${CLAPIER}/vl/bc.jsp?v=0.0.0.13&m=${MAC}`).catch(() => {});
	beat();
	timer = setInterval(beat, 2000);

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
		await Bun.write(join(shots, `services-${String(++n).padStart(2, '0')}-${name}.png`), Buffer.from(s.data, 'base64'));
	};
	const section = () => js<string>(`document.querySelector('.services')?.innerText ?? ''`);
	// a button found by its words and pressed, once it can be (what came before may still be busy)
	const press = async (label: string) => {
		for (const end = Date.now() + 10_000; Date.now() < end; await Bun.sleep(200)) {
			const done = await js<boolean>(
				`(() => { const b = [...document.querySelectorAll('main button')].find(b => b.innerText.trim().includes(${JSON.stringify(label)})); if (!b || b.disabled) return false; b.click(); return true; })()`
			);
			if (done) return true;
		}
		return false;
	};
	const type = (selector: string, value: string) =>
		js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); el.value = ${JSON.stringify(value)}; el.dispatchEvent(new Event('input', { bubbles: true })); el.dispatchEvent(new Event('change', { bubbles: true })); })()`);
	const waitFor = async (what: () => Promise<boolean> | boolean, ms: number, label: string) => {
		for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(250)) if (await what()) return;
		throw new Error(`timed out: ${label}\n${await section()}`);
	};
	const expect = (cond: unknown, label: string) => {
		if (!cond) throw new Error(`failed: ${label}`);
		console.log(`  ok  ${label}`);
	};
	/** The orders heard since the last call. */
	const orders = () => heard.splice(0, heard.length);

	await send('Page.enable');
	await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
	await send('Emulation.setTimezoneOverride', { timezoneId: 'Europe/Paris' });
	await send('Page.addScriptToEvaluateOnNewDocument', { source: `localStorage.setItem('clapier-locale', 'en')` });
	await send('Page.navigate', { url: `http://localhost:${CLAPIER}/` });

	console.log(`services e2e (${voice ? 'with a voice' : 'no voice'})`);
	// the first account, from this machine: the rabbit that already called becomes hers
	const made = await js<number>(
		`fetch('/api/setup', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ login: 'Léa', password: 'carotte-et-navet-42', locale: 'en' }) }).then(r => r.status)`
	);
	expect(made === 200, 'the first account is made');
	await send('Page.reload');
	await waitFor(async () => js<boolean>(`!!document.querySelector('.tile')`), 10_000, 'the rabbit’s tile');
	expect(await press('What it does by itself'), 'open the services section');
	await waitFor(async () => (await section()).includes('is awake'), 10_000, 'the section says it is awake');
	const text = await section();
	expect(text.includes('lives on Europe/Paris time and speaks English'), 'its clock set from this device and the person’s language');
	expect(text.includes('Sleep at night') && text.includes('The weather on its belly'), 'sleep and weather offered');
	expect(text.includes('The talking clock') === !!voice, voice ? 'the talking clock offered' : 'no voice: no talking clock');
	expect(text.includes('Make it say') === !!voice, voice ? 'a sentence to say offered' : 'no voice: nothing to say');
	expect(text.includes('Weather data: Open-Meteo.com'), 'the weather credited');
	await shot('awake');
	orders();

	// a hand on it
	expect(await press('Put it to sleep'), 'put it to sleep');
	await waitFor(async () => (await section()).includes('is asleep'), 10_000, 'asleep');
	const slept = orders();
	expect(
		JSON.stringify(slept) === JSON.stringify(['stop', 'color 000000', 'led 1 000000', 'led 2 000000', 'led 3 000000', 'ears 8 8']),
		`asleep: silent, lights off, ears down (${slept.join(', ')})`
	);
	await shot('asleep');
	expect(await press('Wake it up'), 'wake it up');
	await waitFor(async () => (await section()).includes('is awake'), 10_000, 'awake again');
	// the glow lasts a moment, then its belly goes dark
	await waitFor(() => heard.includes('led 3 000000'), 10_000, 'the glow over');
	const woke = orders();
	expect(
		JSON.stringify(woke) ===
			JSON.stringify(['ears 0 0', 'color 7c5cff', 'led 1 ffa000', 'led 2 ffd23f', 'led 3 ffa000', 'led 1 000000', 'led 2 000000', 'led 3 000000']),
		`awake: ears up, its colour, a glow a moment (${woke.join(', ')})`
	);

	// the weather: a place by name, tried, kept
	await type('.services input[minlength="2"]', 'Rennes');
	expect(await press('Search'), 'search a place');
	await waitFor(async () => (await section()).includes('Bretagne, France'), 10_000, 'Rennes found');
	expect(searched.some((s) => s.includes('name=Rennes') && s.includes('language=en')), 'asked by name, in the person’s language');
	expect(await press('Rennes'), 'choose Rennes');
	await shot('weather-place');
	expect(await press('Try it now'), 'try the weather');
	await waitFor(() => heard.includes('led 3 0030c0'), 10_000, 'the belly drawn');
	if (voice) await waitFor(() => heard.some((o) => o.startsWith('play ')), 60_000, 'the weather said');
	const belly = orders();
	expect(belly.slice(0, 3).join(', ') === 'led 1 0030c0, led 2 2b7bff, led 3 0030c0', `rain on its belly (${belly.join(', ')})`);
	if (voice) expect(belly.some((o) => o.startsWith('play /vl/.voice/')), 'and the weather said');
	expect(await js<boolean>(`(() => { const s = [...document.querySelectorAll('.service')].find(s => s.innerText.includes('weather on its belly')); const i = s.querySelector('input[role=switch]'); i.click(); return true; })()`), 'turn the weather on');
	await waitFor(async () => (await section()).includes('In Rennes: rain, 7 °C'), 10_000, 'the weather shown');
	expect(true, 'the weather in Rennes shown in words');
	await shot('weather-on');

	// its week: Monday up at 6:45, every day like Monday, kept
	await js(`(() => { const el = document.querySelector('.day input[type=time]'); el.value = '06:45'; el.dispatchEvent(new Event('change', { bubbles: true })); })()`);
	expect(await press('Monday’s hours for every day'), 'Monday’s hours for every day');
	expect(await press('Keep these settings'), 'keep the week');
	await waitFor(async () => !(await section()).includes('Keep these settings'), 10_000, 'the week kept');
	const kept = await js<{ days: { wake: string }[] }>(`fetch('/api/rabbits/${MAC}/services').then(r => r.json()).then(s => s.sleep.settings)`);
	expect(kept.days.every((d) => d.wake === '06:45'), 'every day up at 6:45, as kept by the burrow');

	if (voice) {
		orders();
		const clockTry = await js<boolean>(
			`(() => { const s = [...document.querySelectorAll('.service')].find(s => s.innerText.includes('talking clock')); const b = [...s.querySelectorAll('button')].find(b => b.innerText.includes('Try it now')); b.click(); return true; })()`
		);
		expect(clockTry, 'try the talking clock');
		await waitFor(() => heard.some((o) => o.startsWith('play ')), 60_000, 'the hour said');
		const play = orders().find((o) => o.startsWith('play '))!;
		const mp3 = new Uint8Array(await (await fetch(`http://127.0.0.1:${CLAPIER}${play.slice(5)}?m=${MAC}`)).arrayBuffer());
		const f = frames(mp3);
		expect(f > 20, `the rabbit fetches the hour: ${mp3.length} bytes, ${f} frames of MPEG-1 Layer III, 32 kHz, mono, 48 kbit/s`);
		await type('.services textarea', 'Hello Garen, dinner is ready!');
		expect(await press('Say it'), 'say a sentence');
		await waitFor(() => heard.some((o) => o.startsWith('play ')), 60_000, 'the sentence said');
		const said = orders().find((o) => o.startsWith('play '))!;
		const other = await fetch(`http://127.0.0.1:${CLAPIER}${said.slice(5)}?m=0019db0a0b0e`);
		expect(other.status === 404, 'another rabbit cannot fetch what was typed for this one');
		await shot('voice');
	}
	ok = true;
	ws.close();
} catch (e) {
	console.error(String(e instanceof Error ? e.message : e));
	console.error('its control port heard:', heard.join(' | '));
} finally {
	clearInterval(timer);
	browser.kill();
	server.kill();
	meteo.stop(true);
	ctl.close();
	pulse.close();
}
console.log(ok ? 'services e2e: passed' : 'services e2e: FAILED');
process.exit(ok ? 0 : 1);
