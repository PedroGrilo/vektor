import { TrendingDown, TrendingUp } from "lucide-react";
import { backend } from "./mock";
import { useLoad } from "./hooks";
import { effects, type Measurement } from "./fpsEffects";

const pct = (d: number) => `${d >= 0 ? "+" : ""}${(d * 100).toFixed(1)}%`;
const day = (iso: string) => new Date(iso).toLocaleDateString("pt-PT", { day: "2-digit", month: "short" });

/** Effect of each optimization on FPS, measured before and after it was applied. */
export default function EffectsPanel() {
  const data = useLoad(async () => {
    const [log, bench, fps] = await Promise.all([
      backend.changeLog().catch(() => []),
      backend.benchHistory().catch(() => []),
      backend.fpsHistory().catch(() => []),
    ]);
    const ms: Measurement[] = [
      ...bench.map((b) => ({ date: b.date, source: "bench" as const, game: "Counter-Strike 2", avgFps: b.avgFps })),
      ...fps.map((f) => ({ date: f.date, source: "fps" as const, game: f.game, avgFps: f.avgFps })),
    ];
    return effects(log, ms);
  });
  const rows = data.data ?? [];

  return (
    <div className="panel corners" style={{ marginTop: 16 }}>
      <h3>Antes e depois</h3>
      <div className="sub">O efeito de cada otimização no FPS, comparando as medições feitas antes e depois de a aplicares.</div>
      {data.loading && !data.data ? null : rows.length === 0 ? (
        <div className="sub" style={{ marginTop: 12 }}>
          Ainda não há medições dos dois lados de uma otimização. Faz um benchmark do CS2 ou grava uma sessão com o Monitor de FPS, aplica
          uma otimização e volta a medir no mesmo jogo.
        </div>
      ) : (
        <div className="stack" style={{ gap: 0, marginTop: 12 }}>
          {rows.slice(0, 12).map((r) => (
            <div key={`${r.change.id}|${r.change.date}|${r.source}|${r.game}`} className="row" style={{ gap: 14, padding: "8px 4px", borderBottom: "1px solid var(--line)", fontSize: 13 }}>
              <span className="mono faint" style={{ width: 56, fontSize: 12 }}>{day(r.change.date)}</span>
              <span style={{ flex: 1 }}>{r.change.title}</span>
              <span className="faint" style={{ width: 170, fontSize: 12 }}>{r.source === "bench" ? "benchmark CS2" : `sessões · ${r.game}`}</span>
              <span className="mono" style={{ width: 110, textAlign: "right" }}>{r.before.toFixed(0)} → {r.after.toFixed(0)}</span>
              <span className="mono row" style={{ width: 84, justifyContent: "flex-end", gap: 4, color: r.delta >= 0 ? "var(--accent)" : "var(--danger)" }}>
                {r.delta >= 0 ? <TrendingUp size={14} /> : <TrendingDown size={14} />}{pct(r.delta)}
              </span>
            </div>
          ))}
          <div className="sub" style={{ marginTop: 8, fontSize: 12 }}>
            Média de até 3 medições de cada lado, só entre esta otimização e a anterior/seguinte. Diferenças de 1–3% podem ser só variação normal.
          </div>
        </div>
      )}
    </div>
  );
}
