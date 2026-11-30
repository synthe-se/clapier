<script lang="ts">
	// Recovery codes, shown once: what gets a person back in when every passkey (or the
	// password) is lost. Copied, saved as a file, or written down; the page moves on only when
	// the person says they kept them.
	import { m } from '#lib/paraglide/messages.js';
	import { ui } from '#lib/ui.svelte.ts';
	import Icon from './Icon.svelte';

	interface Props {
		codes: string[];
		login: string;
		ondone: () => void;
	}
	let { codes, login, ondone }: Props = $props();
	let kept = $state(false);

	const text = $derived(`${m.codes_file_head({ login })}\n\n${codes.join('\n')}\n`);
	let url = $state<string | null>(null);
	$effect(() => {
		const u = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
		url = u;
		return () => URL.revokeObjectURL(u);
	});

	async function copy() {
		try {
			await navigator.clipboard.writeText(codes.join('\n'));
			ui.toast(m.codes_copied());
		} catch {
			ui.toast(m.codes_copy_failed(), true);
		}
	}
	const focus = (el: HTMLElement) => el.focus();
</script>

<div class="page narrow">
	<section class="card" aria-labelledby="codes-title">
		<h1 id="codes-title" tabindex="-1" {@attach focus}>{m.codes_title()}</h1>
		<p>{m.codes_lead()}</p>
		<ol class="codes mono" aria-label={m.account_codes()}>
			{#each codes as c (c)}<li>{c}</li>{/each}
		</ol>
		<div class="actions">
			<button class="btn" onclick={copy}><Icon name="copy" />{m.codes_copy()}</button>
			{#if url}<a class="btn" href={url} download="clapier-recovery-codes.txt"><Icon name="download" />{m.codes_save()}</a>{/if}
		</div>
		<p class="hint">{m.codes_how()}</p>
		<label class="check"><input type="checkbox" bind:checked={kept} />{m.codes_kept()}</label>
		<div class="actions end">
			<button class="btn primary big" disabled={!kept} onclick={ondone}>{m.codes_done()}</button>
		</div>
	</section>
</div>

