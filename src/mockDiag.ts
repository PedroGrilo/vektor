// Diagnosis data for the browser preview. The conclusions were written by the real rules
// (src-tauri/src/diag/analysis) from a made-up recording.
import type { DiagHead, DiagIncident, DiagMode, DiagReport, DiagSample, DiagStatus } from "./api";
import { peak } from "./diag";

const wait = <T,>(v: T, ms = 200) => new Promise<T>((r) => setTimeout(() => r(structuredClone(v)), ms));
const noise = (i: number, k: number) => Math.abs(Math.sin(i * 12.9898 + k * 78.233) * 43758.5453) % 1;

const DATE = "2026-12-29T20:00:00Z";
const STARTED = Date.parse(DATE) / 1000;
const DURATION = 2292;
/** 38 minutes of play in 10 s steps: the PC warms up, Windows Defender scans for two minutes, the graphics driver fails. */
const samples: DiagSample[] = Array.from({ length: 229 }, (_, i) => {
  const t = i * 10 + 1;
  const warm = 1 - Math.exp(-t / 300);
  const scan = t > 1205 && t < 1330;
  const stutters = scan ? 2 + (i % 3) : [7, 41, 98, 160, 187, 210].includes(i) ? 1 : 0;
  return {
    t, focused: true, stutters,
    fps: 116 + 9 * Math.sin(t / 90) + 6 * noise(i, 1) - (scan ? 14 : 0),
    worstMs: stutters ? 58 + 30 * noise(i, 11) : 12 + 4 * noise(i, 2),
    gpu: 96 + 3 * noise(i, 6), gpuTemp: 48 + 28 * warm + 2 * noise(i, 7),
    cpu: 41 + 8 * noise(i, 3) + (scan ? 27 : 0), cpuTemp: 52 + 24 * warm + 3 * noise(i, 5),
    vram: 86 + 2 * noise(i, 8), driverMs: 0.35 + 0.5 * noise(i, 9) + (i === 60 ? 1.8 : 0),
  };
});

const crash: DiagReport = {
  id: "d1798660800000", mode: "game", date: DATE, started: STARTED, durationS: DURATION,
  game: "Assetto Corsa Competizione", exe: "ac2-win64-shipping.exe", outcome: "crash", exitCode: 3221225477,
  pc: {"os": "Windows 11 Pro", "cpu": "AMD Ryzen 7 5800X 8-Core Processor", "gpu": "NVIDIA GeForce RTX 3070", "gpuDriver": "566.14", "ramGb": 32.0},
  frames: { frames: 270000, durationS: DURATION, avgFps: 117.8, p1Fps: 84.2, p01Fps: 41.6, stutters: samples.reduce((a, s) => a + s.stutters, 0) },
  freezes: [], usb: [{ t: 1502, name: "Pedais USB", connected: false }, { t: 1503, name: "Pedais USB", connected: true }],
  drivers: [
    {"name": "wdf01000.sys", "label": "drivers de USB e periféricos", "isr": 40229184, "dpc": 2062800, "maxMs": 2.65, "load": 17.2, "over1ms": 5, "stutters": 0},
    {"name": "nvlddmkm.sys", "label": "driver da gráfica NVIDIA", "isr": 527160, "dpc": 1031400, "maxMs": 2.08, "load": 1.4, "over1ms": 3, "stutters": 0},
    {"name": "dxgkrnl.sys", "label": "sistema gráfico do Windows (DirectX)", "isr": 0, "dpc": 1398120, "maxMs": 1.98, "load": 0.6, "over1ms": 3, "stutters": 0},
    {"name": "ndis.sys", "label": "placa de rede", "isr": 0, "dpc": 275040, "maxMs": 0.41, "load": 0.1, "over1ms": 0, "stutters": 0},
    {"name": "storport.sys", "label": "discos", "isr": 217740, "dpc": 217740, "maxMs": 0.22, "load": 0.1, "over1ms": 0, "stutters": 0},
    {"name": "ntoskrnl.exe", "label": "núcleo do Windows", "isr": 0, "dpc": 3208800, "maxMs": 0.19, "load": 0.5, "over1ms": 0, "stutters": 0},
  ],
  incidents: [
    {"time": STARTED + 2281, "kind": "gpu-reset", "title": "O driver da gráfica deixou de responder e foi reiniciado", "detail": "Display 4101", "app": null, "module": null, "code": null, "count": 2},
    {"time": STARTED + 2284, "kind": "app-crash", "title": "ac2-win64-shipping.exe crashou", "detail": "Application Error 1000 · módulo nvwgf2umx.dll · código 0xC0000005", "app": "ac2-win64-shipping.exe", "module": "nvwgf2umx.dll", "code": 3221225477, "count": 1},
  ],
  findings: [
    {"id": "gpu-reset", "severity": "critical", "confidence": "high", "title": "A gráfica deixou de responder e o jogo fechou", "detail": "Aos 38 min 1 s de jogo, o Windows teve de reiniciar o driver da gráfica e o jogo não aguentou. Nessa altura a gráfica estava a 78 °C e o processador a 79 °C. Registo do Windows: ficheiro nvwgf2umx.dll, código 0xC0000005, acesso inválido à memória.", "actions": ["Tira qualquer overclock ou undervolt da gráfica e volta a testar.", "Reinstala o driver da gráfica de raiz: DDU em modo de segurança e depois a versão estável mais recente.", "Fecha overlays e gravadores (NVIDIA, Discord, RivaTuner, OBS) e testa sem eles.", "Confirma os cabos de alimentação da gráfica: bem encaixados e sem adaptadores."], "page": null},
    {"id": "program-stutter", "severity": "warning", "confidence": "high", "title": "Programa por trás dos engasgos: Windows Defender (msmpeng.exe)", "detail": "Chegou a usar 30% do processador. Aconteceu em 85% dos momentos com engasgos, mas só em 4% do resto do jogo.", "actions": ["É uma parte do Windows: não a feches. Deixa acabar as verificações e atualizações antes de jogar.", "Se for o Windows Defender, marca a verificação para uma hora em que não jogas."], "page": "optimize"},
    {"id": "usb-drops", "severity": "warning", "confidence": "high", "title": "Há aparelhos USB a desligar-se", "detail": "Desligaram-se e voltaram durante o teste: Pedais USB (1 vez).", "actions": ["Liga o volante, a base ou o headset diretamente à placa-mãe, noutra porta.", "Se precisas de um hub, usa um com alimentação própria.", "Troca o cabo do aparelho e atualiza o firmware dele.", "Desliga a suspensão seletiva de USB no plano de energia."], "page": null},
    {"id": "usb-polling", "severity": "warning", "confidence": "high", "title": "Um aparelho USB interrompe o processador sem parar", "detail": "São cerca de 17 600 interrupções por segundo, que ocupam 17% de um núcleo. Um rato a 1000 Hz faz perto de 1000; tantas assim costumam ser de um rato ou teclado a 4000 ou 8000 Hz.", "actions": ["Baixa a taxa do rato para 1000 Hz no software dele. É a causa mais comum.", "Se tens um teclado de 8000 Hz, baixa-o também.", "Repete o teste sem mexer no rato e compara: se o número cair, é ele."], "page": null},
    {"id": "afterburner-power", "severity": "warning", "confidence": "low", "title": "O MSI Afterburner está a ler o consumo da gráfica", "detail": "Em muitas gráficas NVIDIA, essa leitura basta para causar engasgos. Não é certo que seja o teu caso, mas testa-se num minuto.", "actions": ["Nas definições do MSI Afterburner, em Monitorização, desliga os gráficos \"Power\" e \"Power percent\".", "Repete o mesmo percurso e compara o número de engasgos."], "page": null},
    {"id": "limit-gpu", "severity": "info", "confidence": "medium", "title": "Quem limita os FPS é a gráfica", "detail": "Esteve a 97% em média. É o normal num jogo exigente.", "actions": ["Para mais FPS, baixa a resolução, as sombras ou usa DLSS/FSR."], "page": null},
    {"id": "driver-rare", "severity": "info", "confidence": "medium", "title": "Houve atrasos raros em drivers", "detail": "wdf01000.sys (2,65 ms), nvlddmkm.sys (2,08 ms). Aconteceu menos de uma vez por minuto, o que num jogo não se nota.", "actions": [], "page": null},
  ],
  notes: [], changes: [], lostEvents: 0, gpuPowerPolled: true,
  samples,
};

const found = (id: string) => crash.findings.find((f) => f.id === id)!;
const lap = samples.slice(20, 110);
const max = (get: (s: DiagSample) => number | undefined) => Math.round(peak(lap, get) ?? 0);
const benchmark = (id: string, date: string, avgFps: number, p1Fps: number, p01Fps: number, stutters: number): DiagReport => ({
  ...crash, id, date, mode: "benchmark", durationS: 180, outcome: "stopped", exitCode: null, usb: [], incidents: [],
  started: Date.parse(date) / 1000,
  frames: { frames: Math.round(avgFps * 180), durationS: 180, avgFps, p1Fps, p01Fps, stutters },
  samples: lap.map((s, i) => ({ ...s, t: i * 2 + 1, stutters: i % Math.round(90 / (stutters + 1)) === 5 ? 1 : 0, fps: (s.fps ?? 0) * (avgFps / 118) })),
  findings: [
    { id: "good", severity: "good", confidence: "high", title: "Sem sinais de problemas nesta sessão", detail: `Em 3 min: ${stutters} engasgos, média de ${Math.round(avgFps)} FPS, gráfica até ${max((s) => s.gpuTemp)} °C, processador até ${max((s) => s.cpuTemp)} °C.`, actions: ["Se o problema só aparece de vez em quando, deixa o diagnóstico ligado até voltar a acontecer."], page: null },
    found("limit-gpu"),
  ],
});

const latency: DiagReport = {
  ...crash, id: "d1798500000000", date: "2026-12-27T18:10:00Z", mode: "latency", durationS: 60, outcome: "stopped", exitCode: null, game: null, exe: null, frames: null, usb: [], incidents: [],
  started: Date.parse("2026-12-27T18:10:00Z") / 1000,
  drivers: crash.drivers.map((d) => ({ ...d, isr: Math.round(d.isr / 38), dpc: Math.round(d.dpc / 38), over1ms: 0, maxMs: d.maxMs / 4 })),
  samples: samples.slice(0, 60).map((s, i) => ({ t: i + 1, focused: true, stutters: 0, cpu: 6 + 4 * noise(i, 3), gpu: 3, gpuTemp: 41, driverMs: (s.driverMs ?? 0) / 2 })),
  findings: [found("usb-polling")],
};

let reports = [crash, benchmark("d1798600000000", "2026-12-28T21:42:00Z", 126.4, 97.3, 61.2, 2), benchmark("d1798590000000", "2026-12-28T21:15:00Z", 113.9, 78.8, 38.4, 11), latency];
const head = (r: DiagReport): DiagHead => ({
  id: r.id, mode: r.mode, date: r.date, durationS: r.durationS, game: r.game, outcome: r.outcome, severity: r.findings[0].severity, verdict: r.findings[0].title, frames: r.frames,
  worstDriverMs: Math.max(...r.drivers.map((d) => d.maxMs)), gpuTemp: peak(r.samples, (s) => s.gpuTemp), cpuTemp: peak(r.samples, (s) => s.cpuTemp),
});

const recent: DiagIncident[] = [
  ...crash.incidents.toReversed(),
  { time: STARTED - 190_000, kind: "hardware-corrected", title: "Erro de hardware corrigido (WHEA)", detail: "Microsoft-Windows-WHEA-Logger 17", app: null, module: null, code: null, count: 3 },
];

const idle: DiagStatus = { supported: true, phase: "idle", mode: null, game: null, elapsedS: 0, limitS: null, startsInS: null, now: null, stutters: 0, worstDriver: null, lastId: null, error: null };
let run: { mode: DiagMode; since: number; stopped: number | null } | null = null;
let lastId: string | null = null;

function status(): DiagStatus {
  if (!run) return { ...idle, lastId };
  const { mode } = run;
  const base = { ...idle, mode, lastId };
  const game = mode === "latency" ? null : crash.game;
  if (run.stopped) {
    if (Date.now() - run.stopped < 2500) return { ...base, phase: "analysing", game };
    lastId = (reports.find((r) => r.mode === mode) ?? crash).id;
    run = null;
    return { ...idle, lastId };
  }
  const s = (Date.now() - run.since) / 1000 - (mode === "latency" ? 0 : 4);
  if (s < 0) return { ...base, phase: "waiting" };
  const i = Math.floor(s) % samples.length;
  return { ...base, phase: "recording", game, elapsedS: s, limitS: { game: null, benchmark: 180, latency: 60 }[mode], now: samples[i], stutters: samples.slice(0, i).reduce((a, x) => a + x.stutters, 0), worstDriver: { name: "wdf01000.sys", label: "drivers de USB e periféricos", ms: 2.65 } };
}

export const diagMock = {
  diagStatus: () => wait(status(), 60),
  diagStart: (mode: DiagMode) => { run = { mode, since: Date.now(), stopped: null }; return wait(status()); },
  diagStop: () => {
    if (run) {
      if (status().phase === "waiting") run = null;
      else run.stopped = Date.now();
    }
    return wait(status());
  },
  diagHistory: () => wait(reports.map(head)),
  diagReport: (id: string) => wait(reports.find((r) => r.id === id)!),
  diagDelete: (id: string) => { reports = reports.filter((r) => r.id !== id); return wait(reports.map(head)); },
  diagRecent: () => wait(recent, 500),
};
