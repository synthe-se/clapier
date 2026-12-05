// `just landing-shots`: the landing in a real Chrome, as a visitor who is not signed in finds it
// on a hosted clapier, registration open then by invitation: at 390 and 1440 px, light and
// dark, French and English, a screenshot of each whole page. With AXE naming axe-core's
// axe.min.js, axe runs on each (WCAG 2.2 A and AA, and its best practices) and any violation
// fails the run. Also says what the first visit weighs. Not in CI: it needs Chrome and a build.
//
//   bun scripts/landing.shots.ts <clapier binary> <screenshot folder>
//
// ONLY=<regex> keeps the shots whose name matches (`open-390-fr-light`, `invite-1440-en-dark`…).

import { mkdirSync, mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

const [binaryArg, outArg] = Bun.argv.slice(2);
if (!binaryArg || !outArg) {
	console.error('usage: bun scripts/landing.shots.ts <clapier binary> <screenshot folder>');
	process.exit(2);
}
const [binary, out] = [resolve(binaryArg), resolve(outArg)];
mkdirSync(out, { recursive: true });
const only = process.env.ONLY ? new RegExp(process.env.ONLY) : null;
const axe = process.env.AXE ? readFileSync(process.env.AXE, 'utf8') : null;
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
const work = mkdtempSync(join(tmpdir(), 'landing-shots-'));

/** A hosted clapier, its first account made (so a visitor finds it signed out, not at its setup). */
async function clapier(registration: 'open' | 'invite') {
	const port = free();
	const overlay = join(work, registration);
	mkdirSync(overlay);
	const origin = `http://localhost:${port}`;
	// open doors want mail: a mail server that is never reached (nothing is sent here)
	const mail = registration === 'open' ? ['--jmap-url', 'http://127.0.0.1:9', '--jmap-from', 'clapier@example.org'] : [];
	const proc = Bun.spawn(
		[binary, '--bind', `127.0.0.1:${port}`, '--overlay', overlay, '--hosted', '--public-origin', origin, '--passwords', 'on', '--registration', registration, '--pulse-port', String(free()), '--poll-secs', '0', ...mail],
		{ cwd: work, stdout: 'pipe', stderr: 'pipe', env: { ...process.env, CLAPIER_JMAP_TOKEN: 'never-used', NO_COLOR: '1', RUST_LOG: 'info' } }
	);
	let log = '';
	const read = async (stream: ReadableStream<Uint8Array>) => {
		for await (const chunk of stream) log += new TextDecoder().decode(chunk);
	};
	void read(proc.stdout);
	void read(proc.stderr);
	let code = '';
	for (let i = 0; i < 100 && !code; i++) {
		await Bun.sleep(100);
		code = /with the code ([0-9a-f]{5}-[0-9a-f]{5})/.exec(log)?.[1] ?? '';
	}
	if (!code) throw new Error(`no setup code in the log:\n${log}`);
	const made = await fetch(`${origin}/api/setup`, {
		method: 'POST',
		headers: { 'content-type': 'application/json' },
		body: JSON.stringify({ login: 'operator', password: 'carotte des bois', code })
	});
	if (!made.ok) throw new Error(`setup: ${made.status} ${await made.text()}`);
	return { origin, stop: () => proc.kill() };
}

// ── Chrome, driven through its DevTools ──
const DEVTOOLS = free();
const browser = Bun.spawn(
	[chrome, '--headless=new', `--remote-debugging-port=${DEVTOOLS}`, `--user-data-dir=${join(work, 'chrome')}`, '--no-first-run', '--no-default-browser-check', '--hide-scrollbars', 'about:blank'],
	{ stdout: 'ignore', stderr: 'ignore' }
);

let failed = false;
try {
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
	const pending = new Map<number, (v: { result?: unknown; error?: unknown }) => void>();
	const events: { method: string; params: Record<string, unknown> }[] = [];
	ws.onmessage = (m) => {
		const msg = JSON.parse(String(m.data));
		if (msg.id) pending.get(msg.id)?.(msg);
		else events.push(msg);
	};
	const send = <T = unknown>(method: string, params: object = {}) =>
		new Promise<T>((resolve, reject) => {
			pending.set(++id, (msg) => (msg.error ? reject(new Error(`${method}: ${JSON.stringify(msg.error)}`)) : resolve(msg.result as T)));
			ws.send(JSON.stringify({ id, method, params }));
		});
	const js = async <T = unknown>(expression: string): Promise<T> =>
		(await send<{ result: { value: T } }>('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result.value;
	const waitFor = async (what: () => Promise<boolean>, ms: number, label: string) => {
		for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(100)) if (await what()) return;
		throw new Error(`timed out: ${label}`);
	};

	await send('Page.enable');
	await send('Network.enable');
	await send('Network.setCacheDisabled', { cacheDisabled: true });
	// the page's own policy stays on: what is looked at is what is served
	let prefs = { locale: 'fr', theme: 'light' };

	const load = async (url: string) => {
		events.length = 0;
		await send('Page.navigate', { url });
		await waitFor(async () => js<boolean>(`!!document.getElementById('landing-title') && document.fonts.status === 'loaded'`), 15_000, `the landing at ${url}`);
		await Bun.sleep(300);
	};

	for (const registration of ['open', 'invite'] as const) {
		const server = await clapier(registration);
		try {
			for (const [width, height, mobile] of [
				[390, 844, true],
				[1440, 900, false]
			] as const) {
				await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
				for (const locale of ['fr', 'en']) {
					for (const theme of ['light', 'dark']) {
						prefs = { locale, theme };
						// the person's choices, as the app keeps them, before the page reads them
						await send('Page.navigate', { url: `${server.origin}/health` });
						await js(`localStorage.setItem('clapier-locale', ${JSON.stringify(prefs.locale)}); localStorage.setItem('clapier-theme', ${JSON.stringify(prefs.theme)})`);
						await load(`${server.origin}/`);
						const name = `${registration}-${width}-${locale}-${theme}`;
						if (only && !only.test(name)) continue;
						const size = await send<{ cssContentSize: { width: number; height: number } }>('Page.getLayoutMetrics');
						const shot = await send<{ data: string }>('Page.captureScreenshot', {
							format: 'png',
							captureBeyondViewport: true,
							clip: { x: 0, y: 0, width, height: Math.ceil(size.cssContentSize.height), scale: 1 }
						});
						await Bun.write(join(out, `${name}.png`), Buffer.from(shot.data, 'base64'));
						// the first view, as it opens
						const fold = await send<{ data: string }>('Page.captureScreenshot', { format: 'png' });
						await Bun.write(join(out, `${name}-fold.png`), Buffer.from(fold.data, 'base64'));
						// each part, on its own
						for (const [part, selector] of [
							['does', '.band.raised'],
							['yours', '[aria-labelledby="yours-title"]'],
							['footer', '.foot']
						]) {
							const box = await js<{ y: number; height: number }>(`(() => { const r = document.querySelector('${selector}').getBoundingClientRect(); return { y: r.top + scrollY, height: r.height }; })()`);
							const pic = await send<{ data: string }>('Page.captureScreenshot', { format: 'png', captureBeyondViewport: true, clip: { x: 0, y: box.y, width, height: Math.ceil(box.height), scale: 1 } });
							await Bun.write(join(out, `${name}-${part}.png`), Buffer.from(pic.data, 'base64'));
						}
						if (registration === 'open' && width === 390 && locale === 'fr' && theme === 'light') {
							const got = events.filter((e) => e.method === 'Network.loadingFinished').reduce((n, e) => n + Number(e.params.encodedDataLength), 0);
							const urls = await js<string[]>(`performance.getEntriesByType('resource').map((r) => r.name.replace(location.origin, '') + ' ' + r.transferSize)`);
							console.log(`first visit: ${(got / 1024).toFixed(1)} KiB over the wire, ${urls.length + 1} requests\n  ${urls.join('\n  ')}`);
						}
						let verdict = 'shot';
						if (axe) {
							await js(axe);
							const found = await js<{ id: string; impact: string; nodes: number; help: string; targets: string[] }[]>(
								`axe.run(document, { runOnly: { type: 'tag', values: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa', 'best-practice'] } }).then((r) => r.violations.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.length, help: v.help, targets: v.nodes.slice(0, 3).map((n) => String(n.target)) })))`
							);
							verdict = found.length ? `axe: ${found.length} violation(s)` : 'axe: none';
							for (const v of found) console.log(`    ${v.impact} ${v.id} (${v.nodes}): ${v.help}\n      ${v.targets.join('\n      ')}`);
							if (found.length) failed = true;
						}
						console.log(`  ${name}: ${verdict}`);
					}
				}
			}
		} finally {
			server.stop();
		}
	}
	console.log(`screenshots in ${out}`);
} finally {
	browser.kill();
}
process.exit(failed ? 1 : 0);
