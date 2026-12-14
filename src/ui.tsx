import { memo, useCallback, useState } from "react";
import type { ReactNode } from "react";
import { CircleAlert, CircleCheck } from "lucide-react";
import type { Risk } from "./api";
import { ToastCtx, type Toast } from "./hooks";

// ---------- toasts ----------

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const push = useCallback((kind: Toast["kind"], text: string) => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t.slice(-3), { id, kind, text }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "err" ? 7000 : 3500);
  }, []);
  return (
    <ToastCtx.Provider value={push}>
      {children}
      <div className="toasts" role="status" aria-live="polite">
        {toasts.map((t) => (
          <div key={t.id} className={`toast ${t.kind}`}>
            {t.kind === "ok" ? <CircleCheck size={18} /> : <CircleAlert size={18} />}
            <span>{t.text}</span>
          </div>
        ))}
      </div>
    </ToastCtx.Provider>
  );
}

// ---------- primitives ----------

export function PageHead({ eyebrow, title, desc, right }: { eyebrow: string; title: string; desc?: string; right?: ReactNode }) {
  return (
    <div className="page-head">
      <div>
        <div className="eyebrow">{eyebrow}</div>
        <h1>{title}</h1>
        {desc && <p>{desc}</p>}
      </div>
      {right}
    </div>
  );
}

export function Toggle({ on, busy, disabled, onChange, label }: { on: boolean; busy?: boolean; disabled?: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label}
      className={`toggle ${on ? "on" : ""} ${busy ? "busy" : ""}`}
      disabled={disabled || busy} onClick={() => onChange(!on)} />
  );
}

const riskLabel: Record<Risk, string> = { low: "risco baixo", medium: "risco médio", high: "risco alto" };
export const RiskChip = ({ risk }: { risk: Risk }) => <span className={`chip ${risk}`}>{riskLabel[risk]}</span>;

export const Gauge = memo(function Gauge({ value, max = 100, label, unit = "%", size = 148, color = "var(--accent)" }: { value: number; max?: number; label: string; unit?: string; size?: number; color?: string }) {
  const stroke = 8;
  const r = (size - stroke) / 2;
  const c = 2 * Math.PI * r;
  const sweep = 0.75; // 270° arc
  const pct = max > 0 ? Math.max(0, Math.min(1, value / max)) : 0;
  return (
    <div className="gauge" style={{ width: size, height: size }}>
      <svg width={size} height={size}>
        <circle className="track" cx={size / 2} cy={size / 2} r={r} fill="none" strokeWidth={stroke}
          strokeDasharray={`${c * sweep} ${c}`} strokeLinecap="round" />
        <circle className="fill" cx={size / 2} cy={size / 2} r={r} fill="none" stroke={color} strokeWidth={stroke}
          strokeDasharray={`${c * sweep * pct} ${c}`} strokeLinecap="round" />
      </svg>
      <div className="center">
        <div className="value">{value.toFixed(0)}<span className="faint" style={{ fontSize: 13 }}>{unit}</span></div>
        <div className="label">{label}</div>
      </div>
    </div>
  );
});
