<script lang="ts">
	// A rabbit set up through its own setup page rather than "Wake a rabbit": the person asks for
	// a claim token, types the server field that carries it into the rabbit's page, and the rabbit
	// that then calls with it is theirs (crates/clapier/src/claim_token.rs). The proof that holds on
	// the internet: only someone at the rabbit, on its own Wi-Fi in setup mode, can give it this.
	// With it, what "Wake a rabbit" gives by itself: the clapier's two keys for the rabbit's
	// "keys" card (lapin 0.2 and later), without which its line stays in plain.
	import { m } from '#lib/paraglide/messages.js';
	import { api, type ClaimToken, type ClaimTokenState, type Wake } from '#lib/api.ts';
	import { keysOk } from '#lib/wake.ts';
	import { live } from '#lib/live.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import Icon from './Icon.svelte';

	let issued = $state<ClaimToken | null>(null);
	let said = $state<ClaimTokenState | null>(null);
	let busy = $state(false);
	const id = $props.id();
	const text = $derived(issued ? (issued.field ?? `/vl/c/${issued.token}`) : '');

	// the clapier's keys, as the rabbit's setup page takes them
	let trust = $state<Wake['trust'] | null>(null);
	const keys = $derived(trust && keysOk({ pin: trust.line_pin, key: trust.bytecode_key }) ? trust : null);

	async function start() {
		busy = true;
		try {
			issued = await api.claimToken();
			said = null;
			trust = (await api.wake().catch(() => null))?.trust ?? null;
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = false;
		}
	}

	// where its rabbit stands, until it is claimed or the token is spent
	$effect(() => {
		const token = issued?.token;
		if (!token) return;
		const tick = setInterval(async () => {
			try {
				said = await api.claimTokenState(token);
			} catch {
				return;
			}
			if (said.state === 'claimed' || said.state === 'keyed') {
				clearInterval(tick);
				ui.toast(m.claim_done());
				issued = null;
				void live.refresh();
			} else if (said.state === 'expired' || said.state === 'taken') {
				clearInterval(tick);
			}
		}, 3000);
		return () => clearInterval(tick);
	});

	async function copy(what = text, field = 'field') {
		try {
			await navigator.clipboard.writeText(what);
			ui.toast(m.byhand_copied());
		} catch {
			document.getElementById(`${id}-${field}`)?.focus();
		}
	}
</script>

<section class="section" aria-labelledby="{id}-title">
	<div class="group-head">
		<h2 class="group-title" id="{id}-title">{m.byhand_title()}</h2>
	</div>
	{#if !issued}
		<p class="hint">{m.byhand_lead()}</p>
		<div class="actions">
			<button class="btn" disabled={busy} onclick={start}><Icon name="key" busy={busy} />{m.byhand_go()}</button>
		</div>
	{:else}
		<ol class="how">
			<li>{m.byhand_setup()}</li>
			<li>
				<label class="label" for="{id}-field">{issued.field ? m.byhand_field() : m.byhand_field_unknown()}</label>
				<input id="{id}-field" class="mono" readonly value={text} onfocus={(e) => e.currentTarget.select()} />
				<div class="actions"><button class="btn" onclick={() => copy()}><Icon name="copy" />{m.codes_copy()}</button></div>
			</li>
			{#if keys}
				<li>
					<p class="label">{m.byhand_keys()}</p>
					<p class="hint">{m.byhand_keys_why()}</p>
					<label class="label" for="{id}-pin">Server key pin</label>
					<input id="{id}-pin" class="mono" readonly value={keys.line_pin} onfocus={(e) => e.currentTarget.select()} />
					<div class="actions"><button class="btn" onclick={() => copy(keys.line_pin, 'pin')}><Icon name="copy" />{m.codes_copy()}</button></div>
					<label class="label" for="{id}-key">Program key</label>
					<input id="{id}-key" class="mono" readonly value={keys.bytecode_key} onfocus={(e) => e.currentTarget.select()} />
					<div class="actions"><button class="btn" onclick={() => copy(keys.bytecode_key, 'key')}><Icon name="copy" />{m.codes_copy()}</button></div>
				</li>
			{/if}
		</ol>
		<p class="hint">{m.byhand_once({ minutes: Math.round(issued.expires_s / 60) })}</p>
		{#if said?.state === 'taken'}
			<p class="banner warn" role="alert"><Icon name="circle-alert" /><span>{m.wake_claim_taken()}</span></p>
		{:else if said?.state === 'expired'}
			<div class="banner warn" role="alert">
				<Icon name="circle-alert" />
				<p>{m.wake_claim_expired()}</p>
				<button class="btn" onclick={start}>{m.byhand_go()}</button>
			</div>
		{:else if said?.state === 'press'}
			<p class="status" role="status"><Icon name="hand" />{m.wake_claim_press()}</p>
		{:else}
			<p class="status" role="status"><Icon name="loader-circle" busy />{said?.state === 'booted' ? m.wake_claim_booted() : m.byhand_waiting()}</p>
		{/if}
	{/if}
</section>

<style>
	.section { display: grid; gap: var(--s-3); }
	.how { display: grid; gap: var(--s-3); padding-left: var(--s-4); }
	.how li { display: grid; gap: var(--s-2); }
	.how input { width: 100%; }
</style>
