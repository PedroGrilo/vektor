import { useState } from "react";
import { Check, ClipboardCopy, Crosshair, Loader2 } from "lucide-react";
import type { VideoSettings } from "../api";
import { backend } from "../mock";
import { useLoad, useToast } from "../hooks";
import { LEGACY_CROSSHAIR, consoleLine } from "../cs2Custom";
import { CrosshairCodeError, decodeCrosshairCode, encodeCs2, type DecodedCrosshair } from "../crosshairCode";

const NO_VIDEO: VideoSettings = { width: null, height: null, refreshRate: null, values: {} };
const FORMAT: Record<DecodedCrosshair["format"], string> = {
  "cs2-v1": "código CS2 atual",
  "legacy-v1": "código antigo do CS:GO",
  "legacy-v3": "código CS2 antigo (v3)",
  "legacy-v4": "código CS2 antigo (v4)",
};

// cs2-v1 field <- convar, to turn a saved crosshair back into a share code.
const FIELD_OF: Record<string, string> = {
  cl_crosshair_drawoutline: "outlineMode",
  cl_crosshair_dynamic_maxdist_splitratio: "splitSizeRatio",
  cl_crosshair_dynamic_splitalpha_innermod: "innerSplitAlpha",
  cl_crosshair_dynamic_splitalpha_outermod: "outerSplitAlpha",
  cl_crosshair_dynamic_splitdist: "splitDistance",
  cl_crosshair_dynamic_spread_limit: "dynamicSpreadLimit",
  cl_crosshair_gap: "gap",
  cl_crosshair_length: "length",
  cl_crosshair_recoil: "followRecoil",
  cl_crosshair_screen_height: "screenHeight",
  cl_crosshair_t: "tStyleEnabled",
  cl_crosshair_thickness: "thickness",
  cl_crosshaircolor_a: "alpha",
  cl_crosshaircolor_b: "blue",
  cl_crosshaircolor_g: "green",
  cl_crosshaircolor_r: "red",
  cl_crosshairdot: "centerDotEnabled",
  cl_crosshairoutline_a: "outlineAlpha",
  cl_crosshairoutline_b: "outlineBlue",
  cl_crosshairoutline_g: "outlineGreen",
  cl_crosshairoutline_r: "outlineRed",
  cl_crosshairstyle: "style",
  cl_ironsight_dot_scale: "scopeDotScale",
  cl_ironsight_usecrosshaircolor: "scopeDotUseCrosshairColor",
};
const BOOL = new Set(["followRecoil", "tStyleEnabled", "centerDotEnabled", "scopeDotUseCrosshairColor"]);

/** Share code of the pixel crosshair saved in vektor.cfg, if there is a complete one. */
function codeFromConvars(c: Record<string, string>): string | null {
  const fields: Record<string, number | boolean> = {};
  for (const [cv, f] of Object.entries(FIELD_OF)) {
    const v = Number(c[cv]);
    if (c[cv] === undefined || !Number.isFinite(v)) return null;
    fields[f] = BOOL.has(f) ? v !== 0 : v;
  }
  return encodeCs2(fields);
}

export default function CrosshairImport({ account, running, onApplied }: { account: number; running: boolean; onApplied: () => void }) {
  const toast = useToast();
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const cur = useLoad(() => backend.cs2ReadConfig(account).catch(() => null), [account]);

  let decoded: DecodedCrosshair | null = null;
  let err: string | null = null;
  if (code.trim()) {
    try {
      decoded = decodeCrosshairCode(code);
    } catch (e) {
      err = e instanceof CrosshairCodeError ? e.message : "Código inválido.";
    }
  }
  const mine = cur.data ? codeFromConvars(cur.data.convars) : null;

  const save = async () => {
    if (!decoded) return;
    setBusy(true);
    try {
      const c = await backend.cs2ReadConfig(account).catch(() => null);
      await backend.cs2ApplyConfig(account, {
        // Old CS:GO crosshair convars are dead in CS2; drop them so they don't linger.
        convars: { ...Object.fromEntries(Object.entries(c?.convars ?? {}).filter(([k]) => !LEGACY_CROSSHAIR.has(k))), ...decoded.convars },
        binds: c?.binds ?? {},
        video: NO_VIDEO,
        reloadKey: c?.reloadKey ?? null,
      });
      toast("ok", running ? "Mira guardada. No jogo, prime a tecla de recarregar (ou exec vektor)." : "Mira guardada no vektor.cfg.");
      setCode("");
      cur.reload();
      onApplied();
    } catch (e) {
      toast("err", String(e));
    } finally {
      setBusy(false);
    }
  };

  const copy = async (text: string, msg: string) => {
    try {
      await navigator.clipboard.writeText(text);
      toast("ok", msg);
    } catch {
      toast("err", "Não foi possível copiar.");
    }
  };

  const f = decoded?.fields;
  const swatch = f ? `rgba(${f.red}, ${f.green}, ${f.blue}, ${Number(f.alpha ?? 255) / 255})` : undefined;

  return (
    <div className="panel corners" style={{ marginTop: 16 }}>
      <h3 className="row" style={{ gap: 8 }}><Crosshair size={16} color="var(--accent)" />Código de mira</h3>
      <div className="sub">Cola o código de mira de um pro ou de um amigo (no CS2: Definições › Mira › Partilhar). Funciona com os códigos atuais <span className="mono">CS…</span> e os antigos <span className="mono">CSGO-…</span>.</div>
      <div className="row" style={{ gap: 10, marginTop: 12 }}>
        <input className="input mono" style={{ flex: 1 }} placeholder="CSvbPubOq37zTGqtsPTP5QTrp5CB4xFXiKRLfzJsm49ZRe" value={code} onChange={(e) => setCode(e.target.value)} spellCheck={false} aria-label="Código de mira" />
        <button className="btn primary" disabled={!decoded || busy} onClick={save}>{busy ? <Loader2 size={15} className="spin" /> : <Check size={15} />} Guardar</button>
        <button className="btn" disabled={!decoded} onClick={() => decoded && copy(consoleLine(decoded.convars), "Comandos copiados. Cola na consola do CS2.")}><ClipboardCopy size={14} /> Consola</button>
      </div>
      {err && <div className="callout" style={{ marginTop: 10 }}>{err}</div>}
      {decoded && f && (
        <div className="row" style={{ gap: 14, marginTop: 12, fontSize: 13 }}>
          <span style={{ width: 22, height: 22, borderRadius: 6, background: swatch, border: "1px solid var(--line-hi)" }} />
          <span className="mono">
            {FORMAT[decoded.format]} · estilo {String(f.style)} · cor {String(f.red)},{String(f.green)},{String(f.blue)}
            {f.centerDotEnabled ? " · ponto" : ""}{f.tStyleEnabled ? " · T" : ""} · {Object.keys(decoded.convars).length} convars
          </span>
        </div>
      )}
      {decoded?.format === "legacy-v1" && (
        <div className="sub" style={{ marginTop: 8 }}>Código do CS:GO: usa os comandos antigos da mira, que o CS2 pode já não reconhecer.</div>
      )}
      {mine && (
        <div className="row between" style={{ marginTop: 14, gap: 10, borderTop: "1px solid var(--line)", paddingTop: 12 }}>
          <span className="sub">A tua mira guardada: <span className="mono" style={{ color: "var(--text)" }}>{mine}</span></span>
          <button className="btn ghost" onClick={() => copy(mine, "Código copiado.")}><ClipboardCopy size={14} /> Copiar</button>
        </div>
      )}
    </div>
  );
}
