// What the "Services" section computes for itself: hours typed, a week made the same every day,
// a time said in the rabbit's own zone. The burrow checks everything again.

import type { Day, Week } from '#lib/api.ts';

/** `HH:MM`, as an `<input type="time">` gives it and the burrow takes it. */
export const isHour = (s: string): boolean => /^([01]\d|2[0-3]):[0-5]\d$/.test(s);

/** Every day given the hours of day `from` (0 Monday). */
export const sameEveryDay = (week: Week, from: number): Week => ({ days: week.days.map(() => ({ ...week.days[from] })) });

/** The week with one day's hour changed. */
export const withHour = (week: Week, day: number, which: keyof Day, value: string): Week => ({
	days: week.days.map((d, i) => (i === day ? { ...d, [which]: value } : d))
});

export const weekOk = (week: Week): boolean => week.days.length === 7 && week.days.every((d) => isHour(d.wake) && isHour(d.sleep));

/** Two weeks the same, day by day. */
export const sameWeek = (a: Week, b: Week): boolean => a.days.length === b.days.length && a.days.every((d, i) => d.wake === b.days[i].wake && d.sleep === b.days[i].sleep);

/** The zone this device keeps its hours in (what a rabbit gets until its household says). */
export function deviceZone(): string {
	try {
		return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
	} catch {
		return 'UTC';
	}
}

/** Every zone this browser knows, for the field's suggestions. */
export function zones(): string[] {
	try {
		return Intl.supportedValuesOf('timeZone');
	} catch {
		return [];
	}
}

/** A moment (seconds) said in the rabbit's zone: its hour, its weekday when not today. */
export function moment(at: number, tz: string, locale: string, now: number = Date.now() / 1000): string {
	const d = new Date(at * 1000);
	const day = (t: number) => new Intl.DateTimeFormat('en-CA', { timeZone: tz, year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date(t * 1000));
	const hour = new Intl.DateTimeFormat(locale, { timeZone: tz, hour: '2-digit', minute: '2-digit' }).format(d);
	if (day(at) === day(now)) return hour;
	const weekday = new Intl.DateTimeFormat(locale, { timeZone: tz, weekday: 'long' }).format(d);
	return `${weekday} ${hour}`;
}
