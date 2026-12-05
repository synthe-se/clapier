<script lang="ts">
	// The burrow as one person sees it. First who they are (session.svelte.ts): a burrow without
	// accounts asks for its first, someone signed out finds the door, someone recovering gives
	// their account a new way in. Then their own: their rabbits and their gestures, the rabbits
	// nearby that nobody owns yet, the journal of their rabbits; and their account, their
	// household, "Wake a rabbit". Asked every few seconds while looked at (live.svelte.ts).
	import { m } from '#lib/paraglide/messages.js';
	import '#lib/i18n.svelte.ts';
	import { live } from '#lib/live.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { duration, num } from '#lib/i18n.svelte.ts';
	import { AWAKE_S } from '#lib/format.ts';
	import Account from '#lib/components/Account.svelte';
	import Codes from '#lib/components/Codes.svelte';
	import Door from '#lib/components/Door.svelte';
	import Header from '#lib/components/Header.svelte';
	import Household from '#lib/components/Household.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import Journal from '#lib/components/Journal.svelte';
	import Linked from '#lib/components/Linked.svelte';
	import Nearby from '#lib/components/Nearby.svelte';
	import RabbitTile from '#lib/components/RabbitTile.svelte';
	import Recovering from '#lib/components/Recovering.svelte';
	import Toasts from '#lib/components/Toasts.svelte';
	import Wake from '#lib/components/Wake.svelte';
	import Landing from '#lib/components/Landing.svelte';
	import { onLanding } from '#lib/landing.svelte.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';

	$effect(() => void who.refresh());
	const signedIn = $derived(who.state === 'signed_in');
	// in: the door's own address gives way to the burrow's
	$effect(() => {
		if (signedIn && (route.page === 'signin' || route.page === 'register')) route.replace('burrow');
	});
	// the burrow's news, while someone is signed in to read it
	$effect(() => {
		if (signedIn) return live.start();
	});

	const linked = $derived(route.page === 'join' || route.page === 'verify' || route.page === 'recover');
	const s = $derived(live.status);
	const rabbits = $derived(s ? [...s.rabbits].sort((a, b) => (a.name ?? '').localeCompare(b.name ?? '') || a.mac.localeCompare(b.mac)) : []);
	const awake = $derived(rabbits.filter((r) => r.pulse_s !== null && r.pulse_s <= AWAKE_S).length);
	// the person's role in each household, for what a tile offers
	const owner = $derived(new Set(who.households.filter((h) => h.role === 'owner').map((h) => h.id)));
</script>

<nav class="skip" aria-label={m.skip_to_content()}><a href="#main">{m.skip_to_content()}</a></nav>
<Header />
<main id="main" tabindex="-1" class:flush={onLanding()}>
	{#if who.codes && who.account}
		<Codes codes={who.codes} login={who.account.login} ondone={() => (who.codes = null)} />
	{:else if who.state === null}
		{#if who.unreachable}
			<div class="page body">
				<div class="banner warn" role="status">
					<Icon name="wifi-off" />
					<p>{m.live_never()}</p>
					<button class="btn" onclick={() => who.refresh()}><Icon name="refresh-cw" />{m.retry()}</button>
				</div>
			</div>
		{:else}
			<p class="page muted loading">{m.loading()}</p>
		{/if}
	{:else if who.state === 'recovering'}
		<Recovering />
	{:else if linked && (who.state === 'signed_out' || route.page !== 'recover')}
		<Linked />
	{:else if onLanding()}
		<Landing />
	{:else if who.state === 'setup'}
		<Door mode="setup" />
	{:else if who.state === 'signed_out'}
		{#key route.page}
			<Door mode={route.page === 'register' && who.clapier?.registration === 'open' ? 'register' : 'signin'} />
		{/key}
	{:else if route.page === 'wake'}
		<Wake />
	{:else if route.page === 'account'}
		<Account />
	{:else if route.page === 'household'}
		<Household />
	{:else}
		<section class="door" aria-labelledby="door-title">
			<div class="page door-inner">
				<h1 id="door-title" class="sr-only">{m.rabbits_title()}</h1>
				{#if s}
					<ul class="door-facts">
						<li><Icon name="rabbit" size={16} />{m.door_awake({ awake: num(awake), count: num(rabbits.length) })}</li>
						<li><Icon name="clock" size={16} />{m.door_uptime({ uptime: duration(s.uptime_s) })}</li>
						<li><span class="chip" title={s.serving ?? undefined}>clapier {s.version}</span></li>
					</ul>
				{/if}
			</div>
		</section>

		<div class="page body">
			{#if live.lost}
				<div class="banner warn" role="status">
					<Icon name="wifi-off" />
					<p>{s ? m.live_lost_body() : m.live_never()}</p>
					<button class="btn" onclick={() => live.refresh()}><Icon name="refresh-cw" />{m.retry()}</button>
				</div>
			{/if}

			{#if who.account?.email && !who.account.email.verified}
				<p class="callout" role="status">{m.account_email_unverified_banner({ address: who.account.email.address })}</p>
			{/if}

			{#if s}
				<div class="cols">
					<div class="main-col">
						<section aria-labelledby="rabbits-title" class="section">
							<div class="group-head">
								<h2 class="group-title" id="rabbits-title">{m.rabbits_title()}</h2>
							</div>
							{#if rabbits.length}
								<div class="tiles">
									{#each rabbits as r (r.mac)}
										<RabbitTile rabbit={r} owner={owner.has(r.household)} chors={s.chors} firmwares={s.firmwares.filter((f) => !f.household || f.household === r.household)} sounds={s.sounds.filter((x) => !x.household || x.household === r.household)} />
									{/each}
								</div>
							{:else}
								<div class="empty">
									<p class="empty-title">{m.rabbits_empty()}</p>
									<p>{s.nearby.length ? m.rabbits_empty_nearby() : m.rabbits_empty_hint()}</p>
									<a class="btn primary" href="/wake" onclick={(e) => route.follow(e, 'wake')}><Icon name="rabbit" />{m.wake_title()}</a>
								</div>
							{/if}
						</section>
						{#if s.nearby.length}<Nearby rabbits={s.nearby} />{/if}
					</div>

					<section aria-labelledby="journal-title" class="section journal">
						<Journal hits={s.journal} all={who.account?.admin ?? false} />
					</section>
				</div>
			{:else if !live.lost}
				<p class="muted loading">{m.loading()}</p>
			{/if}
		</div>
	{/if}
</main>
<Toasts />
<div class="sr-only" role="status" aria-live="polite" aria-atomic="true">{ui.polite}</div>
<div class="sr-only" role="alert">{ui.assertive}</div>

<style>
	main { padding-bottom: var(--s-7); }
	/* the landing ends on its own footer */
	main.flush { padding-bottom: 0; }
	main:focus { outline: none; }

	/* the door: a slim band on the brand's violet, in both themes */
	.door { background: var(--brand); color: var(--on-brand); }
	.door-inner { display: flex; flex-wrap: wrap; align-items: baseline; gap: var(--s-2) var(--s-5); padding-block: var(--s-3); }
	.door-facts { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: var(--s-1) var(--s-4); font: var(--t-secondary); }
	.door-facts li { display: inline-flex; align-items: center; gap: 6px; min-width: 0; }
	.door-facts .chip { background: rgb(255 255 255 / 16%); color: inherit; }

	.body { display: grid; gap: var(--s-6); padding-top: var(--s-5); }
	.section { display: grid; gap: var(--s-3); min-width: 0; }
	.main-col { display: grid; gap: var(--s-6); min-width: 0; }
	/* the rabbits, then the journal: stacked on a phone, side by side once there is room, the
	   journal a quieter column that follows the page */
	.cols { display: grid; gap: var(--s-6); align-items: start; }
	@media (min-width: 1100px) {
		.cols { grid-template-columns: minmax(0, 1fr) minmax(20rem, 28rem); gap: var(--s-6); }
		.journal { position: sticky; top: calc(56px + var(--s-4)); max-height: calc(100dvh - 56px - var(--s-5)); overflow: auto; }
	}
	.empty { display: grid; gap: var(--s-2); justify-items: center; }
	.empty .btn { min-height: var(--control-h); margin-top: var(--s-2); }
	.empty-title { font: var(--t-group); color: var(--ink); margin-bottom: var(--s-2); }
	.loading { margin: 0; padding-top: var(--s-5); }
</style>
