<script lang="ts">
	// A rabbit's partner ("mariage d'oreilles"), one fold of its tile's accordion, closed until
	// asked for: its heading says who the partner is and whether it can be reached. Inside: who it is, whether a move would reach it, and the
	// live hint when either one's ears move by hand. To an owner of the household: pairing it with
	// another of its rabbits, or ending the pair (with a friend's rabbit: the household's relations
	// page). To anyone who drives it: a voice or a sound sent to its partner. Every outcome is said
	// once, in a toast and its live region; the hint has a live region of its own.
	import { m } from '#lib/paraglide/messages.js';
	import { ApiError, type Rabbit, type Sound } from '#lib/api.ts';
	import { live } from '#lib/live.svelte.ts';
	import { partners } from '#lib/partners.svelte.ts';
	import { canRecord, hint, partnersApi, record, voiceOf, wav, VOICE_MAX_S } from '#lib/partners.ts';
	import { route } from '#lib/route.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { Accordion } from 'bits-ui';
	import ConfirmDialog from './ConfirmDialog.svelte';
	import Icon from './Icon.svelte';
	import Select from './Select.svelte';

	interface Props {
		rabbit: Rabbit;
		/** The person owns its household: may pair and unpair it. */
		owner: boolean;
		/** Its name as the tile says it. */
		name: string;
		/** The sounds it may send: the tribe's and its household's. */
		sounds: Sound[];
	}
	let { rabbit, owner, name, sounds }: Props = $props();
	const id = $props.id();

	$effect(() => partners.start());
	const pair = $derived(partners.pair(rabbit.mac));
	const partner = $derived(pair?.partner ?? null);
	const partnerName = $derived(partner?.name ?? m.rabbit_unnamed());
	const said = $derived.by(() => {
		const h = hint(pair);
		if (!h) return '';
		const words = { partner_moved: m.partner_hint_moved, followed: m.partner_hint_followed, away: m.partner_hint_away, silent: m.partner_hint_silent };
		return words[h.kind]({ partner: partnerName, name });
	});

	// the household's other rabbits, not paired yet
	const candidates = $derived(
		(live.status?.rabbits ?? [])
			.filter((r) => r.mac !== rabbit.mac && r.household === rabbit.household && !partners.pair(r.mac)?.partner)
			.map((r) => ({ value: r.mac, label: r.name ?? m.rabbit_unnamed() }))
	);
	let chosen = $state('');

	let busy = $state<string | null>(null);
	async function gesture(key: string, run: () => Promise<string>) {
		busy = key;
		try {
			ui.toast(await run());
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = null;
		}
	}

	const pairWith = () =>
		gesture('pair', async () => {
			const other = candidates.find((c) => c.value === chosen)?.label ?? '';
			await partnersApi.pair(rabbit.mac, chosen);
			chosen = '';
			await partners.refresh();
			return m.partner_paired({ name, partner: other });
		});
	const unpair = () =>
		gesture('unpair', async () => {
			const was = partnerName;
			await partnersApi.unpair(rabbit.mac);
			await partners.refresh();
			return m.partner_unpaired({ name, partner: was });
		});

	// ── a message to the partner: a voice, recorded here or chosen, or a sound of the library ──
	const recordable = canRecord();
	// the burrow makes a voice the rabbit's MP3 only where it has LAME
	const voice = $derived(partners.state?.voice ?? false);
	let recording = $state<{ stop: () => Promise<ArrayBuffer>; cancel: () => void } | null>(null);
	let elapsed = $state(0);
	let clock: ReturnType<typeof setInterval> | undefined;

	const sendVoice = (encoded: ArrayBuffer) =>
		gesture('voice', async () => {
			const { samples, cut } = await voiceOf(encoded).catch(() => {
				throw new ApiError('message_undecodable');
			});
			await partnersApi.voice(rabbit.mac, wav(samples));
			return cut ? m.message_sent_cut({ partner: partnerName, seconds: VOICE_MAX_S }) : m.message_sent({ partner: partnerName });
		});

	async function startRecording() {
		try {
			recording = await record();
		} catch {
			ui.toast(m.message_mic_refused(), true);
			return;
		}
		elapsed = 0;
		clock = setInterval(() => {
			elapsed += 1;
			if (elapsed >= VOICE_MAX_S) void stopRecording();
		}, 1000);
	}
	async function stopRecording() {
		clearInterval(clock);
		const r = recording;
		recording = null;
		if (r) await sendVoice(await r.stop());
	}
	function cancelRecording() {
		clearInterval(clock);
		recording?.cancel();
		recording = null;
	}
	$effect(() => () => cancelRecording());

	let clipPicker = $state<HTMLInputElement>();
	const sendClip = async (file: File | undefined) => {
		if (!file) return;
		const bytes = await file.arrayBuffer();
		if (clipPicker) clipPicker.value = '';
		await sendVoice(bytes);
	};

	let sound = $state('');
	const soundOptions = $derived(sounds.map((s) => ({ value: s.path, label: s.path.split('/').pop()!.replace(/\.mp3$/, '') })));
	const sendSound = () =>
		gesture('sound', async () => {
			const picked = sounds.find((s) => s.path === sound);
			if (!picked) return '';
			await partnersApi.sound(rabbit.mac, picked.path, picked.household ?? null);
			return m.message_sent({ partner: partnerName });
		});
</script>

<Accordion.Item value="partner" class="more-item">
	<Accordion.Header level={4}>
		<Accordion.Trigger class="more-trigger">
			<Icon name="heart" />
			<span class="heading">
				<span>{m.partner_title()}</span>
				{#if partner}
					<span class="with">
						<span class="dot" class:on={partner.awake} aria-hidden="true"></span>
						{partnerName}<span class="sr-only">, {partner.awake ? m.rabbit_awake() : m.partner_asleep()}</span>
					</span>
				{/if}
			</span>
			<Icon name="chevron-down" class="chev" />
		</Accordion.Trigger>
	</Accordion.Header>
	<!-- always there, open or closed, so that a screen reader hears what it comes to say -->
	<p class="news" class:quiet={!said} role="status">{#if said}<Icon name="ear" size={16} />{said}{/if}</p>
	<Accordion.Content class="more-body">
	{#if partner}
		<p class="hint">
			{partner.household ? m.partner_with_friend({ partner: partnerName, household: partner.household }) : m.partner_with({ partner: partnerName })}
			· {partner.awake ? m.rabbit_awake() : m.partner_asleep()}
		</p>
	{:else if pair}
		<p class="hint">{m.partner_none({ name })}</p>
	{/if}

	{#if partner}
		<div class="block" role="group" aria-labelledby="{id}-msg">
			<p class="label" id="{id}-msg">{m.message_title({ partner: partnerName })}</p>
			<div class="actions">
				{#if recording}
					<button class="btn primary" onclick={stopRecording}><Icon name="send" />{m.message_record_stop({ seconds: elapsed })}</button>
					<button class="btn ghost" onclick={cancelRecording}><Icon name="x" />{m.cancel()}</button>
				{:else if voice}
					{#if recordable}
						<button class="btn" disabled={busy !== null || !partner.awake} onclick={startRecording}><Icon name="mic" busy={busy === 'voice'} />{m.message_record()}</button>
					{/if}
					<input bind:this={clipPicker} id="{id}-clip" class="sr-only" type="file" accept="audio/*" capture="user" disabled={busy !== null || !partner.awake} onchange={(e) => sendClip(e.currentTarget.files?.[0])} />
					<label class="btn" class:disabled={busy !== null || !partner.awake} for="{id}-clip"><Icon name="upload" busy={!recordable && busy === 'voice'} />{m.message_clip()}</label>
				{/if}
			</div>
			{#if !voice}
				<p class="hint">{m.message_no_voice()}</p>
			{:else}
				{#if !recordable}
					<p class="hint">{m.message_record_needs_https()}</p>
				{/if}
				<p class="hint">{m.message_head({ name, partner: partnerName })}</p>
			{/if}
			{#if soundOptions.length}
				<div class="inline">
					<Select label={m.message_sound()} value={sound} options={soundOptions} placeholder={m.sound_pick()} onchange={(v) => (sound = v)} />
					<button class="btn" disabled={!sound || busy !== null || !partner.awake} onclick={sendSound}><Icon name="send" busy={busy === 'sound'} />{m.message_send()}</button>
				</div>
			{/if}
			{#if !partner.awake}<p class="hint">{m.message_partner_away({ partner: partnerName })}</p>{/if}
		</div>
	{/if}

	{#if owner}
		{#if partner}
			<div class="actions end">
				<ConfirmDialog title={m.partner_unpair_title({ name, partner: partnerName })} body={m.partner_unpair_body()} confirm={m.partner_unpair()} onconfirm={unpair}>
					{#snippet trigger(props)}
						<button {...props} class="btn ghost" disabled={busy !== null}><Icon name="x" busy={busy === 'unpair'} />{m.partner_unpair()}</button>
					{/snippet}
				</ConfirmDialog>
			</div>
		{:else if pair}
			{#if candidates.length}
				<div class="inline">
					<Select label={m.partner_pick({ name })} value={chosen} options={candidates} placeholder={m.partner_pick_placeholder()} onchange={(v) => (chosen = v)} />
					<button class="btn primary" disabled={!chosen || busy !== null} onclick={pairWith}><Icon name="link" busy={busy === 'pair'} />{m.partner_pair()}</button>
				</div>
				<p class="hint">{m.partner_help()}</p>
			{/if}
			<p class="hint"><a href="/friends" onclick={(e) => route.follow(e, 'friends')}>{m.partner_friends_link()}</a></p>
		{/if}
	{/if}
	</Accordion.Content>
</Accordion.Item>

<style>
	.heading { display: flex; flex-wrap: wrap; align-items: baseline; gap: 0 var(--s-3); min-width: 0; }
	.with { display: inline-flex; align-items: baseline; gap: 6px; font: var(--t-secondary); color: var(--ink-muted); overflow-wrap: anywhere; }
	/* awake: a filled disc; otherwise an empty ring (two shapes, never colour alone) */
	.dot { width: 8px; height: 8px; border-radius: var(--radius-pill); border: 1.5px solid currentColor; flex: none; transform: translateY(-1px); }
	.dot.on { background: var(--status-ok); border-color: var(--status-ok); }
	.news { margin: 0 var(--s-1) var(--s-2); display: flex; align-items: center; gap: 6px; padding: var(--s-1) var(--s-2); border-radius: var(--radius); background: var(--accent-wash); font: var(--t-secondary); font-weight: 600; color: var(--ink); }
	.news.quiet { position: absolute; width: 1px; height: 1px; padding: 0; overflow: hidden; clip-path: inset(50%); }
	.block { display: grid; gap: var(--s-2); }
	.inline { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--s-2); align-items: end; }
	.inline .btn { min-height: var(--control-h); }
	.actions { display: flex; flex-wrap: wrap; gap: var(--s-2); }
	.actions.end { justify-content: flex-end; }
	.actions .btn { min-height: var(--control-h); }
	label.btn { cursor: pointer; }
	label.btn.disabled { opacity: 0.55; pointer-events: none; }
	input.sr-only:focus-visible + label.btn { outline: 2px solid var(--accent); outline-offset: 2px; }
</style>
