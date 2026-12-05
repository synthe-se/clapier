<script lang="ts">
	// The way in. Three shapes: the first account of a burrow (`setup`), signing in, and a new
	// account (with an invitation, or where anyone may register). Each shows the ways that work
	// from this very page and none other: a passkey where the page is a secure context at the
	// burrow's public origin, a password where the burrow allows them (a home clapier on plain
	// HTTP), else a link to where passkeys work. Two panes: the brand's violet, saying where one
	// is (the title, the rabbit at its door, as the landing's promise), and the form on the
	// ground; one above the other on a phone, side by side from a tablet up.
	import { tick } from 'svelte';
	import { m } from '#lib/paraglide/messages.js';
	import { api } from '#lib/api.ts';
	import { errorText } from '#lib/errors.ts';
	import { cancelled, ways } from '#lib/passkey.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import Icon from './Icon.svelte';
	import Stage from './Stage.svelte';

	interface Props {
		mode: 'setup' | 'signin' | 'register';
		/** An invitation's token (register), and what it opens. */
		invitation?: string;
		invited?: { household: string | null; by: string } | null;
	}
	let { mode: initial, invitation, invited = null }: Props = $props();
	// svelte-ignore state_referenced_locally: the mode starts from the prop, then the person moves
	let mode = $state(initial);

	const c = $derived(who.clapier);
	const w = $derived(ways(c));
	// a passkey first; the password where there is no passkey here, or when the person asks
	let usePassword = $state(false);
	const password = $derived(w.password && (!w.passkey || usePassword));
	const mailHere = $derived(!!c?.mail);
	const mayRegister = $derived(c?.registration === 'open' || !!invitation);

	let login = $state('');
	let secret = $state('');
	let code = $state('');
	let email = $state('');
	let show = $state(false);
	let busy = $state(false);
	let error = $state('');
	let tried = $state(false);

	const loginProblem = $derived(tried && (login.trim().length < 2 || login.trim().length > 64) ? m.door_login_length() : '');
	const passwordProblem = $derived(tried && password && mode !== 'signin' && secret.length < 10 ? m.door_password_short() : '');
	const emailProblem = $derived(tried && mode !== 'signin' && c?.email_required && mailHere && !email.trim() ? m.error_email_needed() : '');

	async function run(work: () => Promise<void>) {
		error = '';
		busy = true;
		try {
			await work();
		} catch (e) {
			if (!cancelled(e)) error = errorText(e);
			else error = m.door_passkey_cancelled();
		} finally {
			busy = false;
		}
	}

	function submit(e: SubmitEvent) {
		e.preventDefault();
		tried = true;
		if (mode !== 'signin' && (loginProblem || passwordProblem || emailProblem)) {
			// the first field to put right, its problem read with it (WCAG 3.3.1)
			void tick().then(() => document.querySelector<HTMLElement>('.entry form [aria-invalid="true"]')?.focus());
			return;
		}
		const mail = email.trim() || undefined;
		if (mode === 'signin') {
			if (password) return run(() => who.signIn(login.trim(), secret));
			return run(() => who.signInPasskey());
		}
		// in through an invitation: it is spent, and the person goes on to its rabbits (the
		// link's page would only say it leads nowhere now)
		const joined = () => {
			if (!invitation) return;
			route.spend();
			route.go('burrow');
		};
		if (password) {
			return run(async () => {
				await (mode === 'setup' ? who.setup(login.trim(), secret, code.trim() || undefined, mail) : who.register(login.trim(), secret, invitation, mail));
				joined();
			});
		}
		return run(async () => {
			await who.registerPasskey({ why: mode === 'setup' ? 'setup' : 'register', login: login.trim(), locale: document.documentElement.lang, invitation, email: mail, code: code.trim() || undefined });
			joined();
		});
	}

	// ── lost: a recovery code, or a link by mail ──
	let lost = $state<'none' | 'code' | 'mail' | 'sent'>('none');
	let lostLogin = $state('');
	let lostCode = $state('');
	let lostAddress = $state('');
	async function useCode(e: SubmitEvent) {
		e.preventDefault();
		await run(async () => {
			await api.signInCode(lostLogin.trim(), lostCode);
			await who.refresh();
		});
	}
	async function askLink(e: SubmitEvent) {
		e.preventDefault();
		await run(async () => {
			await api.recover(lostAddress.trim());
			lost = 'sent';
			ui.say(m.door_lost_sent());
		});
	}

	const title = $derived(mode === 'setup' ? m.door_setup_title() : mode === 'register' ? m.door_register_title() : m.door_signin_title());
	const lead = $derived(
		mode === 'setup'
			? m.door_setup_lead()
			: mode === 'register'
				? invited
					? invited.household
						? m.door_invited_household({ by: invited.by, household: invited.household })
						: m.door_invited_clapier({ by: invited.by })
					: m.door_register_lead()
				: m.door_signin_lead()
	);
	const go = $derived(
		mode === 'signin' ? (password ? m.door_signin_go() : m.door_signin_passkey()) : password ? m.door_create_password() : m.door_create_passkey()
	);
</script>

<div class="entry">
	<div class="art">
		<div class="words">
			<h1 id="door-title">{title}</h1>
			<p class="lead">{lead}</p>
		</div>
		<div class="stage"><Stage ears={mode === 'signin' ? [0, 2] : [1, 16]} /></div>
	</div>
	<div class="main">
	<div class="box">

		{#if mode === 'setup' && c && !c.setup_here}
			<p class="callout warn"><span class="warn-text">{m.door_setup_far()}</span></p>
		{:else if w.elsewhere}
			<div class="callout">
				<p>{m.door_elsewhere()}</p>
				<p><a class="btn primary" href={w.elsewhere}><Icon name="external-link" />{m.door_elsewhere_go({ origin: w.elsewhere.replace(/^https?:\/\//, '') })}</a></p>
			</div>
		{:else if !w.passkey && !w.password}
			<p class="callout warn"><span class="warn-text">{m.door_no_way()}</span></p>
		{:else}
			<form class="form" onsubmit={submit} novalidate aria-labelledby="door-title">
				{#if mode !== 'signin' || password}
					<div class="field">
						<label for="door-login">{mode === 'signin' ? m.door_login() : m.door_login_new()}</label>
						<input id="door-login" bind:value={login} autocomplete={mode === 'signin' ? 'username' : 'username'} autocapitalize="off" spellcheck="false" aria-invalid={!!loginProblem} aria-describedby="door-login-help{loginProblem ? ' door-login-error' : ''}" />
						{#if mode !== 'signin'}<span class="help" id="door-login-help">{m.door_login_help()}</span>{/if}
						{#if loginProblem}<span class="error" id="door-login-error">{loginProblem}</span>{/if}
					</div>
				{/if}
				{#if mode === 'setup' && c?.setup_code}
					<div class="field">
						<label for="door-code">{m.door_setup_code()}</label>
						<input id="door-code" class="mono" bind:value={code} autocomplete="off" autocapitalize="off" spellcheck="false" aria-describedby="door-code-help" />
						<span class="help" id="door-code-help">{m.door_setup_code_help()}</span>
					</div>
				{/if}
				{#if mode !== 'signin' && mailHere}
					<div class="field">
						<label for="door-email">{c?.email_required ? m.door_email() : m.door_email_optional()}</label>
						<input id="door-email" type="email" bind:value={email} autocomplete="email" aria-invalid={!!emailProblem} aria-describedby="door-email-help{emailProblem ? ' door-email-error' : ''}" />
						<span class="help" id="door-email-help">{m.door_email_help()}</span>
						{#if emailProblem}<span class="error" id="door-email-error">{emailProblem}</span>{/if}
					</div>
				{/if}
				{#if password}
					<div class="field">
						<label for="door-password">{m.door_password()}</label>
						<div class="with-button">
							<input
								id="door-password"
								type={show ? 'text' : 'password'}
								bind:value={secret}
								autocomplete={mode === 'signin' ? 'current-password' : 'new-password'}
								aria-invalid={!!passwordProblem}
								aria-describedby="door-password-help{passwordProblem ? ' door-password-error' : ''}"
							/>
							<button type="button" class="btn" aria-pressed={show} onclick={() => (show = !show)}><Icon name={show ? 'eye-off' : 'eye'} />{m.wake_wifi_key_show()}</button>
						</div>
						{#if mode !== 'signin'}<span class="help" id="door-password-help">{m.door_password_help()}</span>{/if}
						{#if passwordProblem}<span class="error" id="door-password-error">{passwordProblem}</span>{/if}
					</div>
				{:else}
					<p class="hint">{mode === 'signin' ? m.door_passkey_signin_help() : m.door_passkey_help()}</p>
				{/if}
				{#if mode === 'setup'}<p class="hint">{m.door_setup_rabbits()}</p>{/if}
				{#if error}<p class="form-error" role="alert">{error}</p>{/if}
				<button class="btn primary big go" disabled={busy}><Icon name={password ? 'check' : 'key'} busy={busy} />{go}</button>
				{#if w.passkey && w.password}
					<button type="button" class="link-btn quiet other" onclick={() => (usePassword = !usePassword)}>{usePassword ? m.door_use_passkey() : m.door_use_password()}</button>
				{/if}
			</form>
		{/if}

		{#if mode === 'signin'}
			<div class="more">
				{#if mayRegister}
					<p class="hint">{m.door_no_account()} <button class="link-btn" onclick={() => ((mode = 'register'), (error = ''))}>{m.door_register_go()}</button></p>
				{/if}
				{#if lost === 'none'}
					<p class="hint">{m.door_lost()} <button class="link-btn" onclick={() => (lost = 'code')}>{m.door_lost_code()}</button>{#if mailHere}{' · '}<button class="link-btn" onclick={() => (lost = 'mail')}>{m.door_lost_mail()}</button>{/if}</p>
				{:else if lost === 'code'}
					<form class="form inset" onsubmit={useCode} aria-labelledby="door-lost-code">
						<h2 id="door-lost-code" class="label">{m.door_lost_code()}</h2>
						<p class="hint">{m.door_lost_code_help()}</p>
						<div class="field">
							<label for="lost-login">{m.door_login()}</label>
							<input id="lost-login" bind:value={lostLogin} autocomplete="username" autocapitalize="off" spellcheck="false" />
						</div>
						<div class="field">
							<label for="lost-code">{m.door_recovery_code()}</label>
							<input id="lost-code" class="mono" bind:value={lostCode} autocomplete="one-time-code" autocapitalize="off" spellcheck="false" placeholder="xxxxx-xxxxx" />
						</div>
						<div class="actions"><button class="btn ghost" type="button" onclick={() => (lost = 'none')}>{m.cancel()}</button><button class="btn primary" disabled={busy}>{m.door_lost_code_go()}</button></div>
					</form>
				{:else if lost === 'mail'}
					<form class="form inset" onsubmit={askLink} aria-labelledby="door-lost-mail">
						<h2 id="door-lost-mail" class="label">{m.door_lost_mail()}</h2>
						<p class="hint">{m.door_lost_mail_help()}</p>
						<div class="field">
							<label for="lost-address">{m.door_email()}</label>
							<input id="lost-address" type="email" bind:value={lostAddress} autocomplete="email" />
						</div>
						<div class="actions"><button class="btn ghost" type="button" onclick={() => (lost = 'none')}>{m.cancel()}</button><button class="btn primary" disabled={busy || !lostAddress.trim()}>{m.door_lost_mail_go()}</button></div>
					</form>
				{:else}
					<p class="callout" role="status">{m.door_lost_sent()}</p>
				{/if}
			</div>
		{:else if mode === 'register' && !invitation}
			<p class="hint more">{m.door_have_account()} <button class="link-btn" onclick={() => ((mode = 'signin'), (error = ''))}>{m.door_signin_go()}</button></p>
		{/if}
	</div>
	</div>
</div>

<style>
	/* the whole page under the header, no margin of its own: the violet goes to the edges */
	.entry { display: grid; min-height: calc(100dvh - var(--header-h)); grid-template-rows: auto 1fr; }
	.entry :global(p) { margin: 0; }

	/* ── where one is, on the brand's violet (the same in both themes) ── */
	.art { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: end; gap: var(--s-4); background: var(--brand); color: var(--on-brand); padding: var(--s-5) var(--page-margin) 0; overflow: hidden; }
	.words { display: grid; gap: var(--s-2); padding-bottom: var(--s-5); }
	.art h1 { font: 500 clamp(1.875rem, 1.3rem + 2.6vw, 3.25rem) / 1.06 var(--font-display); letter-spacing: -0.02em; text-wrap: balance; }
	.lead { font-size: 1.0625rem; line-height: 1.55; color: var(--raw-violet-wash); max-width: 26rem; text-wrap: pretty; }
	.stage { width: 8.5rem; }

	/* ── the way in, on the ground ── */
	.main { display: grid; justify-items: center; align-content: start; padding: var(--s-6) var(--page-margin) var(--s-7); }
	.box { width: 100%; max-width: 25rem; display: grid; gap: var(--s-5); }
	.form { display: grid; gap: var(--s-4); }
	.form .field input { width: 100%; }
	.form.inset { padding: var(--s-4); background: var(--surface); border: 1px solid var(--line); border-radius: var(--radius-l); }
	.go { width: 100%; min-height: 52px; font-size: 1.0625rem; }
	.other { justify-self: center; min-height: var(--control-h-xs); }
	.more { display: grid; gap: var(--s-3); padding-top: var(--s-5); border-top: 1px solid var(--line); }
	.more > .hint { font: var(--t-body); }
	.actions { justify-content: flex-end; }

	@media (min-width: 840px) {
		.entry { grid-template-rows: none; grid-template-columns: minmax(0, 5fr) minmax(0, 6fr); }
		.art { grid-template-columns: none; grid-template-rows: 1fr auto; align-items: stretch; padding: var(--s-7) var(--s-7) 0; }
		.words { align-content: center; gap: var(--s-4); padding-bottom: var(--s-6); }
		.lead { font-size: 1.125rem; }
		.stage { width: min(100%, 30rem); justify-self: center; }
		.main { align-content: center; padding-block: var(--s-7); }
	}
</style>
