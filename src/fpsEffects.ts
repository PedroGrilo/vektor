// Before/after effect of each optimization, from the dated change log and the
// FPS measurements Vektor already keeps (CS2 benchmarks and FPS sessions).
// Only numbers of the same kind and the same game are compared, and only
// between the change and its neighbours, so one change is not credited with
// another's effect.

export interface ChangeEvt {
  date: string;
  id: string;
  title: string;
  applied: boolean;
}
export interface Measurement {
  date: string;
  /** "bench" = CS2 benchmark, "fps" = recorded play session */
  source: "bench" | "fps";
  game: string;
  avgFps: number;
}
export interface Effect {
  change: ChangeEvt;
  source: Measurement["source"];
  game: string;
  before: number;
  after: number;
  /** after / before - 1 */
  delta: number;
  nBefore: number;
  nAfter: number;
}

/** Measurements used on each side of a change. */
const SIDE = 3;
const mean = (xs: number[]) => xs.reduce((a, b) => a + b, 0) / xs.length;

export function effects(events: ChangeEvt[], data: Measurement[]): Effect[] {
  const t = (d: string) => Date.parse(d);
  const evs = events.filter((e) => Number.isFinite(t(e.date))).sort((a, b) => t(a.date) - t(b.date));
  const ms = data.filter((m) => Number.isFinite(t(m.date)) && m.avgFps > 0).sort((a, b) => t(a.date) - t(b.date));
  const groups = [...new Set(ms.map((m) => `${m.source}\u0000${m.game}`))];
  const out: Effect[] = [];
  evs.forEach((e, i) => {
    if (!e.applied) return;
    const lo = i > 0 ? t(evs[i - 1].date) : -Infinity;
    const at = t(e.date);
    const hi = i + 1 < evs.length ? t(evs[i + 1].date) : Infinity;
    for (const g of groups) {
      const [source, game] = g.split("\u0000") as [Measurement["source"], string];
      const of = ms.filter((m) => m.source === source && m.game === game);
      const before = of.filter((m) => t(m.date) > lo && t(m.date) < at).slice(-SIDE).map((m) => m.avgFps);
      const after = of.filter((m) => t(m.date) > at && t(m.date) < hi).slice(0, SIDE).map((m) => m.avgFps);
      if (!before.length || !after.length) continue;
      const b = mean(before);
      const a = mean(after);
      out.push({ change: e, source, game, before: b, after: a, delta: a / b - 1, nBefore: before.length, nAfter: after.length });
    }
  });
  return out.reverse();
}
