/**
 * Calendar dates as `YYYY-MM-DD` strings (what the daemon's filters take), with the arithmetic done in UTC so a
 * daylight-saving change never moves a day.
 */

/** A calendar date, `YYYY-MM-DD`. */
export type IsoDate = string;

function toDate(iso: IsoDate): Date {
  const [year = 1970, month = 1, day = 1] = iso.split("-").map(Number);
  return new Date(Date.UTC(year, month - 1, day));
}

function fromDate(date: Date): IsoDate {
  return date.toISOString().slice(0, 10);
}

/** Today in the local time zone. */
export function localToday(now: Date = new Date()): IsoDate {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/** The date `days` after `iso` (before it when negative). */
export function addDays(iso: IsoDate, days: number): IsoDate {
  const date = toDate(iso);
  date.setUTCDate(date.getUTCDate() + days);
  return fromDate(date);
}

/** The same day `months` later, clamped to the month's last day (Jan 31 + 1 month is Feb 28). */
export function addMonths(iso: IsoDate, months: number): IsoDate {
  const date = toDate(iso);
  const day = date.getUTCDate();
  date.setUTCDate(1);
  date.setUTCMonth(date.getUTCMonth() + months);
  const last = new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1, 0)).getUTCDate();
  date.setUTCDate(Math.min(day, last));
  return fromDate(date);
}

/** The first day of the month of `iso`. */
export function startOfMonth(iso: IsoDate): IsoDate {
  return `${iso.slice(0, 7)}-01`;
}

/** The year of `iso`. */
export function yearOf(iso: IsoDate): number {
  return Number(iso.slice(0, 4));
}

/** The day of the month of `iso`. */
export function dayOf(iso: IsoDate): number {
  return Number(iso.slice(8, 10));
}

/** The weekday of `iso`, 0 for Sunday. */
export function weekdayOf(iso: IsoDate): number {
  return toDate(iso).getUTCDay();
}

/** Six weeks of days covering the month of `month`, starting on `weekStartsOn` (0 Sunday, 1 Monday). */
export function monthGrid(month: IsoDate, weekStartsOn: 0 | 1): IsoDate[][] {
  const first = startOfMonth(month);
  const lead = (weekdayOf(first) - weekStartsOn + 7) % 7;
  const start = addDays(first, -lead);
  return Array.from({ length: 6 }, (_, week) =>
    Array.from({ length: 7 }, (_, day) => addDays(start, week * 7 + day)),
  );
}

/** Formats `iso` with `options` in English, read as a UTC date so the day never shifts. */
export function formatDate(iso: IsoDate, options: Intl.DateTimeFormatOptions): string {
  return new Intl.DateTimeFormat("en-US", { ...options, timeZone: "UTC" }).format(toDate(iso));
}
