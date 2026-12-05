// The pairs and relations, asked every few seconds while something on the page shows them,
// never while the page is hidden: the partner's ears moving is the live hint (partners.ts).

import { partnersApi, type Pair, type Partners } from '#lib/partners.ts';

export const EVERY_MS = 3000;

class Live {
	state = $state<Partners | null>(null);
	#users = 0;
	#timer: ReturnType<typeof setTimeout> | undefined;
	#seen = () => {
		if (document.visibilityState === 'visible') void this.refresh();
		else clearTimeout(this.#timer);
	};

	async refresh() {
		clearTimeout(this.#timer);
		try {
			this.state = await partnersApi.get();
		} catch {
			// the burrow's own banner says it is unreachable; the last state stays
		}
		if (this.#users && document.visibilityState === 'visible') this.#timer = setTimeout(() => this.refresh(), EVERY_MS);
	}

	/** One more part of the page shows it; returns its stop. */
	start(): () => void {
		if (this.#users++ === 0) {
			document.addEventListener('visibilitychange', this.#seen);
			void this.refresh();
		}
		return () => {
			if (--this.#users === 0) {
				document.removeEventListener('visibilitychange', this.#seen);
				clearTimeout(this.#timer);
			}
		};
	}

	pair(mac: string): Pair | undefined {
		return this.state?.rabbits.find((r) => r.mac === mac);
	}
}

export const partners = new Live();

