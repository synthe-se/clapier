<script lang="ts">
	// The households one pairs rabbits with. An owner makes an invitation (a code, and a link
	// carrying it), shown once; an owner of another household opens it here, sees who invites
	// them and nothing else, then accepts, turns it down, or turns it down and blocks. Once
	// accepted, each side offers one of its rabbits; when both have, their ears move together.
	// Either side ends it whenever it likes, blocking the other if it wishes.
	import { m } from '#lib/paraglide/messages.js';
	import { locale } from '#lib/i18n.svelte.ts';
	import { live } from '#lib/live.svelte.ts';
	import { partners } from '#lib/partners.svelte.ts';
	import { codeLooksRight, normalizeCode, partnersApi, type Proposed, type Relation } from '#lib/partners.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import ConfirmDialog from './ConfirmDialog.svelte';
	import Icon from './Icon.svelte';
	import Select from './Select.svelte';

	const day = (s: number) => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(new Date(s * 1000));
	$effect(() => {
		document.title = `${m.friends_title()} · ${m.brand_name()}`;
		return () => (document.title = m.brand_name());
	});
	$effect(() => partners.start());

	const owned = $derived(who.households.filter((h) => h.role === 'owner'));
	const view = $derived(partners.state);
	const relationsOf = (h: string) => (view?.relations ?? []).filter((r) => r.household === h);
	const blocksOf = (h: string) => (view?.blocks ?? []).filter((b) => b.household === h);
	const rabbitsOf = (h: string) => (live.status?.rabbits ?? []).filter((r) => r.household === h);
	const rabbitName = (mac: string | null) => (live.status?.rabbits.find((r) => r.mac === mac)?.name ?? m.rabbit_unnamed());

	let busy = $state<string | null>(null);
	async function gesture(key: string, run: () => Promise<string | void>) {
		busy = key;
		try {
			const said = await run();
			await partners.refresh();
			if (said) ui.toast(said);
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = null;
		}
	}

	// ── an invitation made: its code and link, shown once ──
	const made = $state<Record<string, Proposed>>({});
	const link = (p: Proposed) => `${location.origin}/friends#${p.code}`;
	const propose = (h: string) =>
		gesture(`propose-${h}`, async () => {
			made[h] = await partnersApi.propose(h);
		});
	async function copy(text: string) {
		try {
			await navigator.clipboard.writeText(text);
			ui.toast(m.invite_copied());
		} catch {
			// the field is there to select by hand
		}
	}
	const share = (p: Proposed) => navigator.share?.({ title: m.brand_name(), text: m.friends_share_text({ code: p.code }), url: link(p) }).catch(() => {});

	// ── an invitation received: by its link, or typed ──
	let code = $state(route.token && codeLooksRight(route.token) ? route.token : '');
	let peeked = $state<{ household: string; expires: number } | null>(null);
	let taker = $state('');
	$effect(() => {
		if (!taker && owned.length) taker = owned[0].id;
	});
	const peek = (e?: SubmitEvent) => {
		e?.preventDefault();
		return gesture('peek', async () => {
			peeked = await partnersApi.peek(normalizeCode(code));
		});
	};
	$effect(() => {
		// opened by its link: who invites is shown at once
		if (route.token && codeLooksRight(route.token) && who.state === 'signed_in') void peek();
	});
	const answer = (how: 'accept' | 'decline' | 'block') =>
		gesture(how, async () => {
			const c = normalizeCode(code);
			const from = peeked?.household ?? '';
			if (how === 'accept') await partnersApi.accept(c, taker);
			else await partnersApi.decline(c, taker, how === 'block');
			peeked = null;
			code = '';
			return how === 'accept' ? m.friends_accepted({ household: from }) : how === 'block' ? m.friends_blocked({ household: from }) : m.friends_declined({ household: from });
		});

	// ── a relation: each side's rabbit, its end ──
	const offers = $state<Record<string, string>>({});
	const offer = (r: Relation, mac: string | null) =>
		gesture(`offer-${r.id}`, async () => {
			const out = await partnersApi.offer(r.household, r.id, mac);
			await live.refresh();
			if (!mac) return m.friends_offer_withdrawn();
			return out.paired ? m.friends_paired({ name: rabbitName(mac), household: r.other ?? '' }) : m.friends_offered({ name: rabbitName(mac), household: r.other ?? '' });
		});
	const end = (r: Relation, block: boolean) =>
		gesture(`end-${r.id}`, async () => {
			await partnersApi.end(r.household, r.id, block);
			if (r.open) {
				delete made[r.household];
				return m.invite_revoked();
			}
			return block ? m.friends_blocked({ household: r.other ?? '' }) : m.friends_ended({ household: r.other ?? '' });
		});
	const unblock = (h: string, other: string, name: string) =>
		gesture(`unblock-${other}`, async () => {
			await partnersApi.unblock(h, other);
			return m.friends_unblocked({ household: name });
		});
</script>

<div class="page settings">
	<div class="page-head">
		<h1>{m.friends_title()}</h1>
		<p class="sub">{m.friends_lead()}</p>
	</div>

	<section class="block-section" aria-labelledby="friends-received">
		<h2 class="group-title" id="friends-received">{m.friends_received_title()}</h2>
		{#if peeked}
			<div class="callout" role="status">
				<p>{m.friends_invites_you({ household: peeked.household })}</p>
				<p class="hint">{m.friends_invites_help({ date: day(peeked.expires) })}</p>
				{#if owned.length > 1}
					<Select label={m.friends_for_household()} value={taker} options={owned.map((h) => ({ value: h.id, label: h.name }))} onchange={(v) => (taker = v)} />
				{/if}
				{#if owned.length}
					<div class="actions">
						<button class="btn primary" disabled={busy !== null} onclick={() => answer('accept')}><Icon name="check" busy={busy === 'accept'} />{m.friends_accept()}</button>
						<button class="btn" disabled={busy !== null} onclick={() => answer('decline')}><Icon name="x" busy={busy === 'decline'} />{m.friends_decline()}</button>
						<ConfirmDialog title={m.friends_block_title({ household: peeked.household })} body={m.friends_block_body()} confirm={m.friends_block()} onconfirm={() => answer('block')}>
							{#snippet trigger(props)}<button {...props} class="btn ghost" disabled={busy !== null}><Icon name="ban" busy={busy === 'block'} />{m.friends_block()}</button>{/snippet}
						</ConfirmDialog>
					</div>
				{:else}
					<p class="hint">{m.friends_owners_only()}</p>
				{/if}
			</div>
		{:else}
			<form class="with-button" onsubmit={peek}>
				<label class="sr-only" for="friends-code">{m.friends_code_label()}</label>
				<input id="friends-code" class="mono" bind:value={code} placeholder="XXXX-XXXX-XXXX" autocomplete="off" autocapitalize="characters" spellcheck="false" aria-describedby="friends-code-help" />
				<button class="btn" disabled={busy !== null || !codeLooksRight(code)}><Icon name="eye" busy={busy === 'peek'} />{m.friends_code_open()}</button>
			</form>
			<p class="hint" id="friends-code-help">{m.friends_code_help()}</p>
		{/if}
	</section>

	{#each who.households as h (h.id)}
		{@const owner = h.role === 'owner'}
		{@const mine = rabbitsOf(h.id)}
		<section class="block-section" aria-labelledby="friends-h-{h.id}">
			<div class="title-row">
				<h2 class="group-title" id="friends-h-{h.id}">{h.name}</h2>
				<span class="chip">{owner ? m.role_owner() : m.role_member()}</span>
			</div>

			{#if relationsOf(h.id).some((r) => !r.open)}
				<ul class="list">
					{#each relationsOf(h.id).filter((r) => !r.open) as r (r.id)}
						<li class="item relation">
							<Icon name="users" />
							<div class="grow">
								<p class="item-title">{r.other ?? m.friends_unknown_household()}</p>
								<p class="hint">
									{#if r.paired}
										{m.friends_state_paired({ mine: rabbitName(r.offered), theirs: r.their_rabbit ?? m.rabbit_unnamed() })}
									{:else if r.offered && !r.they_offered}
										{m.friends_state_waiting({ mine: rabbitName(r.offered), household: r.other ?? '' })}
									{:else if !r.offered && r.they_offered}
										{m.friends_state_theirs({ theirs: r.their_rabbit ?? m.rabbit_unnamed() })}
									{:else}
										{m.friends_state_none()}
									{/if}
									{#if r.accepted} · {m.household_since({ date: day(r.accepted) })}{/if}
								</p>
								{#if owner}
									<div class="inline">
										<Select
											label={m.friends_offer_label()}
											value={offers[r.id] ?? r.offered ?? ''}
											options={mine.map((x) => ({ value: x.mac, label: x.name ?? m.rabbit_unnamed() }))}
											placeholder={m.partner_pick_placeholder()}
											onchange={(v) => (offers[r.id] = v)}
										/>
										<button class="btn primary" disabled={busy !== null || !(offers[r.id] ?? r.offered) || (offers[r.id] ?? r.offered) === r.offered} onclick={() => offer(r, offers[r.id] ?? null)}>
											<Icon name="link" busy={busy === `offer-${r.id}`} />{m.partner_pair()}
										</button>
									</div>
									<div class="actions">
										{#if r.offered}
											<button class="btn ghost" disabled={busy !== null} onclick={() => offer(r, null)}><Icon name="x" />{m.friends_offer_withdraw()}</button>
										{/if}
										<span class="grow"></span>
										<ConfirmDialog title={m.friends_end_title({ household: r.other ?? '' })} body={m.friends_end_body()} confirm={m.friends_end()} onconfirm={() => end(r, false)}>
											{#snippet trigger(props)}<button {...props} class="btn ghost" disabled={busy !== null}>{m.friends_end()}</button>{/snippet}
										</ConfirmDialog>
										<ConfirmDialog title={m.friends_block_title({ household: r.other ?? '' })} body={m.friends_block_body()} confirm={m.friends_end_block()} onconfirm={() => end(r, true)}>
											{#snippet trigger(props)}<button {...props} class="btn ghost" disabled={busy !== null}><Icon name="ban" />{m.friends_end_block()}</button>{/snippet}
										</ConfirmDialog>
									</div>
								{/if}
							</div>
						</li>
					{/each}
				</ul>
			{:else}
				<p class="hint">{m.friends_none()}</p>
			{/if}

			{#if owner}
				<h3 class="label">{m.friends_invite_title()}</h3>
				<p class="hint">{m.friends_invite_help()}</p>
				<div class="actions"><button class="btn" disabled={busy !== null} onclick={() => propose(h.id)}><Icon name="link" busy={busy === `propose-${h.id}`} />{m.friends_invite_go()}</button></div>
				{#if made[h.id]}
					{@const p = made[h.id]}
					<div class="callout invite" role="status">
						<p class="label">{m.friends_code_ready()}</p>
						<p class="code mono">{p.code}</p>
						<label class="label" for="friends-link-{h.id}">{m.friends_link_label()}</label>
						<input id="friends-link-{h.id}" class="mono" readonly value={link(p)} onfocus={(e) => e.currentTarget.select()} />
						<div class="actions">
							<button class="btn" onclick={() => copy(link(p))}><Icon name="copy" />{m.invite_copy()}</button>
							{#if 'share' in navigator}<button class="btn" onclick={() => share(p)}><Icon name="external-link" />{m.invite_share()}</button>{/if}
						</div>
						<p class="hint">{m.friends_code_once({ date: day(p.expires) })}</p>
					</div>
				{/if}
				{#if relationsOf(h.id).some((r) => r.open)}
					<ul class="list">
						{#each relationsOf(h.id).filter((r) => r.open) as r (r.id)}
							<li class="item">
								<Icon name="link" />
								<p class="grow hint">{m.invite_open_until({ date: day(r.expires ?? 0) })}</p>
								<button class="btn ghost" disabled={busy !== null} onclick={() => end(r, false)}>{m.invite_revoke()}</button>
							</li>
						{/each}
					</ul>
				{/if}
				{#if blocksOf(h.id).length}
					<h3 class="label">{m.friends_blocks_title()}</h3>
					<ul class="list">
						{#each blocksOf(h.id) as b (b.other)}
							<li class="item">
								<Icon name="ban" />
								<p class="grow">{b.name ?? m.friends_unknown_household()} <span class="hint">· {m.household_since({ date: day(b.since) })}</span></p>
								<button class="btn ghost" disabled={busy !== null} onclick={() => unblock(h.id, b.other, b.name ?? '')}><Icon name="check" busy={busy === `unblock-${b.other}`} />{m.friends_unblock()}</button>
							</li>
						{/each}
					</ul>
				{/if}
			{/if}
		</section>
	{/each}
</div>

<style>
	.relation .grow { display: grid; gap: var(--s-2); min-width: 0; }
	.inline { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: var(--s-2); align-items: end; }
	.inline .btn, .actions .btn { min-height: var(--control-h); }
	.actions { display: flex; flex-wrap: wrap; gap: var(--s-2); align-items: center; }
	.actions .grow { flex: 1; }
	.invite input { width: 100%; }
	.code { margin: 0; font-size: 1.5rem; letter-spacing: 0.08em; overflow-wrap: anywhere; }
	@media (max-width: 420px) {
		.inline { grid-template-columns: minmax(0, 1fr); }
	}
</style>
