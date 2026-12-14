import { expect, test } from "bun:test";
import { effects, type ChangeEvt, type Measurement } from "../../src/fpsEffects";

const ev = (date: string, id: string, applied = true): ChangeEvt => ({ date, id, title: id, applied });
const m = (date: string, avgFps: number, source: Measurement["source"] = "bench", game = "CS2"): Measurement => ({ date, source, game, avgFps });

test("compares only between neighbouring changes", () => {
  const events = [ev("2026-12-02T00:00:00Z", "a"), ev("2026-12-05T00:00:00Z", "b")];
  const data = [m("2026-12-01T00:00:00Z", 300), m("2026-12-03T00:00:00Z", 330), m("2026-12-04T00:00:00Z", 330), m("2026-12-06T00:00:00Z", 363)];
  const r = effects(events, data);
  expect(r.map((x) => x.change.id)).toEqual(["b", "a"]);
  expect(r[1].before).toBe(300);
  expect(r[1].after).toBe(330);
  expect(r[1].delta).toBeCloseTo(0.1, 6);
  expect(r[0].before).toBe(330);
  expect(r[0].delta).toBeCloseTo(0.1, 6);
});

test("never mixes games or sources", () => {
  const events = [ev("2026-12-02T00:00:00Z", "a")];
  const data = [m("2026-12-01T00:00:00Z", 300, "fps", "CS2"), m("2026-12-03T00:00:00Z", 150, "fps", "Apex"), m("2026-12-03T00:00:00Z", 999, "bench")];
  expect(effects(events, data)).toEqual([]);
});

test("reverts and bad data are skipped", () => {
  const events = [ev("2026-12-02T00:00:00Z", "a", false), ev("garbage", "b")];
  const data = [m("2026-12-01T00:00:00Z", 300), m("2026-12-03T00:00:00Z", 330), m("x", 1)];
  expect(effects(events, data)).toEqual([]);
});

test("uses at most 3 measurements per side", () => {
  const events = [ev("2026-12-10T00:00:00Z", "a")];
  const data = [1, 2, 3, 4, 5].map((d) => m(`2026-12-0${d}T00:00:00Z`, d === 1 ? 1000 : 100)).concat([m("2026-12-11T00:00:00Z", 110)]);
  const r = effects(events, data);
  expect(r[0].nBefore).toBe(3);
  expect(r[0].before).toBe(100);
});
