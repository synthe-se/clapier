<script lang="ts">
	// The person's account: how they get in (passkeys, a password), their address, their
	// recovery codes, the devices signed in, what they can take away, and leaving. To the one
	// running the clapier, inviting people to it.
	import { m } from '#lib/paraglide/messages.js';
	import { api, type Invited } from '#lib/api.ts';
	import { errorText } from '#lib/errors.ts';
	import { locale } from '#lib/i18n.svelte.ts';
	import { cancelled, passkeysHere } from '#lib/passkey.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import ConfirmDialog from './ConfirmDialog.svelte';
	import Icon from './Icon.svelte';
	import InviteLink from './InviteLink.svelte';

	const a = $derived(who.account!);
	const c = $derived(who.clapier!);
	const here = $derived(passkeysHere(c));
	const day = (s: number) => new Intl.DateTimeFormat(locale(), { dateStyle: 'medium' }).format(new Date(s * 1000));
	// the last way in stays: a passkey, or a password where passwords are a way in
	const ways = $derived(a.passkeys.length + (c.passwords && a.password ? 1 : 0));

	$effect(() => {
		document.title = `${m.account_title()} · ${m.brand_name()}`;
		return () => (document.title = m.brand_name());
	});

	let busy = $state<string | null>(null);
	async function gesture(key: string, run: () => Promise<string | void>) {
		busy = key;
		try {
			const said = await run();
			if (said) ui.toast(said);
		} catch (e) {
			if (cancelled(e)) ui.toast(m.door_passkey_cancelled());
			else ui.fail(e);
		} finally {
			busy = null;
		}
	}

	// ── passkeys ──
	const addPasskey = () =>
		gesture('add', async () => {
			await who.addPasskey('add');
			return m.account_passkey_added();
		});
	let renaming = $state<string | null>(null);
	let draft = $state('');
	const rename = (e: SubmitEvent, id: string) => {
		e.preventDefault();
		void gesture('rename', async () => {
			await api.renamePasskey(id, draft);
			renaming = null;
			await who.refresh();
		});
	};
	const removePasskey = (id: string, name: string) =>
		gesture(`remove-${id}`, async () => {
			await api.removePasskey(id);
			await who.refresh();
			return m.account_passkey_removed({ name });
		});

	// ── password ──
	let current = $state('');
	let next = $state('');
	let pwError = $state('');
	function setPassword(e: SubmitEvent) {
		e.preventDefault();
		pwError = '';
		if (next.length < 10) {
			pwError = m.door_password_short();
			return;
		}
		void gesture('password', async () => {
			try {
				await api.password(next, a.password ? current : undefined);
			} catch (err) {
				pwError = errorText(err);
				return;
			}
			current = next = '';
			await who.refresh();
			return m.account_password_saved();
		});
	}

	// ── address ──
	let address = $state('');
	let editingAddress = $state(false);
	function saveAddress(e: SubmitEvent) {
		e.preventDefault();
		void gesture('email', async () => {
			await api.email(address.trim() || null);
			editingAddress = false;
			await who.refresh();
			return address.trim() ? m.account_email_sent({ address: address.trim() }) : m.account_email_removed();
		});
	}
	const resend = () =>
		gesture('resend', async () => {
			await api.email(a.email!.address);
			return m.account_email_sent({ address: a.email!.address });
		});

	// ── codes, devices ──
	const newCodes = () =>
		gesture('codes', async () => {
			const r = await api.recoveryCodes();
			who.codes = r.recovery_codes;
			await who.refresh();
		});
	const everywhere = () =>
		gesture('everywhere', async () => {
			await api.signOutEverywhere();
			await who.refresh();
		});

	// ── leaving ──
	let leaving = $state(false);
	let confirmLogin = $state('');
	let confirmPassword = $state('');
	let leaveError = $state('');
	async function deleteAccount(e: SubmitEvent) {
		e.preventDefault();
		leaveError = '';
		busy = 'delete';
		try {
			await api.deleteAccount(confirmLogin, a.password ? confirmPassword : undefined);
			route.go('burrow');
			await who.refresh();
			ui.toast(m.account_deleted());
		} catch (err) {
			leaveError = errorText(err);
		} finally {
			busy = null;
		}
	}

	// ── the clapier (to the one running it) ──
	let invited = $state<Invited | null>(null);
	let inviteMail = $state('');
	const inviteClapier = (e: SubmitEvent) => {
		e.preventDefault();
		void gesture('invite', async () => {
			invited = await api.inviteClapier(inviteMail.trim() || undefined, locale());
			inviteMail = '';
			await who.refresh();
		});
	};
	const revokeClapier = (id: string) =>
		gesture(`revoke-${id}`, async () => {
			await api.revokeClapier(id);
			if (invited?.id === id) invited = null;
			await who.refresh();
			return m.invite_revoked();
		});
</script>

<div class="page settings">
	<a class="back-link" href="/" onclick={(e) => route.follow(e, 'burrow')}><Icon name="chevron-left" size={16} />{m.rabbits_title()}</a>
	<div class="page-head">
		<h1>{m.account_title()}</h1>
		<p class="sub">{m.account_lead({ login: a.login, since: day(a.created) })}</p>
	</div>

	<section class="block-section" aria-labelledby="ways-title">
		<h2 class="group-title" id="ways-title">{m.account_ways()}</h2>
		{#if a.passkeys.length}
			<ul class="list">
				{#each a.passkeys as p (p.id)}
					<li class="item">
						<Icon name="key" />
						{#if renaming === p.id}
							<form class="with-button grow" onsubmit={(e) => rename(e, p.id)}>
								<label class="sr-only" for="pk-{p.id}">{m.account_passkey_name()}</label>
								<input id="pk-{p.id}" bind:value={draft} maxlength="48" />
								<button class="btn primary" disabled={busy !== null}>{m.name_save()}</button>
							</form>
						{:else}
							<div class="grow">
								<p class="item-title">{p.name}{#if p.synced}<span class="chip">{m.account_passkey_synced()}</span>{/if}</p>
								<p class="hint">{m.account_passkey_facts({ added: day(p.added), used: p.used ? day(p.used) : m.account_never() })}</p>
							</div>
							<button class="icon-btn" aria-label={m.name_edit({ name: p.name })} onclick={() => ((renaming = p.id), (draft = p.name))}><Icon name="pencil" size={16} /></button>
							<ConfirmDialog title={m.account_passkey_remove_title({ name: p.name })} body={m.account_passkey_remove_body()} confirm={m.remove()} onconfirm={() => removePasskey(p.id, p.name)}>
								{#snippet trigger(props)}
									<button {...props} class="icon-btn" aria-label={m.account_passkey_remove_label({ name: p.name })} disabled={ways <= 1 || busy !== null} title={ways <= 1 ? m.account_last_way() : undefined}><Icon name="trash-2" size={16} /></button>
								{/snippet}
							</ConfirmDialog>
						{/if}
					</li>
				{/each}
			</ul>
			{#if ways <= 1}<p class="hint">{m.account_last_way()}</p>{/if}
		{/if}
		{#if here}
			<div class="actions"><button class="btn" disabled={busy !== null} onclick={addPasskey}><Icon name="key" busy={busy === 'add'} />{m.account_passkey_add()}</button></div>
		{:else if c.passkeys}
			<p class="hint">{m.account_passkey_elsewhere({ origin: c.passkeys.replace(/^https?:\/\//, '') })}</p>
		{/if}

		{#if c.passwords}
			<form class="form" onsubmit={setPassword} aria-labelledby="pw-title">
				<h3 class="label" id="pw-title">{a.password ? m.account_password_change() : m.account_password_set()}</h3>
				{#if a.password}
					<div class="field">
						<label for="pw-current">{m.account_password_current()}</label>
						<input id="pw-current" type="password" bind:value={current} autocomplete="current-password" />
					</div>
				{/if}
				<div class="field">
					<label for="pw-next">{m.account_password_new()}</label>
					<input id="pw-next" type="password" bind:value={next} autocomplete="new-password" aria-describedby="pw-help" />
					<span class="help" id="pw-help">{m.door_password_help()}</span>
				</div>
				{#if pwError}<p class="form-error" role="alert">{pwError}</p>{/if}
				<div class="actions"><button class="btn" disabled={busy !== null}><Icon name="check" busy={busy === 'password'} />{m.account_password_go()}</button></div>
			</form>
		{/if}
	</section>

	{#if c.mail}
		<section class="block-section" aria-labelledby="email-title">
			<h2 class="group-title" id="email-title">{m.door_email()}</h2>
			<p class="hint">{m.account_email_why()}</p>
			{#if a.email && !editingAddress}
				<div class="item">
					<Icon name="mail" />
					<div class="grow">
						<p class="item-title">{a.email.address} {#if a.email.verified}<span class="chip accent">{m.account_email_verified()}</span>{:else}<span class="chip warn">{m.account_email_unverified()}</span>{/if}</p>
						{#if !a.email.verified}<p class="hint">{m.account_email_check()}</p>{/if}
					</div>
				</div>
				<div class="actions">
					{#if !a.email.verified}<button class="btn" disabled={busy !== null} onclick={resend}><Icon name="mail" busy={busy === 'resend'} />{m.account_email_resend()}</button>{/if}
					<button class="btn ghost" onclick={() => ((editingAddress = true), (address = a.email?.address ?? ''))}>{m.account_email_change()}</button>
				</div>
			{:else}
				<form class="form" onsubmit={saveAddress}>
					<div class="field">
						<label for="email-new">{m.door_email()}</label>
						<input id="email-new" type="email" bind:value={address} autocomplete="email" />
					</div>
					<div class="actions">
						{#if a.email}<button type="button" class="btn ghost" onclick={() => (editingAddress = false)}>{m.cancel()}</button>{/if}
						<button class="btn" disabled={busy !== null}><Icon name="mail" busy={busy === 'email'} />{m.account_email_go()}</button>
					</div>
				</form>
			{/if}
		</section>
	{/if}

	<section class="block-section" aria-labelledby="codes-title">
		<h2 class="group-title" id="codes-title">{m.account_codes()}</h2>
		<p class="hint">{m.account_codes_left({ count: a.recovery_left })}</p>
		<div class="actions">
			<ConfirmDialog title={m.account_codes_new_title()} body={m.account_codes_new_body()} confirm={m.account_codes_new()} onconfirm={newCodes}>
				{#snippet trigger(props)}<button {...props} class="btn" disabled={busy !== null}><Icon name="refresh-cw" busy={busy === 'codes'} />{m.account_codes_new()}</button>{/snippet}
			</ConfirmDialog>
		</div>
	</section>

	<section class="block-section" aria-labelledby="devices-title">
		<h2 class="group-title" id="devices-title">{m.account_devices()}</h2>
		<p class="hint">{m.account_devices_count({ count: a.sessions })}</p>
		<div class="actions">
			<ConfirmDialog title={m.account_everywhere_title()} body={m.account_everywhere_body()} confirm={m.account_everywhere()} onconfirm={everywhere}>
				{#snippet trigger(props)}<button {...props} class="btn" disabled={busy !== null}><Icon name="log-out" busy={busy === 'everywhere'} />{m.account_everywhere()}</button>{/snippet}
			</ConfirmDialog>
		</div>
	</section>

	{#if a.admin}
		<section class="block-section" aria-labelledby="clapier-title">
			<h2 class="group-title" id="clapier-title">{m.account_clapier()}</h2>
			<p class="hint">{c.registration === 'open' ? m.account_clapier_open() : m.account_clapier_invite()}</p>
			<form class="form" onsubmit={inviteClapier}>
				{#if c.mail}
					<div class="field">
						<label for="invite-clapier-mail">{m.invite_mail_optional()}</label>
						<input id="invite-clapier-mail" type="email" bind:value={inviteMail} autocomplete="off" />
					</div>
				{/if}
				<div class="actions"><button class="btn" disabled={busy !== null}><Icon name="link" busy={busy === 'invite'} />{m.account_clapier_invite_go()}</button></div>
			</form>
			{#if invited}<InviteLink invited={invited} />{/if}
			{#if who.s?.clapier_invitations?.length}
				<ul class="list">
					{#each who.s.clapier_invitations as i (i.id)}
						<li class="item">
							<Icon name="link" />
							<p class="grow hint">{m.invite_open_until({ date: day(i.expires) })}</p>
							<button class="btn ghost" disabled={busy !== null} onclick={() => revokeClapier(i.id)}>{m.invite_revoke()}</button>
						</li>
					{/each}
				</ul>
			{/if}
		</section>
	{/if}

	<section class="block-section" aria-labelledby="data-title">
		<h2 class="group-title" id="data-title">{m.account_data()}</h2>
		<p class="hint">{m.account_data_body()}</p>
		<div class="actions"><a class="btn" href="/api/account/export" download="clapier-export.tar"><Icon name="download" />{m.account_data_go()}</a></div>
	</section>

	<section class="block-section danger-zone" aria-labelledby="leave-title">
		<h2 class="group-title" id="leave-title">{m.account_leave()}</h2>
		<p class="hint">{m.account_leave_body()}</p>
		{#if !leaving}
			<div class="actions"><button class="btn danger" onclick={() => (leaving = true)}><Icon name="trash-2" />{m.account_leave_go()}</button></div>
		{:else}
			<form class="form" onsubmit={deleteAccount}>
				<div class="field">
					<label for="leave-login">{m.account_leave_confirm({ login: a.login })}</label>
					<input id="leave-login" bind:value={confirmLogin} autocomplete="off" autocapitalize="off" spellcheck="false" />
				</div>
				{#if a.password}
					<div class="field">
						<label for="leave-password">{m.door_password()}</label>
						<input id="leave-password" type="password" bind:value={confirmPassword} autocomplete="current-password" />
					</div>
				{/if}
				{#if leaveError}<p class="form-error" role="alert">{leaveError}</p>{/if}
				<div class="actions">
					<button type="button" class="btn ghost" onclick={() => (leaving = false)}>{m.cancel()}</button>
					<button class="btn danger" disabled={busy !== null || confirmLogin.trim().toLowerCase() !== a.login.toLowerCase()}><Icon name="trash-2" busy={busy === 'delete'} />{m.account_leave_final()}</button>
				</div>
			</form>
		{/if}
	</section>
</div>
