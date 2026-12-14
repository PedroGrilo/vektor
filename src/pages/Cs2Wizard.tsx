import { useMemo, useState } from "react";
import { AlertTriangle, ArrowLeft, ArrowRight, Check, Copy, Cpu, Loader2, Monitor, Sparkles, Target, X } from "lucide-react";
import type { ConfigPreset, Cs2Install, DisplayInfo, DisplayMode, SystemInfo } from "../api";
import { personal } from "../cs2Custom";
import { backend } from "../mock";
import { useLoad, useToast } from "../hooks";

const STEPS = ["Verificar", "O teu PC", "Objetivo", "Resolução", "Extras", "Aplicar"] as const;

type Res = { kind: "keep" } | { kind: "mode"; mode: DisplayMode };

/** Picks a preset id from the hardware, and says why. */
function recommend(sys: SystemInfo | null, hz: number | null): { id: string; why: string } {
  if (sys) {
    const dedicated = sys.gpus.filter((g) => g.vendor !== "intel" && (g.vramMb ?? 0) >= 3000);
    if (sys.ramTotalGb < 12) return { id: "low-end", why: `só ${sys.ramTotalGb} GB de RAM` };
    if (!dedicated.length) return { id: "low-end", why: "sem placa gráfica dedicada" };
    if (sys.cpu.threads <= 4) return { id: "low-end", why: `CPU com ${sys.cpu.threads} threads` };
  }
  if (hz && hz >= 240) return { id: "max-fps", why: `monitor de ${hz} Hz — cada frame conta` };
  return { id: "competitive", why: "PC capaz: equilíbrio entre FPS e ver adversários" };
}

const same = (a: DisplayMode, b: DisplayMode) => a.width === b.width && a.height === b.height && a.refresh === b.refresh;
const ratio = (m: DisplayMode) => {
  const r = m.width / m.height;
  return r < 1.4 ? "4:3 / 5:4" : r < 1.7 ? "16:10" : "16:9";
};

/** Best refresh for each resolution, largest first. */
function resolutions(d: DisplayInfo | undefined): DisplayMode[] {
  if (!d) return [];
  const best = new Map<string, DisplayMode>();
  for (const m of d.modes) {
    const k = `${m.width}x${m.height}`;
    if (!best.has(k) || best.get(k)!.refresh < m.refresh) best.set(k, m);
  }
  return [...best.values()].filter((m) => m.width >= 1024).sort((a, b) => b.width * b.height - a.width * a.height).slice(0, 8);
}

export default function Cs2Wizard({ install, presets, onClose, onApplied }: {
  install: Cs2Install | null;
  presets: ConfigPreset[];
  onClose: () => void;
  onApplied: () => void;
}) {
  const toast = useToast();
  const sys = useLoad(() => backend.systemInfo());
  const displays = useLoad(() => backend.displayList());
  const launchOpts = useLoad(() => backend.cs2RecommendedLaunchOptions());
  const [step, setStep] = useState(0);
  const [pickedAccount, setAccount] = useState<number | null>(null);
  const [pickedPreset, setPreset] = useState<string | null>(null);
  const [res, setRes] = useState<Res>({ kind: "keep" });
  const [reloadKey, setReloadKey] = useState("F5");
  const [copied, setCopied] = useState(false);
  const [applying, setApplying] = useState(false);
  const [done, setDone] = useState(false);

  const users = install?.users ?? [];
  const account = pickedAccount ?? (users.find((u) => u.mostRecent) ?? users[0])?.accountId ?? null;

  const primary = displays.data?.find((d) => d.primary) ?? displays.data?.[0];
  const maxHz = primary ? Math.max(...primary.modes.map((m) => m.refresh), primary.current.refresh) : null;
  const rec = useMemo(() => recommend(sys.data ?? null, maxHz), [sys.data, maxHz]);
  const hwRead = (sys.data || sys.error) && (displays.data || displays.error);
  const preset = pickedPreset ?? (hwRead ? rec.id : null);

  const chosen = presets.find((p) => p.id === preset);
  const resList = resolutions(primary);
  const blocked = !install?.installed || install.running || account === null;
  const canNext = [!blocked, true, !!chosen, true, true, false][step];

  const apply = async () => {
    if (!chosen || account === null) return;
    setApplying(true);
    try {
      const video = res.kind === "mode"
        ? { ...chosen.config.video, width: res.mode.width, height: res.mode.height, refreshRate: res.mode.refresh }
        : chosen.config.video;
      // Keep the player's own crosshair, mouse, viewmodel, HUD and binds unless the preset sets them.
      const cur = await backend.cs2ReadConfig(account).catch(() => null);
      const convars = { ...personal(cur?.convars ?? {}), ...chosen.config.convars };
      const binds = { ...(cur?.binds ?? {}), ...chosen.config.binds };
      await backend.cs2ApplyConfig(account, { convars, binds, video, reloadKey: reloadKey.trim() || null });
      setDone(true);
      onApplied();
    } catch (e) {
      toast("err", String(e));
    } finally {
      setApplying(false);
    }
  };

  const copy = async () => {
    if (!launchOpts.data) return;
    await navigator.clipboard.writeText(launchOpts.data);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  const s = sys.data;
  return (
    <div className="panel corners wizard">
      <div className="row between" style={{ marginBottom: 16 }}>
        <div>
          <div className="label">assistente de configuração</div>
          <h3 style={{ marginTop: 4 }}>CS2 pronto a jogar em 6 passos</h3>
        </div>
        <button className="btn ghost" onClick={onClose} aria-label="Fechar assistente"><X size={16} /></button>
      </div>

      <ol className="wizard-steps">
        {STEPS.map((name, idx) => (
          <li key={name} className={idx === step ? "cur" : idx < step || done ? "done" : ""}>
            <span className="n">{idx < step || done ? <Check size={12} /> : idx + 1}</span>{name}
          </li>
        ))}
      </ol>

      <div className="wizard-body">
        {step === 0 && (
          <div className="stack" style={{ gap: 12 }}>
            <dl className="kv">
              <dt>cs2</dt>
              <dd>{install ? (install.installed ? <span className="chip on"><span className="dot" />instalado</span> : <span className="chip high">não encontrado</span>) : "…"}</dd>
              <dt>estado</dt>
              <dd>{install?.running ? <span className="chip medium">em execução</span> : <span className="chip">fechado</span>}</dd>
              <dt>build</dt><dd className="mono">{install?.buildId ?? "—"}</dd>
            </dl>
            {install?.running && <div className="callout"><AlertTriangle size={18} /><span>Fecha o CS2 para continuar — o jogo reescreve a config ao sair.</span></div>}
            {install && !install.installed && <div className="callout"><AlertTriangle size={18} /><span>Não encontrámos o CS2 em nenhuma biblioteca da Steam.</span></div>}
            {install?.updateRequired && <div className="callout"><AlertTriangle size={18} /><span>Há uma atualização pendente na Steam. Podes configurar na mesma, mas atualiza antes de jogar.</span></div>}
            <label className="stack" style={{ gap: 6 }}>
              <span className="label">conta steam a configurar</span>
              {users.length === 0
                ? <span className="sub">Nenhuma conta encontrada. Entra na Steam pelo menos uma vez neste PC.</span>
                : <select className="input" value={account ?? ""} onChange={(e) => setAccount(Number(e.target.value))}>
                    {users.map((u) => <option key={u.accountId} value={u.accountId}>{u.personaName}{u.mostRecent ? " · recente" : ""}</option>)}
                  </select>}
            </label>
          </div>
        )}

        {step === 1 && (
          <div className="stack" style={{ gap: 12 }}>
            <div className="grid-2">
              <div className="tweak">
                <div>
                  <h4 className="row" style={{ gap: 8 }}><Cpu size={15} color="var(--accent)" />Hardware</h4>
                  {s ? <p>{s.cpu.name} · {s.cpu.threads} threads<br />{s.gpus.map((g) => g.name).join(", ") || "GPU desconhecida"}<br />{s.ramTotalGb} GB RAM</p>
                    : <p>{sys.error ?? "A ler…"}</p>}
                </div>
              </div>
              <div className="tweak">
                <div>
                  <h4 className="row" style={{ gap: 8 }}><Monitor size={15} color="var(--accent)" />Monitor</h4>
                  {primary ? <p>{primary.name}<br />{primary.current.width}×{primary.current.height} a {primary.current.refresh} Hz · máx. {maxHz} Hz</p>
                    : <p>{displays.error ?? "A ler…"}</p>}
                </div>
              </div>
            </div>
            {primary && maxHz !== null && primary.current.refresh < maxHz && (
              <div className="callout"><AlertTriangle size={18} /><span>O Windows está a {primary.current.refresh} Hz mas o monitor suporta {maxHz} Hz. Muda em Definições → Ecrã → Ecrã avançado — é FPS que estás a deitar fora.</span></div>
            )}
            <div className="callout info"><Sparkles size={18} /><span>Recomendação: <b>{presets.find((p) => p.id === rec.id)?.name ?? rec.id}</b> — {rec.why}.</span></div>
          </div>
        )}

        {step === 2 && (
          <div className="grid-2">
            {presets.map((p) => (
              <button key={p.id} className={`tweak ${preset === p.id ? "applied" : ""}`} style={{ textAlign: "left", cursor: "pointer", color: "inherit" }} onClick={() => setPreset(p.id)}>
                <div>
                  <h4 className="row" style={{ gap: 8 }}><Target size={15} color="var(--accent)" />{p.name}{p.id === rec.id && <span className="chip on">recomendado</span>}</h4>
                  <p>{p.description}</p>
                </div>
                {preset === p.id ? <Check color="var(--accent)" /> : <span />}
              </button>
            ))}
          </div>
        )}

        {step === 3 && (
          <div className="stack" style={{ gap: 12 }}>
            <div className="grid-2">
              <button className={`tweak ${res.kind === "keep" ? "applied" : ""}`} style={{ textAlign: "left", cursor: "pointer", color: "inherit" }} onClick={() => setRes({ kind: "keep" })}>
                <div><h4>Manter a resolução do jogo</h4><p>Não mexe na resolução nem na frequência que já tens no CS2.</p></div>
                {res.kind === "keep" ? <Check color="var(--accent)" /> : <span />}
              </button>
              {resList.map((m) => {
                const on = res.kind === "mode" && same(res.mode, m);
                return (
                  <button key={`${m.width}x${m.height}`} className={`tweak ${on ? "applied" : ""}`} style={{ textAlign: "left", cursor: "pointer", color: "inherit" }} onClick={() => setRes({ kind: "mode", mode: m })}>
                    <div>
                      <h4 className="mono">{m.width}×{m.height} @ {m.refresh} Hz</h4>
                      <div className="meta">
                        <span className="chip">{ratio(m)}</span>
                        {primary && m.width === primary.current.width && m.height === primary.current.height && <span className="chip on">nativa</span>}
                        {m.width === 1280 && m.height === 960 && <span className="chip">stretched popular</span>}
                      </div>
                    </div>
                    {on ? <Check color="var(--accent)" /> : <span />}
                  </button>
                );
              })}
            </div>
            {res.kind === "mode" && ratio(res.mode) !== "16:9" && (
              <div className="callout info"><Monitor size={18} /><span>Para 4:3 esticado, põe o redimensionamento em “Ecrã inteiro” no painel da NVIDIA/AMD — senão aparecem barras pretas.</span></div>
            )}
          </div>
        )}

        {step === 4 && (
          <div className="stack" style={{ gap: 16 }}>
            <label className="row" style={{ gap: 12 }}>
              <div style={{ flex: 1 }}>
                <h4 style={{ margin: 0 }}>Tecla para recarregar a config</h4>
                <div className="sub">Prime-a no jogo depois de mudares algo no Vektor. Deixa vazio para não criar bind.</div>
              </div>
              <input className="input" style={{ width: 90 }} value={reloadKey} onChange={(e) => setReloadKey(e.target.value)} />
            </label>
            <div>
              <h4 style={{ margin: "0 0 4px" }}>Opções de arranque</h4>
              <div className="sub" style={{ marginBottom: 8 }}>Steam → Biblioteca → CS2 → Propriedades → Opções de arranque. Cola isto lá.</div>
              <div className="row">
                <div className="code" style={{ flex: 1 }}>{launchOpts.data ?? "…"}</div>
                <button className="btn" onClick={copy} aria-label="Copiar opções de arranque">{copied ? <Check size={15} /> : <Copy size={15} />}</button>
              </div>
            </div>
          </div>
        )}

        {step === 5 && (
          done ? (
            <div className="stack" style={{ gap: 12 }}>
              <div className="callout info"><Check size={18} /><span>Config aplicada. Abre o CS2 e ela carrega sozinha. Se a mudares com o jogo aberto, prime <b className="mono">{reloadKey.trim() || "exec vektor na consola"}</b>.</span></div>
              <div className="sub">Próximo passo: corre o benchmark de FPS mais abaixo para teres um número de referência.</div>
            </div>
          ) : (
            <dl className="kv">
              <dt>conta</dt><dd>{users.find((u) => u.accountId === account)?.personaName ?? "—"}</dd>
              <dt>preset</dt><dd>{chosen?.name ?? "—"} · {chosen ? Object.keys(chosen.config.convars).length : 0} convars · {chosen ? Object.keys(chosen.config.video.values).length : 0} vídeo</dd>
              <dt>resolução</dt><dd className="mono">{res.kind === "mode" ? `${res.mode.width}×${res.mode.height} @ ${res.mode.refresh} Hz` : "sem alterações"}</dd>
              <dt>recarregar</dt><dd className="mono">{reloadKey.trim() || "(sem bind)"}</dd>
              <dt>ficheiros</dt><dd className="sub">vektor.cfg, autoexec.cfg e cs2_video.txt — com backup, reversível em Restaurar.</dd>
            </dl>
          )
        )}
      </div>

      <div className="row between" style={{ marginTop: 18 }}>
        <button className="btn ghost" disabled={step === 0 || applying || done} onClick={() => setStep(step - 1)}><ArrowLeft size={15} /> Anterior</button>
        {step < 5 && <button className="btn primary" disabled={!canNext} onClick={() => setStep(step + 1)}>Seguinte <ArrowRight size={15} /></button>}
        {step === 5 && !done && (
          <button className="btn primary" disabled={applying || blocked || !chosen} onClick={apply}>
            {applying ? <Loader2 size={15} className="spin" /> : <Sparkles size={15} />} Aplicar
          </button>
        )}
        {step === 5 && done && <button className="btn primary" onClick={onClose}>Concluir</button>}
      </div>
    </div>
  );
}
