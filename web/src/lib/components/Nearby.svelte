<script lang="ts">
	// Rabbits nobody owns, near this browser (the same home network, or the same address): each
	// can be made one's own by proving it is at hand.
	import { m } from '#lib/paraglide/messages.js';
	import type { Nearby } from '#lib/api.ts';
	import { ago } from '#lib/i18n.svelte.ts';
	import { mac as formatMac } from '#lib/format.ts';
	import Claim from './Claim.svelte';
	import Icon from './Icon.svelte';

	interface Props {
		rabbits: Nearby[];
		/** Shown before the person's own rabbits (they have none yet): its gesture is the page's. */
		first?: boolean;
	}
	let { rabbits, first = false }: Props = $props();
	let open = $state<string | null>(null);
</script>

<section class="section" aria-labelledby="nearby-title">
	<div class="group-head">
		<h2 class="group-title" id="nearby-title">{m.nearby_title()}</h2>
	</div>
	<p class="hint">{m.nearby_lead()}</p>
	<ul class="list">
		{#each rabbits as r (r.mac)}
			<li class="nearby">
				<div class="row">
					<Icon name="rabbit" />
					<div class="who">
						<span class="mono">{formatMac(r.mac)}</span>
						<span class="hint">{r.pulse_s !== null ? m.nearby_heard({ ago: ago(r.pulse_s) }) : r.boot_s !== null ? m.rabbit_booted({ ago: ago(r.boot_s) }) : m.rabbit_heard()}</span>
					</div>
					{#if open !== r.mac}
						<button class="btn" class:primary={first} onclick={() => (open = r.mac)} aria-expanded="false">{m.nearby_mine()}</button>
					{/if}
				</div>
				{#if open === r.mac}
					<div class="inset"><Claim mac={r.mac} button={r.button} onclaimed={() => (open = null)} /></div>
				{/if}
			</li>
		{/each}
	</ul>
</section>

<style>
	.section { display: grid; gap: var(--s-3); }
	.nearby { display: grid; gap: var(--s-2); padding: var(--s-3) 0; border-bottom: 1px solid var(--line); }
	.nearby:last-child { border-bottom: 0; }
	.row { display: flex; align-items: center; gap: var(--s-3); flex-wrap: wrap; color: var(--ink-muted); }
	.who { display: grid; flex: 1; min-width: 10rem; color: var(--ink); }
</style>
