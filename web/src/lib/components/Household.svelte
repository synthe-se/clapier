<script lang="ts">
	// The person's households: the name, who is in it, the invitations its owners hand out, and
	// leaving. Owners invite and remove members, make another owner; a member may leave.
	import { m } from '#lib/paraglide/messages.js';
	import { api, type Household, type Invited, type Role } from '#lib/api.ts';
	import { locale } from '#lib/i18n.svelte.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import ConfirmDialog from './ConfirmDialog.svelte';
	import Icon from './Icon.svelte';
	import InviteLink from './InviteLink.svelte';

	const me = $derived(who.account!);
	const day = (s: number) => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(new Date(s * 1000));

	$effect(() => {
		document.title = `${m.household_title()} · ${m.brand_name()}`;
		return () => (document.title = m.brand_name());
	});

	let busy = $state<string | null>(null);
	async function gesture(key: string, run: () => Promise<string | void>) {
		busy = key;
		try {
			const said = await run();
			await who.refresh();
			if (said) ui.toast(said);
		} catch (e) {
			ui.fail(e);
		} finally {
			busy = null;
		}
	}

	let renaming = $state<string | null>(null);
	let draft = $state('');
	const rename = (e: SubmitEvent, h: Household) => {
		e.preventDefault();
		void gesture('rename', async () => {
			await api.renameHousehold(h.id, draft);
			renaming = null;
		});
	};

	const invited = $state<Record<string, Invited>>({});
	const mails = $state<Record<string, string>>({});
	const invite = (e: SubmitEvent, h: Household) => {
		e.preventDefault();
		void gesture(`invite-${h.id}`, async () => {
			invited[h.id] = await api.invite(h.id, mails[h.id]?.trim() || undefined, locale());
			mails[h.id] = '';
		});
	};
	const revoke = (h: Household, id: string) =>
		gesture(`revoke-${id}`, async () => {
			await api.revoke(h.id, id);
			if (invited[h.id]?.id === id) delete invited[h.id];
			return m.invite_revoked();
		});
	const setRole = (h: Household, id: string, role: Role, login: string) =>
		gesture(`role-${id}`, async () => {
			await api.setRole(h.id, id, role);
			return role === 'owner' ? m.household_made_owner({ login }) : m.household_made_member({ login });
		});
	const remove = (h: Household, id: string, login: string) =>
		gesture(`remove-${id}`, async () => {
			await api.removeMember(h.id, id);
			return id === me.id ? m.household_left({ household: h.name }) : m.household_removed({ login });
		});
</script>

<div class="page settings">
	<a class="back-link" href="/" onclick={(e) => route.follow(e, 'burrow')}><Icon name="chevron-left" size={16} />{m.rabbits_title()}</a>
	<div class="page-head">
		<h1>{m.household_title()}</h1>
		<p class="sub">{m.household_lead()}</p>
	</div>

	{#if !who.households.length}
		<div class="empty"><p>{m.household_none()}</p></div>
	{/if}

	{#each who.households as h (h.id)}
		{@const owner = h.role === 'owner'}
		{@const owners = h.members.filter((x) => x.role === 'owner').length}
		<section class="block-section" aria-labelledby="h-{h.id}">
			{#if renaming === h.id}
				<form class="with-button" onsubmit={(e) => rename(e, h)}>
					<label class="sr-only" for="h-name-{h.id}">{m.household_name()}</label>
					<input id="h-name-{h.id}" bind:value={draft} maxlength="48" />
					<button class="btn primary" disabled={busy !== null}>{m.name_save()}</button>
				</form>
			{:else}
				<div class="title-row">
					<h2 class="group-title" id="h-{h.id}">{h.name}</h2>
					{#if owner}<button class="icon-btn" aria-label={m.household_rename({ household: h.name })} onclick={() => ((renaming = h.id), (draft = h.name))}><Icon name="pencil" size={16} /></button>{/if}
					<span class="chip">{owner ? m.role_owner() : m.role_member()}</span>
				</div>
			{/if}
			<p class="hint">{m.household_rabbits({ count: h.rabbits })}</p>

			<h3 class="label">{m.household_members()}</h3>
			<ul class="list">
				{#each h.members as x (x.id)}
					<li class="item">
						<Icon name="user" />
						<div class="grow">
							<p class="item-title">{x.login}{#if x.id === me.id} <span class="muted">({m.household_you()})</span>{/if}</p>
							<p class="hint">{x.role === 'owner' ? m.role_owner() : m.role_member()} · {m.household_since({ date: day(x.since) })}</p>
						</div>
						{#if owner && x.id !== me.id}
							{#if x.role === 'member'}
								<button class="btn ghost" disabled={busy !== null} onclick={() => setRole(h, x.id, 'owner', x.login)}>{m.household_make_owner()}</button>
							{:else}
								<button class="btn ghost" disabled={busy !== null} onclick={() => setRole(h, x.id, 'member', x.login)}>{m.household_make_member()}</button>
							{/if}
							<ConfirmDialog title={m.household_remove_title({ login: x.login })} body={m.household_remove_body({ household: h.name })} confirm={m.remove()} onconfirm={() => remove(h, x.id, x.login)}>
								{#snippet trigger(props)}<button {...props} class="icon-btn" aria-label={m.household_remove_label({ login: x.login })} disabled={busy !== null}><Icon name="trash-2" size={16} /></button>{/snippet}
							</ConfirmDialog>
						{/if}
					</li>
				{/each}
			</ul>

			{#if owner}
				<h3 class="label">{m.household_invite()}</h3>
				<p class="hint">{m.household_invite_help()}</p>
				<form class="form" onsubmit={(e) => invite(e, h)}>
					{#if who.clapier?.mail}
						<div class="field">
							<label for="invite-mail-{h.id}">{m.invite_mail_optional()}</label>
							<input id="invite-mail-{h.id}" type="email" bind:value={mails[h.id]} autocomplete="off" />
						</div>
					{/if}
					<div class="actions"><button class="btn" disabled={busy !== null}><Icon name="link" busy={busy === `invite-${h.id}`} />{m.household_invite_go()}</button></div>
				</form>
				{#if invited[h.id]}<InviteLink invited={invited[h.id]} />{/if}
				{#if h.invitations.length}
					<ul class="list">
						{#each h.invitations as i (i.id)}
							<li class="item">
								<Icon name="link" />
								<p class="grow hint">{m.invite_open_until({ date: day(i.expires) })}</p>
								<button class="btn ghost" disabled={busy !== null} onclick={() => revoke(h, i.id)}>{m.invite_revoke()}</button>
							</li>
						{/each}
					</ul>
				{/if}
			{/if}

			{#if h.members.length > 1}
				<div class="actions">
					<ConfirmDialog title={m.household_leave_title({ household: h.name })} body={owner && owners === 1 ? m.household_leave_last_owner() : m.household_leave_body()} confirm={m.household_leave()} onconfirm={() => remove(h, me.id, me.login)}>
						{#snippet trigger(props)}<button {...props} class="btn ghost" disabled={busy !== null || (owner && owners === 1)}><Icon name="log-out" />{m.household_leave()}</button>{/snippet}
					</ConfirmDialog>
				</div>
				{#if owner && owners === 1}<p class="hint">{m.household_leave_last_owner()}</p>{/if}
			{/if}
		</section>
	{/each}
</div>
