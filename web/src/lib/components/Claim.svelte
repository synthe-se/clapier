<script lang="ts">
	// Proving a rabbit is at hand, to make it one's own: its three body lights show colours the
	// person picks out (twice), or (where clapier hears the rabbit, at home) one press on its
	// head. The lights go out whatever the outcome.
	import { m } from '#lib/paraglide/messages.js';
	import { api } from '#lib/api.ts';
	import { errorText } from '#lib/errors.ts';
	import { live } from '#lib/live.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import Icon from './Icon.svelte';

	interface Props {
		mac: string;
		/** Its button can prove it (clapier hears it). */
		button: boolean;
		household?: string;
		/** One of the person's own rabbits that lost its key: paired again by its button only. */
		pairing?: boolean;
		onclaimed: () => void;
	}
	let { mac, button, household, pairing = false, onclaimed }: Props = $props();
	const id = $props.id();

	// the six colours, in the burrow's order (claim.rs PALETTE), named: never colour alone
	const COLOURS: { label: () => string; css: string }[] = [
		{ label: m.claim_red, css: '#e5312f' },
		{ label: m.color_green, css: '#2fbf4f' },
		{ label: m.color_blue, css: '#2b6bff' },
		{ label: m.color_yellow, css: '#f2c200' },
		{ label: m.color_pink, css: '#e23fd0' },
		{ label: m.color_white, css: '#ffffff' }
	];
	const PLACES = [m.claim_left, m.claim_middle, m.claim_right];

	let step = $state<'choose' | 'colours' | 'button'>('choose');
	let round = $state(1);
	let rounds = $state(2);
	let picks = $state<(number | null)[]>([null, null, null]);
	let busy = $state(false);
	let error = $state('');
	let until = $state(0);

	async function begin(proof: 'colours' | 'button') {
		error = '';
		busy = true;
		try {
			const s = await api.claim(mac, proof, household);
			step = proof;
			round = s.round ?? 1;
			rounds = s.rounds ?? 2;
			picks = [null, null, null];
			until = Date.now() + s.expires_s * 1000;
			ui.say(proof === 'colours' ? m.claim_colours_now({ round, rounds }) : m.claim_button_now());
		} catch (e) {
			error = errorText(e);
		} finally {
			busy = false;
		}
	}

	async function answer(e: SubmitEvent) {
		e.preventDefault();
		if (picks.some((p) => p === null)) {
			error = m.claim_pick_all();
			return;
		}
		error = '';
		busy = true;
		try {
			const r = await api.answer(mac, picks as [number, number, number]);
			if (r.claimed) {
				await live.refresh();
				ui.toast(m.claim_done());
				onclaimed();
				return;
			}
			round = r.round ?? round + 1;
			picks = [null, null, null];
			ui.say(m.claim_colours_now({ round, rounds }));
			document.getElementById(`${id}-round`)?.focus();
		} catch (err) {
			error = errorText(err);
			step = 'choose';
		} finally {
			busy = false;
		}
	}

	// the button: the burrow hears the press; the page sees the rabbit become the person's (or,
	// pairing, its line keyed again)
	$effect(() => {
		if (step !== 'button') return;
		const r = live.status?.rabbits.find((r) => r.mac === mac);
		if (r && (!pairing || r.line?.keyed)) {
			ui.toast(pairing ? m.claim_paired() : m.claim_done());
			onclaimed();
		}
	});
	let now = $state(Date.now());
	$effect(() => {
		if (step !== 'button') return;
		const t = setInterval(() => {
			now = Date.now();
			void live.refresh();
		}, 2000);
		return () => clearInterval(t);
	});
	const expired = $derived(step === 'button' && now > until);

	async function cancel() {
		await api.cancelClaim(mac).catch(() => {});
		step = 'choose';
		error = '';
	}
</script>

<div class="claim">
	{#if step === 'choose' && pairing}
		<div class="actions">
			<button class="btn primary" disabled={busy} onclick={() => begin('button')}><Icon name="hand" busy={busy} />{m.claim_by_button()}</button>
			<button class="btn ghost" onclick={onclaimed}>{m.cancel()}</button>
		</div>
	{:else if step === 'choose'}
		<p>{m.claim_why()}</p>
		<div class="actions">
			<button class="btn primary" disabled={busy} onclick={() => begin('colours')}><Icon name="palette" busy={busy} />{m.claim_by_colours()}</button>
			{#if button}<button class="btn" disabled={busy} onclick={() => begin('button')}><Icon name="hand" />{m.claim_by_button()}</button>{/if}
		</div>
	{:else if step === 'colours'}
		<form class="colours" onsubmit={answer} aria-labelledby="{id}-round">
			<p id="{id}-round" tabindex="-1" class="label">{m.claim_round({ round, rounds })}</p>
			<p class="hint">{m.claim_colours_help()}</p>
			{#each PLACES as place, i (i)}
				<fieldset class="place">
					<legend class="label">{place()}</legend>
					<div class="swatches">
						{#each COLOURS as c, n (n)}
							<label class="swatch-pick">
								<input type="radio" name="{id}-place-{i}" value={n} checked={picks[i] === n} onchange={() => (picks[i] = n)} />
								<span class="dot" style:background={c.css} aria-hidden="true"></span>
								<span class="name">{c.label()}</span>
							</label>
						{/each}
					</div>
				</fieldset>
			{/each}
			<div class="actions">
				<button type="button" class="btn ghost" onclick={cancel}>{m.cancel()}</button>
				<button class="btn primary" disabled={busy}><Icon name="check" busy={busy} />{round < rounds ? m.claim_next() : m.claim_answer()}</button>
			</div>
		</form>
	{:else}
		{#if expired}
			<p class="callout warn"><span class="warn-text">{m.claim_button_expired()}</span></p>
			<div class="actions"><button class="btn" onclick={() => begin('button')}>{m.retry()}</button></div>
		{:else}
			<p class="status" role="status"><Icon name="loader-circle" busy />{m.claim_button_now()}</p>
			<p class="hint">{m.claim_button_help()}</p>
			<div class="actions"><button class="btn ghost" onclick={cancel}>{m.cancel()}</button></div>
		{/if}
	{/if}
	{#if error}<p class="form-error" role="alert">{error}</p>{/if}
</div>

<style>
	.claim { display: grid; gap: var(--s-3); }
	.claim p { margin: 0; }
	.colours { display: grid; gap: var(--s-3); }
	.place { border: 0; margin: 0; padding: 0; display: grid; gap: var(--s-1); }
	.swatches { display: grid; grid-template-columns: repeat(auto-fill, minmax(6.5rem, 1fr)); gap: var(--s-1); }
	.swatch-pick { display: flex; align-items: center; gap: var(--s-2); min-height: var(--control-h); padding: 0 var(--s-2); border: 1px solid var(--line); border-radius: var(--radius); cursor: pointer; background: var(--ground); }
	.swatch-pick:has(input:checked) { border-color: var(--accent); background: var(--accent-wash); font-weight: 600; }
	.swatch-pick:has(input:focus-visible) { outline: 3px solid var(--accent); outline-offset: 2px; }
	.swatch-pick input { position: absolute; opacity: 0; width: 1px; height: 1px; }
	.dot { width: 18px; height: 18px; border-radius: var(--radius-pill); box-shadow: 0 0 0 1px var(--line); flex: none; }
	.name { font: var(--t-secondary); }
	.status { display: flex; align-items: center; gap: var(--s-2); color: var(--ink-muted); }
</style>
