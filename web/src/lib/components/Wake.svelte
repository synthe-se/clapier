<script lang="ts">
	// "Wake a rabbit": six numbered steps, one action and one status line each, from a rabbit on
	// any firmware to a rabbit at home in this burrow. The phone leaves the home Wi-Fi for the
	// rabbit's halfway through: everything the steps need is taken into the page first, and the
	// flow survives a reload (wake.svelte.ts). At the end, the rabbit it brought in becomes the
	// person's once they prove it is at hand (Claim.svelte), then gets a name.
	import { m } from '#lib/paraglide/messages.js';
	import { api } from '#lib/api.ts';
	import { bytes, duration } from '#lib/i18n.svelte.ts';
	import { AWAKE_S, mac as formatMac } from '#lib/format.ts';
	import { live } from '#lib/live.svelte.ts';
	import { keepOffline } from '#lib/offline.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { FLASH_S, wake } from '#lib/wake.svelte.ts';
	import { claimField, keysToSend, newcomer, serverField, serverOk, setupFields, setupUrl, STEPS, wifiProblems, type Security, type Step, type WifiProblem } from '#lib/wake.ts';
	import Claim from './Claim.svelte';
	import Icon from './Icon.svelte';
	import RabbitAvatar from './RabbitAvatar.svelte';

	const s = $derived(wake.s);
	const at = $derived(STEPS.indexOf(s.step));
	const version = $derived(s.image?.version ?? null);

	$effect(() => {
		void wake.start();
		void keepOffline();
	});

	$effect(() => {
		document.title = `${m.wake_title()} · ${m.brand_name()}`;
		return () => (document.title = m.brand_name());
	});

	// ── a new step: its title takes the focus and is said once ──
	const TITLES: Record<Step, () => string> = {
		prepare: m.wake_prepare_title,
		setup: m.wake_setup_title,
		join: m.wake_join_title,
		flash: m.wake_flash_title,
		wifi: m.wake_wifi_title,
		welcome: m.wake_welcome_title
	};
	let shown: Step | null = null;
	$effect(() => {
		const step = s.step;
		if (shown !== null && shown !== step) {
			const title = document.getElementById(`wake-${step}`);
			title?.focus();
			title?.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
			ui.say(m.wake_step_now({ n: STEPS.indexOf(step) + 1, total: STEPS.length, title: TITLES[step]() }));
		}
		shown = step;
	});

	// ── what each gesture ends on, said through the live regions ──
	let heard = '';
	$effect(() => {
		const key = `${s.step}:${s.probe}:${s.flash}:${s.wifi}`;
		if (key === heard) return;
		heard = key;
		if (s.probe === 'missing') ui.say(m.wake_join_missing(), true);
		else if (s.step === 'flash' && s.flash === 'done') ui.say(m.wake_flash_done());
		else if (s.step === 'flash' && s.flash === 'refused') ui.say(m.wake_flash_refused(), true);
		else if (s.step === 'flash' && s.flash === 'unsure') ui.say(m.wake_flash_unsure(), true);
	});

	// leaving in the middle of a flash would lose the only copy of lapin on the rabbit's network
	$effect(() => {
		if (s.flash !== 'sending' && s.flash !== 'checking') return;
		const hold = (e: BeforeUnloadEvent) => e.preventDefault();
		addEventListener('beforeunload', hold);
		return () => removeEventListener('beforeunload', hold);
	});

	// ── step 1: the address the rabbit will be given ──
	let editing = $state(false);
	let serverDraft = $state('');
	let serverTried = $state(false);
	const draftField = $derived(serverField(serverDraft));
	function editServer() {
		serverDraft = s.server.replace(/\/vl$/, '');
		serverTried = false;
		editing = true;
	}
	function saveServer(e: SubmitEvent) {
		e.preventDefault();
		serverTried = true;
		if (!serverOk(draftField)) return;
		wake.go({ type: 'server', server: draftField });
		editing = false;
	}
	const serverHint = $derived(
		wake.info?.server && s.server === wake.info.server
			? { flag: m.wake_server_from_flag, host: m.wake_server_from_host, route: m.wake_server_from_route }[wake.info.server_from ?? 'host']()
			: m.wake_server_from_you()
	);
	const httpsGuess = $derived(typeof location !== 'undefined' && location.protocol === 'https:' && wake.info?.server_from !== 'flag');

	// the rabbits known when the flow begins: the person's, and those waiting nearby; and the
	// claim token the rabbit will be given, asked while the phone is still at home
	let beginning = $state(false);
	async function begin() {
		beginning = true;
		try {
			await wake.begin([...(live.status?.rabbits ?? []), ...(live.status?.nearby ?? [])].map((r) => r.mac));
		} catch (e) {
			ui.fail(e);
		} finally {
			beginning = false;
		}
	}
	const ready = $derived(wake.carry === 'ready' && serverOk(s.server) && !editing);

	// ── steps 3 to 5 through the rabbit's own pages in a new tab, for browsers that keep this
	// page from the rabbit: plain links only (a browser lets a person go to an HTTP page; it
	// does not let an HTTPS page send one a form), lapin kept as a file to choose there ──
	const lapinFile = $derived(wake.sim ? wake.file() : null);
	let lapinUrl = $state<string | null>(null);
	$effect(() => {
		if (!lapinFile) return;
		const url = URL.createObjectURL(lapinFile);
		lapinUrl = url;
		return () => URL.revokeObjectURL(url);
	});
	let kept = $state(false);
	// the browser refused this page the local network (asked again after each silence)
	const refused = $derived(location.protocol === 'https:' && wake.local === 'denied');
	const midGesture = $derived(s.flash === 'sending' || s.flash === 'checking' || s.wifi === 'sending');
	const confirmJoined = () => {
		wake.go({ type: 'probe' });
		wake.go({ type: 'probed', there: true });
	};

	// ── step 4: the flash, its clock ──
	const slow = $derived(wake.elapsed > FLASH_S * 2);

	// ── step 5: the Wi-Fi ──
	let ssid = $state(wake.s.ssid);
	let key = $state('');
	let security = $state<Security>(wake.s.security);
	let showKey = $state(false);
	let wifiTried = $state(false);
	// the field the rabbit is given: the server's, with the claim token in it when there is one
	// (an address edited here must still leave it room)
	const field = $derived(s.claim ? claimField(s.server, s.claim) : s.server);
	const problems = $derived(wifiProblems(ssid, key, security, field ?? ''));
	const PROBLEM: Record<WifiProblem, () => string> = {
		ssid_empty: m.wake_err_ssid_empty,
		ssid_long: m.wake_err_ssid_long,
		key_short: m.wake_err_key_short,
		key_long: m.wake_err_key_long,
		key_wep: m.wake_err_key_wep,
		server: m.wake_server_invalid
	};
	const ssidProblem = $derived(wifiTried ? problems.find((p) => p.startsWith('ssid')) : undefined);
	const keyProblem = $derived(wifiTried ? problems.find((p) => p.startsWith('key')) : undefined);
	const serverProblem = $derived(wifiTried && problems.includes('server'));
	const securities: { value: Security; label: () => string }[] = [
		{ value: 'wpa2', label: m.wake_sec_wpa2 },
		{ value: 'wpa', label: m.wake_sec_wpa },
		{ value: 'wep', label: m.wake_sec_wep },
		{ value: 'open', label: m.wake_sec_open }
	];
	function submitWifi(e: SubmitEvent) {
		wifiTried = true;
		if (problems.length) {
			e.preventDefault();
			document.getElementById(problems.some((p) => p.startsWith('ssid')) ? 'wake-ssid' : problems.includes('server') ? 'wake-server2' : 'wake-key')?.focus();
			return;
		}
		if (s.road === 'form') {
			// the rabbit's own page, opened in a new tab with what it must keep; the person says
			// what that tab showed
			e.preventDefault();
			window.open(setupUrl(wake.base, setupFields(ssid, key, security, field ?? s.server, keysToSend(s))), '_blank', 'noopener');
			wake.s = { ...wake.s, ssid, security };
			wake.go({ type: 'formSent' });
			return;
		}
		e.preventDefault();
		void wake.sendWifi(ssid, key, security);
	}
	// the form a new tab sends: exactly the fields the direct road sends
	const hidden = $derived(setupFields(ssid, key, security, field ?? s.server, keysToSend(s)).filter(([k]) => !['k', 'n'].includes(k)));

	// ── step 6: the rabbit at home ──
	let now = $state(Date.now());
	$effect(() => {
		if (s.step !== 'welcome') return;
		const tick = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(tick);
	});
	$effect(() => {
		if (s.step !== 'welcome' || s.rabbit || !live.status) return;
		// with a token, the rabbit is the one that called with it, and nothing else says so
		if (s.claim) return;
		const mac = newcomer([...live.status.rabbits, ...live.status.nearby], s.known, s.sentAt, Date.now());
		if (mac) wake.go({ type: 'met', mac });
	});
	// the token's rabbit: claimed on its line the moment it calls
	$effect(() => {
		if (s.step !== 'welcome' || s.rabbit || !s.claim) return;
		void wake.checkClaim();
		const tick = setInterval(() => {
			void wake.checkClaim().then(() => (wake.s.rabbit ? live.refresh() : undefined));
		}, 3000);
		return () => clearInterval(tick);
	});
	const claimSaid = $derived(s.claim && !s.rabbit ? wake.claimState?.state : undefined);
	const met = $derived(s.rabbit ? live.status?.rabbits.find((r) => r.mac === s.rabbit) : undefined);
	// the rabbit met, still nobody's: it is claimed here first
	const unclaimed = $derived(s.rabbit && !met ? live.status?.nearby.find((r) => r.mac === s.rabbit) : undefined);
	const metAwake = $derived(!!met && met.pulse_s !== null && met.pulse_s <= AWAKE_S);
	const waited = $derived(s.sentAt ? Math.max(0, (now - s.sentAt) / 1000) : 0);
	const home = $derived(!!live.status && !live.lost);
	let name = $state('');
	let busy = $state<string | null>(null);
	async function gesture(id: string, run: () => Promise<string>) {
		busy = id;
		try {
			ui.toast(await run());
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = null;
		}
	}
	const metName = $derived(met?.name ?? m.wake_welcome_your_rabbit());
	const saveName = (e: SubmitEvent) => {
		e.preventDefault();
		if (!met?.mac || !name.trim()) return;
		void gesture('name', async () => {
			await api.name(met.mac, name);
			await live.refresh();
			return m.name_saved({ name: name.trim() });
		});
	};
	const sign = (cmd: string) =>
		met &&
		gesture(cmd, async () => {
			const r = await api.ctl(met.mac, cmd);
			return r.reply === null ? m.reply_silent({ name: metName }) : m.reply_said({ name: metName, reply: r.reply });
		});
	function openBurrow(e: MouseEvent) {
		wake.finish();
		route.follow(e, 'burrow');
	}

	// ── the rescue road, should an update stop halfway ──
	let rescueUrl = $state<string | null>(null);
	const rescueFile = $derived(wake.rescueImage());
	$effect(() => {
		if (!rescueFile) return;
		const url = URL.createObjectURL(rescueFile);
		rescueUrl = url;
		return () => URL.revokeObjectURL(url);
	});
</script>

<div class="page wake">
	<div class="page-head">
		<div class="head-text">
			<h1 id="wake-heading">{m.wake_title()}</h1>
			<p class="sub">{m.wake_lead()}</p>
		</div>
	</div>
	<ul class="facts" aria-label={m.wake_facts()}>
		{#if version}<li><span class="chip accent">lapin {version}</span></li>{/if}
		<li><Icon name="clock" size={16} />{m.wake_fact_time()}</li>
		<li><Icon name="check" size={16} />{m.wake_fact_nothing()}</li>
	</ul>

	<ol class="steps" aria-labelledby="wake-heading">
		{#each STEPS as step, i (step)}
			{@const now = step === s.step}
			{@const done = i < at}
			<li class="step" class:now class:done aria-current={now ? 'step' : undefined}>
				<div class="step-head">
					<span class="num" aria-hidden="true">{#if done}<Icon name="check" size={16} />{:else}{i + 1}{/if}</span>
					<h2 id="wake-{step}" tabindex="-1">
						<span class="sr-only">{m.wake_step_of({ n: i + 1, total: STEPS.length })}</span>
						{TITLES[step]()}
					</h2>
					{#if done}<span class="chip">{m.wake_step_done()}</span>{/if}
				</div>

				{#if now && step === 'prepare'}
					<div class="step-body">
						<p>{m.wake_prepare_body()}</p>
						{#if wake.carry === 'loading' || wake.carry === 'idle'}
							<p class="status" role="status"><Icon name="loader-circle" busy />{m.wake_prepare_loading()}</p>
						{:else if wake.carry === 'ready'}
							<p class="status ok" role="status">
								<Icon name="check" />{version ? m.wake_prepare_ready({ version, size: bytes(s.image?.bytes ?? 0) }) : m.wake_prepare_ready_unnamed({ size: bytes(s.image?.bytes ?? 0) })}
							</p>
						{:else if wake.carry === 'failed'}
							<div class="banner warn" role="alert">
								<Icon name="wifi-off" />
								<p>{m.wake_prepare_failed()}</p>
								<button class="btn" onclick={() => wake.refresh()}><Icon name="refresh-cw" />{m.retry()}</button>
							</div>
						{:else if wake.carry === 'none'}
							<div class="callout warn" role="status">
								<p class="warn-text">{wake.info?.overlay === false ? m.wake_prepare_no_overlay() : m.wake_prepare_none()}</p>
								{#if wake.info?.overlay !== false}
									<!-- only the operator's lapin, the one clapier signs: never one a household uploaded -->
									<p>{m.wake_prepare_none_how()} <a href="https://github.com/synthe-se/clapier/releases/latest" target="_blank" rel="noopener">{m.wake_prepare_releases()}</a></p>
								{/if}
							</div>
						{/if}

						<div class="inset server">
							{#if editing || !s.server}
								<form class="field" onsubmit={saveServer} novalidate>
									<label for="wake-server">{m.wake_server_field()}</label>
									{#if !s.server}<p class="hint" id="wake-server-why">{m.wake_server_unknown()}</p>{/if}
									<div class="inline">
										<input
											id="wake-server"
											bind:value={serverDraft}
											inputmode="decimal"
											autocomplete="off"
											autocapitalize="off"
											spellcheck="false"
											placeholder="192.168.1.10"
											aria-invalid={serverTried && !serverOk(draftField)}
											aria-describedby="wake-server-help{s.server ? '' : ' wake-server-why'}"
										/>
										<button class="btn primary">{m.wake_server_save()}</button>
									</div>
									<span class="help" id="wake-server-help">{m.wake_server_help()}</span>
									{#if serverTried && !serverOk(draftField)}<span class="error" role="alert">{m.wake_server_invalid()}</span>{/if}
								</form>
							{:else}
								<div class="server-row">
									<div>
										<p class="label">{m.wake_server_label()}</p>
										<p class="mono server-value">{s.server}</p>
									</div>
									<button class="btn ghost" onclick={editServer}><Icon name="pencil" size={16} />{m.wake_server_edit()}</button>
								</div>
								<p class="hint">{serverHint}</p>
								{#if httpsGuess}<p class="hint warn-text">{who.account?.admin ? m.wake_server_https() : m.wake_server_https_ask()}</p>{/if}
							{/if}
						</div>

						{#if wake.info && !wake.info.adoption && wake.info.overlay}
							<p class="callout warn"><span class="warn-text">{who.account?.admin ? m.wake_adoption_off() : m.wake_adoption_off_ask()}</span></p>
						{/if}
						<p class="hint">{m.wake_prepare_note()}</p>
						<div class="actions">
							<button class="btn primary big" disabled={!ready || beginning} onclick={begin}>{#if beginning}<Icon name="loader-circle" busy />{/if}{m.wake_prepare_go()}</button>
						</div>
					</div>
				{:else if now && step === 'setup'}
					<div class="step-body">
						<p>{m.wake_setup_body()}</p>
						<p class="hint">{m.wake_setup_hint()}</p>
						<div class="actions">
							<button class="btn ghost" onclick={() => wake.go({ type: 'back' })}>{m.wake_back()}</button>
							<button class="btn primary big" onclick={() => wake.go({ type: 'next' })}>{m.wake_setup_go()}</button>
						</div>
					</div>
				{:else if now && step === 'join'}
					<div class="step-body">
						<p>{m.wake_join_body()}</p>
						<p class="hint">{m.wake_join_hint()}</p>
						{#if s.road === 'direct'}
							{#if refused}
								<p class="banner warn"><Icon name="circle-alert" /><span>{m.wake_local_refused()}</span></p>
							{:else if wake.local === 'prompt' && location.protocol === 'https:'}
								<p class="callout">{m.wake_local_ask()}</p>
							{/if}
							{#if s.probe === 'looking'}
								<p class="status" role="status"><Icon name="loader-circle" busy />{m.wake_join_looking()}</p>
							{:else if s.probe === 'missing'}
								<p class="banner warn"><Icon name="wifi-off" /><span>{m.wake_join_missing()}</span></p>
							{/if}
							<div class="actions">
								<button class="btn ghost" onclick={() => wake.go({ type: 'back' })}>{m.wake_back()}</button>
								<button class="btn primary big" disabled={s.probe === 'looking'} onclick={() => wake.probe()}><Icon name="wifi" busy={s.probe === 'looking'} />{m.wake_join_go()}</button>
							</div>
							{#if s.probe === 'missing'}
								<div class="inset">
									<p class="hint">{m.wake_road_form_offer()}</p>
									<div class="actions"><button class="btn" onclick={() => wake.go({ type: 'road', road: 'form' })}><Icon name="external-link" />{m.wake_road_form_go()}</button></div>
								</div>
							{/if}
						{:else}
							<p class="callout">{m.wake_road_form_body()}</p>
							<div class="actions">
								<button class="btn ghost" onclick={() => wake.go({ type: 'back' })}>{m.wake_back()}</button>
								<button class="btn primary big" onclick={confirmJoined}><Icon name="wifi" />{m.wake_join_confirm()}</button>
							</div>
							<button class="link-btn quiet" onclick={() => wake.go({ type: 'road', road: 'direct' })}>{m.wake_road_direct_go()}</button>
						{/if}
					</div>
				{:else if now && step === 'flash'}
					<div class="step-body">
						{#if s.flash === 'ready' || s.flash === 'refused'}
							{#if s.flash === 'refused'}
								<p class="banner warn"><Icon name="circle-alert" /><span>{m.wake_flash_refused()}</span></p>
							{:else if s.road === 'direct'}
								<p class="status ok"><Icon name="check" />{m.wake_flash_found()}</p>
							{/if}
							<p>{m.wake_flash_body()}</p>
							{#if s.road === 'direct'}
								<div class="actions">
									<button class="btn ghost" onclick={() => wake.go({ type: 'back' })}>{m.wake_back()}</button>
									<button class="btn primary big" onclick={() => wake.flash()}><Icon name="cpu" />{s.flash === 'refused' ? m.wake_flash_again() : m.wake_flash_title()}</button>
								</div>
							{:else}
								<ol class="by-hand">
									<li>
										<span>{m.wake_flash_form_keep()}</span>
										{#if lapinUrl && lapinFile}
											<a class="btn" href={lapinUrl} download={lapinFile.name} onclick={() => (kept = true)}><Icon name="download" />{m.wake_flash_form_keep_go({ file: lapinFile.name })}</a>
										{/if}
									</li>
									<li>
										<span>{m.wake_flash_form_body()}</span>
										<a class="btn primary big" href="{wake.base}/u.htm" target="_blank" rel="noopener" onclick={() => queueMicrotask(() => wake.go({ type: 'formSent' }))}><Icon name="external-link" />{m.wake_flash_form_go()}</a>
									</li>
								</ol>
								{#if !kept}<p class="hint">{m.wake_flash_form_first()}</p>{/if}
								<div class="actions">
									<button type="button" class="btn ghost" onclick={() => wake.go({ type: 'back' })}>{m.wake_back()}</button>
								</div>
							{/if}
						{:else if s.flash === 'sending' || s.flash === 'checking'}
							<p class="warn-text">{m.wake_flash_keep()}</p>
							<ol class="phases">
								<li class:done={s.flash === 'checking'} class:now={s.flash === 'sending'}>
									<Icon name={s.flash === 'checking' ? 'check' : 'loader-circle'} busy={s.flash === 'sending'} />{m.wake_flash_sending()}
								</li>
								<li class:now={s.flash === 'checking'}>
									{#if s.flash === 'checking'}<Icon name="loader-circle" busy />{:else}<span class="pending" aria-hidden="true"></span>{/if}{m.wake_flash_writing()}
								</li>
							</ol>
							<div class="bar" aria-hidden="true"><i></i></div>
							<p class="hint clock">{m.wake_flash_clock({ elapsed: wake.elapsed, expected: FLASH_S })}</p>
							{#if slow}<p class="hint">{m.wake_flash_slow()}</p>{/if}
						{:else if s.flash === 'blocked'}
							<p class="banner warn"><Icon name="circle-alert" /><span>{m.wake_flash_blocked()}</span></p>
							<p class="hint">{m.wake_local_refused()}</p>
							<div class="actions">
								<button class="btn" onclick={() => wake.flash()}><Icon name="cpu" />{m.wake_flash_again()}</button>
								<button class="btn primary" onclick={() => wake.go({ type: 'road', road: 'form' })}><Icon name="external-link" />{m.wake_road_form_go()}</button>
							</div>
						{:else if s.flash === 'done'}
							<p class="banner ok"><Icon name="check" /><span>{m.wake_flash_done()}</span></p>
							<p class="hint">{m.wake_flash_done_hint()}</p>
							<div class="actions"><button class="btn primary big" onclick={() => wake.go({ type: 'next' })}>{m.wake_flash_next()}</button></div>
						{:else}
							<!-- the rabbit's verdict is not certain: the person looks and says -->
							<p class="banner warn">
								<Icon name="circle-alert" />
								<span>{s.flash === 'unsure' ? m.wake_flash_unsure() : s.flash === 'interrupted' ? m.wake_flash_interrupted() : m.wake_flash_away()}</span>
							</p>
							<div class="actions">
								<button class="btn" onclick={() => wake.go({ type: 'told', took: false, at: Date.now() })}>{s.flash === 'away' ? m.wake_flash_away_refused() : m.wake_flash_again()}</button>
								<button class="btn primary" onclick={() => wake.go({ type: 'told', took: true, at: Date.now() })}>{s.flash === 'away' ? m.wake_flash_away_took() : m.wake_flash_took()}</button>
							</div>
						{/if}
					</div>
				{:else if now && step === 'wifi'}
					<div class="step-body">
						{#if s.wifi === 'waiting'}
							<p>{m.wake_wifi_waiting()}</p>
							<p>{m.wake_wifi_join()}</p>
							{#if s.road === 'direct'}
								{#if s.probe === 'looking'}
									<p class="status" role="status"><Icon name="loader-circle" busy />{m.wake_join_looking()}</p>
								{:else if s.probe === 'missing'}
									<p class="banner warn"><Icon name="wifi-off" /><span>{m.wake_join_missing()}</span></p>
								{/if}
								<div class="actions">
									<button class="btn primary big" disabled={s.probe === 'looking'} onclick={() => wake.probe()}><Icon name="wifi" busy={s.probe === 'looking'} />{m.wake_join_go()}</button>
								</div>
								{#if s.probe === 'missing'}
									<div class="inset">
										<p class="hint">{m.wake_road_form_offer()}</p>
										<div class="actions"><button class="btn" onclick={() => wake.go({ type: 'road', road: 'form' })}><Icon name="external-link" />{m.wake_road_form_go()}</button></div>
									</div>
								{/if}
							{:else}
								<div class="actions"><button class="btn primary big" onclick={confirmJoined}><Icon name="wifi" />{m.wake_join_confirm()}</button></div>
							{/if}
							<p class="hint">{m.wake_wifi_skip_hint()} <button class="link-btn" onclick={() => wake.go({ type: 'skipWifi', at: Date.now() })}>{m.wake_wifi_skip()}</button></p>
						{:else if s.wifi === 'away'}
							<p class="banner"><Icon name="external-link" /><span>{m.wake_wifi_away()}</span></p>
							<div class="actions">
								<button class="btn" onclick={() => wake.go({ type: 'told', took: false, at: Date.now() })}>{m.wake_wifi_away_no()}</button>
								<button class="btn primary" onclick={() => wake.go({ type: 'told', took: true, at: Date.now() })}>{m.wake_wifi_away_yes()}</button>
							</div>
						{:else}
							{#if s.probe === 'missing'}
								<p class="banner warn"><Icon name="wifi-off" /><span>{m.wake_join_missing()}</span></p>
							{:else if s.road === 'direct'}
								<p class="status ok"><Icon name="check" />{m.wake_flash_found()}</p>
							{/if}
							<p>{m.wake_wifi_body()}</p>
							<form class="wifi" method="get" action="{wake.base}/b.htm" target="_blank" novalidate onsubmit={submitWifi}>
								<div class="field">
									<label for="wake-ssid">{m.wake_wifi_ssid()}</label>
									<input
										id="wake-ssid"
										name="k"
										bind:value={ssid}
										autocomplete="off"
										autocapitalize="off"
										spellcheck="false"
										aria-invalid={!!ssidProblem}
										aria-describedby="wake-ssid-help{ssidProblem ? ' wake-ssid-error' : ''}"
									/>
									<span class="help" id="wake-ssid-help">{m.wake_wifi_ssid_help()}</span>
									{#if ssidProblem}<span class="error" id="wake-ssid-error">{PROBLEM[ssidProblem]()}</span>{/if}
								</div>
								<div class="field">
									<label for="wake-key">{m.wake_wifi_key()}</label>
									<div class="inline">
										<input
											id="wake-key"
											name="n"
											type={showKey ? 'text' : 'password'}
											bind:value={key}
											disabled={security === 'open'}
											autocomplete="off"
											autocapitalize="off"
											spellcheck="false"
											aria-invalid={!!keyProblem}
											aria-describedby="wake-key-help{keyProblem ? ' wake-key-error' : ''}"
										/>
										<button type="button" class="btn" aria-pressed={showKey} onclick={() => (showKey = !showKey)}>
											<Icon name={showKey ? 'eye-off' : 'eye'} />{m.wake_wifi_key_show()}
										</button>
									</div>
									<span class="help" id="wake-key-help">{m.wake_wifi_key_help()}</span>
									{#if keyProblem}<span class="error" id="wake-key-error">{PROBLEM[keyProblem]()}</span>{/if}
								</div>
								<details class="more-wifi" open={serverProblem || security !== 'wpa2'}>
									<summary>{m.wake_wifi_more()}<Icon name="chevron-down" class="chev" /></summary>
									<div class="more-body">
										<fieldset class="field">
											<legend class="label">{m.wake_wifi_security()}</legend>
											{#each securities as o (o.value)}
												<label class="radio"><input type="radio" name="m" value={o.value} bind:group={security} form="wake-none" />{o.label()}</label>
											{/each}
										</fieldset>
										<div class="field">
											<label for="wake-server2">{m.wake_server_field()}</label>
											<input
												id="wake-server2"
												class="mono"
												value={s.server}
												onchange={(e) => wake.go({ type: 'server', server: serverField(e.currentTarget.value) })}
												autocomplete="off"
												autocapitalize="off"
												spellcheck="false"
												inputmode="decimal"
												aria-invalid={serverProblem}
												aria-describedby="wake-server2-help"
											/>
											<span class="help" id="wake-server2-help">{m.wake_server_help()}</span>
											{#if serverProblem}<span class="error">{m.wake_server_invalid()}</span>{/if}
										</div>
									</div>
								</details>
								{#each hidden as [k, v] (k)}<input type="hidden" name={k} value={v} />{/each}
								<p class="hint">{m.wake_wifi_privacy()}</p>
								<div class="actions">
									<button class="btn primary big" disabled={s.wifi === 'sending'}>
										<Icon name={s.road === 'form' ? 'external-link' : 'wifi'} busy={s.wifi === 'sending'} />{s.road === 'form' ? m.wake_wifi_form_go() : m.wake_wifi_send()}
									</button>
								</div>
								{#if s.wifi === 'sending'}<p class="status" role="status">{m.wake_wifi_sending()}</p>{/if}
							</form>
						{/if}
					</div>
				{:else if now && step === 'welcome'}
					<div class="step-body">
						{#if met}
							<div class="met">
								<div class="glyph" class:awake={metAwake}><RabbitAvatar ears={null} awake={metAwake} size={72} /></div>
								<div>
									<p class="met-title">{met.name ? m.wake_welcome_met_named({ name: met.name }) : m.wake_welcome_met()}</p>
									<p class="hint">{met.ip ? m.wake_welcome_met_body({ ip: met.ip }) : ''} <span class="mono">{formatMac(met.mac)}</span></p>
								</div>
							</div>
							{#if !met.name}
								<form class="field" onsubmit={saveName}>
									<label for="wake-name">{m.name_label()}</label>
									<div class="inline">
										<input id="wake-name" bind:value={name} maxlength="32" placeholder={m.name_placeholder()} autocomplete="off" />
										<button class="btn primary" disabled={!name.trim() || busy !== null}><Icon name="check" busy={busy === 'name'} />{m.name_save()}</button>
									</div>
								</form>
							{/if}
							<div class="block">
								<p class="label">{m.wake_welcome_sign()}</p>
								<div class="actions">
									<button class="btn" disabled={busy !== null} onclick={() => sign('dance')}><Icon name="sparkles" busy={busy === 'dance'} />{m.action_salute()}</button>
									<button class="btn" disabled={busy !== null} onclick={() => sign('color 7c5cff')}><Icon name="palette" busy={busy === 'color 7c5cff'} />{m.wake_welcome_color()}</button>
								</div>
							</div>
							{#if !metAwake && met.pulse_s === null && waited > 90}
								<p class="callout warn"><span class="warn-text">{m.wake_welcome_silent()}</span></p>
							{/if}
							<div class="actions end">
								<button class="btn ghost" onclick={() => wake.again()}>{m.wake_welcome_another()}</button>
								<a class="btn primary big" href="/" onclick={openBurrow}>{m.wake_welcome_open()}</a>
							</div>
						{:else if unclaimed}
							<div class="met">
								<div class="glyph"><RabbitAvatar ears={null} awake={unclaimed.pulse_s !== null} size={72} /></div>
								<div>
									<p class="met-title">{m.wake_welcome_met()}</p>
									<p class="hint"><span class="mono">{formatMac(unclaimed.mac)}</span></p>
								</div>
							</div>
							<h3 class="label">{m.wake_welcome_claim()}</h3>
							<Claim mac={unclaimed.mac} button={unclaimed.button} onclaimed={() => {}} />
						{:else}
							<p>{m.wake_welcome_back()}</p>
							{#if claimSaid === 'taken'}
								<p class="banner warn" role="alert"><Icon name="circle-alert" /><span>{m.wake_claim_taken()}</span></p>
							{:else if claimSaid === 'expired'}
								<div class="banner warn" role="alert">
									<Icon name="circle-alert" />
									<p>{m.wake_claim_expired()}</p>
									<button class="btn" onclick={() => wake.again()}>{m.wake_welcome_redo()}</button>
								</div>
							{:else if claimSaid === 'press'}
								<p class="status" role="status"><Icon name="hand" />{m.wake_claim_press()}</p>
							{:else}
								<p class="status" role="status">
									<Icon name="loader-circle" busy />{claimSaid === 'booted' ? m.wake_claim_booted() : home ? m.wake_welcome_waiting() : m.wake_welcome_waiting_home()}
								</p>
							{/if}
							{#if s.sentAt}<p class="hint clock">{m.wake_welcome_clock({ elapsed: duration(waited) })}</p>{/if}
							{#if waited > 240}
								<div class="inset">
									<p class="hint">{m.wake_welcome_long()}</p>
									<div class="actions"><button class="btn" onclick={() => wake.go({ type: 'back' })}>{m.wake_welcome_redo()}</button></div>
								</div>
							{/if}
						{/if}
					</div>
				{/if}
			</li>
		{/each}
	</ol>

	{#if at >= STEPS.indexOf('flash') && !s.rabbit}
		<details class="rescue">
			<summary><Icon name="triangle-alert" /><span>{m.wake_rescue_title()}</span><Icon name="chevron-down" class="chev" /></summary>
			<div class="rescue-body">
				<p>{m.wake_rescue_body()}</p>
				<ol>
					<li>
						{m.wake_rescue_1()}
						{#if rescueUrl && rescueFile}
							<a class="btn" href={rescueUrl} download={rescueFile.name}><Icon name="download" />{m.wake_rescue_save({ file: rescueFile.name })}</a>
						{/if}
					</li>
					<li>{m.wake_rescue_2()}</li>
					<li>{m.wake_rescue_3()}</li>
					<li>{m.wake_rescue_4()}</li>
				</ol>
			</div>
		</details>
	{/if}

	{#if s.step !== 'prepare' && !midGesture}
		<p class="hint foot"><button class="link-btn quiet" onclick={() => wake.again()}>{m.wake_restart()}</button></p>
	{/if}

	<p class="hint foot">{m.wake_foot()} <a href="https://github.com/uplg/nabgcc" target="_blank" rel="noopener">github.com/uplg/nabgcc</a></p>
</div>

<!-- a form of nothing: the security radios belong to it, so the form sent from a new tab carries `m` as a number (hidden) -->
<form id="wake-none" hidden></form>

<style>
	.wake { max-width: calc(var(--measure) + 2 * var(--page-margin)); }
	.head-text { display: grid; gap: var(--s-2); }
	.facts { list-style: none; margin: 0 0 var(--s-5); padding: 0; display: flex; flex-wrap: wrap; gap: var(--s-1) var(--s-4); font: var(--t-secondary); color: var(--ink-muted); }
	.facts li { display: inline-flex; align-items: center; gap: 6px; }

	.steps { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s-3); }
	.step { border: 1px solid var(--line); border-radius: var(--radius-xl); padding: var(--s-3) var(--s-4); display: grid; gap: var(--s-3); min-width: 0; }
	.step.now { background: var(--surface); border-color: var(--accent-soft); box-shadow: var(--shadow); padding-block: var(--s-4); }
	.step-head { display: flex; align-items: center; gap: var(--s-3); min-height: var(--control-h-s); }
	.step-head h2 { font: var(--t-group); margin: 0; flex: 1; min-width: 0; }
	.step-head h2:focus { outline: none; }
	.step:not(.now) h2 { color: var(--ink-muted); }
	.num {
		flex: none; display: inline-grid; place-items: center; width: 28px; height: 28px; border-radius: var(--radius-pill);
		font: var(--t-label); border: 1.5px solid var(--line); color: var(--ink-muted);
	}
	.now .num { background: var(--accent); border-color: var(--accent); color: var(--on-accent); }
	.done .num { border-color: var(--status-ok); color: var(--status-ok); }
	.step-body { display: grid; gap: var(--s-3); min-width: 0; }
	.step-body > p, .step-body p { margin: 0; }
	.step-body .actions { margin-top: var(--s-1); }
	.btn.big { min-height: var(--control-h); padding-inline: var(--s-4); font-size: 1rem; }
	.actions .btn.big { flex: 1 1 auto; justify-content: center; }
	@media (min-width: 600px) { .actions .btn.big { flex: 0 0 auto; } }

	.status { display: flex; align-items: center; gap: var(--s-2); font: var(--t-secondary); color: var(--ink-muted); }
	.status.ok { color: var(--status-ok); font-weight: 600; }
	.banner { margin: 0; align-items: flex-start; }
	.banner span { flex: 1; min-width: 0; }
	.banner.ok { background: var(--accent-wash); color: var(--ink); }
	.callout.warn .warn-text { font-weight: 600; }

	.server { gap: var(--s-2); }
	.server-row { display: flex; align-items: center; justify-content: space-between; gap: var(--s-3); flex-wrap: wrap; }
	.server-value { font-size: 1rem; margin: 0; overflow-wrap: anywhere; }
	.inline { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--s-2); align-items: center; }
	.inline input { width: 100%; }
	.inline .btn { min-height: var(--control-h); }

	.by-hand { margin: 0; padding-left: var(--s-5); display: grid; gap: var(--s-4); }
	.by-hand li { display: grid; gap: var(--s-2); justify-items: start; }
	.phases { list-style: none; margin: 0; padding: 0; display: grid; gap: var(--s-2); }
	.phases li { display: flex; align-items: center; gap: var(--s-2); color: var(--ink-muted); }
	.phases li.now { color: var(--ink); font-weight: 600; }
	.phases li.done { color: var(--status-ok); }
	.pending { width: 18px; height: 18px; border-radius: var(--radius-pill); border: 1.5px solid var(--line); flex: none; }
	/* how long, not how far: the rabbit says nothing on the way, so the bar does not pretend */
	.bar { height: 6px; border-radius: var(--radius-pill); background: var(--ground-raised); overflow: hidden; }
	.bar i { display: block; height: 100%; width: 30%; background: var(--accent); border-radius: var(--radius-pill); animation: slide 1.6s ease-in-out infinite alternate; }
	@keyframes slide { from { margin-left: 0; } to { margin-left: 70%; } }
	@media (prefers-reduced-motion: reduce) { .bar i { width: 100%; opacity: 0.4; } }
	.clock { font-variant-numeric: tabular-nums; }

	.wifi { display: grid; gap: var(--s-4); }
	.wifi .field input:not([type='radio']) { width: 100%; }
	fieldset.field { border: 0; margin: 0; padding: 0; gap: var(--s-1); }
	fieldset legend { margin-bottom: var(--s-1); }
	.radio { display: flex; align-items: center; gap: var(--s-2); min-height: var(--control-h); font: var(--t-body); cursor: pointer; }
	.radio input { width: 20px; height: 20px; accent-color: var(--accent); margin: 0; }
	.more-wifi summary, .rescue summary {
		display: flex; align-items: center; gap: var(--s-2); min-height: var(--control-h); cursor: pointer; font: var(--t-label); color: var(--ink);
		border-radius: var(--radius); list-style: none;
	}
	summary::-webkit-details-marker { display: none; }
	summary :global(.chev) { margin-left: auto; color: var(--ink-muted); transition: transform 0.2s; }
	details[open] > summary :global(.chev) { transform: rotate(180deg); }
	.more-body { display: grid; gap: var(--s-4); padding-top: var(--s-2); }

	.met { display: flex; align-items: center; gap: var(--s-4); }
	.glyph { flex: none; display: grid; place-items: center; padding: var(--s-1); border-radius: var(--radius-l); background: var(--ground-raised); }
	.glyph.awake { background: var(--accent-wash); }
	.met-title { font: var(--t-group); }

	.rescue { margin-top: var(--s-5); border: 1px dashed var(--line); border-radius: var(--radius-xl); padding: var(--s-2) var(--s-4); }
	.rescue-body { display: grid; gap: var(--s-3); padding-bottom: var(--s-3); }
	.rescue-body p { margin: 0; }
	.rescue-body ol { margin: 0; padding-left: 1.25rem; display: grid; gap: var(--s-3); }
	.rescue-body li { display: grid; gap: var(--s-2); justify-items: start; }
	.foot { margin-top: var(--s-6); }
</style>
