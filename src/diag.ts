// Diagnosis: formatting, comparisons and the text to share. Pure functions, tested in scripts/tests.
import type { DiagFinding, DiagHead, DiagMode, DiagOutcome, DiagReport, DiagSample } from "./api";

/** Number as written in Portugal, "—" when it was not measured: 6.84 -> "6,84". */
export const pt = (n: number | null | undefined, digits = 0) =>
  n == null || !Number.isFinite(n) ? "—" : n.toLocaleString("pt-PT", { minimumFractionDigits: 0, maximumFractionDigits: digits });

/** 2292 -> "38 min 12 s" */
export function span(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  const [h, m, r] = [Math.floor(s / 3600), Math.floor(s / 60) % 60, s % 60];
  if (h) return m ? `${h} h ${m} min` : `${h} h`;
  if (m) return r ? `${m} min ${r} s` : `${m} min`;
  return `${r} s`;
}

/** 2292 -> "38:12" */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  const two = (n: number) => String(n).padStart(2, "0");
  const h = Math.floor(s / 3600);
  return h ? `${h}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
}

/** "29/12/26, 20:00", from an ISO date or Unix milliseconds. */
export const shortDate = (d: string | number) => new Date(d).toLocaleString("pt-PT", { dateStyle: "short", timeStyle: "short" });

export const MODE_NAME: Record<DiagMode, string> = { game: "Jogo", benchmark: "Benchmark", latency: "Latência" };

const OUTCOME: Record<DiagOutcome, string> = {
  closed: "fechado normalmente",
  stopped: "parado por ti",
  crash: "o jogo crashou",
  hang: "o jogo congelou",
  "blue-screen": "ecrã azul",
  "power-loss": "o PC foi abaixo",
  restarted: "o PC foi reiniciado",
  interrupted: "o Vektor fechou-se a meio",
};
/** How it ended, in a few words. */
export const outcomeName = (o: DiagOutcome, mode: DiagMode) => (o === "stopped" && mode !== "game" ? "teste completo" : OUTCOME[o]);

export const CONFIDENCE: Record<DiagFinding["confidence"], string> = { high: "muito provável", medium: "provável", low: "possível" };

export const peak = (samples: DiagSample[], get: (s: DiagSample) => number | undefined) =>
  samples.reduce<number | null>((max, s) => {
    const v = get(s);
    return v !== undefined && (max === null || v > max) ? v : max;
  }, null);

/** Per minute of image: with the game in a menu or behind another window there are no stutters. */
export const stuttersPerMin = (r: Pick<DiagHead, "frames">) =>
  r.frames && r.frames.durationS > 0 ? r.frames.stutters / (r.frames.durationS / 60) : null;

/** The test to compare with: the one before, of the same kind and game. `heads` comes newest first. */
export function previous(r: Pick<DiagReport, "id" | "mode" | "game" | "date">, heads: DiagHead[]): DiagHead | null {
  return heads.find((h) => h.id !== r.id && h.date < r.date && h.mode === r.mode && h.game === r.game && (r.mode === "latency" ? h.worstDriverMs != null : h.frames != null)) ?? null;
}

/** Relative change, or null when it is too small to mean anything between two runs. */
export function change(now: number | null, before: number | null, noise = 0.03): number | null {
  if (now == null || before == null || before <= 0) return null;
  const d = (now - before) / before;
  return Math.abs(d) < noise ? null : d;
}

/** At most `n` rows for the table twin of the chart, each one covering the same time. */
export function slices(samples: DiagSample[], n: number): { from: number; stutters: number; mean: (get: (s: DiagSample) => number | undefined) => number | null; max: (get: (s: DiagSample) => number | undefined) => number | null }[] {
  const size = Math.max(1, Math.ceil(samples.length / n));
  const out = [];
  for (let i = 0; i < samples.length; i += size) {
    const part = samples.slice(i, i + size);
    out.push({
      from: part[0].t,
      stutters: part.reduce((a, s) => a + s.stutters, 0),
      mean: (get: (s: DiagSample) => number | undefined) => {
        const v = part.map(get).filter((x) => x !== undefined);
        return v.length ? v.reduce((a, x) => a + x, 0) / v.length : null;
      },
      max: (get: (s: DiagSample) => number | undefined) => peak(part, get),
    });
  }
  return out;
}

/** Tick positions for an axis of `duration` seconds: round steps, at most seven. */
export function ticks(duration: number): number[] {
  const step = [5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200].find((s) => duration / s <= 7) ?? 14400;
  return Array.from({ length: Math.floor(duration / step) + 1 }, (_, i) => i * step);
}

/** The report as plain text, to paste in a chat or a forum. */
export function summaryText(r: DiagReport, version: string): string {
  const lines = [
    `Vektor ${version} · Diagnóstico · ${r.game ?? "latência dos drivers"} · ${shortDate(r.date)}`,
    `Durou ${span(r.durationS)}: ${outcomeName(r.outcome, r.mode)}.`,
    "",
  ];
  r.findings.forEach((f, i) => {
    lines.push(`${i + 1}. ${f.title}${f.severity === "good" || f.severity === "info" ? "" : ` (${CONFIDENCE[f.confidence]})`}`, `   ${f.detail}`);
    for (const a of f.actions) lines.push(`   - ${a}`);
  });
  lines.push("");
  if (r.frames) lines.push(`FPS: média ${pt(r.frames.avgFps)} · 1% low ${pt(r.frames.p1Fps)} · 0,1% low ${pt(r.frames.p01Fps)} · ${r.frames.stutters} engasgos`);
  const temps = [["gráfica", peak(r.samples, (s) => s.gpuTemp)], ["processador", peak(r.samples, (s) => s.cpuTemp)]].filter((x) => x[1] != null);
  if (temps.length) lines.push(`Temperatura máxima: ${temps.map(([n, v]) => `${n} ${pt(v as number)} °C`).join(" · ")}`);
  if (r.drivers.length) lines.push(`Drivers mais lentos: ${r.drivers.slice(0, 5).map((d) => `${d.name} ${pt(d.maxMs, 2)} ms`).join(" · ")}`);
  const gpu = r.pc.gpu && `${r.pc.gpu}${r.pc.gpuDriver ? ` (driver ${r.pc.gpuDriver})` : ""}`;
  lines.push(`PC: ${[r.pc.cpu, gpu, r.pc.ramGb ? `${pt(r.pc.ramGb)} GB de RAM` : "", r.pc.os].filter(Boolean).join(" · ")}`);
  for (const n of r.notes) lines.push(n);
  return lines.join("\n");
}

// ---------- which report the user has already seen ----------

let seen: string | null = null;
export const markSeen = (id: string) => { seen = id; };
export const isUnseen = (id: string | null | undefined) => !!id && id !== seen;
