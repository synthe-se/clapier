// The "Wake a rabbit" page's controller: the flow's state (wake.ts), kept at every move
// (wake-store.ts), and the gestures that talk to the rabbit (wake-rabbit.ts) or to the burrow.

import { api, ApiError, type ClaimTokenState, type Wake } from '#lib/api.ts';
import { forgetState, keepImage, loadImage, loadState, saveState } from '#lib/wake-store.ts';
import { localAccess, postFirmware, present, rabbitBase, sendSetup, stillThere, type Local } from '#lib/wake-rabbit.ts';
import { claimField, decodeSim, fieldOf, flashOutcome, fresh, isSim, keysToSend, next, road, setupFields, type Event, type Security, type State } from '#lib/wake.ts';

/** How long a flash usually takes, from a rabbit on an older firmware, in seconds. */
export const FLASH_S = 35;

export type Carry = 'idle' | 'loading' | 'ready' | 'none' | 'failed';

class WakeFlow {
	s = $state<State>(fresh());
	/** What the burrow said (`/api/wake`); null until it did, or while it cannot be reached. */
	info = $state<Wake | null>(null);
	/** Getting lapin into the page. */
	carry = $state<Carry>('idle');
	/** lapin, as the rabbit takes it, once in the page. */
	sim = $state.raw<Uint8Array | null>(null);
	/** Seconds since the flash began, while it runs. */
	elapsed = $state(0);
	/** The burrow could not be reached on the last ask. */
	offline = $state(false);
	/** Where the rabbit that called with the flow's claim token stands, once asked. */
	claimState = $state<ClaimTokenState | null>(null);
	/** What the browser lets this page do on the local network, as last asked. */
	local = $state<Local>('unknown');
	/** Where the rabbit answers. */
	readonly base = typeof location === 'undefined' ? 'http://192.168.0.1' : rabbitBase(location.search);
	#started = false;
	#clock: ReturnType<typeof setInterval> | undefined;

	/** Moves the flow and keeps where it stands. */
	go(e: Event) {
		this.s = next(this.s, e);
		saveState(this.s);
	}

	/** Once per visit: where the flow stood, lapin if the page already holds it, then the burrow's news. */
	async start() {
		if (this.#started) return;
		this.#started = true;
		const kept = loadState();
		this.local = await localAccess();
		const can = road(location.protocol, this.local);
		this.s = kept ?? fresh(can);
		// a flow kept from a day the browser let the page through, or begun before it refused
		if (can === 'form' && this.s.road === 'direct') this.go({ type: 'road', road: 'form' });
		const image = await loadImage();
		if (image && isSim(image.sim)) {
			this.sim = image.sim;
			this.carry = 'ready';
			if (!this.s.image) this.go({ type: 'carried', image: { version: image.version, bytes: image.sim.length } });
		}
		await this.refresh();
	}

	/** Asks the burrow for lapin and its address; takes lapin into the page if it is newer than the one held. */
	async refresh() {
		try {
			this.info = await api.wake();
			this.offline = false;
		} catch {
			this.offline = true;
			if (!this.sim) this.carry = 'failed';
			return;
		}
		if (!this.s.server && this.info.server) this.go({ type: 'server', server: this.info.server });
		// what the rabbit will be given to trust this clapier: carried with the image, as the
		// burrow cannot be asked from the rabbit's network
		const t = this.info.trust;
		if (t && (this.s.keys?.pin !== t.line_pin || this.s.keys?.key !== t.bytecode_key)) this.go({ type: 'keys', keys: { pin: t.line_pin, key: t.bytecode_key } });
		// past the first step the image held is the one being written: it does not change under the person
		if (this.s.step !== 'prepare') return;
		const offered = this.info.lapin;
		if (!offered) {
			if (!this.sim) this.carry = 'none';
			return;
		}
		if (this.sim && this.s.image?.version === offered.version && offered.version !== null) return;
		await this.load(offered.version);
	}

	async load(version: string | null) {
		this.carry = 'loading';
		try {
			const sim = await api.lapinSim();
			if (!isSim(sim)) throw new Error('not a .sim');
			this.sim = sim;
			await keepImage({ sim, version });
			this.go({ type: 'carried', image: { version, bytes: sim.length } });
			this.carry = 'ready';
		} catch {
			this.carry = this.sim ? 'ready' : 'failed';
		}
	}

	/** lapin, as a file for the update page and for the form sent from a new tab. */
	file(): File | null {
		if (!this.sim) return null;
		const v = this.s.image?.version;
		return new File([this.sim as Uint8Array<ArrayBuffer>], v ? `lapin-${v}.sim` : 'lapin.sim', { type: 'application/octet-stream' });
	}

	/** lapin's raw image, for its rescue page (`lapin-full.bin` there). */
	rescueImage(): File | null {
		if (!this.sim) return null;
		const v = this.s.image?.version;
		return new File([decodeSim(this.sim) as Uint8Array<ArrayBuffer>], v ? `lapin-${v}.bin` : 'lapin.bin', { type: 'application/octet-stream' });
	}

	/** Is the rabbit there, in setup mode? */
	async probe() {
		this.go({ type: 'probe' });
		// the browser may ask the person first: its question must have time to be answered
		const there = await present(this.base, this.local === 'prompt' ? 60_000 : 6000);
		if (!there) await this.refused();
		this.go({ type: 'probed', there });
	}

	/** After a silence: was it the browser's refusal? Then nothing reached the rabbit. */
	async refused(): Promise<boolean> {
		this.local = await localAccess();
		return location.protocol === 'https:' && this.local === 'denied';
	}

	/** Sends lapin, then watches the rabbit go (it took it) or stay (it did not). */
	async flash() {
		const file = this.file();
		if (!file) return;
		// the rabbit must be there before anything is said about what it did
		if (!(await present(this.base))) {
			await this.refused();
			this.go({ type: 'lost' });
			return;
		}
		this.go({ type: 'flash' });
		const began = Date.now();
		this.elapsed = 0;
		this.#clock = setInterval(() => (this.elapsed = Math.round((Date.now() - began) / 1000)), 1000);
		try {
			const answered = await postFirmware(this.base, file);
			// a silence the browser made is not the rabbit taking lapin: nothing was sent
			if (!answered && (await this.refused())) {
				this.go({ type: 'flashed', outcome: 'blocked' });
				return;
			}
			this.go({ type: 'posted' });
			const still = answered ? true : await stillThere(this.base);
			this.go({ type: 'flashed', outcome: flashOutcome(answered, still) });
		} finally {
			clearInterval(this.#clock);
		}
	}

	/** Hands the rabbit the home Wi-Fi and this clapier's address. */
	async sendWifi(ssid: string, key: string, security: Security) {
		this.go({ type: 'wifi', ssid, security });
		const answered = await sendSetup(this.base, setupFields(ssid, key, security, fieldOf(this.s), keysToSend(this.s)));
		if (!answered) await this.refused();
		this.go(answered ? { type: 'wifiSent', at: Date.now() } : { type: 'wifiFailed' });
	}

	/**
	 * Off we go: a claim token first, while the phone is still at home and signed in. The rabbit
	 * is given it in its server field at step 5, and the one that calls with it is the person's:
	 * on a hosted clapier the only proof there is, so the flow does not begin without it. At home
	 * a field with no room for it goes without (the rabbit is then claimed nearby, as before).
	 */
	async begin(known: string[]) {
		let claim: string | null = null;
		try {
			const t = await api.claimToken();
			claim = claimField(this.s.server, t.token) ? t.token : null;
		} catch (e) {
			if (this.info?.hosted) throw e;
		}
		if (!claim && this.info?.hosted) throw new ApiError('claim_field_long');
		this.claimState = null;
		this.go({ type: 'begin', known, claim });
	}

	/** Asks where the rabbit with the flow's token stands; met, the flow says so. */
	async checkClaim() {
		const token = this.s.claim;
		if (!token || this.s.rabbit) return;
		try {
			this.claimState = await api.claimTokenState(token);
		} catch {
			return;
		}
		const st = this.claimState;
		if ((st.state === 'claimed' || st.state === 'keyed') && st.mac) this.go({ type: 'met', mac: st.mac });
	}

	/** Starts over, keeping lapin and the address. */
	again() {
		this.go({ type: 'again' });
	}

	/** The flow is over: nothing of it is kept. */
	finish() {
		forgetState();
		this.s = { ...fresh(this.s.road), image: this.s.image, server: this.s.server, keys: this.s.keys };
	}
}

export const wake = new WakeFlow();
