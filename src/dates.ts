/** Everdo stores calendar dates as the Unix time of *local* midnight. TZ sets the timezone. */

import { EverdoError } from './errors.ts';

export function toEpoch(value: string): number {
  const [year = NaN, month = NaN, day = NaN] = value.split('-').map(Number);
  const midnight = new Date(year, month - 1, day);
  const epoch = midnight.getTime() / 1000;
  // Date rolls 30 February over to March instead of rejecting it.
  if (Number.isNaN(epoch) || toIsoDate(epoch) !== value) {
    throw new EverdoError(`Invalid date '${value}': expected YYYY-MM-DD`);
  }
  return epoch;
}

export function toIsoDateTime(epoch: number): string {
  const offset = -new Date(epoch * 1000).getTimezoneOffset();
  const local = new Date((epoch + offset * 60) * 1000).toISOString().slice(0, 19);
  const pad = (value: number) => String(Math.floor(value)).padStart(2, '0');
  const distance = Math.abs(offset);
  return `${local}${offset < 0 ? '-' : '+'}${pad(distance / 60)}:${pad(distance % 60)}`;
}

export function toIsoDate(epoch: number): string {
  return toIsoDateTime(epoch).slice(0, 10);
}
