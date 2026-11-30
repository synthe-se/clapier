import { describe, expect, it } from 'vitest';
import { postFirmware, present, rabbitBase, sendSetup, stillThere, type Wire } from './wake-rabbit.ts';

// a rabbit that answers (or not) as told, and remembers what it was asked
function rabbit(answers: boolean[]) {
	const asked: { url: string; init: RequestInit }[] = [];
	const wire: Wire = {
		fetch: async (url, init) => {
			asked.push({ url: String(url), init: init ?? {} });
			if (answers.shift() ?? false) return new Response(null, { status: 200 });
			throw new TypeError('Failed to fetch');
		},
		sleep: async () => {}
	};
	return { wire, asked };
}

describe('the rabbit, from the browser', () => {
	it('lives at 192.168.0.1, or on this machine for the tests only', () => {
		expect(rabbitBase('')).toBe('http://192.168.0.1');
		expect(rabbitBase('?rabbit=127.0.0.1:8765')).toBe('http://127.0.0.1:8765');
		expect(rabbitBase('?rabbit=10.0.0.1:80')).toBe('http://192.168.0.1');
		expect(rabbitBase('?rabbit=127.0.0.1:80@evil')).toBe('http://192.168.0.1');
	});

	it('is asked without CORS, as a local address', async () => {
		const { wire, asked } = rabbit([true]);
		expect(await present('http://192.168.0.1', 1000, wire)).toBe(true);
		expect(asked[0].url).toBe('http://192.168.0.1/u.htm');
		expect(asked[0].init.mode).toBe('no-cors');
		expect((asked[0].init as { targetAddressSpace?: string }).targetAddressSpace).toBe('local');
		expect(await present('http://192.168.0.1', 1000, rabbit([false]).wire)).toBe(false);
	});

	it('gets lapin by a POST to /c, and an answer means a refusal', async () => {
		const sim = new Blob(['-violet-']);
		const took = rabbit([false]);
		expect(await postFirmware('http://192.168.0.1', sim, took.wire)).toBe(false);
		expect(took.asked[0].url).toBe('http://192.168.0.1/c');
		expect(took.asked[0].init.method).toBe('POST');
		expect(took.asked[0].init.body).toBe(sim);
		expect(await postFirmware('http://192.168.0.1', sim, rabbit([true]).wire)).toBe(true);
	});

	it('is still there only if it answers twice', async () => {
		expect(await stillThere('http://192.168.0.1', rabbit([true, true]).wire)).toBe(true);
		// gone at once: writing lapin; a later answer may be the home router
		expect(await stillThere('http://192.168.0.1', rabbit([false, true]).wire)).toBe(false);
		expect(await stillThere('http://192.168.0.1', rabbit([true, false]).wire)).toBe(false);
	});

	it('gets the Wi-Fi by its setup form', async () => {
		const { wire, asked } = rabbit([true]);
		expect(await sendSetup('http://192.168.0.1', [['k', 'Maison'], ['z', '1']], wire)).toBe(true);
		expect(asked[0].url).toBe('http://192.168.0.1/b.htm?k=Maison&z=1');
		expect(await sendSetup('http://192.168.0.1', [], rabbit([false]).wire)).toBe(false);
	});
});
