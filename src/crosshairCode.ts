// Crosshair share codes, as CS2 shows them in Settings > Crosshair > Share/Import.
// Port of the MIT-licensed akiver/csgo-sharecode (v7) decoder:
//   current  "CS" + 44 base-57 chars -> 32 bytes  (format cs2-v1, CS2 since 30/09/2026)
//   legacy   "CSGO-xxxxx-xxxxx-xxxxx-xxxxx-xxxxx" -> 18 bytes (v1 CS:GO era, v3/v4 2026)
// Byte 0 of every crosshair code is the sum of the other bytes mod 256.

const DICT = "ABCDEFGHJKLMNOPQRSTUVWXYZabcdefhijkmnopqrstuvwxyz23456789";
const BASE = BigInt(DICT.length);
const CS2_RE = new RegExp(`^CS[${DICT}]{44}$`);
const LEGACY_RE = new RegExp(`^CSGO(-?[${DICT}]{5}){5}$`);

export type CrosshairFormat = "cs2-v1" | "legacy-v1" | "legacy-v3" | "legacy-v4";

export interface DecodedCrosshair {
  format: CrosshairFormat;
  /** decoded fields, named as in the reference library */
  fields: Record<string, number | boolean>;
  /** console variables that reproduce it */
  convars: Record<string, string>;
}

export class CrosshairCodeError extends Error {}

const clamp = (v: number, lo: number, hi: number) => Math.min(Math.max(v, lo), hi);

function charsToBytes(chars: string, byteLength: number): number[] {
  let big = 0n;
  for (const c of Array.from(chars).reverse()) big = big * BASE + BigInt(DICT.indexOf(c));
  const hex = big.toString(16).padStart(byteLength * 2, "0");
  if (hex.length > byteLength * 2) throw new CrosshairCodeError("Código inválido.");
  const out: number[] = [];
  for (let i = 0; i < hex.length; i += 2) out.push(parseInt(hex.slice(i, i + 2), 16));
  return out;
}

function bytesToChars(bytes: number[], count: number): string {
  let total = BigInt(`0x${bytes.map((b) => (b & 0xff).toString(16).padStart(2, "0")).join("")}`);
  let s = "";
  for (let i = 0; i < count; i++) {
    s += DICT[Number(total % BASE)];
    total /= BASE;
  }
  return s;
}

function checksum(bytes: number[]) {
  if (bytes[0] !== bytes.slice(1).reduce((a, b) => a + b, 0) % 256) throw new CrosshairCodeError("Código inválido (checksum).");
}

const n = (v: number | boolean) => String(typeof v === "boolean" ? Number(v) : v);

function toConvars(map: [string, number | boolean][]): Record<string, string> {
  return Object.fromEntries(map.map(([k, v]) => [k, n(v)]));
}

// ---------- cs2-v1 ----------

function decodeCs2(bytes: number[]): DecodedCrosshair {
  if (bytes[1] !== 1) throw new CrosshairCodeError("Versão de código de mira desconhecida.");
  const screenHeight = bytes[2] | (bytes[3] << 8);
  if (screenHeight === 0) throw new CrosshairCodeError("Código inválido.");
  const bits = bytes[18] | (bytes[19] << 8) | (bytes[20] << 16) | (bytes[21] << 24);
  const f = {
    style: Math.min(bytes[4] & 0x1f, 9),
    followRecoil: (bytes[4] & 0x20) !== 0,
    centerDotEnabled: (bytes[4] & 0x40) !== 0,
    tStyleEnabled: (bytes[4] & 0x80) !== 0,
    outlineMode: Math.min(bytes[13] >>> 6, 2),
    red: bytes[5], green: bytes[6], blue: bytes[7], alpha: bytes[8],
    outlineRed: bytes[9], outlineGreen: bytes[10], outlineBlue: bytes[11], outlineAlpha: bytes[12],
    gap: clamp(((bytes[14] | (bytes[15] << 8)) << 16) >> 16, -3840, 3840),
    length: bytes[16],
    thickness: Math.min(bytes[13] & 0x3f, 32),
    dynamicSpreadLimit: bytes[17],
    splitDistance: bits & 0x7f,
    innerSplitAlpha: Math.min((bits >> 7) & 0x7f, 100) / 100,
    outerSplitAlpha: (Math.min((bits >> 14) & 0x7f, 70) + 30) / 100,
    splitSizeRatio: Math.min((bits >> 21) & 0x7f, 100) / 100,
    screenHeight: Math.max(screenHeight, 240),
    scopeDotScale: Math.min((bytes[22] + 10) / 100, 2),
    scopeDotUseCrosshairColor: ((bits >>> 28) & 1) === 1,
  };
  return {
    format: "cs2-v1",
    fields: f,
    convars: toConvars([
      ["cl_crosshair_drawoutline", f.outlineMode],
      ["cl_crosshair_dynamic_maxdist_splitratio", f.splitSizeRatio],
      ["cl_crosshair_dynamic_splitalpha_innermod", f.innerSplitAlpha],
      ["cl_crosshair_dynamic_splitalpha_outermod", f.outerSplitAlpha],
      ["cl_crosshair_dynamic_splitdist", f.splitDistance],
      ["cl_crosshair_dynamic_spread_limit", f.dynamicSpreadLimit],
      ["cl_crosshair_gap", f.gap],
      ["cl_crosshair_length", f.length],
      ["cl_crosshair_recoil", f.followRecoil],
      ["cl_crosshair_screen_height", f.screenHeight],
      ["cl_crosshair_t", f.tStyleEnabled],
      ["cl_crosshair_thickness", f.thickness],
      ["cl_crosshaircolor_a", f.alpha],
      ["cl_crosshaircolor_b", f.blue],
      ["cl_crosshaircolor_g", f.green],
      ["cl_crosshaircolor_r", f.red],
      ["cl_crosshairdot", f.centerDotEnabled],
      ["cl_crosshairoutline_a", f.outlineAlpha],
      ["cl_crosshairoutline_b", f.outlineBlue],
      ["cl_crosshairoutline_g", f.outlineGreen],
      ["cl_crosshairoutline_r", f.outlineRed],
      ["cl_crosshairstyle", f.style],
      ["cl_ironsight_dot_scale", f.scopeDotScale],
      ["cl_ironsight_usecrosshaircolor", f.scopeDotUseCrosshairColor],
    ]),
  };
}

/** Inverse of the cs2-v1 decoder, from the decoded fields. */
export function encodeCs2(f: Record<string, number | boolean>): string {
  const num = (k: string) => Number(f[k] ?? 0);
  const inner = Math.round(clamp(num("innerSplitAlpha"), 0, 1) * 100);
  const outer = Math.round(clamp(num("outerSplitAlpha"), 0.3, 1) * 100) - 30;
  const ratio = Math.round(clamp(num("splitSizeRatio"), 0, 1) * 100);
  const bits = clamp(num("splitDistance"), 0, 127) | (inner << 7) | (outer << 14) | (ratio << 21) | (Number(!!f.scopeDotUseCrosshairColor) << 28);
  const h = clamp(num("screenHeight"), 0, 65535);
  const gap = clamp(num("gap"), -3840, 3840);
  const b = new Array<number>(32).fill(0);
  b[1] = 1;
  b[2] = h & 0xff;
  b[3] = h >> 8;
  b[4] = clamp(num("style"), 0, 9) | (Number(!!f.followRecoil) << 5) | (Number(!!f.centerDotEnabled) << 6) | (Number(!!f.tStyleEnabled) << 7);
  ["red", "green", "blue", "alpha", "outlineRed", "outlineGreen", "outlineBlue", "outlineAlpha"].forEach((k, i) => (b[5 + i] = clamp(num(k), 0, 255)));
  b[13] = clamp(num("thickness"), 0, 32) | (clamp(num("outlineMode"), 0, 2) << 6);
  b[14] = gap & 0xff;
  b[15] = (gap >> 8) & 0xff;
  b[16] = clamp(num("length"), 0, 255);
  b[17] = clamp(num("dynamicSpreadLimit"), 0, 255);
  b[18] = bits & 0xff;
  b[19] = (bits >> 8) & 0xff;
  b[20] = (bits >> 16) & 0xff;
  b[21] = (bits >>> 24) & 0xff;
  b[22] = Math.round(clamp(num("scopeDotScale"), 0.1, 2) * 100) - 10;
  b[0] = b.reduce((a, x) => a + x, 0) & 0xff;
  return `CS${bytesToChars(b, 44)}`;
}

// ---------- legacy ----------

function decodeLegacyV1(b: number[]): DecodedCrosshair {
  const i8 = (x: number) => (x << 24) >> 24;
  const f = {
    gap: i8(b[2]) / 10,
    outline: b[3] / 2,
    red: b[4], green: b[5], blue: b[6], alpha: b[7],
    splitDistance: b[8] & 7,
    followRecoil: (b[8] & 0x80) !== 0,
    fixedCrosshairGap: i8(b[9]) / 10,
    color: b[10] & 7,
    outlineEnabled: (b[10] & 8) !== 0,
    innerSplitAlpha: (b[10] >> 4) / 10,
    outerSplitAlpha: (b[11] & 0xf) / 10,
    splitSizeRatio: (b[11] >> 4) / 10,
    thickness: b[12] / 10,
    style: (b[13] & 0xf) >> 1,
    centerDotEnabled: (b[13] & 0x10) !== 0,
    deployedWeaponGapEnabled: (b[13] & 0x20) !== 0,
    alphaEnabled: (b[13] & 0x40) !== 0,
    tStyleEnabled: (b[13] & 0x80) !== 0,
    length: b[14] / 10,
  };
  return {
    format: "legacy-v1",
    fields: f,
    convars: toConvars([
      ["cl_crosshair_drawoutline", f.outlineEnabled],
      ["cl_crosshair_dynamic_maxdist_splitratio", f.splitSizeRatio],
      ["cl_crosshair_dynamic_splitalpha_innermod", f.innerSplitAlpha],
      ["cl_crosshair_dynamic_splitalpha_outermod", f.outerSplitAlpha],
      ["cl_crosshair_dynamic_splitdist", f.splitDistance],
      ["cl_crosshair_outlinethickness", f.outline],
      ["cl_crosshair_t", f.tStyleEnabled],
      ["cl_crosshairalpha", f.alpha],
      ["cl_crosshaircolor", f.color],
      ["cl_crosshaircolor_b", f.blue],
      ["cl_crosshaircolor_g", f.green],
      ["cl_crosshaircolor_r", f.red],
      ["cl_crosshairdot", f.centerDotEnabled],
      ["cl_crosshairgap", f.gap],
      ["cl_crosshairgap_useweaponvalue", f.deployedWeaponGapEnabled],
      ["cl_crosshairsize", f.length],
      ["cl_crosshairstyle", f.style],
      ["cl_crosshairthickness", f.thickness],
      ["cl_crosshairusealpha", f.alphaEnabled],
      ["cl_fixedcrosshairgap", f.fixedCrosshairGap],
      ["cl_crosshair_recoil", f.followRecoil],
    ]),
  };
}

function decodeLegacyPixel(b: number[], version: 3 | 4): DecodedCrosshair {
  const bits = b[10] | (b[11] << 8) | (b[12] << 16) | (b[13] << 24);
  const f: Record<string, number | boolean> = {
    style: b[2] & 0xf,
    followRecoil: (b[2] & 0x10) !== 0,
    centerDotEnabled: (b[2] & 0x40) !== 0,
    tStyleEnabled: (b[2] & 0x80) !== 0,
    red: b[3], green: b[4], blue: b[5], alpha: b[6],
    gap: b[7],
    length: b[8],
    dynamicSpreadLimit: b[9],
    splitDistance: bits & 0x7f,
    innerSplitAlpha: ((bits >> 7) & 0x1f) / 20,
    outerSplitAlpha: (((bits >> 12) & 0xf) + 6) / 20,
    splitSizeRatio: ((bits >> 16) & 0x7f) / 100,
    thickness: (bits >> 23) & 0x1f,
    screenHeight: b[14] | (b[15] << 8),
  };
  if (version === 3) f.outlineEnabled = (b[2] & 0x20) !== 0;
  else f.outlineMode = (b[13] >> 4) & 3;
  const outline = version === 4 ? f.outlineMode : f.outlineEnabled;
  return {
    format: version === 3 ? "legacy-v3" : "legacy-v4",
    fields: f,
    convars: toConvars([
      ["cl_crosshair_drawoutline", outline],
      ["cl_crosshair_dynamic_maxdist_splitratio", f.splitSizeRatio],
      ["cl_crosshair_dynamic_splitalpha_innermod", f.innerSplitAlpha],
      ["cl_crosshair_dynamic_splitalpha_outermod", f.outerSplitAlpha],
      ["cl_crosshair_dynamic_splitdist", f.splitDistance],
      ["cl_crosshair_dynamic_spread_limit", f.dynamicSpreadLimit],
      ["cl_crosshair_gap", f.gap],
      ["cl_crosshair_length", f.length],
      ["cl_crosshair_recoil", f.followRecoil],
      ["cl_crosshair_screen_height", f.screenHeight],
      ["cl_crosshair_t", f.tStyleEnabled],
      ["cl_crosshair_thickness", f.thickness],
      ["cl_crosshaircolor_a", f.alpha],
      ["cl_crosshaircolor_b", f.blue],
      ["cl_crosshaircolor_g", f.green],
      ["cl_crosshaircolor_r", f.red],
      ["cl_crosshairdot", f.centerDotEnabled],
      ["cl_crosshairstyle", f.style],
    ]),
  };
}

/** Decode a crosshair code; throws CrosshairCodeError with a Portuguese message. */
export function decodeCrosshairCode(input: string): DecodedCrosshair {
  const code = input.trim();
  if (CS2_RE.test(code)) {
    const bytes = charsToBytes(code.slice(2), 32);
    checksum(bytes);
    return decodeCs2(bytes);
  }
  if (LEGACY_RE.test(code)) {
    const bytes = charsToBytes(code.replace(/CSGO|-/g, ""), 18);
    checksum(bytes);
    switch (bytes[1]) {
      case 1: return decodeLegacyV1(bytes);
      case 3: return decodeLegacyPixel(bytes, 3);
      case 4: return decodeLegacyPixel(bytes, 4);
      default: throw new CrosshairCodeError("Este código não é de mira (pode ser um código de partida).");
    }
  }
  throw new CrosshairCodeError("Não é um código de mira. Copia-o no CS2 em Definições › Mira › Partilhar.");
}
