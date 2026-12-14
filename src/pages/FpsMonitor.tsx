import { useEffect, useRef, useState } from "react";
import { Activity, Loader2, Play, Square, Trash2 } from "lucide-react";
import type { FpsGraphPoint, FpsSession, FpsStatus } from "../api";
import { backend } from "../mock";
import { Toggle } from "../ui";
import { useLoad, usePoll, useToast } from "../hooks";
import { mapName } from "../cs2Maps";

const fmtDur = (s: number) => {
  const m = Math.floor(s / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min` : `${m}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
};
const f0 = (n: number | null | undefined) => (n == null || !Number.isFinite(n) ? "—" : n.toFixed(0));

export default function FpsMonitor() {
  const toast = useToast();
  const [st, setSt] = usePoll(() => backend.fpsStatus(), 1000);
  const [busy, setBusy] = useState(false);
  const hist = useLoad(() => backend.fpsHistory());

  // Refresh the history when a recording ends (manually or because the game closed).
  const wasRecording = useRef(false);
  const { reload } = hist;
  useEffect(() => {
    if (wasRecording.current && st && !st.recording) void reload();
    wasRecording.current = !!st?.recording;
  }, [st, reload]);

  const act = async (fn: () => Promise<FpsStatus>) => {
    setBusy(true);
    try {
      setSt(await fn());
    } catch (e) {
      toast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const live = st?.live;
  const elapsed = live?.durationS ?? 0;
  const state = !st ? "…" : st.recording ? `a gravar · ${fmtDur(elapsed)}` : st.auto ? (st.gameRunning ? "parado" : "à espera de um jogo") : "parado";

  return (
    <div className="panel corners" style={{ marginTop: 16 }}>
      <div className="row between wrap" style={{ gap: 12 }}>
        <div>
          <h3 className="row" style={{ gap: 8 }}><Activity size={16} color="var(--accent)" />Monitor de FPS</h3>
          <div className="sub">FPS real enquanto jogas, com 1% low e stutters. Cada sessão fica guardada para comparares.{st?.game ? <> Jogo: <b>{st.game}</b>.</> : null}</div>
        </div>
        <div className="row" style={{ gap: 12 }}>
          <span className={`chip ${st?.recording ? "on" : ""}`}>{st?.recording && <span className="dot" />}{state}</span>
          {st?.recording
            ? <button className="btn" disabled={busy} onClick={() => act(backend.fpsStop)}>{busy ? <Loader2 size={15} className="spin" /> : <Square size={14} />} Parar</button>
            : <button className="btn primary" disabled={busy || !st?.supported || !st.gameRunning} onClick={() => act(backend.fpsStart)}
                title={st && !st.gameRunning ? "Abre um jogo primeiro" : undefined}>
                {busy ? <Loader2 size={15} className="spin" /> : <Play size={15} />} Gravar agora
              </button>}
        </div>
      </div>

      <div className="row between" style={{ marginTop: 14, gap: 12 }}>
        <span style={{ fontSize: 13.5 }}>Gravar automaticamente sempre que um jogo abrir</span>
        <Toggle on={!!st?.auto} disabled={!st?.supported} label="Gravar automaticamente" onChange={(on) => act(() => backend.fpsSetAuto(on))} />
      </div>

      {st?.error && <div className="callout" style={{ marginTop: 12 }}>{st.error}</div>}
      {st && !st.supported && <div className="callout" style={{ marginTop: 12 }}>Só disponível no Windows.</div>}

      <div className="fps-stats">
        <Stat label="agora" value={st?.recording ? f0(st.fpsNow) : "—"} big />
        <Stat label="média" value={f0(live?.avgFps)} />
        <Stat label="1% low" value={f0(live?.p1Fps)} accent />
        <Stat label="0.1% low" value={f0(live?.p01Fps)} accent />
        <Stat label="stutters" value={live ? String(live.stutters) : "—"} />
      </div>
      <Graph points={st?.graph ?? []} />

      {!st?.recording && st?.last && <LastSession s={st.last} />}

      <div className="sub" style={{ marginTop: 12 }}>
        Conta os frames que o jogo entrega ao Windows (ETW, o mesmo método do PresentMon) — nada é injetado no jogo. Grava o CS2 e qualquer jogo da tua biblioteca ou do Modo Jogo.
        Funciona com DirectX; jogos em Vulkan ou OpenGL (e o CS2 com <span className="mono">-vulkan</span>) não aparecem. No CS2, para ver o FPS dentro do jogo, liga “mostrar FPS” em HUD e radar.
      </div>

      <SessionHistory list={hist.data ?? []} onDelete={async (id) => {
        try { hist.setData(await backend.fpsDelete(id)); } catch (e) { toast("err", String(e)); }
      }} />
    </div>
  );
}

function Stat({ label, value, big, accent }: { label: string; value: string; big?: boolean; accent?: boolean }) {
  return (
    <div>
      <div className="label">{label}</div>
      <div className="value" style={{ fontSize: big ? 30 : undefined, color: accent ? "var(--accent-2)" : undefined }}>{value}</div>
    </div>
  );
}

const W = 600;
const H = 120;

function Graph({ points }: { points: FpsGraphPoint[] }) {
  if (points.length < 2) {
    return <div className="fps-graph empty sub">O gráfico dos últimos 30 s aparece quando estiveres a gravar.</div>;
  }
  const max = Math.max(...points.map((p) => p.fps)) * 1.1;
  const avg = points.reduce((a, p) => a + p.fps, 0) / points.length;
  const step = W / 119;
  const x0 = W - (points.length - 1) * step;
  const y = (fps: number) => H - (fps / max) * H;
  const line = points.map((p, i) => `${(x0 + i * step).toFixed(1)},${y(p.fps).toFixed(1)}`).join(" ");
  // A bucket whose worst frame took over 3x the average frame time is a visible hitch.
  const hitches = points.map((p, i) => [p, i] as const).filter(([p]) => p.maxMs > (3 * 1000) / avg);
  return (
    <div className="fps-graph">
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label="FPS nos últimos 30 segundos">
        <line x1={0} x2={W} y1={y(avg)} y2={y(avg)} className="avg" />
        {hitches.map(([, i]) => <line key={i} x1={x0 + i * step} x2={x0 + i * step} y1={0} y2={H} className="hitch" />)}
        <polyline points={line} />
      </svg>
      <div className="row between sub mono" style={{ fontSize: 11 }}>
        <span>−30 s</span>
        <span>{hitches.length ? `${hitches.length} engasgos visíveis` : "sem engasgos"} · máx {max.toFixed(0)}</span>
        <span>agora</span>
      </div>
    </div>
  );
}

function LastSession({ s }: { s: FpsSession }) {
  const kept = s.durationS >= 30;
  return (
    <div className="callout info" style={{ marginTop: 12 }}>
      <Activity size={18} />
      <span>
        Última gravação: {fmtDur(s.durationS)} · média <b>{f0(s.avgFps)}</b> · 1% low <b>{f0(s.p1Fps)}</b> · {s.stutters} stutters.
        {kept ? " Guardada no histórico." : " Curta demais para guardar (menos de 30 s)."}
      </span>
    </div>
  );
}

function SessionHistory({ list, onDelete }: { list: FpsSession[]; onDelete: (id: string) => void }) {
  if (!list.length) return null;
  const best = Math.max(1, ...list.map((s) => s.avgFps));
  const avg = (xs: FpsSession[]) => (xs.length ? xs.reduce((a, s) => a + s.avgFps, 0) / xs.length : null);
  // Game Mode on vs off, only within the same game (different games are not comparable).
  const gmRows = [...new Set(list.map((s) => s.game))].flatMap((game) => {
    const of = list.filter((s) => s.game === game);
    const on = avg(of.filter((s) => s.gameMode));
    const off = avg(of.filter((s) => !s.gameMode));
    return on != null && off != null ? [{ game, on, off }] : [];
  });
  return (
    <div style={{ marginTop: 18 }}>
      <div className="label" style={{ marginBottom: 8 }}>sessões gravadas</div>
      <div className="stack" style={{ gap: 6 }}>
        {list.map((s) => (
          <div key={s.id} className="row" style={{ gap: 14, padding: "7px 4px", borderBottom: "1px solid var(--line)" }}>
            <span className="mono faint" style={{ width: 128, fontSize: 12 }}>{new Date(s.date).toLocaleString("pt-PT", { dateStyle: "short", timeStyle: "short" })}</span>
            <span className="mono faint" style={{ width: 84, fontSize: 12 }}>{fmtDur(s.durationS)}</span>
            <span style={{ width: 120, fontSize: 12 }}>
              {s.map ? mapName(s.map) : s.game !== "Counter-Strike 2" ? s.game : <span className="faint">—</span>}
              {s.gameMode && <span className="chip on" style={{ marginLeft: 6, fontSize: 10, padding: "1px 6px" }} title="Modo Jogo ativo">MJ</span>}
            </span>
            <div style={{ flex: 1 }}><div className="bar"><i style={{ width: `${(s.avgFps / best) * 100}%` }} /></div></div>
            <span className="mono" style={{ width: 56, textAlign: "right" }}>{f0(s.avgFps)}</span>
            <span className="mono" style={{ width: 56, textAlign: "right", color: "var(--accent-2)" }}>{f0(s.p1Fps)}</span>
            <span className="mono faint" style={{ width: 56, textAlign: "right" }}>{f0(s.p01Fps)}</span>
            <span className="mono faint" style={{ width: 48, textAlign: "right" }}>{s.stutters}</span>
            <button className="btn ghost" aria-label="Apagar sessão" onClick={() => onDelete(s.id)}><Trash2 size={14} /></button>
          </div>
        ))}
      </div>
      {gmRows.map((r) => (
        <div key={r.game} className="callout info" style={{ marginTop: 10 }}>
          <Activity size={18} />
          <span>{r.game} com Modo Jogo: média <b>{f0(r.on)}</b> FPS · sem: <b>{f0(r.off)}</b> FPS ({r.on >= r.off ? "+" : ""}{f0(((r.on - r.off) / r.off) * 100)}%).{r.game === "Counter-Strike 2" ? " Compara sessões no mesmo mapa para ser justo." : ""}</span>
        </div>
      ))}
      <div className="sub mono" style={{ marginTop: 8, fontSize: 11 }}>colunas: duração · mapa ou jogo (MJ = Modo Jogo ativo) · média · 1% low · 0.1% low · stutters</div>
    </div>
  );
}
