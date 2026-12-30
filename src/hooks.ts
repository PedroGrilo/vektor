// Hooks and formatters shared by the pages (no components here, so React fast refresh works).
import { createContext, useCallback, useContext, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { LiveStats } from "./api";
import { backend } from "./mock";
import { isVisible, onVisibility } from "./visibility";

// ---------- async data ----------

export function useLoad<T>(fn: () => Promise<T>, deps: unknown[] = []) {
  const [data, setData] = useState<T | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const fnRef = useRef(fn);
  fnRef.current = fn;
  // Only the latest request counts: a slow answer to an earlier one (another Steam
  // account, say) must not replace what the user is looking at now.
  const latest = useRef(0);
  const reload = useCallback(async () => {
    const mine = ++latest.current;
    setLoading(true);
    try {
      const v = await fnRef.current();
      if (mine !== latest.current) return;
      setData(v);
      setError(null);
    } catch (e) {
      if (mine === latest.current) setError(String(e));
    } finally {
      if (mine === latest.current) setLoading(false);
    }
  }, []);
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => { void reload(); }, deps);
  return { data, error, loading, reload, setData };
}

/**
 * Runs `tick` every `ms` while the window is on screen. Polling stops when the
 * app is minimised or hidden in the tray (so Vektor costs nothing while the
 * game runs) and resumes with an immediate tick. Ticks never overlap.
 */
function startPolling(tick: () => Promise<void>, ms: number) {
  let timer: ReturnType<typeof setInterval> | null = null;
  let running = false;
  const run = async () => {
    if (running) return;
    running = true;
    try {
      await tick();
    } finally {
      running = false;
    }
  };
  const sync = () => {
    if (isVisible() && timer === null) {
      void run();
      timer = setInterval(run, ms);
    } else if (!isVisible() && timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  };
  const off = onVisibility(sync);
  sync();
  return () => {
    off();
    if (timer !== null) clearInterval(timer);
  };
}

export function usePoll<T>(fn: () => Promise<T>, ms: number) {
  const [data, setData] = useState<T | null>(null);
  const fnRef = useRef(fn);
  useEffect(() => { fnRef.current = fn; });
  useEffect(() => {
    let alive = true;
    const stop = startPolling(async () => {
      try {
        const v = await fnRef.current();
        if (alive) setData(v);
      } catch {
        /* keep last value */
      }
    }, ms);
    return () => { alive = false; stop(); };
  }, [ms]);
  return [data, setData] as const;
}

// One shared poll for CPU/RAM, however many components show it.
const live = {
  value: null as LiveStats | null,
  subs: new Set<() => void>(),
  stop: null as (() => void) | null,
};
function subscribeLive(cb: () => void) {
  live.subs.add(cb);
  if (!live.stop) {
    live.stop = startPolling(async () => {
      try {
        live.value = await backend.liveStats();
        live.subs.forEach((s) => s());
      } catch {
        /* keep last value */
      }
    }, 2000);
  }
  return () => {
    live.subs.delete(cb);
    if (live.subs.size === 0 && live.stop) {
      live.stop();
      live.stop = null;
    }
  };
}
export const useLiveStats = () => useSyncExternalStore(subscribeLive, () => live.value);

// ---------- toasts ----------

export type Toast = { id: number; kind: "ok" | "err"; text: string };
export const ToastCtx = createContext<(kind: Toast["kind"], text: string) => void>(() => {});
export const useToast = () => useContext(ToastCtx);

export const fmtBytes = (b: number) => {
  const u = ["B", "KB", "MB", "GB"];
  let i = 0;
  while (b >= 1024 && i < u.length - 1) { b /= 1024; i++; }
  return `${b.toFixed(i ? 1 : 0)} ${u[i]}`;
};

/** MB as a compact GB/MB string, e.g. 14320 -> "14.0 GB". */
export const fmtMb = (mb: number) => (mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${Math.round(mb)} MB`);
