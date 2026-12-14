// Run with: bun test scripts/tests
// Vectors: akiver/csgo-sharecode v7 tests (MIT), see src/crosshairCode.ts.
import { describe, expect, test } from "bun:test";
import { decodeCrosshairCode, encodeCs2 } from "../../src/crosshairCode";
import vectors from "./crosshairVectors.json";

describe("crosshair share codes", () => {
  for (const v of vectors as { code: string; x: Record<string, unknown> }[]) {
    test(`${v.x.format} ${v.code}`, () => {
      const d = decodeCrosshairCode(v.code);
      const { format, ...fields } = v.x;
      expect(d.format).toBe(format as never);
      for (const [k, val] of Object.entries(fields)) {
        if (typeof val === "number") expect(d.fields[k] as number).toBeCloseTo(val, 6);
        else expect(d.fields[k]).toBe(val as boolean);
      }
      if (format === "cs2-v1") expect(encodeCs2(d.fields)).toBe(v.code);
    });
  }

  test("convars for the CS2 1.41.8.8 sample", () => {
    const d = decodeCrosshairCode("CSvbPubOq37zTGqtsPTP5QTrp5CB4xFXiKRLfzJsm49ZRe");
    expect(d.convars.cl_crosshairstyle).toBe("2");
    expect(d.convars.cl_crosshaircolor_r).toBe("255");
    expect(d.convars.cl_crosshair_length).toBe("5");
    expect(d.convars.cl_crosshair_screen_height).toBe("768");
    expect(d.convars.cl_crosshair_dynamic_splitalpha_outermod).toBe("0.35");
  });

  test("clamped values", () => {
    expect(decodeCrosshairCode("CS7uw3wMkJBJ4rMDLEaYbyfTJFFPvkLAhOmBFi8zOM6H2d").fields.gap).toBe(-3840);
    expect(decodeCrosshairCode("CSDfPcMpj4e9NRxx6SGiVoFCHzYRYGmb34WHpbYHy6E6id").fields.gap).toBe(3840);
  });

  test.each([
    "CSGO-L9spZ-ihuov-cyhtE-kxbqa-FkBAA", // match code
    "CSGO-eRqP8-AkrwM-3Wsqh-pKDTh-eAPtQ", // legacy version 2
    "CSuZhVyU8icUwjTjopBSVi6ctEbq5GiOXJBRdC6LNLKaFL", // cs2 version 2
    "CSkSCHQKunGr2yPsJr2U3RTd8ycMA2pEs9jWnxK5KjMmWL", // bad checksum
    "CSoQhciXBHZUKAbfexZBeMWFKxkrXL5MLumDLj3JYW4snP", // screen height 0
    "CSGO-12345-12345-12345-12345-1234",
    "whateverCSGO-12345-12345-12345-12345-12345",
    "CSGO-12345-12345-12345-12345-12345",
    "CSGO-11111-22222-33333-44444-55555",
    "",
  ])("rejects %p", (code) => {
    expect(() => decodeCrosshairCode(code)).toThrow();
  });
});
