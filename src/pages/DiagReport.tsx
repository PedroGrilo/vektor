import { ArrowRight, CircleCheck, Copy, Info, OctagonAlert, TriangleAlert, X } from "lucide-react";
import type { DiagFinding, DiagHead, DiagReport as Report, DiagSeverity } from "../api";
import type { PageId } from "../App";
import { CONFIDENCE, change, clock, outcomeName, peak, previous, pt, shortDate, span, stuttersPerMin, summaryText } from "../diag";
import { useToast } from "../hooks";
import DiagTimeline from "./DiagTimeline";

const ICON: Record<DiagSeverity, typeof Info> = { critical: OctagonAlert, warning: TriangleAlert, good: CircleCheck, info: Info };
const PAGE_NAME: Record<NonNullable<DiagFinding["page"]>, string> = { optimize: "Otimizações", startup: "Arranque", memory: "Memória", nvidia: "NVIDIA", game: "Modo Jogo", restore: "Restaurar" };

export default function DiagReport({ r, heads, go, onClose }: { r: Report; heads: DiagHead[]; go: (p: PageId) => void; onClose: () => void }) {
  const toast = useToast();
  const [verdict, ...others] = r.findings;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(summaryText(r, __APP_VERSION__));
      toast("ok", "Resumo copiado. Cola-o onde quiseres pedir ajuda.");
    } catch (e) {
      toast("err", String(e));
    }
  };
  return (
    <section className="stack" aria-label="Resultado do diagnóstico">
      <div className={`panel corners finding verdict ${verdict?.severity ?? "info"}`}>
        <div className="row between wrap" style={{ marginBottom: 14 }}>
          <span className="sub"><b>{r.game ?? "Latência dos drivers"}</b> · {shortDate(r.date)} · {span(r.durationS)}, {outcomeName(r.outcome, r.mode)}</span>
          <div className="row" style={{ gap: 4 }}>
            <button className="btn ghost" onClick={copy}><Copy size={14} /> Copiar resumo</button>
            <button className="btn ghost" aria-label="Fechar resultado" onClick={onClose}><X size={15} /></button>
          </div>
        </div>
        {verdict && <Finding f={verdict} go={go} main />}
      </div>

      {others.length > 0 && (
        <div className="panel">
          <h3>{verdict?.severity === "good" ? "Bom saber" : "Também encontrei"}</h3>
          {others.map((f) => <div key={f.id} className={`finding ${f.severity}`}><Finding f={f} go={go} /></div>)}
        </div>
      )}

      <div className="panel">
        <h3>O teste em números</h3>
        <Figures r={r} before={previous(r, heads)} />
        <DiagTimeline r={r} />
      </div>

      {r.drivers.length > 0 && <Drivers r={r} />}
      {r.incidents.length > 0 && (
        <div className="panel">
          <h3>Registado pelo Windows</h3>
          <div className="sub" style={{ marginBottom: 6 }}>O que ficou no registo de eventos durante o teste.</div>
          {r.incidents.map((i) => (
            <div key={`${i.time}${i.kind}${i.title}`} className="rule-line">
              <span><b>{i.title}</b>{i.count > 1 && ` (${i.count} vezes)`}<br /><span className="mono faint" style={{ fontSize: 11.5 }}>{i.detail}</span></span>
              <span className="mono faint">{i.time - r.started > r.durationS + 60 ? "ao voltar a ligar" : clock(i.time - r.started)}</span>
            </div>
          ))}
        </div>
      )}
      {r.notes.length > 0 && (
        <div className="callout info">
          <Info size={18} />
          <span>{r.notes.map((n) => <span key={n} style={{ display: "block" }}>{n}</span>)}</span>
        </div>
      )}
    </section>
  );
}

function Finding({ f, go, main }: { f: DiagFinding; go: (p: PageId) => void; main?: boolean }) {
  const Icon = ICON[f.severity];
  const sure = f.severity === "critical" || f.severity === "warning";
  return (
    <div className="finding-body">
      <Icon size={main ? 26 : 18} className="finding-icon" />
      <div>
        <div className="row wrap" style={{ gap: 10 }}>
          {main ? <h2>{f.title}</h2> : <h4>{f.title}</h4>}
          {sure && <span className="chip" title="Certeza do Vektor nesta causa">{CONFIDENCE[f.confidence]}</span>}
        </div>
        <p>{f.detail}</p>
        {f.actions.length > 0 && (
          <>
            {main && f.severity !== "good" && <div className="label" style={{ margin: "14px 0 6px" }}>o que fazer, por ordem</div>}
            {f.actions.length > 1 ? <ol>{f.actions.map((a) => <li key={a}>{a}</li>)}</ol> : <p>{f.actions[0]}</p>}
          </>
        )}
        {f.page && <button className="btn" style={{ marginTop: 10 }} onClick={() => go(f.page!)}>Abrir {PAGE_NAME[f.page]} <ArrowRight size={14} /></button>}
      </div>
    </div>
  );
}

/** Headline numbers, against the test before it when there is one. */
function Figures({ r, before }: { r: Report; before: DiagHead | null }) {
  const f = r.frames;
  const old = before?.frames;
  const slowest = r.drivers.length ? Math.max(...r.drivers.map((d) => d.maxMs)) : null;
  const perMin = stuttersPerMin(r);
  const items: { label: string; value: string; delta?: number | null; lowerIsBetter?: boolean }[] = r.mode === "latency"
    ? [
        { label: "driver mais lento", value: `${pt(slowest, 2)} ms`, delta: change(slowest, before?.worstDriverMs ?? null, 0.15), lowerIsBetter: true },
        { label: "interrupções por segundo", value: pt(r.drivers.reduce((a, d) => a + d.isr, 0) / Math.max(r.durationS, 1)) },
      ]
    : [
        { label: "fps médio", value: pt(f?.avgFps), delta: change(f?.avgFps ?? null, old?.avgFps ?? null) },
        { label: "1% low", value: pt(f?.p1Fps), delta: change(f?.p1Fps ?? null, old?.p1Fps ?? null) },
        { label: "0,1% low", value: pt(f?.p01Fps), delta: change(f?.p01Fps ?? null, old?.p01Fps ?? null, 0.08) },
        { label: "engasgos por min", value: pt(perMin, 1), delta: change(perMin, before ? stuttersPerMin(before) : null, 0.15), lowerIsBetter: true },
        { label: "gráfica, máx.", value: `${pt(peak(r.samples, (s) => s.gpuTemp))} °C` },
        { label: "processador, máx.", value: `${pt(peak(r.samples, (s) => s.cpuTemp))} °C` },
      ];
  return (
    <>
      <div className="fps-stats" style={{ alignItems: "flex-start" }}>
        {items.filter((i) => !i.value.startsWith("—")).map((i) => (
          <div key={i.label}>
            <div className="label">{i.label}</div>
            <div className="value">{i.value}</div>
            {i.delta != null && <div className="sub" style={{ color: i.delta > 0 === !i.lowerIsBetter ? "var(--ok)" : "var(--danger)" }}>{i.delta > 0 ? "+" : "−"}{pt(Math.abs(i.delta) * 100)}%</div>}
          </div>
        ))}
      </div>
      {before && <div className="sub" style={{ marginBottom: 14 }}>Comparado com o teste de {shortDate(before.date)}{r.mode === "game" ? ". Para uma comparação justa, usa o Benchmark no mesmo sítio do jogo" : ""}.</div>}
    </>
  );
}

function Drivers({ r }: { r: Report }) {
  const caused = r.drivers.some((d) => d.stutters > 0);
  const table = (list: Report["drivers"]) => (
    <table className="table">
      <thead><tr><th>Driver</th><th>Pior caso</th><th>Uso de um núcleo</th><th>Acima de 1 ms</th>{caused && <th>Engasgos</th>}</tr></thead>
      <tbody>
        {list.map((d) => (
          <tr key={d.name}>
            <td>{d.label !== d.name && <span className="cap">{d.label}</span>}<span className="mono faint" style={{ fontSize: 11.5 }}>{d.name}</span></td>
            <td>{pt(d.maxMs, 2)} ms</td>
            <td>{pt(d.load, 1)}%</td>
            <td>{d.over1ms ? `${pt(d.over1ms)} ${d.over1ms === 1 ? "vez" : "vezes"}` : "nunca"}</td>
            {caused && <td>{d.stutters || "—"}</td>}
          </tr>
        ))}
      </tbody>
    </table>
  );
  return (
    <div className="panel">
      <h3>Latência dos drivers</h3>
      <div className="sub" style={{ marginBottom: 10 }}>Enquanto um driver trabalha, o núcleo do processador onde está não faz mais nada. É o mesmo que o LatencyMon mede: abaixo de 1 ms não se nota.</div>
      <div className="table-scroll">{table(r.drivers.slice(0, 6))}</div>
      {r.drivers.length > 6 && <details className="diag-more"><summary>Ver mais {r.drivers.length - 6}</summary><div className="table-scroll">{table(r.drivers.slice(6))}</div></details>}
    </div>
  );
}
