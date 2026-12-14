import { useState } from "react";
import { Check, Copy, Loader2, Plus, Sparkles, Target, Trash2 } from "lucide-react";
import type { ConfigPreset, Cs2Config, VideoSettings } from "../api";
import { QUICK_BINDS, SECTIONS, SECTION_KEYS, type Field, type Section, type SectionId, cmPer360, consoleLine, defaults, pick } from "../cs2Custom";
import { backend } from "../mock";
import { Toggle, useLoad, useToast } from "../ui";

const TAG_LABEL: Record<ConfigPreset["tag"], string> = {
  fps: "FPS", competitive: "competitivo", visibility: "visibilidade", lowend: "PC modesto",
};
const NO_VIDEO: VideoSettings = { width: null, height: null, refreshRate: null, values: {} };
const KEY_RE = /^[A-Za-z0-9_.+-]{1,64}$/;
const DPI_KEY = "vektor.cs2.dpi";

/** undefined = follow the base preset, null = off (leave the in-game value), object = user values. */
type Custom = Partial<Record<SectionId, Record<string, string> | null>>;

const withoutSections = (c: Record<string, string>) => Object.fromEntries(Object.entries(c).filter(([k]) => !SECTION_KEYS.has(k)));

export default function ConfigEditor({ account, running, presets }: { account: number | null; running: boolean; presets: ConfigPreset[] }) {
  const current = useLoad(() => (account === null ? Promise.resolve(null) : backend.cs2ReadConfig(account)), [account]);
  if (account === null) return <div className="panel sub">Escolhe uma conta Steam para configurar.</div>;
  if (current.error) return <div className="callout">{current.error}</div>;
  if (current.loading) return <div className="panel sub">A ler a config atual…</div>;
  return <Editor key={account} account={account} running={running} presets={presets} current={current.data} />;
}

function Editor({ account, running, presets, current }: { account: number; running: boolean; presets: ConfigPreset[]; current: Cs2Config | null }) {
  const toast = useToast();
  const curBase = withoutSections(current?.convars ?? {});
  const hasCurrent = Object.keys(curBase).length > 0;
  const [base, setBase] = useState<string | null>(hasCurrent ? "current" : null);
  const [custom, setCustom] = useState<Custom>(() =>
    Object.fromEntries(SECTIONS.map((s) => [s.id, current ? pick(s, current.convars) ?? undefined : undefined])));
  const [binds, setBinds] = useState<Record<string, string>>(current?.binds ?? {});
  const [reloadKey, setReloadKey] = useState(current?.reloadKey ?? "F5");
  const [applying, setApplying] = useState(false);

  const preset = presets.find((p) => p.id === base);
  const baseConvars = preset ? preset.config.convars : base === "current" ? curBase : {};
  const values = (s: Section) => {
    const c = custom[s.id];
    return c === undefined ? pick(s, baseConvars) : c;
  };
  const setSection = (id: SectionId, v: Record<string, string> | null) => setCustom((c) => ({ ...c, [id]: v }));

  const build = (): Cs2Config => {
    const convars = withoutSections(baseConvars);
    for (const s of SECTIONS) Object.assign(convars, values(s) ?? {});
    const video = preset && !running ? preset.config.video : NO_VIDEO;
    return { convars, binds, video, reloadKey: reloadKey.trim() || null };
  };
  const final = build();
  const badBind = Object.entries(binds).find(([k, v]) => !KEY_RE.test(k) || !v.trim() || /["\n;]/.test(v));
  const clash = reloadKey.trim() && Object.keys(binds).some((k) => k.toLowerCase() === reloadKey.trim().toLowerCase());

  const apply = async () => {
    setApplying(true);
    try {
      await backend.cs2ApplyConfig(account, final);
      toast("ok", running ? `Aplicado. No jogo, prime ${reloadKey.trim() || "exec vektor na consola"}.` : "Config aplicada. Abre o CS2.");
    } catch (e) {
      toast("err", String(e));
    } finally {
      setApplying(false);
    }
  };

  return (
    <>
      <h3 style={{ margin: "26px 0 12px", fontSize: 13 }} className="label">1 · base</h3>
      <div className="grid-2">
        {hasCurrent && (
          <BaseCard on={base === "current"} onClick={() => setBase("current")} title="Config atual" desc="Mantém o que já está no vektor.cfg e só muda o que personalizares abaixo. Não mexe no vídeo." chips={[`${Object.keys(curBase).length} convars`]} />
        )}
        {presets.map((p) => (
          <BaseCard key={p.id} on={base === p.id} onClick={() => setBase(p.id)} title={p.name} desc={p.description}
            chips={[TAG_LABEL[p.tag], `${Object.keys(p.config.convars).length} convars`, `${Object.keys(p.config.video.values).length} vídeo`]} />
        ))}
      </div>

      <h3 style={{ margin: "26px 0 12px", fontSize: 13 }} className="label">2 · personalizar</h3>
      <div className="stack" style={{ gap: 12 }}>
        {SECTIONS.map((s) => (
          <SectionPanel key={s.id} section={s} values={values(s)}
            onToggle={(on) => setSection(s.id, on ? { ...defaults(s), ...(pick(s, baseConvars) ?? {}) } : null)}
            onChange={(v) => setSection(s.id, v)} />
        ))}
        <BindsPanel binds={binds} setBinds={setBinds} />
      </div>

      <div className="panel row wrap" style={{ marginTop: 16, gap: 16 }}>
        <div style={{ flex: 1, minWidth: 260 }}>
          <h3>3 · aplicar</h3>
          <div className="sub">
            {Object.keys(final.convars).length} convars · {Object.keys(final.binds).length} binds
            {preset && (running ? " · vídeo ignorado (o CS2 está aberto)" : ` · ${Object.keys(preset.config.video.values).length} definições de vídeo`)}.
            {running ? " Com o jogo aberto, prime a tecla de recarregar depois de aplicar." : " Backup automático, reversível em Restaurar."}
          </div>
          {badBind && <div className="sub" style={{ color: "var(--danger)", marginTop: 6 }}>Bind inválido em “{badBind[0]}”: uma tecla e um só comando, sem aspas nem “;”.</div>}
          {clash && <div className="sub" style={{ color: "var(--warn)", marginTop: 6 }}>A tecla de recarregar também está num bind — o bind de recarregar ganha.</div>}
        </div>
        <label className="row" style={{ gap: 8 }}>
          <span className="label">tecla recarregar</span>
          <input className="input" style={{ width: 80 }} value={reloadKey} onChange={(e) => setReloadKey(e.target.value)} />
        </label>
        <button className="btn primary" disabled={applying || !!badBind || (!base && !Object.keys(final.convars).length && !Object.keys(binds).length)} onClick={apply}>
          {applying ? <Loader2 size={15} className="spin" /> : <Sparkles size={15} />} Aplicar
        </button>
      </div>
    </>
  );
}

function BaseCard({ on, onClick, title, desc, chips }: { on: boolean; onClick: () => void; title: string; desc: string; chips: string[] }) {
  return (
    <button className={`tweak ${on ? "applied" : ""}`} style={{ textAlign: "left", cursor: "pointer", color: "inherit" }} onClick={onClick}>
      <div>
        <h4 className="row" style={{ gap: 8 }}><Target size={15} color="var(--accent)" />{title}</h4>
        <p>{desc}</p>
        <div className="meta">{chips.map((c) => <span key={c} className="chip">{c}</span>)}</div>
      </div>
      {on ? <Check color="var(--accent)" /> : <span />}
    </button>
  );
}

const decimals = (step: number) => (String(step).split(".")[1] ?? "").length;
const fmt = (n: number, step: number) => String(Number(n.toFixed(decimals(step))));

/** Fields that only matter when another one is set. */
function hidden(key: string, v: Record<string, string>) {
  if (key.startsWith("cl_crosshaircolor_")) return v.cl_crosshaircolor !== "5";
  if (key === "cl_crosshair_outlinethickness") return v.cl_crosshair_drawoutline !== "1";
  if (key === "cl_crosshairalpha") return v.cl_crosshairusealpha !== "1";
  return false;
}

function SectionPanel({ section: s, values, onToggle, onChange }: {
  section: Section; values: Record<string, string> | null; onToggle: (on: boolean) => void; onChange: (v: Record<string, string>) => void;
}) {
  const [copied, setCopied] = useState(false);
  const on = values !== null;
  const set = (k: string, v: string) => values && onChange({ ...values, [k]: v });
  const copy = async () => {
    if (!values) return;
    await navigator.clipboard.writeText(consoleLine(values));
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="panel">
      <div className="row between">
        <div>
          <h3>{s.title}</h3>
          <div className="sub">{on ? s.desc : `${s.desc} Desligado: fica o valor que tens no jogo.`}</div>
        </div>
        <Toggle on={on} onChange={onToggle} label={`Controlar ${s.title.toLowerCase()} no Vektor`} />
      </div>
      {values && (
        <>
          {s.templates && (
            <div className="row wrap" style={{ gap: 6, marginTop: 14 }}>
              {s.templates.map((t) => <button key={t.name} className="btn" style={{ padding: "6px 12px", fontSize: 12.5 }} onClick={() => onChange({ ...values, ...t.values })}>{t.name}</button>)}
              {s.id === "crosshair" && (
                <button className="btn ghost" style={{ padding: "6px 12px", fontSize: 12.5 }} onClick={copy}>
                  {copied ? <Check size={14} /> : <Copy size={14} />} Copiar para a consola
                </button>
              )}
            </div>
          )}
          <div className="custom-grid">
            {s.id === "crosshair" && <CrosshairPreview v={values} />}
            <div className="custom-fields">
              {s.fields.filter((f) => !hidden(f.key, values)).map((f) => <FieldRow key={f.key} f={f} value={values[f.key] ?? f.def} onChange={(v) => set(f.key, v)} />)}
              {s.id === "mouse" && <MouseStats sens={Number(values.sensitivity)} />}
            </div>
          </div>
        </>
      )}
    </div>
  );
}

function FieldRow({ f, value, onChange }: { f: Field; value: string; onChange: (v: string) => void }) {
  return (
    <label className="field-row">
      <span className="label">{f.label}</span>
      {f.kind === "toggle" && <Toggle on={value === "1" || value === "true"} onChange={(on) => onChange(on ? "1" : "0")} label={f.label} />}
      {f.kind === "select" && (
        <select className="input" value={value} onChange={(e) => onChange(e.target.value)}>
          {f.options.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
        </select>
      )}
      {f.kind === "range" && (
        <span className="row" style={{ gap: 10 }}>
          <input type="range" aria-label={f.label} min={f.min} max={f.max} step={f.step} value={Number(value)} onChange={(e) => onChange(fmt(Number(e.target.value), f.step))} />
          <input className="input mono" style={{ width: 74, padding: "6px 8px" }} type="number" aria-label={`${f.label} (valor)`} min={f.min} max={f.max} step={f.step} value={value}
            onChange={(e) => e.target.value !== "" && onChange(fmt(Math.min(f.max, Math.max(f.min, Number(e.target.value))), f.step))} />
        </span>
      )}
    </label>
  );
}

const COLORS: Record<string, [number, number, number]> = { "0": [250, 50, 50], "1": [50, 250, 50], "2": [250, 250, 50], "3": [50, 50, 250], "4": [50, 250, 250] };

function CrosshairPreview({ v }: { v: Record<string, string> }) {
  const n = (k: string) => Number(v[k] ?? 0);
  const [r, g, b] = v.cl_crosshaircolor === "5" ? [n("cl_crosshaircolor_r"), n("cl_crosshaircolor_g"), n("cl_crosshaircolor_b")] : COLORS[v.cl_crosshaircolor] ?? COLORS["1"];
  const alpha = v.cl_crosshairusealpha === "1" ? n("cl_crosshairalpha") / 255 : 1;
  const u = 3;
  const len = n("cl_crosshairsize") * u * 2;
  const gap = Math.max(0, (n("cl_crosshairgap") + 5) * u * 0.8);
  const th = Math.max(1, n("cl_crosshairthickness") * u * 2);
  const ol = v.cl_crosshair_drawoutline === "1" ? Math.max(0.5, n("cl_crosshair_outlinethickness")) * 1.5 : 0;
  const c = 80;
  const rects: [number, number, number, number][] = [];
  if (len > 0) {
    rects.push([c + gap, c - th / 2, len, th], [c - gap - len, c - th / 2, len, th], [c - th / 2, c + gap, th, len]);
    if (v.cl_crosshair_t !== "1") rects.push([c - th / 2, c - gap - len, th, len]);
  }
  if (v.cl_crosshairdot === "1") rects.push([c - th / 2, c - th / 2, th, th]);
  const fill = `rgba(${r},${g},${b},${alpha})`;
  return (
    <div className="xhair">
      <svg viewBox="0 0 160 160" width="160" height="160" role="img" aria-label="Pré-visualização da mira">
        {rects.map(([x, y, w, h], i) => (
          <rect key={i} x={x} y={y} width={w} height={h} fill={fill} stroke={ol ? "#000" : "none"} strokeWidth={ol} paintOrder="stroke" shapeRendering="crispEdges" />
        ))}
      </svg>
      <span className="sub">pré-visualização aproximada</span>
    </div>
  );
}

function MouseStats({ sens }: { sens: number }) {
  const [dpi, setDpi] = useState(() => localStorage.getItem(DPI_KEY) ?? "800");
  const d = Number(dpi);
  const cm = cmPer360(d, sens);
  return (
    <div className="field-row">
      <span className="label">dpi do rato</span>
      <span className="row" style={{ gap: 14 }}>
        <input className="input mono" style={{ width: 90, padding: "6px 8px" }} type="number" min={100} max={32000} aria-label="DPI do rato" value={dpi}
          onChange={(e) => { setDpi(e.target.value); localStorage.setItem(DPI_KEY, e.target.value); }} />
        <span className="mono sub">eDPI {d > 0 ? Math.round(d * sens) : "—"} · {cm ? `${cm.toFixed(1)} cm/360°` : "—"}</span>
      </span>
    </div>
  );
}

function BindsPanel({ binds, setBinds }: { binds: Record<string, string>; setBinds: (b: Record<string, string>) => void }) {
  const [key, setKey] = useState("");
  const [cmd, setCmd] = useState("");
  const quick = new Set(QUICK_BINDS.map((q) => q.key));
  const others = Object.entries(binds).filter(([k, v]) => !(quick.has(k) && QUICK_BINDS.some((q) => q.key === k && q.cmd === v)));
  const without = (k: string) => Object.fromEntries(Object.entries(binds).filter(([x]) => x !== k));
  const keyOk = KEY_RE.test(key.trim());
  const cmdOk = cmd.trim() !== "" && !/["\n;]/.test(cmd);

  return (
    <div className="panel">
      <h3>Binds</h3>
      <div className="sub">Uma tecla, um comando. Binds com vários comandos (jumpthrow, etc.) estão bloqueados pela Valve no CS2.</div>
      <div className="stack" style={{ gap: 10, marginTop: 14 }}>
        {QUICK_BINDS.map((q) => (
          <div key={q.key} className="row between" style={{ gap: 12 }}>
            <div>
              <div style={{ fontSize: 13.5 }}>{q.label}</div>
              <div className="sub">{q.note}</div>
            </div>
            <Toggle on={binds[q.key] === q.cmd} label={q.label} onChange={(on) => setBinds(on ? { ...binds, [q.key]: q.cmd } : without(q.key))} />
          </div>
        ))}
        {others.map(([k, v]) => (
          <div key={k} className="row" style={{ gap: 10 }}>
            <span className="mono chip">{k}</span>
            <span className="mono" style={{ flex: 1 }}>{v}</span>
            <button className="btn ghost" aria-label={`Apagar bind ${k}`} onClick={() => setBinds(without(k))}><Trash2 size={14} /></button>
          </div>
        ))}
        <div className="row wrap" style={{ gap: 8 }}>
          <input className="input mono" style={{ width: 120 }} placeholder="tecla (ex: f)" aria-label="Tecla do novo bind" value={key} onChange={(e) => setKey(e.target.value)} />
          <input className="input mono" style={{ flex: 1, minWidth: 160 }} placeholder="comando (ex: +voicerecord)" aria-label="Comando do novo bind" value={cmd} onChange={(e) => setCmd(e.target.value)} />
          <button className="btn" disabled={!keyOk || !cmdOk} onClick={() => { setBinds({ ...binds, [key.trim()]: cmd.trim() }); setKey(""); setCmd(""); }}>
            <Plus size={15} /> Adicionar
          </button>
        </div>
        {cmd && !cmdOk && <div className="sub" style={{ color: "var(--danger)" }}>Só um comando, sem aspas nem “;”.</div>}
      </div>
    </div>
  );
}
