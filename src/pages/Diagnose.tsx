import { useEffect, useRef, useState } from "react";
import { Loader2, Play, Square, Stethoscope, Trash2 } from "lucide-react";
import type { DiagHead, DiagIncident, DiagMode, DiagStatus } from "../api";
import type { PageId } from "../App";
import { MODE_NAME, clock, markSeen, pt, shortDate } from "../diag";
import { useLoad, usePoll, useToast } from "../hooks";
import { backend } from "../mock";
import { PageHead } from "../ui";
import DiagReport from "./DiagReport";

const MODES: { id: DiagMode; tab: string; text: string }[] = [
  { id: "game", tab: "Jogar até falhar", text: "Carrega em iniciar, abre o jogo e joga. Quando ele fechar, crashar ou o PC for abaixo, volta aqui e vês a causa mais provável." },
  { id: "benchmark", tab: "Benchmark de 3 min", text: "Três minutos de jogo, para comparares antes e depois de uma mudança. Abre o jogo primeiro, carrega em iniciar e volta a ele: um som avisa quando começa e quando acaba." },
  { id: "latency", tab: "Latência dos drivers", text: "Um minuto sem jogo, com o PC como costuma estar. Mede quanto tempo cada driver prende o processador, como o LatencyMon." },
];

export default function Diagnose({ go }: { go: (p: PageId) => void }) {
  const toast = useToast();
  const [st, setSt] = usePoll(() => backend.diagStatus(), 1000);
  const [mode, setMode] = useState<DiagMode>("game");
  const [busy, setBusy] = useState(false);
  // The report on screen: the newest one, until the user picks another (or none).
  const lastId = st?.lastId ?? null;
  const [picked, setPicked] = useState<{ id: string | null; insteadOf: string | null } | null>(null);
  const open = picked && picked.insteadOf === lastId ? picked.id : lastId;
  const pick = (id: string | null) => setPicked({ id, insteadOf: lastId });
  const hist = useLoad(() => backend.diagHistory());
  const recent = useLoad(() => backend.diagRecent());
  const report = useLoad(() => (open ? backend.diagReport(open) : Promise.resolve(null)), [open]);
  const result = useRef<HTMLDivElement>(null);

  // A test just ended, or ended while this page was closed.
  const { reload } = hist;
  useEffect(() => {
    if (!lastId) return;
    markSeen(lastId);
    void reload();
  }, [lastId, reload]);
  useEffect(() => {
    if (report.error) toast("err", report.error);
  }, [report.error, toast]);

  const act = async (fn: () => Promise<DiagStatus>) => {
    setBusy(true);
    try {
      setSt(await fn());
    } catch (e) {
      toast("err", String(e));
    } finally {
      setBusy(false);
    }
  };
  const show = (id: string) => {
    pick(id);
    result.current?.scrollIntoView({ block: "start" });
  };
  const remove = async (id: string) => {
    try {
      hist.setData(await backend.diagDelete(id));
      if (open === id) pick(null);
    } catch (e) {
      toast("err", String(e));
    }
  };

  const idle = !st || st.phase === "idle";
  const heads = hist.data ?? [];
  return (
    <>
      <PageHead eyebrow="// jogo" title="Diagnóstico"
        desc="Engasgos ou crashes? Joga com o Vektor à escuta e ele diz-te a causa mais provável e o que fazer." />

      <div className="panel corners">
        {idle ? (
          <>
            <div className="tabs" style={{ marginBottom: 14 }}>
              {MODES.map((m) => <button key={m.id} className={mode === m.id ? "active" : ""} aria-pressed={mode === m.id} onClick={() => setMode(m.id)}>{m.tab}</button>)}
            </div>
            <div className="row between" style={{ gap: 24 }}>
              <div className="sub" style={{ maxWidth: 560 }}>{MODES.find((m) => m.id === mode)?.text}</div>
              <button className="btn primary big" disabled={busy || !st?.supported} onClick={() => { pick(null); void act(() => backend.diagStart(mode)); }}>
                {busy ? <Loader2 size={17} className="spin" /> : <Play size={17} />} Iniciar
              </button>
            </div>
            {st && !st.supported && <div className="callout" style={{ marginTop: 14 }}>Só disponível no Windows.</div>}
            {st?.error && <div className="callout" style={{ marginTop: 14 }}>O último teste não chegou ao fim: {st.error}</div>}
          </>
        ) : <Live st={st} busy={busy} onStop={() => act(backend.diagStop)} go={go} />}
      </div>

      <div ref={result} style={{ scrollMarginTop: 16, marginTop: 16 }}>
        {open && report.data?.id === open && <DiagReport r={report.data} heads={heads} go={go} onClose={() => pick(null)} />}
      </div>

      <History heads={heads} open={open} onOpen={show} onDelete={remove} />
      <Recent list={recent.data} />
    </>
  );
}

/** The test in progress. */
function Live({ st, busy, onStop, go }: { st: DiagStatus; busy: boolean; onStop: () => void; go: (p: PageId) => void }) {
  if (st.phase === "analysing") {
    return (
      <div className="row" style={{ gap: 14 }}>
        <Loader2 size={20} className="spin" color="var(--accent)" />
        <div><h3>A perceber o que aconteceu…</h3><div className="sub">A ler o que o Windows registou{st.game ? ` sobre ${st.game}` : ""}. Demora uns segundos; depois de uma falha do PC, pode chegar aos dois minutos.</div></div>
      </div>
    );
  }
  const stop = (label: string) => <button className="btn" disabled={busy} onClick={onStop}>{busy ? <Loader2 size={15} className="spin" /> : <Square size={14} />} {label}</button>;
  if (st.phase === "waiting") {
    return (
      <div className="row between" style={{ gap: 24 }}>
        <div>
          <h3 className="row" style={{ gap: 8 }}><Loader2 size={16} className="spin" color="var(--accent)" />{st.startsInS != null ? `${st.game}: começa dentro de ${st.startsInS} s` : "À espera do jogo"}</h3>
          <div className="sub">{st.startsInS != null ? "Vai para o sítio que queres medir. Ouves um som quando começar." : <>Abre o jogo e põe-no à frente. Podes minimizar o Vektor. Se ele não o reconhecer, adiciona-o em <a onClick={() => go("games")}>Jogos</a>.</>}</div>
        </div>
        {stop("Cancelar")}
      </div>
    );
  }
  const now = st.now;
  const figures: [string, string][] = [
    ["fps agora", pt(now?.fps)],
    ["engasgos", st.mode === "latency" ? "—" : pt(st.stutters)],
    ["gráfica", now?.gpuTemp == null ? "—" : `${pt(now.gpuTemp)} °C`],
    ["processador", now?.cpuTemp == null ? "—" : `${pt(now.cpuTemp)} °C`],
    ["driver mais lento", st.worstDriver ? `${pt(st.worstDriver.ms, 2)} ms` : "—"],
  ];
  return (
    <>
      <div className="row between" style={{ gap: 24 }}>
        <div>
          <h3 className="row" style={{ gap: 10 }}><span className="chip on"><span className="dot" />a gravar</span>{st.game ?? "Latência dos drivers"}</h3>
          <div className="sub">{st.mode === "game" ? "Joga à vontade. Quando o jogo fechar ou crashar, o resultado aparece aqui." : st.mode === "benchmark" ? "Ouves um som quando acabar." : "Usa o PC como de costume e mexe o rato, como se estivesses a jogar."}</div>
        </div>
        {stop("Parar e ver resultado")}
      </div>
      <div className="fps-stats" style={{ marginBottom: 0 }}>
        <div><div className="label">tempo</div><div className="value" style={{ fontSize: 30 }}>{clock(st.elapsedS)}{st.limitS ? <span className="faint" style={{ fontSize: 15 }}> / {clock(st.limitS)}</span> : null}</div></div>
        {figures.filter(([, v]) => v !== "—").map(([k, v]) => <div key={k}><div className="label">{k}</div><div className="value">{v}</div></div>)}
      </div>
    </>
  );
}

function History({ heads, open, onOpen, onDelete }: { heads: DiagHead[]; open: string | null; onOpen: (id: string) => void; onDelete: (id: string) => void }) {
  if (!heads.length) return null;
  return (
    <div className="panel" style={{ marginTop: 16 }}>
      <h3>Testes anteriores</h3>
      {heads.map((h) => (
        <div key={h.id} className="diag-line">
          <button className="diag-open" aria-current={open === h.id} onClick={() => onOpen(h.id)}>
            <i className={`severity ${h.severity}`} />
            <span className="mono faint">{shortDate(h.date)}</span>
            <span className="diag-what"><b>{h.verdict}</b><span className="sub">{h.game ?? "Sem jogo"} · {MODE_NAME[h.mode]} · {clock(h.durationS)}{h.frames ? ` · ${pt(h.frames.avgFps)} FPS, 1% low ${pt(h.frames.p1Fps)}` : ""}</span></span>
          </button>
          <button className="btn ghost" aria-label={`Apagar o teste de ${shortDate(h.date)}`} onClick={() => onDelete(h.id)}><Trash2 size={14} /></button>
        </div>
      ))}
    </div>
  );
}

/** What already went wrong before anyone asked, straight from the Windows event log. */
function Recent({ list }: { list: DiagIncident[] | null }) {
  if (!list) return null;
  const line = (i: DiagIncident) => (
    <div key={`${i.time}${i.kind}${i.title}`} className="rule-line">
      <span><b>{i.title}</b>{i.count > 1 && ` (${i.count} vezes)`}<br /><span className="mono faint" style={{ fontSize: 11.5 }}>{i.detail}</span></span>
      <span className="mono faint">{shortDate(i.time * 1000)}</span>
    </div>
  );
  return (
    <div className="panel" style={{ marginTop: 16 }}>
      <h3>Falhas dos últimos 7 dias</h3>
      <div className="sub" style={{ marginBottom: 6 }}>Crashes, ecrãs azuis e erros de hardware que o Windows registou, com ou sem teste a decorrer.</div>
      {list.length === 0 && <div className="row sub" style={{ paddingTop: 8 }}><Stethoscope size={16} color="var(--accent)" />Nenhuma. Bom sinal.</div>}
      {list.slice(0, 6).map(line)}
      {list.length > 6 && <details className="diag-more"><summary>Ver mais {list.length - 6}</summary>{list.slice(6).map(line)}</details>}
    </div>
  );
}
