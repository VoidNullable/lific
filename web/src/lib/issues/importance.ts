// Project Overview and Home display the server's shared importance ranking.

/** Whole days since a server timestamp (UTC, no zone suffix). */
export function daysSince(iso: string, now = Date.now()): number {
  const t = new Date(iso.replace(" ", "T") + "Z").getTime();
  if (Number.isNaN(t)) return 0;
  return Math.max(0, Math.floor((now - t) / 86400000));
}

/** A score mapped onto 0..1 for a heat bar. Saturates gently, so a fresh
 *  urgent todo reads hot and a half-year-old medium reads hotter still. */
export function heat(score: number): number {
  return 1 - Math.exp(-Math.max(0, score) / 90);
}

/** "today", "12d", "3mo". */
export function ageLabel(days: number): string {
  if (days >= 60) return `${Math.round(days / 30)}mo`;
  if (days >= 1) return `${days}d`;
  return "today";
}
