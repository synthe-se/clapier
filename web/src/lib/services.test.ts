import { describe, expect, it } from 'vitest';
import { isHour, moment, sameEveryDay, sameWeek, weekOk, withHour } from './services.ts';

const week = {
	days: [
		{ wake: '07:30', sleep: '22:00' },
		{ wake: '07:30', sleep: '22:00' },
		{ wake: '07:30', sleep: '22:00' },
		{ wake: '07:30', sleep: '22:00' },
		{ wake: '07:30', sleep: '23:00' },
		{ wake: '09:00', sleep: '23:00' },
		{ wake: '09:00', sleep: '22:00' }
	]
};

describe('the week', () => {
	it('takes hours as typed and nothing else', () => {
		expect(isHour('07:05')).toBe(true);
		expect(isHour('23:59')).toBe(true);
		for (const bad of ['24:00', '7:05', '07:60', '', 'midi']) expect(isHour(bad)).toBe(false);
		expect(weekOk(week)).toBe(true);
		expect(weekOk(withHour(week, 2, 'sleep', ''))).toBe(false);
		expect(weekOk({ days: week.days.slice(1) })).toBe(false);
	});

	it('changes one day, or makes every day like one', () => {
		const sat = withHour(week, 5, 'wake', '10:00');
		expect(sat.days[5].wake).toBe('10:00');
		expect(sat.days[4].wake).toBe('07:30');
		expect(week.days[5].wake).toBe('09:00');
		const all = sameEveryDay(sat, 5);
		expect(all.days.every((d) => d.wake === '10:00' && d.sleep === '23:00')).toBe(true);
		expect(sameWeek(week, week)).toBe(true);
		expect(sameWeek(week, sat)).toBe(false);
	});
});

describe('a moment in the rabbit’s zone', () => {
	// 2026-12-08 07:00 in Paris is 06:00 UTC
	const at = Date.UTC(2026, 11, 8, 6, 0) / 1000;
	it('says the hour alone today, the weekday otherwise', () => {
		expect(moment(at, 'Europe/Paris', 'fr', at - 3600)).toBe('07:00');
		expect(moment(at, 'Europe/Paris', 'fr', at - 86400)).toBe('mardi 07:00');
		expect(moment(at, 'America/New_York', 'en', at - 3600)).toBe('01:00 AM');
	});
});
