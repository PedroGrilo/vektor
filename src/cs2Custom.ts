// Customisable CS2 convars, grouped in sections the user can hand over to Vektor.
// A section that is on writes all its convars to vektor.cfg; off writes none, so the
// in-game value stays.

export type SectionId = "crosshair" | "mouse" | "viewmodel" | "hud";

export type Field =
  | { key: string; label: string; kind: "range"; min: number; max: number; step: number; def: string }
  | { key: string; label: string; kind: "toggle"; def: string }
  | { key: string; label: string; kind: "select"; options: [string, string][]; def: string };

export interface Section {
  id: SectionId;
  title: string;
  desc: string;
  fields: Field[];
  templates?: { name: string; values: Record<string, string> }[];
}

export const SECTIONS: Section[] = [
  {
    id: "crosshair",
    title: "Mira",
    desc: "Estilo, tamanho, cor e contorno.",
    fields: [
      { key: "cl_crosshairstyle", label: "estilo", kind: "select", def: "4", options: [["4", "Clássica estática"], ["2", "Clássica"], ["3", "Clássica dinâmica"]] },
      { key: "cl_crosshair_length", label: "comprimento (px)", kind: "range", min: 0, max: 40, step: 1, def: "5" },
      { key: "cl_crosshair_gap", label: "espaço (px)", kind: "range", min: -20, max: 20, step: 1, def: "0" },
      { key: "cl_crosshair_thickness", label: "espessura (px)", kind: "range", min: 0, max: 16, step: 1, def: "1" },
      { key: "cl_crosshaircolor_r", label: "vermelho", kind: "range", min: 0, max: 255, step: 1, def: "0" },
      { key: "cl_crosshaircolor_g", label: "verde", kind: "range", min: 0, max: 255, step: 1, def: "255" },
      { key: "cl_crosshaircolor_b", label: "azul", kind: "range", min: 0, max: 255, step: 1, def: "0" },
      { key: "cl_crosshaircolor_a", label: "opacidade", kind: "range", min: 0, max: 255, step: 5, def: "255" },
      { key: "cl_crosshair_drawoutline", label: "contorno", kind: "toggle", def: "1" },
      { key: "cl_crosshairdot", label: "ponto central", kind: "toggle", def: "0" },
      { key: "cl_crosshair_t", label: "estilo T", kind: "toggle", def: "0" },
      { key: "cl_crosshair_recoil", label: "segue o recuo", kind: "toggle", def: "0" },
    ],
    // Sizes in pixels: CS2 moved the crosshair to pixel convars in September 2026.
    templates: [
      { name: "Pequena e fina", values: { cl_crosshairstyle: "4", cl_crosshair_length: "3", cl_crosshair_gap: "-1", cl_crosshair_thickness: "1", cl_crosshairdot: "0", cl_crosshair_t: "0" } },
      { name: "Clássica média", values: { cl_crosshairstyle: "4", cl_crosshair_length: "5", cl_crosshair_gap: "0", cl_crosshair_thickness: "1", cl_crosshairdot: "0", cl_crosshair_t: "0" } },
      { name: "Só ponto", values: { cl_crosshairstyle: "4", cl_crosshair_length: "0", cl_crosshair_gap: "0", cl_crosshair_thickness: "2", cl_crosshairdot: "1", cl_crosshair_t: "0" } },
      { name: "Grande, alto contraste", values: { cl_crosshairstyle: "4", cl_crosshair_length: "8", cl_crosshair_gap: "1", cl_crosshair_thickness: "2", cl_crosshair_drawoutline: "1", cl_crosshaircolor_r: "0", cl_crosshaircolor_g: "255", cl_crosshaircolor_b: "255", cl_crosshaircolor_a: "255" } },
    ],
  },
  {
    id: "mouse",
    title: "Rato",
    desc: "Sensibilidade e mira com zoom.",
    fields: [
      { key: "sensitivity", label: "sensibilidade", kind: "range", min: 0.1, max: 8, step: 0.01, def: "1.25" },
      { key: "zoom_sensitivity_ratio", label: "rácio com zoom", kind: "range", min: 0.5, max: 2, step: 0.01, def: "1" },
    ],
  },
  {
    id: "viewmodel",
    title: "Modelo da arma",
    desc: "Campo de visão e posição da arma no ecrã.",
    fields: [
      { key: "viewmodel_fov", label: "fov", kind: "range", min: 54, max: 68, step: 1, def: "60" },
      { key: "viewmodel_offset_x", label: "offset x", kind: "range", min: -2.5, max: 2.5, step: 0.5, def: "1" },
      { key: "viewmodel_offset_y", label: "offset y", kind: "range", min: -2, max: 2, step: 0.5, def: "1" },
      { key: "viewmodel_offset_z", label: "offset z", kind: "range", min: -2, max: 2, step: 0.5, def: "-1" },
    ],
    templates: [
      { name: "Predefinida", values: { viewmodel_fov: "60", viewmodel_offset_x: "1", viewmodel_offset_y: "1", viewmodel_offset_z: "-1" } },
      { name: "Arma afastada", values: { viewmodel_fov: "68", viewmodel_offset_x: "2.5", viewmodel_offset_y: "0", viewmodel_offset_z: "-1.5" } },
      { name: "Arma mínima", values: { viewmodel_fov: "68", viewmodel_offset_x: "2.5", viewmodel_offset_y: "2", viewmodel_offset_z: "-2" } },
    ],
  },
  {
    id: "hud",
    title: "HUD e radar",
    desc: "Tamanho do HUD, zoom e rotação do radar, contador de FPS.",
    fields: [
      { key: "hud_scaling", label: "escala do HUD", kind: "range", min: 0.5, max: 0.95, step: 0.05, def: "0.85" },
      { key: "cl_hud_radar_scale", label: "tamanho do radar", kind: "range", min: 0.8, max: 1.3, step: 0.05, def: "1" },
      { key: "cl_radar_scale", label: "zoom do radar", kind: "range", min: 0.25, max: 1, step: 0.05, def: "0.7" },
      { key: "cl_radar_always_centered", label: "radar centrado em ti", kind: "toggle", def: "1" },
      { key: "cl_radar_rotate", label: "radar roda contigo", kind: "toggle", def: "1" },
      { key: "cl_showfps", label: "mostrar FPS", kind: "toggle", def: "0" },
    ],
  },
];

export const SECTION_KEYS = new Set(SECTIONS.flatMap((s) => s.fields.map((f) => f.key)));

/** CS:GO-era crosshair convars that CS2 replaced with pixel ones: dropped when a config is rewritten. */
export const LEGACY_CROSSHAIR = new Set([
  "cl_crosshairsize", "cl_crosshairgap", "cl_crosshairthickness", "cl_crosshaircolor", "cl_crosshair_outlinethickness",
  "cl_crosshairusealpha", "cl_crosshairalpha", "cl_fixedcrosshairgap", "cl_crosshairgap_useweaponvalue",
]);

export const defaults = (s: Section): Record<string, string> => Object.fromEntries(s.fields.map((f) => [f.key, f.def]));

/** Section values present in `convars`, or null when none of its keys are there. */
export function pick(s: Section, convars: Record<string, string>): Record<string, string> | null {
  const found = s.fields.filter((f) => f.key in convars);
  return found.length ? { ...defaults(s), ...Object.fromEntries(found.map((f) => [f.key, convars[f.key]])) } : null;
}

/** Only convars that belong to a section: the player's personal settings. */
export const personal = (convars: Record<string, string>) =>
  Object.fromEntries(Object.entries(convars).filter(([k]) => SECTION_KEYS.has(k)));

/** Commands to paste in the CS2 console. */
export const consoleLine = (values: Record<string, string>) => Object.entries(values).map(([k, v]) => `${k} ${v}`).join("; ");

/** Common single-command binds. Multi-command binds can't be written (and Valve blocks them). */
export const QUICK_BINDS: { key: string; cmd: string; label: string; note: string }[] = [
  { key: "mwheeldown", cmd: "+jump", label: "Saltar com a roda (baixo)", note: "Bunny hop e saltos mais consistentes. Tira a troca de arma da roda." },
  { key: "mwheelup", cmd: "+jump", label: "Saltar com a roda (cima)", note: "Tira a troca de arma da roda." },
];

/** cm the mouse moves for one full turn (CS2 yaw = 0.022°/count). */
export const cmPer360 = (dpi: number, sens: number) => (dpi > 0 && sens > 0 ? (360 / (0.022 * sens * dpi)) * 2.54 : null);
