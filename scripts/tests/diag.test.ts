// Run with: bun test scripts/tests
import { describe, expect, test } from "bun:test";
import type { DiagHead, DiagReport, DiagSample } from "../../src/api";
import { change, clock, isUnseen, markSeen, outcomeName, peak, previous, pt, slices, span, stuttersPerMin, summaryText, ticks } from "../../src/diag";

const frames = { frames: 1, durationS: 60, avgFps: 118.4, p1Fps: 84.2, p01Fps: 41.6, stutters: 30 };
const head = (id: string, over: Partial<DiagHead> = {}): DiagHead => ({ id, mode: "benchmark", date: `2026-12-${id}T20:00:00Z`, durationS: 180, game: "ACC", outcome: "stopped", severity: "good", verdict: "", frames, worstDriverMs: 1, gpuTemp: null, cpuTemp: null, ...over });

test("numbers and times read as in Portugal", () => {
  expect([pt(6.84, 1), pt(3, 1), pt(null), pt(Number.NaN)]).toEqual(["6,8", "3", "—", "—"]);
  expect([45, 60, 2292, 3600, 4293].map(span)).toEqual(["45 s", "1 min", "38 min 12 s", "1 h", "1 h 11 min"]);
  expect([5, 2292, 3671].map(clock)).toEqual(["0:05", "38:12", "1:01:11"]);
  expect([outcomeName("stopped", "game"), outcomeName("stopped", "benchmark")]).toEqual(["parado por ti", "teste completo"]);
});

describe("comparing tests", () => {
  test("only with the one before, of the same kind and game", () => {
    const heads = [head("29"), head("28", { game: "iRacing" }), head("27", { mode: "game" }), head("26", { frames: null }), head("25"), head("24")];
    expect(previous(heads[0], heads)?.id).toBe("25");
    expect(previous(heads[5], heads)).toBeNull();
    // A newer test is not "before" when an old one is opened.
    expect(previous(heads[4], heads)?.id).toBe("24");
  });
  test("latency tests have no frames to compare", () => {
    const heads = [head("29", { mode: "latency", game: null, frames: null }), head("28", { mode: "latency", game: null, frames: null })];
    expect(previous(heads[0], heads)?.id).toBe("28");
  });
  test("small differences are noise", () => {
    expect(change(101, 100)).toBeNull();
    expect(change(120, 100)).toBeCloseTo(0.2, 6);
    expect(change(80, 100)).toBeCloseTo(-0.2, 6);
    expect(change(5, 0)).toBeNull();
    expect(change(null, 100)).toBeNull();
    expect(stuttersPerMin(head("1"))).toBe(30);
    expect(stuttersPerMin(head("1", { frames: null }))).toBeNull();
  });
});

const sample = (t: number, over: Partial<DiagSample> = {}): DiagSample => ({ t, focused: true, stutters: 0, ...over });

test("the table covers every sample", () => {
  const all = Array.from({ length: 25 }, (_, i) => sample(i, { stutters: 1, gpuTemp: i === 13 ? 91 : 70, fps: i < 10 ? undefined : 100 }));
  const rows = slices(all, 12);
  expect(rows.length).toBeLessThanOrEqual(12);
  expect(rows.reduce((a, r) => a + r.stutters, 0)).toBe(25);
  expect(Math.max(...rows.map((r) => r.max((s) => s.gpuTemp) ?? 0))).toBe(91);
  expect(rows[0].mean((s) => s.fps)).toBeNull();
  expect(slices([], 12)).toEqual([]);
  expect(peak([], (s) => s.fps)).toBeNull();
});

test("the axis has round, sparse ticks", () => {
  expect(ticks(60)).toEqual([0, 10, 20, 30, 40, 50, 60]);
  expect(ticks(2292)).toEqual([0, 600, 1200, 1800]);
  for (const d of [1, 59, 180, 5000, 40_000]) expect(ticks(d).length).toBeLessThanOrEqual(8);
});

test("the summary stands on its own", () => {
  const r: DiagReport = {
    ...head("29", { mode: "game", outcome: "crash" }), started: 0, exe: "ac2.exe", exitCode: 0xc0000005, durationS: 2292,
    pc: { os: "Windows 11 Pro", cpu: "Ryzen 7 5800X", gpu: "RTX 3070", gpuDriver: "566.14", ramGb: 32 },
    freezes: [], usb: [], incidents: [], changes: [], lostEvents: 0, gpuPowerPolled: false,
    drivers: [{ name: "wdf01000.sys", label: "USB", isr: 1, dpc: 1, maxMs: 2.65, load: 17, over1ms: 5, stutters: 0 }],
    samples: [sample(1, { gpuTemp: 78 })],
    findings: [{ id: "x", severity: "critical", confidence: "high", title: "A gráfica falhou", detail: "Prova.", actions: ["Faz isto."], page: null }],
    notes: ["Temperatura do processador por medir."],
  };
  const text = summaryText(r, "1.7.0");
  for (const part of ["Vektor 1.7.0 · Diagnóstico · ACC", "Durou 38 min 12 s: o jogo crashou.", "1. A gráfica falhou (muito provável)", "   - Faz isto.", "FPS: média 118 · 1% low 84", "gráfica 78 °C", "wdf01000.sys 2,65 ms", "RTX 3070 (driver 566.14) · 32 GB de RAM", "por medir"]) expect(text).toContain(part);
  expect(text).not.toContain("undefined");
});

test("a new result is announced once", () => {
  expect(isUnseen(null)).toBe(false);
  expect(isUnseen("d1")).toBe(true);
  markSeen("d1");
  expect(isUnseen("d1")).toBe(false);
  expect(isUnseen("d2")).toBe(true);
});
