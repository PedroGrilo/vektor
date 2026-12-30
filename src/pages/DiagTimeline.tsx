import { useMemo, useRef, useState } from "react";
import type { DiagReport, DiagSample } from "../api";
import { clock, peak, pt, slices, ticks } from "../diag";

// One small chart per measure, all on the same time axis: nothing shares a scale with something else.
interface Row {
  id: string;
  name: string;
  unit: string;
  digits?: number;
  height: number;
  /** What the figure beside the chart says while the pointer is elsewhere. */
  rest: "média" | "máx.";
  get: (s: DiagSample) => number | undefined;
  range: (peak: number) => [number, number];
  /** Values with a gridline. */
  grid?: (peak: number) => number[];
}
const percent = (): [number, number] => [0, 100];
const degrees = (peak: number): [number, number] => [30, Math.max(100, peak)];
const ROWS: Row[] = [
  { id: "fps", name: "FPS", unit: "", height: 96, rest: "média", get: (s) => s.fps, range: (p) => [0, p * 1.08], grid: (p) => { const step = [10, 20, 30, 50, 100, 200, 500].find((v) => p / v < 3.5) ?? 1000; return [1, 2, 3].map((n) => n * step).filter((v) => v < p); } },
  { id: "gpuTemp", name: "Temp. da gráfica", unit: "°C", height: 38, rest: "máx.", get: (s) => s.gpuTemp, range: degrees },
  { id: "cpuTemp", name: "Temp. do processador", unit: "°C", height: 38, rest: "máx.", get: (s) => s.cpuTemp, range: degrees },
  { id: "gpu", name: "Uso da gráfica", unit: "%", height: 38, rest: "média", get: (s) => s.gpu, range: percent },
  { id: "cpu", name: "Uso do processador", unit: "%", height: 38, rest: "média", get: (s) => s.cpu, range: percent },
  { id: "vram", name: "Memória da gráfica", unit: "%", height: 38, rest: "máx.", get: (s) => s.vram, range: percent },
  { id: "driver", name: "Atraso dos drivers", unit: "ms", digits: 2, height: 38, rest: "máx.", get: (s) => s.driverMs, range: (p) => [0, Math.max(1, p * 1.1)] },
];
const W = 600;

interface Mark { t: number; label: string; tone: "bad" | "warn" }

/** Things that happened at a precise moment. */
function marks(r: DiagReport): Mark[] {
  const at = (t: number) => Math.min(Math.max(t, 0), r.durationS);
  return [
    ...r.incidents.filter((i) => i.kind !== "restart" && i.kind !== "cpu-limited").map((i): Mark => ({ t: at(i.time - r.started), label: i.title, tone: i.kind === "hardware-corrected" ? "warn" : "bad" })),
    ...r.usb.filter((u) => !u.connected).map((u): Mark => ({ t: at(u.t), label: `${u.name} desligou-se`, tone: "warn" })),
    ...r.freezes.map(([end, s]): Mark => ({ t: at(end), label: `Imagem parada ${pt(s, 1)} s`, tone: "warn" })),
  ].sort((a, b) => a.t - b.t);
}

const yOf = (row: Row, [lo, hi]: [number, number]) => (v: number) => row.height - ((Math.min(Math.max(v, lo), hi) - lo) / (hi - lo)) * (row.height - 3) - 1.5;

/** Line segments, broken where nothing was measured. */
function paths(samples: DiagSample[], row: Row, duration: number, y: (v: number) => number) {
  const x = (s: DiagSample) => ((s.t / duration) * W).toFixed(1);
  const out: string[][] = [[]];
  for (const s of samples) {
    const v = row.get(s);
    if (v === undefined) {
      if (out[out.length - 1].length) out.push([]);
    } else {
      out[out.length - 1].push(`${x(s)},${y(v).toFixed(1)}`);
    }
  }
  return out.filter((p) => p.length > 1).map((p) => p.join(" "));
}

export default function DiagTimeline({ r }: { r: DiagReport }) {
  const [cursor, setCursor] = useState<number | null>(null);
  const plot = useRef<HTMLDivElement>(null);
  const { samples } = r;
  const duration = Math.max(r.durationS, samples[samples.length - 1]?.t ?? 0, 1);
  const rows = useMemo(() => ROWS.flatMap((row) => {
    const top = peak(samples, row.get);
    if (top === null) return [];
    const v = samples.map(row.get).filter((x) => x !== undefined);
    const y = yOf(row, row.range(top));
    return [{ ...row, scale: (row.grid?.(top) ?? []).map((g) => [g, y(g)]), lines: paths(samples, row, duration, y), summary: row.rest === "máx." ? top : v.reduce((a, x) => a + x, 0) / v.length }];
  }), [samples, duration]);
  const events = useMemo(() => marks(r), [r]);
  if (samples.length < 2 || !rows.length) return null;

  const at = cursor === null ? null : samples[cursor];
  const near = at && events.filter((m) => Math.abs(m.t - at.t) <= Math.max(duration * 0.012, 2));
  const pointTo = (clientX: number) => {
    const box = plot.current?.getBoundingClientRect();
    if (!box) return;
    const t = ((clientX - box.left) / box.width) * duration;
    let best = 0;
    samples.forEach((s, i) => { if (Math.abs(s.t - t) < Math.abs(samples[best].t - t)) best = i; });
    setCursor(best);
  };
  const onKey = (e: React.KeyboardEvent) => {
    const step = e.shiftKey ? 10 : 1;
    const to = { ArrowRight: (cursor ?? -1) + step, ArrowLeft: (cursor ?? samples.length) - step, Home: 0, End: samples.length - 1 }[e.key];
    if (e.key === "Escape") setCursor(null);
    if (to === undefined) return;
    e.preventDefault();
    setCursor(Math.min(Math.max(to, 0), samples.length - 1));
  };
  const read = (row: (typeof rows)[number]) => {
    const v = at ? row.get(at) : row.summary;
    return `${pt(v, row.digits)}${v === undefined || !row.unit ? "" : ` ${row.unit}`}`;
  };

  return (
    <>
      <div className="timeline" role="slider" tabIndex={0} aria-label="Linha do tempo do teste" aria-valuemin={0} aria-valuemax={Math.round(duration)} aria-valuenow={Math.round(at?.t ?? 0)}
        aria-valuetext={at ? `${clock(at.t)}: ${rows.map((row) => `${row.name} ${read(row)}`).join(", ")}${near?.length ? `. ${near.map((m) => m.label).join(", ")}` : ""}` : "Usa as setas para percorrer"}
        style={{ gridTemplateRows: `20px repeat(${rows.length}, auto) 18px` }} onKeyDown={onKey} onBlur={() => setCursor(null)}>
        <div className="timeline-now mono">{at ? clock(at.t) : clock(duration)}</div>
        <div className={`timeline-event ${near?.length ? near[0].tone : ""}`}>{near?.length ? near.map((m) => m.label).join(" · ") : !at && events.length ? "Passa o rato para ver cada momento" : ""}</div>
        {rows.map((row) => (
          <div key={row.id} className="timeline-row">
            <div className="timeline-key">
              <span className="sub">{row.name}</span>
              <span><b>{read(row)}</b> <span className="faint">{at ? "" : row.rest}</span></span>
            </div>
            <div className="timeline-chart" aria-hidden>
              <svg viewBox={`0 0 ${W} ${row.height}`} height={row.height} preserveAspectRatio="none">
                {[...row.scale.map(([, y]) => y), row.height - 0.5].map((y) => <line key={y} x1={0} x2={W} y1={y} y2={y} className="base" />)}
                {row.id === "fps" && samples.map((s) => s.stutters > 0 && <line key={s.t} x1={(s.t / duration) * W} x2={(s.t / duration) * W} y1={row.height - 12} y2={row.height} className="hitch" />)}
                {row.lines.map((p) => <polyline key={p.slice(0, 24)} points={p} />)}
              </svg>
              {row.scale.map(([v, y]) => <span key={v} className="scale mono" style={{ top: y }}>{v}</span>)}
            </div>
          </div>
        ))}
        <div />
        <div className="timeline-axis mono" aria-hidden>
          {ticks(duration).map((t) => <span key={t} style={{ left: `${(t / duration) * 100}%` }}>{clock(t)}</span>)}
        </div>
        <div className="timeline-plot" ref={plot} style={{ gridRow: `1 / ${rows.length + 2}` }} onPointerMove={(e) => pointTo(e.clientX)} onPointerDown={(e) => pointTo(e.clientX)} onPointerLeave={() => setCursor(null)}>
          {events.map((m, i) => <i key={i} className={`timeline-mark ${m.tone}`} style={{ left: `${(m.t / duration) * 100}%` }} />)}
          {at && <i className="timeline-cursor" style={{ left: `${(at.t / duration) * 100}%` }} />}
        </div>
      </div>
      <div className="row wrap sub" style={{ gap: 18, marginTop: 10 }}>
        {samples.some((s) => s.stutters > 0) && <span className="timeline-legend"><i className="hitch" />engasgo</span>}
        {events.some((m) => m.tone === "bad") && <span className="timeline-legend"><i className="bad" />falha registada pelo Windows</span>}
        {events.some((m) => m.tone === "warn") && <span className="timeline-legend"><i className="warn" />outro acontecimento</span>}
      </div>
      <details className="diag-more">
        <summary>Ver em tabela</summary>
        <div className="table-scroll">
          <table className="table">
            <thead><tr><th>A partir de</th><th>Engasgos</th>{rows.map((row) => <th key={row.id}>{row.name}{row.unit && ` (${row.unit})`}</th>)}</tr></thead>
            <tbody>
              {slices(samples, 12).map((p) => (
                <tr key={p.from}><td>{clock(p.from)}</td><td>{p.stutters}</td>{rows.map((row) => <td key={row.id}>{pt(row.rest === "média" ? p.mean(row.get) : p.max(row.get), row.digits)}</td>)}</tr>
              ))}
            </tbody>
          </table>
        </div>
        <div className="sub" style={{ marginTop: 6 }}>FPS e uso em média; temperaturas, memória e drivers no pior momento de cada intervalo.</div>
      </details>
    </>
  );
}
