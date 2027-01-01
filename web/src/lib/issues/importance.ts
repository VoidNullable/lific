// Project Overview and Home display the server's shared importance ranking.

import { shortSpan } from "../format";

/** Milliseconds of a server timestamp, which is UTC with or without a zone. */
export function stampMs(iso: string): number {
  return new Date(iso.replace(" ", "T") + (/(z|[+-]\d{2}:?\d{2})$/i.test(iso) ? "" : "Z")).getTime();
}

/** Whole days since a server timestamp. */
export function daysSince(iso: string, now = Date.now()): number {
  const t = stampMs(iso);
  if (Number.isNaN(t)) return 0;
  return Math.max(0, Math.floor((now - t) / 86400000));
}

/** A score mapped onto 0..1 for a heat bar. Saturates gently, so a fresh
 *  urgent todo reads hot and a half-year-old medium reads hotter still. */
export function heat(score: number): number {
  return 1 - Math.exp(-Math.max(0, score) / 90);
}

/** Time since a server timestamp: "4m", "1h", "12d", "3mo". */
export function ageLabel(iso: string, now = Date.now()): string {
  const days = daysSince(iso, now);
  if (days >= 60) return `${Math.round(days / 30)}mo`;
  if (days >= 1) return `${days}d`;
  const t = stampMs(iso);
  return shortSpan(Number.isNaN(t) ? 0 : now - t);
}
