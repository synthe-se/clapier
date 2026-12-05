<script lang="ts">
	// The burrow as one person sees it. First who they are (session.svelte.ts): a burrow without
	// accounts asks for its first, someone signed out finds the door, someone recovering gives
	// their account a new way in. Then their own: their rabbits at a glance and their gestures,
	// the rabbits nearby that nobody owns yet (at home), the journal (for the one running the
	// clapier); and their account, their household, "Wake a rabbit". Asked every few seconds
	// while looked at (live.svelte.ts).
	import { m } from '#lib/paraglide/messages.js';
	import '#lib/i18n.svelte.ts';
	import { live } from '#lib/live.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { duration } from '#lib/i18n.svelte.ts';
	import { AWAKE_S } from '#lib/format.ts';
	import type { Rabbit } from '#lib/api.ts';
	import Account from '#lib/components/Account.svelte';
	import Codes from '#lib/components/Codes.svelte';
	import Door from '#lib/components/Door.svelte';
	import Header from '#lib/components/Header.svelte';
	import Household from '#lib/components/Household.svelte';
	import Icon from '#lib/components/Icon.svelte';
	import Journal from '#lib/components/Journal.svelte';
	import Linked from '#lib/components/Linked.svelte';
	import Nearby from '#lib/components/Nearby.svelte';
	import ClaimByHand from '#lib/components/ClaimByHand.svelte';
	import RabbitTile from '#lib/components/RabbitTile.svelte';
	import Relations from '#lib/components/Relations.svelte';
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
	const isAwake = (r: Rabbit) => r.pulse_s !== null && r.pulse_s <= AWAKE_S;
	// rabbits nobody owns, near this browser: at home only (a hosted clapier cannot tell who is
	// near a rabbit); first while the person has none, since one of them may be theirs
	const nearby = $derived(s && !who.clapier?.hosted ? s.nearby : []);
	const nearbyFirst = $derived(!!s && !rabbits.length && nearby.length > 0);
	// the person's role in each household, for what a tile offers
	const owner = $derived(new Set(who.households.filter((h) => h.role === 'owner').map((h) => h.id)));
	const admin = $derived(who.account?.admin ?? false);
</script>

<nav class="skip" aria-label={m.skip_to_content()}><a href="#main">{m.skip_to_content()}</a></nav>
<Header />
<main id="main" tabindex="-1" class:flush={onLanding()}>
	{#if who.codes && who.account}
		<Codes codes={who.codes} login={who.account.login} ondone={() => (who.codes = null)} />
	{:else if who.state === null}
		{#if who.unreachable}
			<div class="page body">
				<h1 class="sr-only">{m.live_lost()}</h1>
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
	{:else if route.page === 'friends'}
		<Relations />
	{:else}
		<h1 class="sr-only">{m.rabbits_title()}</h1>
		<!-- the door: each of the person's rabbits at a glance, awake or not, a link to its tile;
		     how long the burrow has been open and its version for the one running it. Nothing to
		     say (no rabbit, none nearby, not the one running it): no band, the page says it -->
		{#if s && (rabbits.length || nearbyFirst || admin)}
			<section class="door" aria-label={m.glance_label()}>
				<div class="page door-inner">
					{#if rabbits.length}
						<ul class="glance">
							{#each rabbits as r (r.mac)}
								{@const up = !live.lost && isAwake(r)}
								<li>
									<a class="glance-rabbit" href="#rabbit-{r.mac}">
										<span class="dot" class:on={up} aria-hidden="true"></span>
										<span class="glance-name">{r.name ?? m.rabbit_unnamed()}</span>
										<span class="glance-state">{live.lost ? m.glance_unknown() : up ? m.rabbit_awake() : m.glance_silent()}</span>
									</a>
								</li>
							{/each}
						</ul>
					{:else if nearbyFirst}
						<p class="glance-none">{m.glance_nearby()}</p>
					{/if}
					{#if admin}
						<ul class="door-facts">
							<li><Icon name="clock" size={16} />{m.door_uptime({ uptime: duration(s.uptime_s) })}</li>
							<li><span class="chip" title={s.serving ?? undefined}>clapier {s.version}</span></li>
						</ul>
					{/if}
				</div>
			</section>
		{/if}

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
				<div class="cols" class:solo={!admin}>
					<div class="main-col">
						{#if nearbyFirst}<Nearby rabbits={nearby} first />{/if}
						<section aria-labelledby="rabbits-title" class="section">
							<div class="group-head">
								<h2 class="group-title" id="rabbits-title">{m.rabbits_title()}</h2>
								{#if rabbits.length}
									<a class="btn wake" href="/wake" onclick={(e) => route.follow(e, 'wake')}><Icon name="rabbit" />{m.wake_title()}</a>
								{/if}
							</div>
							{#if rabbits.length}
								<div class="tiles">
									{#each rabbits as r (r.mac)}
										<div id="rabbit-{r.mac}" class="tile-at">
											<RabbitTile rabbit={r} owner={owner.has(r.household)} chors={s.chors} firmwares={s.firmwares.filter((f) => !f.household || f.household === r.household)} sounds={s.sounds.filter((x) => !x.household || x.household === r.household)} />
										</div>
									{/each}
								</div>
							{:else if nearbyFirst}
								<p class="hint">{m.rabbits_empty_nearby()} <a href="/wake" onclick={(e) => route.follow(e, 'wake')}>{m.wake_title()}</a></p>
							{:else}
								<div class="empty">
									<p class="empty-title">{m.rabbits_empty()}</p>
									<p>{m.rabbits_empty_hint()}</p>
									<a class="btn primary" href="/wake" onclick={(e) => route.follow(e, 'wake')}><Icon name="rabbit" />{m.wake_title()}</a>
								</div>
							{/if}
						</section>
						{#if nearby.length && !nearbyFirst}<Nearby rabbits={nearby} />{/if}
						<ClaimByHand />
					</div>

					<!-- what the rabbits asked, request by request: for the one running the clapier -->
					{#if admin}
						<section aria-labelledby="journal-title" class="section journal">
							<Journal hits={s.journal} all />
						</section>
					{/if}
				</div>
			{:else if !live.lost}
				<p class="muted loading">{m.loading()}</p>
			{/if}
		</div>
	{/if}
	<!-- inside the main landmark: no content outside one (axe `region`) -->
	<Toasts />
</main>
<div class="sr-only" role="status" aria-live="polite" aria-atomic="true">{ui.polite}</div>
<div class="sr-only" role="alert">{ui.assertive}</div>

<style>
	main { padding-bottom: var(--s-7); }
	/* the landing ends on its own footer */
	main.flush { padding-bottom: 0; }
	main:focus { outline: none; }

	/* the door: a slim band on the brand's violet, in both themes */
	.door { background: var(--brand); color: var(--on-brand); }
	.door-inner { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2) var(--s-5); padding-block: var(--s-2); min-height: var(--row-min); }
	.glance { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: var(--s-2); flex: 1 1 auto; min-width: 0; }
	.glance-rabbit {
		display: inline-flex; align-items: center; gap: var(--s-2); min-height: var(--control-h-xs); padding: 0 var(--s-3);
		border-radius: var(--radius-pill); background: rgb(255 255 255 / 14%); color: inherit; text-decoration: none; max-width: 100%;
	}
	.glance-rabbit:hover { background: rgb(255 255 255 / 24%); }
	.glance-rabbit:focus-visible { outline-color: var(--on-brand); }
	.glance-name { font: var(--t-label); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
	.glance-state { font: var(--t-meta); padding-left: var(--s-2); border-left: 1px solid var(--line-on-ink); }
	/* awake: a filled disc; otherwise an empty ring (two shapes, never colour alone) */
	.glance .dot { width: 10px; height: 10px; flex: none; border-radius: var(--radius-pill); border: 2px solid currentColor; }
	.glance .dot.on { background: currentColor; }
	.glance-none { margin: 0; font: var(--t-label); flex: 1 1 auto; }
	.door-facts { list-style: none; margin: 0 0 0 auto; padding: 0; display: flex; flex-wrap: wrap; gap: var(--s-1) var(--s-4); font: var(--t-secondary); }
	.door-facts li { display: inline-flex; align-items: center; gap: 6px; min-width: 0; }
	.door-facts .chip { background: rgb(255 255 255 / 16%); color: inherit; }
	/* the header names "Wake a rabbit" from 480 px on; below, its icon alone: said here in words */
	.group-head .wake { margin-left: auto; min-height: var(--control-h); }
	@media (min-width: 480px) { .group-head .wake { display: none; } }
	/* a rabbit reached from the door: its tile under the sticky header */
	.tile-at { scroll-margin-top: calc(var(--header-h) + var(--s-3)); min-width: 0; display: grid; }

	.body { display: grid; gap: var(--s-6); padding-top: var(--s-5); }
	.section { display: grid; gap: var(--s-3); min-width: 0; }
	.main-col { display: grid; gap: var(--s-6); min-width: 0; }
	/* the rabbits, then the journal: stacked on a phone, side by side once there is room, the
	   journal a quieter column that follows the page */
	.cols { display: grid; gap: var(--s-6); align-items: start; }
	@media (min-width: 1100px) {
		.cols:not(.solo) { grid-template-columns: minmax(0, 1fr) minmax(20rem, 28rem); gap: var(--s-6); }
		.journal { position: sticky; top: calc(56px + var(--s-4)); max-height: calc(100dvh - 56px - var(--s-5)); overflow: auto; }
	}
	.empty { display: grid; gap: var(--s-2); justify-items: center; }
	.empty .btn { min-height: var(--control-h); margin-top: var(--s-2); }
	.empty-title { font: var(--t-group); color: var(--ink); margin-bottom: var(--s-2); }
	.loading { margin: 0; padding-top: var(--s-5); }
</style>
