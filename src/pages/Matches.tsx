import { useState } from "react";
import { Loader2, Swords, Trash2 } from "lucide-react";
import type { MatchRecord, MatchesStatus } from "../api";
import { backend } from "../mock";
import { Toggle } from "../ui";
import { useLoad, usePoll, useToast } from "../hooks";
import { mapName } from "../cs2Maps";

const RESULT: Record<MatchRecord["result"], { label: string; color: string }> = {
  win: { label: "Vitória", color: "var(--accent)" },
  loss: { label: "Derrota", color: "var(--danger)" },
  tie: { label: "Empate", color: "var(--text-dim)" },
  left: { label: "Saíste", color: "var(--text-faint)" },
};
const pct = (a: number, b: number) => (b > 0 ? `${Math.round((a / b) * 100)}%` : "—");
const kd = (k: number, d: number) => (d > 0 ? (k / d).toFixed(2) : k > 0 ? "∞" : "—");

interface MapRow { map: string; games: number; wins: number; decided: number; kills: number; deaths: number; hs: number; fps: number[] }

function byMap(list: MatchRecord[]): MapRow[] {
  const rows = new Map<string, MapRow>();
  for (const m of list) {
    const r = rows.get(m.map) ?? { map: m.map, games: 0, wins: 0, decided: 0, kills: 0, deaths: 0, hs: 0, fps: [] };
    r.games++;
    if (m.result !== "left") r.decided++;
    if (m.result === "win") r.wins++;
    r.kills += m.kills;
    r.deaths += m.deaths;
    r.hs += m.headshots;
    if (m.avgFps != null) r.fps.push(m.avgFps);
    rows.set(m.map, r);
  }
  return [...rows.values()].sort((a, b) => b.games - a.games);
}

export default function Matches() {
  const toast = useToast();
  const [st, setSt] = usePoll(() => backend.matchesStatus(), 3000);
  const hist = useLoad(() => backend.matchesHistory());
  const [busy, setBusy] = useState(false);

  const toggle = async (on: boolean) => {
    setBusy(true);
    try {
      const s: MatchesStatus = await (on ? backend.matchesInstall() : backend.matchesUninstall());
      setSt(s);
      if (on) toast("ok", "Ligado. Reinicia o CS2 para começar a registar partidas.");
    } catch (e) {
      toast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const list = hist.data ?? [];
  const live = st?.live;
  const maps = byMap(list);

  return (
    <div className="panel corners" style={{ marginTop: 16 }}>
      <div className="row between wrap" style={{ gap: 12 }}>
        <div>
          <h3 className="row" style={{ gap: 8 }}><Swords size={16} color="var(--accent)" />Partidas e mapas</h3>
          <div className="sub">Kills, headshots, multi-kills e resultado de cada partida, e o teu desempenho por mapa — com o FPS de cada uma.</div>
        </div>
        <div className="row" style={{ gap: 10 }}>
          {busy && <Loader2 size={15} className="spin" />}
          <Toggle on={!!st?.installed} busy={busy} label="Registar partidas" onChange={toggle} />
        </div>
      </div>

      {st?.error && <div className="callout" style={{ marginTop: 12 }}>{st.error}</div>}
      {st && !st.installed && (
        <div className="sub" style={{ marginTop: 12 }}>
          Usa o Game State Integration, o sistema oficial da Valve para apps externas (o mesmo das transmissões e das luzes RGB): o
          Vektor põe um ficheiro <span className="mono">gamestate_integration_vektor.cfg</span> na pasta cfg do jogo e o CS2 envia o estado
          da partida para o teu próprio PC. Nada é lido da memória do jogo.
        </div>
      )}

      {live && (
        <div className="callout info" style={{ marginTop: 14, alignItems: "center" }}>
          <span className="dot" />
          <span style={{ flex: 1 }}>
            A jogar <b>{mapName(live.map)}</b> · ronda {live.round + 1} · <b>{live.scoreUs}–{live.scoreThem}</b> · {live.kills}/{live.deaths} K/D · {pct(live.headshots, live.kills)} HS
          </span>
        </div>
      )}
      {st?.installed && !live && (
        <div className="sub" style={{ marginTop: 12 }}>
          {st.lastSeenS == null ? "À espera do CS2. Se o jogo já estava aberto quando ligaste, reinicia-o." : "O CS2 está ligado. A partida aparece aqui quando entrares num mapa."}
        </div>
      )}

      {maps.length > 0 && (
        <div style={{ marginTop: 18 }}>
          <div className="label" style={{ marginBottom: 8 }}>por mapa</div>
          <div className="map-grid">
            {maps.map((r) => (
              <div key={r.map} className="map-card">
                <div className="row between"><b>{mapName(r.map)}</b><span className="mono faint" style={{ fontSize: 12 }}>{r.games} {r.games === 1 ? "jogo" : "jogos"}</span></div>
                <div className="map-stats mono">
                  <span><i>vitórias</i>{pct(r.wins, r.decided)}</span>
                  <span><i>K/D</i>{kd(r.kills, r.deaths)}</span>
                  <span><i>HS</i>{pct(r.hs, r.kills)}</span>
                  <span><i>FPS</i>{r.fps.length ? Math.round(r.fps.reduce((a, b) => a + b, 0) / r.fps.length) : "—"}</span>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {list.length > 0 && (
        <div style={{ marginTop: 18 }}>
          <div className="label" style={{ marginBottom: 8 }}>últimas partidas</div>
          <div className="stack" style={{ gap: 0 }}>
            {list.slice(0, 15).map((m) => (
              <div key={m.id} className="row" style={{ gap: 14, padding: "7px 4px", borderBottom: "1px solid var(--line)", fontSize: 13 }}>
                <span className="mono faint" style={{ width: 118, fontSize: 12 }}>{new Date(m.date).toLocaleString("pt-PT", { dateStyle: "short", timeStyle: "short" })}</span>
                <span style={{ width: 90 }}>{mapName(m.map)}</span>
                <span style={{ width: 70, color: RESULT[m.result].color }}>{RESULT[m.result].label}</span>
                <span className="mono" style={{ width: 52 }}>{m.scoreUs}–{m.scoreThem}</span>
                <span className="mono" style={{ flex: 1 }}>
                  {m.kills}/{m.deaths}/{m.assists} · {pct(m.headshots, m.kills)} HS
                  {m.multi[0] + m.multi[1] + m.multi[2] > 0 && <span className="faint"> · {[m.multi[0] && `${m.multi[0]}×3k`, m.multi[1] && `${m.multi[1]}×4k`, m.multi[2] && `${m.multi[2]}×ace`].filter(Boolean).join(" ")}</span>}
                </span>
                <span className="mono faint" style={{ width: 64, textAlign: "right" }}>{m.avgFps != null ? `${Math.round(m.avgFps)} fps` : ""}</span>
                <button className="btn ghost" aria-label="Apagar partida" onClick={async () => {
                  try { hist.setData(await backend.matchesDelete(m.id)); } catch (e) { toast("err", String(e)); }
                }}><Trash2 size={14} /></button>
              </div>
            ))}
          </div>
          <div className="sub" style={{ marginTop: 8, fontSize: 12 }}>O FPS de cada partida aparece quando o Monitor de FPS estava a gravar. Partidas com menos de 3 rondas não ficam guardadas.</div>
        </div>
      )}
    </div>
  );
}
