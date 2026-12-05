<script lang="ts">
	// What clapier is, for someone who does not know yet (landing.svelte.ts says where it shows):
	// the promise and the way in, how a rabbit wakes, what it does, whose it is, what is under it
	// for the curious, and who made it possible. The way in follows this clapier's doors (`GET
	// /api/session`): open, "Create my account"; by invitation, how to get one or run one's own.
	// The features it lists show as there, the others as coming. No picture but drawings: the
	// rabbit is RabbitAvatar at the door of its burrow, its ears moving through a few poses and
	// the burrow's rings breathing, all still for a reader who asked for less motion.
	import { m } from '#lib/paraglide/messages.js';
	import { locale } from '#lib/i18n.svelte.ts';
	import { landing } from '#lib/landing.svelte.ts';
	import { route, type Page } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import Icon from './Icon.svelte';
	import Scene, { type SceneName } from './Scene.svelte';
	import Signature from './Signature.svelte';
	import Stage from './Stage.svelte';

	const CLAPIER = 'https://github.com/synthe-se/clapier';
	const LAPIN = 'https://github.com/uplg/nabgcc';
	const PRIVACY = `${CLAPIER}/blob/main/docs/privacy.md`;
	const INSTALL = `${CLAPIER}#install`;
	const NABEMU = `${LAPIN}/tree/modern/tools/emu`;
	const THREATS = `${LAPIN}/blob/modern/docs/lapin-tls-audit.md`;
	const VIOLET = 'https://code.google.com/archive/p/nabaztag-source-code/';
	const NABGCC = 'https://github.com/RedoXyde/nabgcc';
	// our fixes there, by their author's name
	const WPA2 = `${NABGCC}/commits/wpa2`;
	// a project that takes them as they are, where it says so
	const TAKEN = 'https://github.com/ClaraVnk/nabaztag/commit/d84cc672b566631915530fe36e52409017b3c6fb';

	const c = $derived(who.clapier);
	const signedIn = $derived(who.state === 'signed_in');
	const open = $derived(c?.registration === 'open');
	const go = (e: MouseEvent, page: Page) => route.follow(e, page);

	const does: { scene: SceneName; title: () => string; body: () => string }[] = [
		{ scene: 'ears', title: m.landing_ears_title, body: m.landing_ears_body },
		{ scene: 'colours', title: m.landing_colours_title, body: m.landing_colours_body },
		{ scene: 'sounds', title: m.landing_sounds_title, body: m.landing_sounds_body },
		{ scene: 'dance', title: m.landing_dances_title, body: m.landing_dances_body },
		{ scene: 'update', title: m.landing_updates_title, body: m.landing_updates_body },
		{ scene: 'household', title: m.landing_household_title, body: m.landing_household_body }
	];
	// the features being finished: shown as coming until this clapier lists them
	const more: { key: string; scene: SceneName; label: () => string }[] = [
		{ key: 'sleep', scene: 'sleep', label: m.landing_sleep },
		{ key: 'weather', scene: 'weather', label: m.svc_weather_title },
		{ key: 'voice', scene: 'voice', label: m.landing_voice },
		{ key: 'pairing', scene: 'pairing', label: m.landing_pairing }
	];
	const has = $derived(new Set(c?.features ?? []));
	const allSoon = $derived(more.every((f) => !has.has(f.key)));

	// the rabbit, alive: its ears through a few poses (0..16 around the turn, 0 up), the brand's
	// first; still for a reader who asked for less motion
	const POSES: [number, number][] = [
		[0, 2],
		[0, 0],
		[1, 1],
		[0, 0],
		[16, 2],
		[2, 16],
		[0, 0]
	];
	let pose = $state(0);
	$effect(() => {
		const still = matchMedia('(prefers-reduced-motion: reduce)');
		let timer: ReturnType<typeof setInterval> | undefined;
		const run = () => {
			clearInterval(timer);
			pose = 0;
			if (!still.matches) timer = setInterval(() => (pose = (pose + 1) % POSES.length), 2400);
		};
		run();
		still.addEventListener('change', run);
		return () => {
			clearInterval(timer);
			still.removeEventListener('change', run);
		};
	});

	// the header says "Sign in" only once the hero's own way in has left the screen
	let cta = $state<HTMLElement>();
	$effect(() => {
		if (!cta) return;
		const seen = new IntersectionObserver(([e]) => (landing.heroInView = e.isIntersecting));
		seen.observe(cta);
		return () => {
			seen.disconnect();
			landing.heroInView = true;
		};
	});

	// the tab says what this page is, in the reader's language
	$effect(() => {
		void locale();
		const before = document.title;
		document.title = m.landing_doc_title();
		return () => (document.title = before);
	});
</script>

<div class="landing">
	<section class="hero" aria-labelledby="landing-title">
		<div class="wrap hero-inner">
			<div class="hero-text">
				<p class="eyebrow">{m.landing_eyebrow()}</p>
				<h1 id="landing-title">{m.landing_title()}</h1>
				<p class="lead">{m.landing_lead()}</p>
				<div class="cta" bind:this={cta}>
					{#if signedIn}
						<a class="btn big on-brand" href="/" onclick={(e) => go(e, 'burrow')}><Icon name="rabbit" />{m.landing_mine()}</a>
					{:else if open}
						<a class="btn big on-brand" href="/register" onclick={(e) => go(e, 'register')}>{m.landing_create()}</a>
						<a class="btn big on-brand-ghost" href="/signin" onclick={(e) => go(e, 'signin')}>{m.door_signin_go()}</a>
					{:else}
						<a class="btn big on-brand" href="/signin" onclick={(e) => go(e, 'signin')}>{m.door_signin_go()}</a>
					{/if}
				</div>
				{#if !signedIn && !open && c?.hosted}
					<p class="invite">{m.landing_invite()} <a href={INSTALL}>{m.landing_invite_own()}</a>.</p>
				{/if}
			</div>
			<!-- the brand mark, large: the rabbit at the door of its burrow, on the band's floor -->
			<div class="stage"><Stage ears={POSES[pose]} /></div>
		</div>
	</section>

	<section class="band" aria-labelledby="steps-title">
		<div class="wrap">
			<h2 id="steps-title">{m.landing_steps_title()}</h2>
			<ol class="steps">
				<li>
					<span class="num" aria-hidden="true">1</span>
					<h3>{m.landing_step1_title()}</h3>
					<p>{m.landing_step1_body()}</p>
				</li>
				<li>
					<span class="num" aria-hidden="true">2</span>
					<h3>{m.landing_step2_title()}</h3>
					<p>{m.landing_step2_body()}</p>
				</li>
				<li>
					<span class="num" aria-hidden="true">3</span>
					<h3>{m.landing_step3_title()}</h3>
					<p>{m.landing_step3_body()}</p>
				</li>
			</ol>
		</div>
	</section>

	<section class="band raised" aria-labelledby="does-title">
		<div class="wrap">
			<div class="head">
				<h2 id="does-title">{m.landing_does_title()}</h2>
				<p class="sub">{m.landing_does_lead()}</p>
			</div>
			<ul class="grid">
				{#each does as f (f.scene)}
					<li class="feature">
						<div class="window"><Scene name={f.scene} /></div>
						<h3>{f.title()}</h3>
						<p>{f.body()}</p>
					</li>
				{/each}
			</ul>
			<div class="more">
				<h3 class="more-title">{allSoon ? m.landing_soon() : m.landing_also()}</h3>
				<ul>
					{#each more as f (f.key)}
						<li>
							<div class="window small"><Scene name={f.scene} /></div>
							<span>{f.label()}</span>
							{#if !allSoon && !has.has(f.key)}<span class="chip">{m.landing_soon()}</span>{/if}
						</li>
					{/each}
				</ul>
			</div>
		</div>
	</section>

	<section class="band" aria-labelledby="yours-title">
		<div class="wrap">
			<h2 id="yours-title">{m.landing_yours_title()}</h2>
			<ul class="grid points">
				<li class="point">
					<h3>{m.landing_own_title()}</h3>
					<p>{m.landing_own_body()}</p>
				</li>
				<li class="point">
					<h3>{m.landing_leave_title()}</h3>
					<p>{m.landing_leave_body()}</p>
					<p class="more-link"><a href={PRIVACY}>{m.landing_privacy_link()}</a></p>
				</li>
				<li class="point">
					<h3>{m.landing_open_title()}</h3>
					<p>{m.landing_open_body()}</p>
					<p class="more-link"><a href={INSTALL}>{m.landing_install_link()}</a></p>
				</li>
			</ul>
		</div>
	</section>

	<section class="band curious" aria-labelledby="curious-title">
		<div class="wrap">
			<div class="head">
				<h2 id="curious-title">{m.landing_curious_title()}</h2>
				<p class="sub">{m.landing_curious_lead()}</p>
			</div>
			<dl class="facts">
				<div>
					<dt>lapin</dt>
					<dd>{m.landing_lapin_body()}</dd>
				</div>
				<div>
					<dt>nabemu</dt>
					<dd>{m.landing_nabemu_body()} <a href={NABEMU}>tools/emu</a></dd>
				</div>
				<div>
					<dt>TLS 1.3</dt>
					<dd>{m.landing_tls_body()}</dd>
				</div>
				<div>
					<dt>{m.landing_signed_title()}</dt>
					<dd>{m.landing_signed_body()}</dd>
				</div>
				<div>
					<dt>{m.landing_rescue_title()}</dt>
					<dd>{m.landing_rescue_body()}</dd>
				</div>
				<div>
					<dt>{m.landing_wifi_title()}</dt>
					<dd>{m.landing_wifi_body()} <a href={WPA2}>{m.landing_thanks_wpa2()}</a></dd>
					<dd>{m.landing_wifi_others()} <a href={TAKEN}>ClaraVnk/nabaztag</a></dd>
				</div>
			</dl>
			<p class="audit">{m.landing_audit()} <a href={THREATS}>{m.landing_threat_link()}</a></p>
			<ul class="repos">
				<li>
					<a href={CLAPIER}>
						<span class="repo-name">clapier</span>
						<span class="repo-what">{m.landing_repo_clapier()}</span>
						<span class="repo-at mono">github.com/synthe-se/clapier</span>
					</a>
				</li>
				<li>
					<a href={LAPIN}>
						<span class="repo-name">lapin</span>
						<span class="repo-what">{m.landing_repo_lapin()}</span>
						<span class="repo-at mono">github.com/uplg/nabgcc</span>
					</a>
				</li>
			</ul>
		</div>
	</section>

	<section class="band thanks" aria-labelledby="thanks-title">
		<div class="wrap thanks-inner">
			<h2 id="thanks-title">{m.landing_thanks_title()}</h2>
			<p>{m.landing_thanks_violet()} {m.landing_thanks_nabgcc()}</p>
			<ul class="thanks-links">
				<li><a href={VIOLET}>{m.landing_violet_sources()}</a></li>
				<li><a href={NABGCC}>RedoXyde/nabgcc</a></li>
				<li><a href={WPA2}>{m.landing_thanks_wpa2()}</a></li>
			</ul>
		</div>
	</section>

	<footer class="foot">
		<div class="wrap foot-inner">
			<div class="foot-row">
				<p class="foot-brand"><img src="{import.meta.env.BASE_URL}brand.svg" alt="" width="24" height="24" /><span class="name">{m.brand_name()}</span></p>
				<nav aria-label={m.landing_footer_nav()}>
					<ul>
						<li><a href={CLAPIER}>{m.landing_source()}</a></li>
						<li><a href={LAPIN}>lapin</a></li>
						<li><a href={PRIVACY}>{m.landing_privacy()}</a></li>
					</ul>
				</nav>
			</div>
			<div class="foot-row quiet">
				<p class="foot-licence">{m.landing_licence()}</p>
				<Signature />
			</div>
		</div>
	</footer>
</div>

<style>
	/* a reading width of its own, wider than the app's measure, on the page's margins */
	.wrap { width: 100%; max-width: calc(72rem + 2 * var(--page-margin)); margin-inline: auto; padding-inline: var(--page-margin); }
	/* the bands' breath: 64 px on a phone, 96 px from a tablet up (the 4 px scale) */
	.landing { --band-y: calc(var(--s-7) + var(--s-4)); }
	@media (min-width: 840px) { .landing { --band-y: calc(2 * var(--s-7)); } }

	.landing h2 { font: 500 clamp(1.75rem, 1.35rem + 1.6vw, 2.5rem) / 1.15 var(--font-display); letter-spacing: -0.015em; text-wrap: balance; }
	.landing h3 { font: var(--t-group); text-wrap: balance; }
	.landing p { margin: 0; }
	.landing :is(p, li, dd) { text-wrap: pretty; }
	.landing ul, .landing ol { list-style: none; margin: 0; padding: 0; }
	.head { display: grid; gap: var(--s-2); }
	.sub { color: var(--ink-muted); font-size: 1.0625rem; }

	/* ── the promise, on the brand's violet (the same in both themes) ── */
	.hero { background: var(--brand); color: var(--on-brand); overflow: hidden; }
	.hero-inner { display: grid; gap: var(--s-6); padding-top: var(--s-7); }
	.hero-text { display: grid; gap: var(--s-4); align-content: center; }
	.hero .eyebrow { color: var(--raw-violet-wash); }
	.hero h1 { font: 500 clamp(2.375rem, 1.5rem + 3.6vw, 4.25rem) / 1.04 var(--font-display); letter-spacing: -0.02em; text-wrap: balance; }
	.lead { font-size: 1.125rem; line-height: 1.6; color: var(--raw-violet-wash); max-width: 34rem; }
	.cta { display: flex; flex-wrap: wrap; gap: var(--s-3); margin-top: var(--s-2); }
	.cta .btn { flex: 1 1 auto; }
	@media (min-width: 600px) { .cta .btn { flex: 0 0 auto; } }
	.btn.on-brand { background: var(--raw-cloud); border-color: var(--raw-cloud); color: var(--raw-violet); }
	.btn.on-brand:hover { background: #fff; }
	.btn.on-brand-ghost { background: transparent; border-color: rgb(242 240 234 / 55%); color: var(--on-brand); }
	.btn.on-brand-ghost:hover { border-color: var(--raw-cloud); background: rgb(255 255 255 / 8%); }
	.invite { font: var(--t-secondary); color: var(--raw-violet-wash); max-width: 30rem; }
	.hero a:not(.btn) { color: var(--on-brand); }
	/* the accent is the band itself: focus shows in the band's light */
	.hero :focus-visible { outline-color: var(--raw-cloud); }

	.stage { justify-self: center; width: min(100%, 26rem); }

	@media (min-width: 840px) {
		.hero-inner { grid-template-columns: minmax(0, 1.1fr) minmax(0, 0.9fr); gap: var(--s-6); padding-top: var(--band-y); }
		.hero-text { padding-bottom: var(--band-y); }
		.stage { align-self: end; width: min(100%, 34rem); }
	}

	/* ── bands ── */
	.band { padding-block: var(--band-y); }
	.band .wrap { display: grid; gap: var(--s-6); }
	.band.raised { background: var(--ground-raised); }

	/* a path of three stations: each number in its disc, a dotted line to the next (down the
	   side on a phone, across from a tablet up) */
	.steps { --disc: 3.5rem; display: grid; gap: var(--s-6); }
	.steps li { position: relative; display: grid; grid-template-columns: var(--disc) minmax(0, 1fr); gap: var(--s-1) var(--s-4); align-content: start; }
	.num {
		grid-row: 1 / span 2; display: grid; place-items: center; width: var(--disc); height: var(--disc); border-radius: var(--radius-pill);
		background: var(--accent-wash); color: var(--accent); font: 500 1.625rem/1 var(--font-display); font-variant-numeric: lining-nums;
	}
	.steps h3 { align-self: end; }
	.steps li:not(:last-child)::before {
		content: ''; position: absolute; left: calc(var(--disc) / 2); top: calc(var(--disc) + var(--s-2)); bottom: calc(-1 * var(--s-6) + var(--s-2));
		border-left: 2px dotted var(--accent-soft);
	}
	.steps p, .feature p, .point p { color: var(--ink-muted); }
	@media (min-width: 840px) {
		.steps { grid-template-columns: repeat(3, minmax(0, 1fr)); }
		.steps li { grid-template-columns: none; gap: var(--s-2); }
		.num { grid-row: auto; margin-bottom: var(--s-3); }
		.steps li:not(:last-child)::before {
			left: calc(var(--disc) + var(--s-3)); right: calc(-1 * var(--s-6) + var(--s-3)); top: calc(var(--disc) / 2); bottom: auto;
			border-left: 0; border-top: 2px dotted var(--accent-soft);
		}
	}

	.grid { display: grid; gap: var(--s-4); }
	@media (min-width: 600px) { .grid { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--s-5); } }
	@media (min-width: 1024px) { .grid { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
	.feature { display: grid; gap: var(--s-2); align-content: start; padding: var(--s-3) var(--s-3) var(--s-5); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-xl); }
	.feature > :not(.window) { margin-inline: var(--s-2); }
	/* a picture's window: the brand's violet, the rabbit on its floor */
	.window { display: block; height: 128px; padding: var(--s-3) var(--s-4) 0; margin-bottom: var(--s-3); background: var(--brand); border-radius: var(--radius-l); overflow: hidden; }
	@media (min-width: 1024px) { .window { height: 152px; } }

	.more { display: grid; gap: var(--s-4); padding: var(--s-5); border: 1px dashed var(--ink-muted); border-radius: var(--radius-xl); }
	.more-title { font: var(--t-meta) !important; letter-spacing: 0.06em; text-transform: uppercase; color: var(--ink-muted); }
	.more ul { display: grid; gap: var(--s-3); }
	@media (min-width: 840px) { .more ul { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--s-3) var(--s-6); } }
	.more li { display: flex; align-items: center; gap: var(--s-4); }
	.window.small { flex: none; width: 112px; height: 68px; margin: 0; padding: var(--s-2) var(--s-2) 0; border-radius: var(--radius-m); }
	.more .chip { margin-left: auto; flex: none; }

	.points { gap: var(--s-6) var(--s-5); }
	/* words alone, as a page of a book: a hairline, the title, the text */
	.point { display: grid; gap: var(--s-2); align-content: start; padding-top: var(--s-4); border-top: 1px solid var(--line); }
	.more-link { margin-top: var(--s-1) !important; }

	/* ── for the curious: on ink in light, deeper than the night in dark ── */
	.curious { background: light-dark(var(--raw-ink), #0f1318); color: var(--raw-paper-dark); }
	.curious .sub { color: var(--raw-muted-dark); }
	.curious a { color: var(--raw-violet-bright); }
	.curious :focus-visible { outline-color: var(--raw-violet-bright); }
	.facts { display: grid; gap: var(--s-5); margin: 0; }
	@media (min-width: 840px) { .facts { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--s-6); } }
	.facts div { display: grid; gap: var(--s-2); align-content: start; padding-left: var(--s-4); border-left: 2px solid var(--raw-violet-dim); }
	.facts dt { font: var(--t-group); color: #fff; }
	.facts dd { margin: 0; color: var(--raw-muted-dark); }
	.audit { color: var(--raw-muted-dark); }
	.repos { display: grid; gap: var(--s-4); }
	@media (min-width: 840px) { .repos { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: var(--s-5); } }
	.repos a {
		display: grid; gap: var(--s-1); padding: var(--s-4) var(--s-5); border: 1px solid rgb(255 255 255 / 14%); border-radius: var(--radius-xl);
		text-decoration: none; color: var(--raw-paper-dark); background: rgb(255 255 255 / 4%);
	}
	.repos a:hover { border-color: var(--raw-violet-bright); }
	.repo-name { font: 500 1.375rem/1.2 var(--font-display); color: #fff; }
	.repo-at { color: var(--raw-violet-bright); overflow-wrap: anywhere; }

	.thanks-inner { max-width: calc(40rem + 2 * var(--page-margin)); text-align: center; justify-items: center; gap: var(--s-4) !important; }
	.thanks p { color: var(--ink-muted); }
	.thanks-links { display: flex; flex-wrap: wrap; justify-content: center; gap: var(--s-1) var(--s-5); }
	.thanks-links a { display: inline-flex; align-items: center; min-height: var(--control-h-xs); }

	.foot { border-top: 1px solid var(--line); padding-block: var(--s-6) var(--s-5); }
	.foot-inner { display: grid; gap: var(--s-4); }
	.foot-row { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--s-2) var(--s-5); }
	.foot-row.quiet { padding-top: var(--s-4); border-top: 1px solid var(--line); }
	.foot-brand { display: inline-flex; align-items: center; gap: var(--s-2); }
	.foot-brand .name { font-family: var(--font-brand); font-size: 1.2rem; line-height: 1; padding-top: 0.3em; }
	.foot-licence { color: var(--ink-muted); font: var(--t-secondary); }
	.foot nav ul { display: flex; flex-wrap: wrap; gap: var(--s-1) var(--s-4); }
	.foot nav a { display: inline-flex; align-items: center; min-height: var(--control-h-xs); font: var(--t-secondary); }
</style>
