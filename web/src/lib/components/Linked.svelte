<script lang="ts">
	// The pages a link opens: an invitation (`/join`), an address to confirm (`/verify`), a way
	// back in (`/recover`). The link's token arrived in the address's fragment (route.svelte.ts)
	// and goes to the burrow once, in a request's body.
	import { m } from '#lib/paraglide/messages.js';
	import { api } from '#lib/api.ts';
	import { errorText } from '#lib/errors.ts';
	import { route } from '#lib/route.svelte.ts';
	import { who } from '#lib/session.svelte.ts';
	import Door from './Door.svelte';
	import Icon from './Icon.svelte';

	const token = route.token;
	const signedIn = $derived(who.state === 'signed_in');

	// ── an invitation ──
	let invited = $state<{ household: string | null; by: string } | null>(null);
	let peeked = $state<'idle' | 'ok' | 'gone'>('idle');
	$effect(() => {
		if (route.page !== 'join' || !token || peeked !== 'idle') return;
		api.peek(token).then(
			(p) => ((invited = p), (peeked = 'ok')),
			() => (peeked = 'gone')
		);
	});

	// ── an address, a way back ──
	let outcome = $state<'idle' | 'busy' | 'ok' | 'gone'>('idle');
	let error = $state('');
	$effect(() => {
		if (route.page !== 'verify' || !token || outcome !== 'idle') return;
		outcome = 'busy';
		api.verify(token).then(
			() => {
				outcome = 'ok';
				route.spend();
				if (who.state === 'signed_in') void who.refresh();
			},
			() => (outcome = 'gone')
		);
	});

	async function act(work: () => Promise<void>) {
		error = '';
		outcome = 'busy';
		try {
			await work();
			outcome = 'ok';
			route.spend();
		} catch (e) {
			outcome = 'idle';
			error = errorText(e);
		}
	}
	const join = () =>
		act(async () => {
			await api.join(token);
			await who.refresh();
			route.go('household');
		});
	const recover = () =>
		act(async () => {
			await api.recoverOpen(token);
			await who.refresh();
		});
</script>

{#if route.page === 'join' && peeked === 'ok' && invited && !signedIn}
	<Door mode="register" invitation={token} {invited} />
{:else}
	<div class="page narrow">
		<section class="card" aria-labelledby="linked-title">
			{#if !token || peeked === 'gone' || outcome === 'gone'}
				<h1 id="linked-title">{m.linked_gone_title()}</h1>
				<p>{route.page === 'join' ? m.linked_gone_join() : route.page === 'verify' ? m.linked_gone_verify() : m.linked_gone_recover()}</p>
				<p><a class="btn" href="/" onclick={(e) => route.follow(e, 'burrow')}>{m.linked_home()}</a></p>
			{:else if route.page === 'join'}
				{#if peeked === 'idle'}
					<p class="muted">{m.loading()}</p>
				{:else if invited && !invited.household}
					<h1 id="linked-title">{m.linked_join_have()}</h1>
					<p>{m.linked_join_have_body()}</p>
					<p><a class="btn" href="/" onclick={(e) => route.follow(e, 'burrow')}>{m.linked_home()}</a></p>
				{:else if invited}
					<h1 id="linked-title">{m.linked_join_title({ household: invited.household ?? '' })}</h1>
					<p>{m.linked_join_body({ by: invited.by, household: invited.household ?? '' })}</p>
					<div class="actions">
						<a class="btn ghost" href="/" onclick={(e) => route.follow(e, 'burrow')}>{m.linked_join_not()}</a>
						<button class="btn primary big" disabled={outcome === 'busy'} onclick={join}><Icon name="users" busy={outcome === 'busy'} />{m.linked_join_go()}</button>
					</div>
				{/if}
			{:else if route.page === 'verify'}
				{#if outcome === 'ok'}
					<h1 id="linked-title">{m.linked_verified_title()}</h1>
					<p role="status">{m.linked_verified_body()}</p>
					<p><a class="btn primary" href="/" onclick={(e) => route.follow(e, 'burrow')}>{m.linked_home()}</a></p>
				{:else}
					<p class="muted" role="status">{m.linked_verifying()}</p>
				{/if}
			{:else}
				<h1 id="linked-title">{m.linked_recover_title()}</h1>
				<p>{m.linked_recover_body()}</p>
				<p class="callout warn"><span class="warn-text">{m.recovering_warn()}</span></p>
				<div class="actions"><button class="btn primary big" disabled={outcome === 'busy'} onclick={recover}><Icon name="key" busy={outcome === 'busy'} />{m.codes_done()}</button></div>
			{/if}
			{#if error}<p class="form-error" role="alert">{error}</p>{/if}
		</section>
	</div>
{/if}
