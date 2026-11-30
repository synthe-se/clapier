// Who is at this page: what the burrow said at `GET /api/session`, kept fresh, and the
// gestures that let a person in or out. The CSRF token it gives rides on every request that
// changes something (api.ts); an answer saying the session is gone brings the door back.

import { api, wire, type Session } from '#lib/api.ts';
import { asserted, created, creationOptions, deviceName, requestOptions } from '#lib/passkey.ts';
import { locale } from '#lib/i18n.svelte.ts';

class Who {
	s = $state<Session | null>(null);
	/** The burrow could not be asked. */
	unreachable = $state(false);
	/** Recovery codes just made, shown once until the person says they kept them. */
	codes = $state<string[] | null>(null);

	constructor() {
		wire.gone = () => void this.refresh();
	}

	get state() {
		return this.s?.state ?? null;
	}
	get account() {
		return this.s?.account ?? null;
	}
	get households() {
		return this.s?.households ?? [];
	}
	get clapier() {
		return this.s?.clapier;
	}

	async refresh() {
		try {
			this.s = await api.session();
			wire.csrf = this.s.csrf ?? '';
			this.unreachable = false;
		} catch {
			this.unreachable = true;
		}
	}

	/** An account just made: its recovery codes are shown before anything else. */
	async opened(codes?: string[]) {
		if (codes?.length) this.codes = codes;
		await this.refresh();
	}

	// ── passkeys ──

	async registerPasskey(body: Parameters<typeof api.registerStart>[0]) {
		const start = await api.registerStart(body);
		const cred = (await navigator.credentials.create(creationOptions(start.options))) as PublicKeyCredential;
		const done = await api.registerFinish(start.ceremony, created(cred), deviceName());
		await this.opened(done?.recovery_codes);
	}

	/** A passkey more (signed in), or the new way in (recovering). */
	async addPasskey(why: 'add' | 'recover') {
		const start = await api.addStart(why);
		const cred = (await navigator.credentials.create(creationOptions(start.options))) as PublicKeyCredential;
		await api.registerFinish(start.ceremony, created(cred), deviceName());
		await this.refresh();
	}

	async signInPasskey() {
		const start = await api.signInStart();
		const cred = (await navigator.credentials.get(requestOptions(start.options))) as PublicKeyCredential;
		await api.signInFinish(start.ceremony, asserted(cred));
		await this.refresh();
	}

	// ── passwords ──

	async setup(login: string, password: string, code?: string, email?: string) {
		const r = await api.setup(login, password, locale(), code, email);
		await this.opened(r.recovery_codes);
	}

	async register(login: string, password: string, invitation?: string, email?: string) {
		const r = await api.register(login, password, locale(), invitation, email);
		await this.opened(r.recovery_codes);
	}

	async signIn(login: string, password: string) {
		await api.signIn(login, password);
		await this.refresh();
	}

	async signOut() {
		await api.signOut().catch(() => {});
		await this.refresh();
	}
}

export const who = new Who();
