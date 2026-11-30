<script lang="ts">
	// An invitation just made: its link, shown once (the burrow keeps only its digest), to copy
	// or share; said when it also went by mail.
	import { m } from '#lib/paraglide/messages.js';
	import type { Invited } from '#lib/api.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import Icon from './Icon.svelte';

	let { invited }: { invited: Invited } = $props();
	const link = $derived(`${location.origin}/join#${invited.token}`);
	const id = $props.id();

	async function copy() {
		try {
			await navigator.clipboard.writeText(link);
			ui.toast(m.invite_copied());
		} catch {
			document.getElementById(`${id}-link`)?.focus();
		}
	}
	const share = () => navigator.share?.({ title: m.brand_name(), url: link }).catch(() => {});
</script>

<div class="callout invite" role="status">
	<label class="label" for="{id}-link">{invited.mailed ? m.invite_mailed() : m.invite_ready()}</label>
	<input id="{id}-link" class="mono" readonly value={link} onfocus={(e) => e.currentTarget.select()} />
	<div class="actions">
		<button class="btn" onclick={copy}><Icon name="copy" />{m.invite_copy()}</button>
		{#if 'share' in navigator}<button class="btn" onclick={share}><Icon name="external-link" />{m.invite_share()}</button>{/if}
	</div>
	<p class="hint">{m.invite_once()}</p>
</div>

<style>
	.invite input { width: 100%; }
</style>
