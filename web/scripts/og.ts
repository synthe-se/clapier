// `bun scripts/og.ts`: the picture a shared link to clapier shows (Open Graph, 1200 × 630), drawn
// in og/og.svg, rendered by headless Chrome with the app's own fonts to public/og.png. Run it
// after changing the drawing: the PNG is kept in the repository, so a build needs no Chrome.

import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const web = new URL('../', import.meta.url).pathname;
const chrome =
	process.env.CHROME ??
	['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/google-chrome', '/usr/bin/chromium'].find((p) => Bun.file(p).size > 0);
if (!chrome) throw new Error('no Chrome found: set CHROME');

const font = (family: string, file: string, weight = '400') =>
	`@font-face { font-family: '${family}'; font-weight: ${weight}; src: url(data:font/woff2;base64,${readFileSync(join(web, file)).toString('base64')}) format('woff2'); }`;
const page = `<!doctype html><meta charset="utf-8"><style>
${font('Fraunces Variable', 'node_modules/@fontsource-variable/fraunces/files/fraunces-latin-wght-normal.woff2', '100 900')}
${font('Cal Sans', 'src/fonts/CalSansVF.woff2', '400 700')}
${font('Borel Display', 'src/fonts/BorelDisplay-Regular.woff2')}
html, body { margin: 0; } svg { display: block; }
</style>${readFileSync(join(web, 'og/og.svg'), 'utf8')}`;

const work = mkdtempSync(join(tmpdir(), 'og-'));
await Bun.write(join(work, 'og.html'), page);
const out = join(web, 'public/og.png');
const run = Bun.spawnSync([
	chrome,
	'--headless=new',
	'--hide-scrollbars',
	'--force-device-scale-factor=1',
	'--window-size=1200,630',
	'--virtual-time-budget=5000',
	`--user-data-dir=${join(work, 'chrome')}`,
	`--screenshot=${out}`,
	`file://${join(work, 'og.html')}`
]);
if (run.exitCode !== 0) throw new Error(`chrome: ${run.stderr.toString()}`);
console.log(`og: ${out}, ${Bun.file(out).size} bytes`);
