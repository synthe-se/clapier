<script lang="ts">
	// What a rabbit does by itself (crates/clapier/src/services): it sleeps at night, shows the
	// weather on its belly, says the hour, says what is typed. Each service says what it does in
	// a sentence, then its settings, on or off, and a way to try it now. What needs the voice is
	// absent when the burrow has none; the weather, when the burrow does not fetch it.
	import { onMount } from 'svelte';
	import { m } from '#lib/paraglide/messages.js';
	import { api, type Found, type Lang, type Place, type Services, type Sky, type Week } from '#lib/api.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { locale, localeName } from '#lib/i18n.svelte.ts';
	import { deviceZone, isHour, moment, sameEveryDay, sameWeek, weekOk, withHour, zones } from '#lib/services.ts';
	import Icon from './Icon.svelte';
	import Select from './Select.svelte';

	interface Props {
		mac: string;
		/** The rabbit's name as the tile says it. */
		name: string;
	}
	let { mac, name }: Props = $props();
	const id = $props.id();

	let s = $state<Services | null>(null);
	let busy = $state<string | null>(null);
	// drafts: what the person is changing, kept apart from what the burrow said
	let week = $state<Week | null>(null);
	let zone = $state('');
	let lang = $state<Lang>('fr');
	let whereOpen = $state(false);
	let query = $state('');
	let found = $state<Found[] | null>(null);
	let place = $state<Place | null>(null);
	let speakAt = $state('');
	let text = $state('');

	async function refresh() {
		const fresh = await api.services(mac);
		s = fresh;
		return fresh;
	}

	onMount(async () => {
		try {
			let fresh = await refresh();
			// never told where it lives: this device's zone, the person's language
			if (!fresh.clock_set) {
				await api.setClock(mac, deviceZone(), locale() === 'en' ? 'en' : 'fr');
				fresh = await refresh();
			}
			week = { days: fresh.sleep.settings.days.map((d) => ({ ...d })) };
			zone = fresh.tz;
			lang = fresh.lang;
			place = fresh.weather.settings?.place ?? null;
			speakAt = fresh.weather.settings?.speak_at ?? '';
		} catch (e) {
			ui.fail(e);
		}
	});

	async function act(key: string, run: () => Promise<string>) {
		busy = key;
		try {
			const said = await run();
			await refresh();
			ui.toast(said);
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = null;
		}
	}

	const speaks = $derived(!!s && s.voice.includes(s.lang));
	const when = (at: number) => (s ? moment(at, s.tz, locale()) : '');
	const condition = $derived.by(() => {
		if (!s) return '';
		const until = s.hold?.until ?? (s.hold ? null : s.next?.at ?? null);
		if (s.asleep) return until ? m.svc_asleep_until({ name, at: when(until) }) : m.svc_asleep({ name });
		return until ? m.svc_awake_until({ name, at: when(until) }) : m.svc_awake({ name });
	});

	// ── where it lives, what it speaks ──
	const allZones = zones();
	const langOptions = (['fr', 'en'] as const).map((l) => ({ value: l, label: localeName(l) }));
	const saveWhere = (e: SubmitEvent) => {
		e.preventDefault();
		return act('where', async () => {
			await api.setClock(mac, zone.trim(), lang);
			whereOpen = false;
			return m.svc_where_saved();
		});
	};

	// ── sleep ──
	// Monday first, in the person's language (2026-12-07 is a Monday)
	const weekdays = Array.from({ length: 7 }, (_, i) =>
		new Intl.DateTimeFormat(locale(), { weekday: 'long', timeZone: 'UTC' }).format(new Date(Date.UTC(2026, 11, 7 + i)))
	);
	const weekChanged = $derived(!!s && !!week && !sameWeek(week, s.sleep.settings));
	const keepWeek = (enabled: boolean) =>
		week &&
		weekOk(week) &&
		act('sleep', async () => {
			await api.setService(mac, 'sleep', enabled, week);
			return m.svc_kept({ name });
		});
	const sleepNow = (asleep: boolean) =>
		act('sleep-now', async () => {
			await api.sleep(mac, asleep);
			return asleep ? m.svc_slept({ name }) : m.svc_woke({ name });
		});

	// ── weather ──
	const SKY: Record<Sky, () => string> = {
		sun: m.svc_sky_sun,
		clouds: m.svc_sky_clouds,
		fog: m.svc_sky_fog,
		rain: m.svc_sky_rain,
		snow: m.svc_sky_snow,
		storm: m.svc_sky_storm
	};
	const search = (e: SubmitEvent) => {
		e.preventDefault();
		busy = 'places';
		api
			.places(query.trim(), locale() === 'en' ? 'en' : 'fr')
			.then((r) => (found = r))
			.catch((err) => ui.fail(err))
			.finally(() => (busy = null));
	};
	const choose = (f: Found) => {
		place = { name: f.name, lat: f.lat, lon: f.lon };
		found = null;
		query = '';
	};
	const weatherSettings = () => (place ? { place, ...(speakAt && isHour(speakAt) ? { speak_at: speakAt } : {}) } : null);
	const keepWeather = (enabled: boolean) => {
		const settings = weatherSettings();
		if (!settings) return ui.toast(m.svc_place_needed(), true);
		return act('weather', async () => {
			await api.setService(mac, 'weather', enabled, settings);
			return m.svc_kept({ name });
		});
	};
	const weatherChanged = $derived(
		!!s && (place?.name !== s.weather.settings?.place.name || place?.lat !== s.weather.settings?.place.lat || (speakAt || undefined) !== s.weather.settings?.speak_at)
	);
	const tryWeather = () => {
		const settings = weatherSettings();
		if (!settings) return ui.toast(m.svc_place_needed(), true);
		return act('weather-try', async () => {
			const r = await api.tryService(mac, 'weather', settings);
			return m.svc_tried_weather({ name, sky: r.sky ? SKY[r.sky]() : '' });
		});
	};

	// ── the talking clock, and what is typed ──
	const keepClock = (enabled: boolean) =>
		act('clock', async () => {
			await api.setService(mac, 'clock', enabled);
			return m.svc_kept({ name });
		});
	const tryClock = () =>
		act('clock-try', async () => {
			await api.tryService(mac, 'clock');
			return m.svc_clock_tried({ name });
		});
	const say = (e: SubmitEvent) => {
		e.preventDefault();
		return act('say', async () => {
			await api.say(mac, text);
			text = '';
			return m.svc_said({ name });
		});
	};
	const SAY_MAX = 200;
</script>

{#if !s || !week}
	<p class="hint" role="status">{m.svc_loading()}</p>
{:else}
	<div class="services">
		<!-- now: asleep or awake, and the hand on it -->
		<div class="now">
			<p class="state" role="status"><Icon name="sun-moon" size={16} />{condition}</p>
			{#if s.asleep}
				<button class="btn" disabled={busy !== null} onclick={() => sleepNow(false)}><Icon name="sun-moon" busy={busy === 'sleep-now'} />{m.svc_wake_now()}</button>
			{:else}
				<button class="btn" disabled={busy !== null} onclick={() => sleepNow(true)}><Icon name="sun-moon" busy={busy === 'sleep-now'} />{m.svc_sleep_now()}</button>
			{/if}
		</div>

		<!-- where it lives, what it speaks -->
		<div class="where">
			<p class="hint">{m.svc_where({ name, zone: s.tz, language: localeName(s.lang) })}</p>
			{#if !whereOpen}
				<button class="link-btn" onclick={() => (whereOpen = true)}>{m.svc_where_change()}</button>
			{/if}
		</div>
		{#if whereOpen}
			<form class="where-form" onsubmit={saveWhere}>
				<div class="field">
					<label for="{id}-zone">{m.svc_zone()}</label>
					<input id="{id}-zone" bind:value={zone} list="{id}-zones" autocomplete="off" spellcheck="false" aria-describedby="{id}-zone-help" />
					<datalist id="{id}-zones">
						{#each allZones as z (z)}<option value={z}></option>{/each}
					</datalist>
					<span class="help" id="{id}-zone-help">{m.svc_zone_help()}</span>
				</div>
				<Select label={m.svc_language()} value={lang} options={langOptions} onchange={(v) => (lang = v)} />
				<div class="actions end">
					<button type="button" class="btn ghost" onclick={() => (whereOpen = false)}>{m.cancel()}</button>
					<button class="btn primary" disabled={busy !== null || !zone.trim()}><Icon name="check" busy={busy === 'where'} />{m.svc_keep()}</button>
				</div>
			</form>
		{/if}

		<!-- sleep at night -->
		<section class="service" aria-labelledby="{id}-sleep">
			<div class="service-head">
				<h5 id="{id}-sleep">{m.svc_sleep_title()}</h5>
				<label class="switch">
					<input type="checkbox" role="switch" checked={s.sleep.enabled} disabled={busy !== null || !weekOk(week)} onchange={(e) => keepWeek(e.currentTarget.checked)} />
					<span>{m.svc_on()}</span>
				</label>
			</div>
			<p class="hint">{m.svc_sleep_what()}</p>
			<div class="days" role="group" aria-labelledby="{id}-sleep" aria-describedby="{id}-hours-help">
				{#each weekdays as day, i (day)}
					<div class="day">
						<span class="day-name">{day}</span>
						<label class="hour">
							<span class="hour-label">{m.svc_wake_at()}</span>
							<input type="time" value={week.days[i].wake} aria-label="{day}, {m.svc_wake_at()}" onchange={(e) => week && (week = withHour(week, i, 'wake', e.currentTarget.value))} />
						</label>
						<label class="hour">
							<span class="hour-label">{m.svc_sleep_at()}</span>
							<input type="time" value={week.days[i].sleep} aria-label="{day}, {m.svc_sleep_at()}" onchange={(e) => week && (week = withHour(week, i, 'sleep', e.currentTarget.value))} />
						</label>
					</div>
				{/each}
			</div>
			<p class="hint" id="{id}-hours-help">{m.svc_hours_help()}</p>
			<div class="actions">
				<button class="btn ghost" disabled={busy !== null} onclick={() => week && (week = sameEveryDay(week, 0))}>{m.svc_same_days()}</button>
				<span class="grow"></span>
				{#if weekChanged}
					<button class="btn primary" disabled={busy !== null || !weekOk(week)} onclick={() => keepWeek(s?.sleep.enabled ?? true)}>
						<Icon name="check" busy={busy === 'sleep'} />{m.svc_keep()}
					</button>
				{/if}
			</div>
		</section>

		<!-- the weather on its belly -->
		{#if s.weather_ready}
			<section class="service" aria-labelledby="{id}-weather">
				<div class="service-head">
					<h5 id="{id}-weather">{m.svc_weather_title()}</h5>
					<label class="switch">
						<input type="checkbox" role="switch" checked={s.weather.enabled} disabled={busy !== null || !place} onchange={(e) => keepWeather(e.currentTarget.checked)} />
						<span>{m.svc_on()}</span>
					</label>
				</div>
				<p class="hint">{m.svc_weather_what()}</p>
				{#if s.report?.now && s.weather.settings}
					<p class="report">{m.svc_weather_now({ place: s.weather.settings.place.name, sky: SKY[s.report.now.sky](), degrees: Math.round(s.report.now.celsius) })}</p>
				{/if}
				{#if s.report?.failed}
					<p class="report warn-text" role="status">{m.svc_weather_late({ name })}</p>
				{/if}
				<form class="inline" onsubmit={search}>
					<div class="field">
						<label for="{id}-place">{m.svc_place()}</label>
						<input id="{id}-place" bind:value={query} minlength="2" maxlength="80" autocomplete="off" />
					</div>
					<button class="btn" disabled={busy !== null || query.trim().length < 2}><Icon name="globe" busy={busy === 'places'} />{m.svc_place_search()}</button>
				</form>
				{#if found}
					{#if found.length}
						<ul class="found">
							{#each found as f (`${f.lat},${f.lon}`)}
								<li>
									<button class="pill-btn" onclick={() => choose(f)}>{f.name}{#if f.region}<span class="muted">, {f.region}</span>{/if}</button>
								</li>
							{/each}
						</ul>
					{:else}
						<p class="hint" role="status">{m.svc_place_none()}</p>
					{/if}
				{/if}
				{#if place}<p class="hint">{m.svc_place_chosen({ place: place.name })}</p>{/if}
				{#if speaks}
					<div class="field narrow">
						<label for="{id}-speak">{m.svc_speak_at()}</label>
						<input id="{id}-speak" type="time" bind:value={speakAt} aria-describedby="{id}-speak-help" />
						<span class="help" id="{id}-speak-help">{m.svc_speak_help()}</span>
					</div>
				{/if}
				<div class="actions">
					<button class="btn" disabled={busy !== null || !place || s.asleep} onclick={tryWeather}><Icon name="play" busy={busy === 'weather-try'} />{m.svc_try()}</button>
					<span class="grow"></span>
					{#if weatherChanged && place}
						<button class="btn primary" disabled={busy !== null} onclick={() => keepWeather(s?.weather.enabled ?? true)}>
							<Icon name="check" busy={busy === 'weather'} />{m.svc_keep()}
						</button>
					{/if}
				</div>
				<p class="credit"><a href="https://open-meteo.com/" target="_blank" rel="noopener noreferrer">{m.svc_weather_credit()}</a></p>
			</section>
		{/if}

		<!-- what needs the voice -->
		{#if speaks}
			<section class="service" aria-labelledby="{id}-clock">
				<div class="service-head">
					<h5 id="{id}-clock">{m.svc_clock_title()}</h5>
					<label class="switch">
						<input type="checkbox" role="switch" checked={s.clock.enabled} disabled={busy !== null} onchange={(e) => keepClock(e.currentTarget.checked)} />
						<span>{m.svc_on()}</span>
					</label>
				</div>
				<p class="hint">{m.svc_clock_what()}</p>
				<div class="actions">
					<button class="btn" disabled={busy !== null || s.asleep} onclick={tryClock}><Icon name="play" busy={busy === 'clock-try'} />{m.svc_try()}</button>
				</div>
			</section>

			<section class="service" aria-labelledby="{id}-say">
				<h5 id="{id}-say">{m.svc_say_title()}</h5>
				<p class="hint">{m.svc_say_what({ name })}</p>
				<form class="say" onsubmit={say}>
					<div class="field">
						<label for="{id}-text">{m.svc_say_label()}</label>
						<textarea id="{id}-text" bind:value={text} maxlength={SAY_MAX} rows="2" aria-describedby="{id}-count"></textarea>
						<span class="help" id="{id}-count">{m.svc_say_count({ count: text.length, max: SAY_MAX })}</span>
					</div>
					<div class="actions end">
						<button class="btn primary" disabled={busy !== null || !text.trim() || s.asleep}><Icon name="volume-2" busy={busy === 'say'} />{m.svc_say_go()}</button>
					</div>
				</form>
				{#if s.asleep}<p class="hint">{m.svc_quiet_asleep()}</p>{/if}
			</section>

			<div class="credits">
				{#each s.credits as c (c.voice)}
					<p class="credit">
						{#if c.from && c.licence}
							{#if c.link}<a href={c.link} target="_blank" rel="noopener noreferrer">{m.svc_voice_credit({ language: localeName(c.lang), from: c.from, licence: c.licence })}</a>
							{:else}{m.svc_voice_credit({ language: localeName(c.lang), from: c.from, licence: c.licence })}{/if}
						{:else}
							{m.svc_voice_unknown({ language: localeName(c.lang), voice: c.voice })}
						{/if}
					</p>
				{/each}
			</div>
		{/if}
	</div>
{/if}

<style>
	.services { display: grid; gap: var(--s-4); }
	.now { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: var(--s-2); }
	.state { margin: 0; display: inline-flex; align-items: center; gap: var(--s-2); font: var(--t-label); }
	.where { display: flex; flex-wrap: wrap; align-items: baseline; gap: var(--s-2); }
	.where-form { display: grid; gap: var(--s-3); padding: var(--s-3); border-radius: var(--radius-l); background: var(--ground-raised); }
	.service { display: grid; gap: var(--s-2); padding-top: var(--s-3); border-top: 1px solid var(--line); }
	.service-head { display: flex; align-items: center; justify-content: space-between; gap: var(--s-2); }
	h5 { margin: 0; font: var(--t-label); }
	/* on/off: a native checkbox in the role of a switch, its label beside it, a 44 px target */
	.switch { display: inline-flex; align-items: center; gap: var(--s-2); min-height: var(--control-h); cursor: pointer; font: var(--t-secondary); }
	.switch input { width: 1.25rem; height: 1.25rem; accent-color: var(--accent); cursor: pointer; }
	.days { display: grid; gap: var(--s-1); }
	/* a day per row: its name, then its two hours; on a narrow phone the hours go under the name */
	.day { display: grid; grid-template-columns: minmax(6rem, 1fr) auto auto; align-items: center; gap: var(--s-2); }
	.day-name { font: var(--t-secondary); text-transform: capitalize; }
	.hour { display: inline-flex; align-items: center; gap: var(--s-1); }
	.hour-label { font: var(--t-meta); color: var(--ink-muted); }
	.hour input { min-width: 0; }
	@media (max-width: 420px) {
		.day { grid-template-columns: 1fr 1fr; }
		.day-name { grid-column: 1 / -1; font-weight: 600; }
	}
	.report { margin: 0; font: var(--t-body); }
	.inline { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--s-2); align-items: end; }
	.inline .btn { min-height: var(--control-h); }
	.found { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: var(--s-2); }
	.narrow { max-width: 16rem; justify-self: start; width: 100%; }
	.actions .grow { flex: 1; }
	.say textarea { min-height: calc(2 * var(--control-h)); }
	.credits { display: grid; gap: var(--s-1); }
	.credit { margin: 0; font: var(--t-meta); color: var(--ink-muted); overflow-wrap: anywhere; }
	.credit a { color: inherit; }
</style>
