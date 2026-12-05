<script lang="ts">
	// Back through a recovery code or a link: a quarter of an hour to give the account a new way
	// in. Whatever is chosen replaces the old passkeys and signs every device out.
	import { m } from '#lib/paraglide/messages.js';
	import { api } from '#lib/api.ts';
	import { errorText } from '#lib/errors.ts';
	import { cancelled, ways } from '#lib/passkey.ts';
	import { who } from '#lib/session.svelte.ts';
	import Icon from './Icon.svelte';

	const w = $derived(ways(who.clapier));
	let secret = $state('');
	let show = $state(false);
	let busy = $state(false);
	let error = $state('');

	async function run(work: () => Promise<void>) {
		error = '';
		busy = true;
		try {
			await work();
		} catch (e) {
			error = cancelled(e) ? m.door_passkey_cancelled() : errorText(e);
		} finally {
			busy = false;
		}
	}
	const passkey = () => run(() => who.addPasskey('recover'));
	function password(e: SubmitEvent) {
		e.preventDefault();
		if (secret.length < 10) {
			error = m.door_password_short();
			return;
		}
		void run(async () => {
			await api.password(secret);
			await who.refresh();
		});
	}
</script>

<div class="page narrow">
	<section class="card" aria-labelledby="recovering-title">
		<h1 id="recovering-title">{m.recovering_title({ login: who.account?.login ?? '' })}</h1>
		<p>{m.recovering_lead()}</p>
		<p class="callout warn"><span class="warn-text">{m.recovering_warn()}</span></p>
		{#if w.passkey}
			<div class="actions"><button class="btn primary big" disabled={busy} onclick={passkey}><Icon name="key" busy={busy} />{m.recovering_passkey()}</button></div>
		{/if}
		{#if w.password}
			<form class="form" onsubmit={password}>
				<div class="field">
					<label for="rec-password">{m.account_password_new()}</label>
					<div class="with-button">
						<input id="rec-password" type={show ? 'text' : 'password'} bind:value={secret} autocomplete="new-password" aria-describedby="rec-password-help" />
						<button type="button" class="btn" aria-pressed={show} onclick={() => (show = !show)}><Icon name={show ? 'eye-off' : 'eye'} />{m.wake_wifi_key_show()}</button>
					</div>
					<span class="help" id="rec-password-help">{m.door_password_help()}</span>
				</div>
				<div class="actions"><button class="btn" class:primary={!w.passkey} disabled={busy}>{m.recovering_password_go()}</button></div>
			</form>
		{/if}
		{#if w.elsewhere}
			<p><a class="btn primary" href={w.elsewhere}><Icon name="external-link" />{m.door_elsewhere_go({ origin: w.elsewhere.replace(/^https?:\/\//, '') })}</a></p>
		{/if}
		{#if error}<p class="form-error" role="alert">{error}</p>{/if}
		<button class="link-btn quiet" onclick={() => who.signOut()}>{m.sign_out()}</button>
	</section>
</div>

