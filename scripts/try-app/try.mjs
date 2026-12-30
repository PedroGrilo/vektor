// Drives the installed Vektor through its own window (WebView2 remote debugging) and
// prints what every page shows and what every command does. Run by run.ps1.
import puppeteer from "puppeteer-core";
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const only = (process.env.TRY ?? "").split(",").filter(Boolean);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cut = (s, n) => (s.length > n ? `${s.slice(0, n)}… (${s.length})` : s);
const say = (title, v, n = 2500) => console.log(`${title}: ${cut(typeof v === "string" ? v : JSON.stringify(v), n)}`);
const pwsh = (cmd, ms = 120000) => {
  try {
    return execFileSync("pwsh", ["-NoProfile", "-Command", cmd], { encoding: "utf8", timeout: ms, maxBuffer: 1 << 28 }).trim();
  } catch (e) {
    return `ERRO ${e.message} ${e.stdout ?? ""}`;
  }
};

// ---------- the window ----------

async function connect() {
  for (let i = 0; i < 60; i++) {
    try {
      const b = await puppeteer.connect({ browserURL: "http://127.0.0.1:9222", defaultViewport: null });
      const pages = await b.pages();
      const page = pages.find((p) => p.url().includes("tauri.localhost"));
      if (page) return page;
      console.log("páginas:", pages.map((p) => p.url()));
    } catch {}
    await sleep(1000);
  }
  throw new Error("a janela do Vektor não respondeu");
}
let page = await connect();
const problems = [];
function watch() {
  page.on("pageerror", (e) => problems.push(`pageerror ${e.message}`));
  page.on("console", (m) => ["error", "warn"].includes(m.type()) && problems.push(`console ${m.type()} ${m.text()}`));
  page.on("requestfailed", (r) => problems.push(`pedido falhado ${r.url()} ${r.failure()?.errorText}`));
}
watch();
const drain = (where) => {
  for (const p of problems.splice(0)) console.log(`!! ${where}: ${cut(p, 600)}`);
};

/** A command of the backend, exactly as the interface calls it. */
async function call(cmd, args = {}) {
  const t = Date.now();
  const r = await page.evaluate(
    (c, a) => window.__TAURI_INTERNALS__.invoke(c, a).then((v) => ({ ok: true, v: v ?? null }), (e) => ({ ok: false, e: String(e) })),
    cmd, args,
  );
  r.ms = Date.now() - t;
  if (!r.ok) console.log(`!! ${cmd} ${JSON.stringify(args)} -> ${r.e} (${r.ms} ms)`);
  return r;
}
const get = async (cmd, args) => (await call(cmd, args)).v;

async function photo(name) {
  const data = await page.screenshot({ type: "jpeg", quality: 50, encoding: "base64" });
  for (let i = 0; i * 4000 < data.length; i++) console.log(`IMG|${name}|${i}|${data.slice(i * 4000, (i + 1) * 4000)}`);
}
const text = () => page.evaluate(() => document.querySelector(".page")?.innerText ?? document.body.innerText);
async function open(label) {
  const ok = await page.evaluate((l) => {
    const b = [...document.querySelectorAll(".nav-item")].find((x) => x.innerText.trim() === l);
    b?.click();
    return Boolean(b);
  }, label);
  if (!ok) console.log(`!! não há ${label} no menu`);
  await sleep(2500);
}

// ---------- what Windows says ----------

const KEYS = [
  "HKLM\\SYSTEM\\CurrentControlSet\\Control",
  "HKLM\\SYSTEM\\CurrentControlSet\\Services",
  "HKLM\\SOFTWARE\\Policies",
  "HKLM\\SOFTWARE\\Microsoft\\Windows\\Dwm",
  "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Multimedia",
  "HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options",
  "HKCU\\Software",
  "HKCU\\Control Panel",
  "HKCU\\System",
];
function registry() {
  const all = new Map();
  KEYS.forEach((k, i) => {
    const f = `C:\\teste\\reg${i}.reg`;
    try {
      execFileSync("reg.exe", ["export", k, f, "/y"], { stdio: "ignore" });
    } catch {
      return;
    }
    let key = "";
    for (const line of readFileSync(f, "utf16le").replace(/\\\r\n\s*/g, "").split("\r\n")) {
      if (line.startsWith("[")) all.set((key = line.slice(1, -1)), "");
      else if (/^["@]/.test(line)) all.set(`${key} :: ${line.slice(0, line.indexOf("=", line.startsWith('"') ? line.indexOf('"', 1) : 0))}`, line.slice(line.indexOf("=", line.startsWith('"') ? line.indexOf('"', 1) : 0) + 1));
    }
  });
  return all;
}
const services = () => new Map(JSON.parse(pwsh("Get-CimInstance Win32_Service | Select-Object Name,StartMode,State,DelayedAutoStart | ConvertTo-Json -Compress")).map((s) => [s.Name, `${s.StartMode}${s.DelayedAutoStart ? " (atrasado)" : ""} ${s.State}`]));
const plans = () => pwsh("powercfg /list").split(/\r?\n/).filter((l) => l.includes("GUID"));
const snapshot = () => ({ reg: registry(), svc: services(), plans: plans() });
/** Noise: things Windows itself keeps writing. */
const NOISE = /EventLog|\\bam\\|\\W32Time|Notifications|\\Tcpip.*(Lease|T1|T2|Dhcp)|SharedAccess\\Epoch|\\WaaS|\\CloudStore|UserAssist|\\Bags|RecentDocs|FeatureUsage|SessionInfo|\\StartPage|\\Search\\|\\MuiCache|\\WBEM\\|DiagTrack|\\Diagnostics|\\Nsi\\|\\TPM\\|\\Edge\\|EdgeUpdate|EdgeWebView|\\Cryptography|\\hivelist|DeviceContainers|\\Lsa\\|rdyboost|\\Winmgmt|CurrentVersion\\\\Run ::/i;
function compare(a, b, label) {
  const out = [];
  const diff = (x, y, what) => {
    for (const [k, v] of y) if (!x.has(k)) out.push(`${what} + ${k} = ${cut(v, 90)}`);
      else if (x.get(k) !== v) out.push(`${what} ~ ${k}: ${cut(x.get(k), 90)} -> ${cut(v, 90)}`);
    for (const k of x.keys()) if (!y.has(k)) out.push(`${what} - ${k} (era ${cut(x.get(k), 90)})`);
  };
  diff(a.reg, b.reg, "reg");
  diff(a.svc, b.svc, "svc");
  if (a.plans.join() !== b.plans.join()) out.push(`planos ${a.plans.join(" | ")} -> ${b.plans.join(" | ")}`);
  const kept = out.filter((l) => !NOISE.test(l));
  console.log(`== ${label}: ${kept.length} diferenças (${out.length - kept.length} de ruído)`);
  kept.slice(0, 90).forEach((l) => console.log(`   ${l}`));
}

// ---------- the trials ----------

const GAME = "C:\\Jogos de teste\\Jogo Teste\\JogoTeste.exe";
mkdirSync("C:\\Jogos de teste\\Jogo Teste", { recursive: true });
copyFileSync("jogo.exe", GAME);
mkdirSync("C:\\Apps\\Discord", { recursive: true });
copyFileSync("jogo.exe", "C:\\Apps\\Discord\\Discord.exe");
const play = (...args) => spawn(GAME, args, { detached: true, stdio: "ignore" });

const trials = {
  async leituras() {
    for (const c of ["system_info", "live_stats", "list_background_apps", "cs2_detect", "cs2_recommended_launch_options", "memory_status", "nvidia_status",
      "session_status", "session_topology", "display_list", "vibrance_info", "bench_history", "fps_status", "fps_history", "diag_status", "diag_history",
      "diag_recent", "matches_status", "matches_history", "app_settings", "games_running_processes", "restore_point_last", "list_changes",
      "change_log", "startup_list", "dns_status", "dns_test", "update_check", "clean_scan"]) {
      const r = await call(c);
      if (r.ok) say(`${c} (${r.ms} ms)`, r.v, 1800);
    }
    const g = await call("games_list", { refresh: true });
    say(`games_list (${g.ms} ms)`, g.v);
    say("tweaks", (await get("list_tweaks")).map((t) => `${t.id}${t.available ? "" : ` (${t.reason})`}${t.applied ? " APLICADA" : ""}`), 4000);
    drain("leituras");
  },

  async paginas() {
    const labels = await page.evaluate(() => [...document.querySelectorAll(".nav-item")].map((x) => x.innerText.trim()));
    say("menu", labels);
    for (const l of labels) {
      await open(l);
      if (["Limpeza", "Rede"].includes(l)) await sleep(4000);
      console.log(`---- ${l}\n${cut(await text(), 1500)}`);
      await photo(l);
      drain(l);
    }
  },

  async otimizacoes() {
    const before = snapshot();
    const list = (await get("list_tweaks")).filter((t) => t.available && !t.applied);
    for (const t of list) {
      const r = await call("apply_tweak", { id: t.id });
      if (r.ok && !r.v.applied) console.log(`!! ${t.id} não ficou aplicada`);
      if (r.ms > 5000) console.log(`   ${t.id} demorou ${r.ms} ms`);
    }
    const mid = snapshot();
    compare(before, mid, "com tudo aplicado");
    say("list_changes", await get("list_changes"), 4000);
    await open("Otimizações");
    await photo("otimizacoes-aplicadas");
    for (const t of list) {
      const r = await call("revert_tweak", { id: t.id });
      if (r.ok && r.v.applied) console.log(`!! ${t.id} continua aplicada`);
      if (r.ms > 5000) console.log(`   ${t.id} demorou ${r.ms} ms a reverter`);
    }
    const after = snapshot();
    compare(before, after, "depois de reverter uma a uma");
    for (const t of list) await call("apply_tweak", { id: t.id });
    const all = await call("revert_all");
    console.log(`revert_all ${all.ok ? "ok" : all.e} em ${all.ms} ms; ficou: ${JSON.stringify(await get("list_changes"))}`);
    compare(before, snapshot(), "depois de reverter tudo");
    drain("otimizacoes");
  },

  async memoria() {
    say("instalar", await call("memory_install_service"));
    await sleep(8000);
    say("estado", await get("memory_status"));
    say("purgar", await call("memory_purge_now"));
    const st = await get("memory_status");
    say("regras", await call("memory_set_config", { config: { ...st.config, enabled: true, standbyThresholdMb: 64, freeThresholdMb: st.totalMb, intervalSec: 2 } }));
    await sleep(9000);
    say("a purgar sempre", await get("memory_status"));
    await open("Memória");
    await photo("memoria-ligada");
    console.log(cut(await text(), 1200));
    say("remover", await call("memory_uninstall_service"));
    drain("memoria");
  },

  async arranque() {
    pwsh("New-ItemProperty -Path 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Run' -Name 'Programa de teste' -Value 'C:\\Windows\\notepad.exe' -Force");
    const id = (await get("startup_list")).find((e) => e.name === "Programa de teste")?.id;
    const flag = () => pwsh("(Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run' -ErrorAction SilentlyContinue).'Programa de teste' -join ' '");
    for (const on of [false, true, false]) {
      const e = (await get("startup_set_enabled", { id, enabled: on }))?.find((x) => x.id === id);
      console.log(`${id} pedido ${on}: enabled=${e?.enabled} changedByVektor=${e?.changedByVektor} flag=${flag()}`);
    }
    const c = (await get("list_changes")).find((x) => x.title.includes("Programa de teste"));
    say("alteração", c ?? "nenhuma");
    if (c) await call("revert_change", { id: c.id });
    console.log(`depois de reverter: ${JSON.stringify((await get("startup_list")).find((x) => x.id === id))} flag=${flag()}`);
    drain("arranque");
  },

  async jogos() {
    const g = await call("games_add", { exe: GAME, name: "Jogo de teste" });
    say("games_add", g);
    const id = g.v?.id;
    say("games_optimize on", await call("games_optimize", { id, on: true }));
    console.log(pwsh(`reg query 'HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\JogoTeste.exe' /s; reg query HKCU\\Software\\Microsoft\\DirectX\\UserGpuPreferences; reg query 'HKCU\\Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers'`));
    play("4", "exit");
    await sleep(2000);
    console.log(`prioridade do jogo: ${pwsh("(Get-Process JogoTeste).PriorityClass")}`);
    say("a correr", (await get("games_list", { refresh: false })).map((x) => `${x.name} ${x.running}`));
    await sleep(4000);
    await open("Jogos");
    await photo("jogos-com-um");
    say("games_optimize off", await call("games_optimize", { id, on: false }));
    console.log(pwsh(`reg query 'HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Image File Execution Options\\JogoTeste.exe' /s; reg query HKCU\\Software\\Microsoft\\DirectX\\UserGpuPreferences; reg query 'HKCU\\Software\\Microsoft\\Windows NT\\CurrentVersion\\AppCompatFlags\\Layers'`));
    drain("jogos");
  },

  async modoJogo() {
    const [d] = await get("display_list");
    const other = d.modes.find((m) => m.width !== d.current.width && m.width >= 800) ?? d.modes[0];
    const st = await get("session_status");
    say("config de quem não tem o CS2", st.config);
    const config = {
      ...st.config, enabled: true, closeApps: ["discord.exe"], reopenApps: true, affinity: "auto", resolution: other, vibrance: 80,
      games: [{ exe: "jogoteste.exe", name: "Jogo de teste", display: true }],
    };
    say("session_set_config", (await get("session_set_config", { config }))?.config);
    spawn("C:\\Apps\\Discord\\Discord.exe", ["600", "exit", "window"], { detached: true, stdio: "ignore" });
    await sleep(1500);
    say("apps em segundo plano", await get("list_background_apps"));
    play("14", "exit");
    await sleep(6000);
    const s = await get("session_status");
    say("durante", { active: s.active, game: s.game, actions: s.actions });
    say("ecrã durante", { era: d.current, pedido: other, agora: (await get("display_list"))[0].current });
    console.log(`Discord aberto: ${pwsh("@(Get-Process Discord -ErrorAction SilentlyContinue).Count")}; afinidade ${pwsh("(Get-Process JogoTeste).ProcessorAffinity")}`);
    await open("Modo Jogo");
    await photo("modo-jogo-ativo");
    await sleep(9000);
    const e = await get("session_status");
    say("depois", { active: e.active, actions: e.actions });
    say("ecrã depois", (await get("display_list"))[0].current);
    await sleep(3000);
    console.log(`Discord aberto: ${pwsh("Get-CimInstance Win32_Process -Filter \"Name='Discord.exe'\" | ForEach-Object { \"$($_.ProcessId) pai $($_.ParentProcessId) $($_.CommandLine)\" }")}`);
    pwsh("Stop-Process -Name Discord -ErrorAction SilentlyContinue");
    drain("modoJogo");
  },

  /** Vektor dies with a game open and a recording running, and is opened again. */
  async morrer() {
    const [d] = await get("display_list");
    const st = await get("session_status");
    const other = d.modes.find((m) => m.width !== d.current.width && m.width >= 800) ?? d.modes[0];
    await get("session_set_config", { config: { ...st.config, enabled: true, closeApps: [], resolution: other, vibrance: null, games: [{ exe: "jogoteste.exe", name: "Jogo de teste", display: true }] } });
    await call("diag_start", { mode: "game" });
    play("110", "exit");
    await sleep(75000);
    say("antes de morrer", { sessao: (await get("session_status")).actions, diag: (await get("diag_status")).phase, ecra: (await get("display_list"))[0].current });
    pwsh("Stop-Process -Name vektor -Force");
    await sleep(2000);
    console.log(`sessões ETW que ficaram: ${pwsh("(logman query -ets | Select-String -SimpleMatch 'Vektor') -join ' | '")}`);
    console.log(pwsh("Get-ChildItem C:\\ProgramData\\Vektor -Recurse -File | ForEach-Object { \"$($_.FullName.Substring(22)) $($_.Length)\" }"));
    spawn(`${process.env.ProgramFiles}\\Vektor\\vektor.exe`, ["--minimized"], { detached: true, stdio: "ignore" });
    page = await connect();
    watch();
    await sleep(6000);
    say("ao voltar", { sessao: (await get("session_status")).actions, ativa: (await get("session_status")).active, diag: await get("diag_status"), ecra: (await get("display_list"))[0].current });
    console.log(`sessões ETW: ${pwsh("(logman query -ets | Select-String -SimpleMatch 'Vektor') -join ' | '") || "nenhuma"}`);
    console.log(`janela: ${pwsh("(Get-Process vektor).MainWindowHandle")}`);
    await sleep(35000);
    say("com o jogo fechado", { sessao: (await get("session_status")).actions, ecra: (await get("display_list"))[0].current });
    const h = await get("diag_history");
    say("diag_history", h);
    if (h[0]) {
      const r = await get("diag_report", { id: h[0].id });
      say("relatório interrompido", { ...r, samples: r.samples.length, drivers: r.drivers.length }, 5000);
    }
    drain("morrer");
  },

  async benchmark() {
    say("diag_start", await call("diag_start", { mode: "benchmark" }), 300);
    play("215", "exit");
    for (let i = 0; i < 80; i++) {
      await sleep(3000);
      const s = await get("diag_status");
      if (i % 12 === 0) say(`${i * 3} s`, { phase: s.phase, startsInS: s.startsInS, elapsedS: s.elapsedS, limitS: s.limitS, stutters: s.stutters }, 400);
      if (s.phase === "idle") break;
    }
    const r = await get("diag_report", { id: (await get("diag_status")).lastId });
    if (r) say("relatório", { outcome: r.outcome, durationS: r.durationS, frames: r.frames, findings: r.findings.map((f) => f.title) }, 1500);
    await open("Diagnóstico");
    await photo("benchmark");
    pwsh("Stop-Process -Name JogoTeste -Force -ErrorAction SilentlyContinue");
    drain("benchmark");
  },

  async diagnostico() {
    console.log(pwsh("reg query 'HKLM\\SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting'; reg query 'HKLM\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Error Reporting'; (Get-Service WerSvc).StartType"));
    await call("games_add", { exe: GAME, name: "Jogo de teste" });
    say("diag_start", await call("diag_start", { mode: "game" }));
    await sleep(1500);
    play("75", "crash");
    for (let i = 0; i < 60; i++) {
      await sleep(3000);
      const s = await get("diag_status");
      if (i % 5 === 0 || s.phase !== "recording") say(`${i * 3} s`, s, 900);
      if (i === 12) {
        say("fps_status", { ...(await get("fps_status")), graph: "…" });
        await open("Diagnóstico");
        await photo("diagnostico-a-gravar");
      }
      if (s.phase === "idle") break;
    }
    const id = (await get("diag_status")).lastId;
    const r = await get("diag_report", { id });
    if (r) {
      say("relatório", { ...r, samples: r.samples.length }, 9000);
      say("amostras", [r.samples[0], r.samples[Math.floor(r.samples.length / 2)], r.samples.at(-1)], 3000);
    }
    await open("Diagnóstico");
    await photo("diagnostico-crash");
    console.log(cut(await text(), 3000));
    say("diag_recent", await get("diag_recent"));
    drain("diagnostico");
  },

  async latencia() {
    say("diag_start", await call("diag_start", { mode: "latency" }), 300);
    for (let i = 0; i < 40; i++) {
      await sleep(3000);
      if ((await get("diag_status")).phase === "idle") break;
    }
    const r = await get("diag_report", { id: (await get("diag_status")).lastId });
    if (r) say("relatório", { ...r, samples: r.samples.length }, 7000);
    await open("Diagnóstico");
    await photo("latencia");
    drain("latencia");
  },

  async limpeza() {
    const t = await get("clean_scan");
    const ids = t.filter((x) => x.available).map((x) => x.id);
    say("antes", t.map((x) => `${x.id} ${x.available ? `${(x.sizeBytes / 1e6).toFixed(1)} MB, ${x.files}` : "indisponível"}`));
    say("clean_run", await call("clean_run", { ids }), 3000);
    say("depois", (await get("clean_scan")).map((x) => `${x.id} ${(x.sizeBytes / 1e6).toFixed(1)} MB, ${x.files}`));
    drain("limpeza");
  },

  async cs2() {
    // A Steam with CS2 in it, as files.
    const steam = "C:\\Steam falsa", bin = `${steam}\\steamapps\\common\\Counter-Strike Global Offensive\\game\\bin\\win64`;
    const cfg = `${steam}\\userdata\\1234567\\730\\local\\cfg`;
    for (const d of [bin, cfg, `${steam}\\config`, `${steam}\\userdata\\1234567\\config`, `${steam}\\steamapps\\common\\Counter-Strike Global Offensive\\game\\csgo\\cfg`]) mkdirSync(d, { recursive: true });
    copyFileSync("jogo.exe", `${bin}\\cs2.exe`);
    copyFileSync("jogo.exe", `${steam}\\steam.exe`);
    const p = steam.replaceAll("\\", "\\\\");
    writeFileSync(`${steam}\\steamapps\\libraryfolders.vdf`, `"libraryfolders"\n{\n\t"0"\n\t{\n\t\t"path"\t\t"${p}"\n\t\t"apps"\n\t\t{\n\t\t\t"730"\t\t"1"\n\t\t}\n\t}\n}\n`);
    writeFileSync(`${steam}\\steamapps\\appmanifest_730.acf`, `"AppState"\n{\n\t"appid"\t\t"730"\n\t"name"\t\t"Counter-Strike 2"\n\t"StateFlags"\t\t"4"\n\t"installdir"\t\t"Counter-Strike Global Offensive"\n\t"buildid"\t\t"20481234"\n}\n`);
    writeFileSync(`${steam}\\config\\loginusers.vdf`, `"users"\n{\n\t"76561197961500295"\n\t{\n\t\t"AccountName"\t\t"teste"\n\t\t"PersonaName"\t\t"João Teste"\n\t\t"MostRecent"\t\t"1"\n\t}\n}\n`);
    writeFileSync(`${steam}\\userdata\\1234567\\config\\localconfig.vdf`, `"UserLocalConfigStore"\n{\n\t"Software"\n\t{\n\t\t"Valve"\n\t\t{\n\t\t\t"Steam"\n\t\t\t{\n\t\t\t\t"apps"\n\t\t\t\t{\n\t\t\t\t\t"730"\n\t\t\t\t\t{\n\t\t\t\t\t\t"LaunchOptions"\t\t"-novid"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n`);
    writeFileSync(`${cfg}\\cs2_video.txt`, `"video.cfg"\n{\n\t"Version"\t\t"15"\n\t"setting.defaultres"\t\t"1920"\n\t"setting.defaultresheight"\t\t"1080"\n\t"setting.msaa_samples"\t\t"4"\n}\n`);
    pwsh(`New-Item -Force 'HKCU:\\Software\\Valve\\Steam' | Out-Null; Set-ItemProperty 'HKCU:\\Software\\Valve\\Steam' SteamPath 'c:/steam falsa'; Set-ItemProperty 'HKCU:\\Software\\Valve\\Steam' SteamExe 'c:/steam falsa/steam.exe'; New-Item -Force 'HKLM:\\SOFTWARE\\WOW6432Node\\Valve\\Steam' | Out-Null; Set-ItemProperty 'HKLM:\\SOFTWARE\\WOW6432Node\\Valve\\Steam' InstallPath '${steam}'`);
    const files = () => pwsh(`Get-ChildItem -Recurse -File '${steam}' -Include *.cfg,*.txt,*.vdf | ForEach-Object { "$($_.FullName.Substring(${steam.length})) $($_.Length) $((Get-FileHash $_.FullName -Algorithm MD5).Hash.Substring(0,8))" }`);
    const before = files();
    const d = await get("cs2_detect");
    say("cs2_detect", d);
    say("games_list", (await get("games_list", { refresh: true })).map((g) => `${g.id} ${g.name} ${g.exe}`));
    say("tweaks do CS2", (await get("list_tweaks")).filter((t) => t.id.startsWith("cs2")).map((t) => `${t.id} ${t.available}`));
    await open("Jogos");
    console.log(cut(await text(), 900));
    await photo("jogos-com-cs2");
    const opened = await page.evaluate(() => { const b = [...document.querySelectorAll("button, a")].find((x) => x.innerText.includes("Configs, benchmark")); b?.click(); return Boolean(b); });
    await sleep(2500);
    console.log(`página do CS2 aberta pelo cartão: ${opened}`);
    await photo("cs2");
    const presets = await get("cs2_presets");
    const a = d?.users?.[0]?.accountId ?? 1234567;
    say("cs2_apply_config", await call("cs2_apply_config", { accountId: a, config: { ...presets[0].config, reloadKey: "F5" } }));
    say("lido de volta", await get("cs2_read_config", { accountId: a }), 1500);
    console.log(`ficheiros antes:\n${before}\ndepois:\n${files()}`);
    const proc = () => pwsh("Get-CimInstance Win32_Process -Filter \"Name='steam.exe'\" | ForEach-Object { \"$($_.ProcessId) pai $($_.ParentProcessId) prioridade $($_.Priority) $($_.CommandLine)\" }");
    say("cs2_launch", await call("cs2_launch", { args: ["-novid", "+exec vektor"] }));
    await sleep(1500);
    console.log(`Steam: ${proc()}`);
    say("cs2_benchmark_start", await call("cs2_benchmark_start"));
    say("cs2_benchmark_poll", await call("cs2_benchmark_poll"));
    pwsh("Stop-Process -Name steam -Force -ErrorAction SilentlyContinue");
    for (const id of ["cs2-high-priority", "cs2-gpu-high-performance", "cs2-fso-off"]) await call("apply_tweak", { id });
    say("list_changes", await get("list_changes"));
    say("matches_install", await call("matches_install"));
    say("matches_uninstall", await call("matches_uninstall"));
    await call("revert_all");
    say("ficou", await get("list_changes"));
    console.log(`ficheiros no fim:\n${files()}`);
    drain("cs2");
  },

  async restauro() {
    say("restore_point_create(false)", await call("restore_point_create", { enableProtection: false }));
    say("restore_point_create(true)", await call("restore_point_create", { enableProtection: true }));
    say("restore_point_last", await call("restore_point_last"));
  },

  async suporte() {
    const f = await get("export_diagnostics");
    say("export_diagnostics", f ?? "nada");
    if (f) console.log(pwsh(`Expand-Archive -Force '${f}' C:\\teste\\zip; Get-ChildItem -Recurse -File C:\\teste\\zip | ForEach-Object { "$($_.FullName.Substring(12)) $($_.Length)" }; Get-ChildItem C:\\teste\\zip -File | ForEach-Object { "--- $($_.Name)"; (Get-Content $_.FullName -Raw).Substring(0, [Math]::Min(500, (Get-Item $_.FullName).Length)) }`));
  },

  async definicoes() {
    const s = await get("app_settings");
    say("ligar", await call("app_set_settings", { settings: { ...s, autostart: true, startMinimized: true } }));
    console.log(pwsh("schtasks /Query /TN Vektor /V /FO LIST | Select-String 'Status|Run As|Power|Stop Task|Schedule Type|Task To Run|Next'"));
    say("desligar", await call("app_set_settings", { settings: { ...s, autostart: false } }));
    console.log(`tarefa: ${pwsh("(schtasks /Query /TN Vektor 2>&1) -join ' '")}`);
    drain("definicoes");
  },

  async dns() {
    const nic = () => pwsh("Get-DnsClientServerAddress | Where-Object ServerAddresses | ForEach-Object { \"$($_.InterfaceAlias) $($_.AddressFamily) $($_.ServerAddresses -join ',')\" }");
    const before = snapshot();
    console.log(`antes: ${nic()}`);
    say("dns_apply", await call("dns_apply", { provider: "cloudflare" }));
    console.log(`com a Cloudflare: ${nic()}\n${pwsh("Resolve-DnsName github.com -Type A -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty IPAddress")}`);
    say("dns_revert", await call("dns_revert"));
    console.log(`depois: ${nic()}`);
    compare(before, snapshot(), "DNS depois de reverter");
  },

  /** Closing with a game open must put everything back. Last: it ends the app. */
  async fechar() {
    const count = () => pwsh("@(Get-Process vektor -ErrorAction SilentlyContinue).Count");
    const second = spawn(`${process.env.ProgramFiles}\\Vektor\\vektor.exe`, [], { stdio: "ignore" });
    const code = await Promise.race([new Promise((r) => second.on("exit", r)), sleep(10000).then(() => "não fechou")]);
    console.log(`segunda cópia: saída ${code}; abertas ${count()}`);
    const s = await get("app_settings");
    await call("app_set_settings", { settings: { ...s, closeToTray: false } });
    const [d] = await get("display_list");
    const st = await get("session_status");
    const other = d.modes.find((m) => m.width !== d.current.width && m.width >= 800) ?? d.modes[0];
    await get("session_set_config", { config: { ...st.config, enabled: true, closeApps: [], resolution: other, games: [{ exe: "jogoteste.exe", name: "Jogo de teste", display: true }] } });
    await call("fps_set_auto", { auto: true });
    play("40", "exit");
    await sleep(7000);
    say("ecrã com o jogo aberto", (await get("display_list"))[0].current);
    say("sessões ETW", pwsh("logman query -ets | Select-String -SimpleMatch 'Vektor'"));
    await call("plugin:window|close", {}).catch(() => {});
    await sleep(6000);
    console.log(`Vektor aberto: ${count()}; sessões ETW: ${pwsh("logman query -ets | Select-String -SimpleMatch 'Vektor'") || "nenhuma"}`);
    console.log(`ecrã: ${pwsh("Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.ToString()")} (era ${d.current.width}x${d.current.height})`);
    console.log(pwsh("Get-Content C:\\ProgramData\\Vektor\\journal.json"));
  },
};

for (const [name, run] of Object.entries(trials)) {
  if (only.length && !only.includes(name)) continue;
  console.log(`\n######## ${name} ${new Date().toISOString().slice(11, 19)}`);
  try {
    await run();
  } catch (e) {
    console.log(`!! ${name} parou: ${e.stack}`);
  }
}
rmSync("C:\\teste\\zip", { recursive: true, force: true });
process.exit(0);
