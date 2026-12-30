//! The state of the PC during the recording: heat, memory, drivers, USB and
//! hardware errors, whether or not the game suffered from them.

use super::{Severity::*, count, crash::MORE_MEMORY, finding, ms, num, percent, stutter};
use crate::diag::events::IncidentKind;
use crate::diag::knowledge::{self, Area};
use crate::diag::report::{Capture, Confidence::*, Driver, Finding, Mode, Page, Sample, peak};
use crate::diag::usb;

/// A single call this long is worth mentioning...
const LONG_MS: f64 = 2.0;
/// ...and with this many calls over 1 ms per minute it is a habit, not an accident.
const OFTEN_PER_MIN: f64 = 1.0;
/// % of a core a driver may use without anyone caring.
const HEAVY_LOAD: f64 = 10.0;
/// USB interrupts per second that only a mouse or keyboard above 1000 Hz reaches.
const FAST_USB: f64 = 6000.0;

pub fn findings(c: &Capture, earlier: &[Finding]) -> Vec<Finding> {
    let mut out = Vec::new();
    out.extend(hardware_errors(c));
    out.extend(disk_errors(c));
    if c.mode != Mode::Latency {
        out.extend(gpu_heat(c));
        out.extend(cpu_heat(c));
        out.extend(slow_cpu(c));
        out.extend(memory(c, earlier));
        out.extend(video_memory(c, earlier));
    }
    out.extend(usb_devices(c));
    out.extend(drivers(c, earlier));
    out
}

fn total(c: &Capture, kind: IncidentKind) -> u64 {
    c.incidents.iter().filter(|i| i.kind == kind).map(|i| u64::from(i.count)).sum()
}

fn hardware_errors(c: &Capture) -> Option<Finding> {
    let (bad, fixed) = (total(c, IncidentKind::Hardware), total(c, IncidentKind::HardwareCorrected));
    if bad > 0 {
        let detail = format!("O Windows recebeu {} do próprio hardware (WHEA). Vêm do processador, da RAM ou das ligações PCIe.", count(bad, "erro", "erros"));
        return Some(finding("hardware-errors", Critical, High, "O hardware comunicou erros", detail, Area::Cpu));
    }
    (fixed > 0).then(|| Finding {
        actions: vec![
            "Se usas um cabo riser na gráfica, testa sem ele.".into(),
            "Na BIOS, baixa a velocidade PCIe da gráfica um nível (por exemplo de Gen 4 para Gen 3) e vê se param.".into(),
            "Tira overclock, undervolt e XMP/EXPO e repete o teste.".into(),
        ],
        ..finding(
            "hardware-corrected",
            Warning,
            Medium,
            "Há erros de hardware a serem corrigidos",
            format!("O Windows registou {} (WHEA). O PC corrigiu-os sozinho, mas podem causar engasgos e mostram uma ligação ou um overclock no limite.", count(fixed, "erro corrigido", "erros corrigidos")),
            Area::Cpu,
        )
    })
}

fn disk_errors(c: &Capture) -> Option<Finding> {
    let n = total(c, IncidentKind::Disk);
    (n > 0).then(|| {
        let detail = format!("O Windows registou {} de disco durante o teste.", count(n, "erro", "erros"));
        finding("disk-errors", Critical, High, "Um disco está a dar erros", detail, Area::Storage)
    })
}

// ---------- heat ----------

/// Share of the readings that pass the test.
fn share(c: &Capture, reading: impl Fn(&Sample) -> Option<bool>) -> f64 {
    let v: Vec<bool> = c.samples.iter().filter_map(reading).collect();
    if v.len() < 10 { 0.0 } else { v.iter().filter(|x| **x).count() as f64 / v.len() as f64 }
}

const COOLER_GPU: [&str; 3] = [
    "Limpa o pó da gráfica e das ventoinhas da caixa e garante que o ar circula.",
    "Sobe a curva das ventoinhas da gráfica no MSI Afterburner ou no software da marca.",
    "Se a gráfica já tem uns anos, troca a pasta térmica e os pads.",
];

fn gpu_heat(c: &Capture) -> Option<Finding> {
    let hot = share(c, |s| s.gpu_hot);
    let temp = peak(&c.samples, |s| s.gpu_temp);
    let hotspot = peak(&c.samples, |s| s.gpu_hotspot);
    let build = |confidence, detail: String| Finding {
        actions: COOLER_GPU.map(String::from).to_vec(),
        ..finding("gpu-heat", Warning, confidence, "A gráfica está quente demais", detail, Area::Gpu)
    };
    if hot >= 0.05 {
        let reached = temp.map(|t| format!(" Chegou aos {} °C.", num(f64::from(t)))).unwrap_or_default();
        return Some(build(High, format!("O driver diz que ela teve de abrandar por calor em {} do tempo.{reached}", percent(hot))));
    }
    if temp.is_some_and(|t| t >= 90.0) || hotspot.is_some_and(|t| t >= 108.0) {
        let spot = hotspot.map(|t| format!(" e {} °C no ponto mais quente", num(f64::from(t)))).unwrap_or_default();
        return Some(build(Medium, format!("Chegou aos {} °C{spot}.", num(f64::from(temp.unwrap_or(0.0))))));
    }
    None
}

/// Close to where the processor starts to slow itself down.
fn cpu_limit(name: &str) -> (f32, &'static str) {
    if name.to_uppercase().contains("INTEL") { (97.0, "100 °C") } else { (89.0, "89 a 95 °C, conforme o modelo") }
}

fn cpu_heat(c: &Capture) -> Option<Finding> {
    let (limit, max) = cpu_limit(&c.pc.cpu);
    let hot = share(c, |s| s.cpu_temp.map(|t| t >= limit));
    if hot < 0.05 {
        return None;
    }
    let temp = peak(&c.samples, |s| s.cpu_temp).unwrap_or(limit);
    Some(Finding {
        actions: vec![
            "Confirma que o cooler está bem apertado e que a ventoinha ou a bomba trabalha.".into(),
            "Limpa o pó e troca a pasta térmica.".into(),
            "Nos Ryzen, um undervolt com o Curve Optimizer baixa vários graus sem perder FPS.".into(),
        ],
        ..finding(
            "cpu-heat",
            Warning,
            Medium,
            "O processador está quente demais",
            format!("Chegou aos {} °C e passou {} do tempo perto do limite, que é {max}. A partir daí abranda para se proteger.", num(f64::from(temp)), percent(hot)),
            Area::Cpu,
        )
    })
}

fn slow_cpu(c: &Capture) -> Option<Finding> {
    let limited = total(c, IncidentKind::CpuLimited) > 0;
    // Only while working: an idle processor is slow on purpose.
    let slow = share(c, |s| s.cpu_core.is_some_and(|v| v >= 80.0).then_some(s.cpu_speed? < 95.0));
    if !limited && slow < 0.1 {
        return None;
    }
    let mut seen = Vec::new();
    if slow >= 0.1 {
        seen.push(format!("em {} do tempo em que esteve ocupado, trabalhou abaixo da velocidade de base", percent(slow)));
    }
    if limited {
        seen.push("o Windows registou que a placa-mãe lhe limitou a velocidade".into());
    }
    let detail = seen.join(" e ");
    let detail = format!("{}{}.", detail[..1].to_uppercase(), &detail[1..]);
    Some(Finding {
        actions: vec![
            "Usa um plano de energia de alto desempenho e, num portátil, joga sempre com o carregador ligado.".into(),
            "Vê a temperatura do processador: o calor é a causa mais comum.".into(),
            "Atualiza a BIOS e repõe as definições de origem.".into(),
        ],
        page: Some(Page::Optimize),
        ..finding("cpu-slow", Warning, if limited { High } else { Medium }, "O processador está a trabalhar mais devagar do que devia", detail, Area::Power)
    })
}

// ---------- memory ----------

fn already(earlier: &[Finding], id: &str) -> bool {
    earlier.iter().any(|f| f.id == id)
}

fn memory(c: &Capture, earlier: &[Finding]) -> Option<Finding> {
    if already(earlier, "paging-stutter") || already(earlier, "out-of-memory") {
        return None;
    }
    let low = share(c, |s| s.ram_free_mb.map(|v| v < 800.0));
    let commit = peak(&c.samples, |s| s.commit).filter(|v| *v >= 92.0);
    if low < 0.1 && commit.is_none() && total(c, IncidentKind::LowMemory) == 0 {
        return None;
    }
    let least = c.samples.iter().filter_map(|s| s.ram_free_mb).min_by(f32::total_cmp).unwrap_or(0.0);
    let promised = commit.map(|v| format!(" A RAM e o ficheiro de paginação juntos chegaram a {}%.", num(f64::from(v)))).unwrap_or_default();
    Some(Finding {
        actions: MORE_MEMORY.map(String::from).to_vec(),
        page: Some(Page::Memory),
        ..finding(
            "low-memory",
            Warning,
            Medium,
            "A RAM está no limite",
            format!("Dos {} GB, chegaram a sobrar só {} MB.{promised}", num(c.pc.ram_gb), num(f64::from(least))),
            Area::Memory,
        )
    })
}

fn video_memory(c: &Capture, earlier: &[Finding]) -> Option<Finding> {
    let full = share(c, |s| s.vram.map(|v| v >= 97.0));
    if full < 0.3 || already(earlier, "vram-stutter") {
        return None;
    }
    Some(Finding {
        actions: stutter::LESS_VRAM.map(String::from).to_vec(),
        ..finding(
            "vram-full",
            Warning,
            Medium,
            "A memória da gráfica está cheia",
            format!("Esteve acima de 97% em {} do tempo. O que não cabe vai para a RAM, que é muito mais lenta.", percent(full)),
            Area::Gpu,
        )
    })
}

// ---------- USB and drivers ----------

fn usb_devices(c: &Capture) -> Option<Finding> {
    // Wheels and controllers restart by themselves when a game opens or closes.
    let during = |t: f32| c.mode == Mode::Latency || (t > 60.0 && f64::from(t) < c.duration_s - 30.0);
    let events: Vec<_> = c.usb.iter().filter(|e| during(e.t)).cloned().collect();
    // Something that left for good was unplugged by its owner.
    let drops: Vec<_> = usb::drops(&events).into_iter().filter(|d| d.returned || d.count >= 2).collect();
    let together = usb::hub_drop(&events);
    let controller = total(c, IncidentKind::Usb) > 0;
    if drops.is_empty() && !together && !controller {
        return None;
    }
    let mut detail = Vec::new();
    if !drops.is_empty() {
        let names: Vec<String> = drops.iter().take(4).map(|d| format!("{} ({})", d.name, count(u64::from(d.count), "vez", "vezes"))).collect();
        detail.push(format!("Desligaram-se e voltaram durante o teste: {}.", names.join(", ")));
    }
    if together {
        detail.push("Vários saíram ao mesmo tempo, por isso o problema está no que têm em comum: o hub, o cabo ou a alimentação dele.".into());
    }
    if controller {
        detail.push("O Windows registou um erro no controlador USB.".into());
    }
    Some(Finding {
        actions: vec![
            "Liga o volante, a base ou o headset diretamente à placa-mãe, noutra porta.".into(),
            "Se precisas de um hub, usa um com alimentação própria.".into(),
            "Troca o cabo do aparelho e atualiza o firmware dele.".into(),
            "Desliga a suspensão seletiva de USB no plano de energia.".into(),
        ],
        ..finding(
            "usb-drops",
            Warning,
            High,
            if together { "Vários aparelhos USB foram abaixo juntos" } else { "Há aparelhos USB a desligar-se" },
            detail.join(" "),
            Area::Usb,
        )
    })
}

fn is_usb(d: &Driver) -> bool {
    knowledge::driver(&d.name).0 == Area::Usb
}

fn drivers(c: &Capture, earlier: &[Finding]) -> Vec<Finding> {
    let minutes = (c.duration_s / 60.0).max(0.5);
    let mut out = Vec::new();
    let isr = |d: &Driver| d.isr as f64 / c.duration_s.max(1.0);
    let fast = c.drivers.iter().filter(|d| is_usb(d)).max_by(|a, b| a.isr.cmp(&b.isr)).filter(|d| isr(d) >= FAST_USB);
    if let Some(d) = fast {
        let per_s = (isr(d) / 100.0).round() * 100.0;
        out.push(Finding {
            actions: vec![
                "Baixa a taxa do rato para 1000 Hz no software dele. É a causa mais comum.".into(),
                "Se tens um teclado de 8000 Hz, baixa-o também.".into(),
                "Repete o teste sem mexer no rato e compara: se o número cair, é ele.".into(),
            ],
            ..finding(
                "usb-polling",
                if d.load >= HEAVY_LOAD { Warning } else { Info },
                High,
                "Um aparelho USB interrompe o processador sem parar",
                format!(
                    "São cerca de {} interrupções por segundo, que ocupam {}% de um núcleo. Um rato a 1000 Hz faz perto de 1000; tantas assim costumam ser de um rato ou teclado a 4000 ou 8000 Hz.",
                    thousands(per_s),
                    num(d.load)
                ),
                Area::Usb,
            )
        });
    }
    let slow = c.drivers.iter().filter(|d| d.max_ms >= LONG_MS && !stutter::blamed(d, earlier));
    let worst = |d: &&Driver| f64::from(d.over_1ms) / minutes >= OFTEN_PER_MIN;
    let (often, rare): (Vec<&Driver>, Vec<&Driver>) = slow.partition(worst);
    for d in often.iter().take(3) {
        out.push(finding(
            &format!("driver-slow-{}", d.name),
            Warning,
            if d.max_ms >= 4.0 { High } else { Medium },
            format!("Driver lento: {}", d.label),
            format!("{} bloqueou um núcleo do processador durante {} no pior caso. Passou de 1 ms em {}.", d.name, ms(d.max_ms), count(u64::from(d.over_1ms), "ocasião", "ocasiões")),
            knowledge::driver(&d.name).0,
        ));
    }
    if often.is_empty() && !rare.is_empty() {
        let names: Vec<String> = rare.iter().take(3).map(|d| format!("{} ({})", d.name, ms(d.max_ms))).collect();
        out.push(Finding {
            actions: Vec::new(),
            ..finding(
                "driver-rare",
                Info,
                Medium,
                "Houve atrasos raros em drivers",
                format!("{}. Aconteceu menos de uma vez por minuto, o que num jogo não se nota.", names.join(", ")),
                Area::Driver,
            )
        });
    }
    let heavy = c.drivers.iter().filter(|d| d.load >= HEAVY_LOAD && fast.is_none_or(|f| f.name != d.name));
    for d in heavy.take(2).filter(|d| !out.iter().any(|f| f.id.ends_with(&d.name)) && !stutter::blamed(d, earlier)).collect::<Vec<_>>() {
        out.push(finding(
            &format!("driver-heavy-{}", d.name),
            Warning,
            Medium,
            format!("Driver a gastar muito processador: {}", d.label),
            format!("{} ocupou {}% de um núcleo durante todo o teste.", d.name, num(d.load)),
            knowledge::driver(&d.name).0,
        ));
    }
    out
}

/// "17 500"
fn thousands(v: f64) -> String {
    let n = v.round() as u64;
    if n < 1000 { n.to_string() } else { format!("{} {:03}", n / 1000, n % 1000) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::analysis::analyse;
    use crate::diag::events::Incident;
    use crate::diag::report::tests::capture;
    use crate::diag::usb::UsbEvent;

    fn with(f: impl Fn(usize, &mut Sample)) -> Capture {
        let mut c = capture(Mode::Game);
        c.samples = (0..600)
            .map(|i| {
                let mut s = Sample { t: i as f32, focused: true, ..Default::default() };
                f(i, &mut s);
                s
            })
            .collect();
        c
    }

    fn ids(c: &Capture) -> Vec<String> {
        findings(c, &[]).into_iter().map(|f| f.id).collect()
    }

    fn driver(name: &str, seconds: f64, isr: u64, max_ms: f64, total_ms: f64, over_1ms: u32) -> Driver {
        let label = knowledge::driver(name).1.unwrap_or(name).to_string();
        Driver { name: name.into(), label, isr, dpc: 1000, max_ms, load: total_ms / seconds / 10.0, over_1ms, stutters: 0 }
    }

    #[test]
    fn heat() {
        let c = with(|i, s| {
            s.gpu_temp = Some(84.0);
            s.gpu_hot = Some(i % 5 == 0);
        });
        let f = findings(&c, &[]);
        assert_eq!((f[0].id.as_str(), f[0].confidence), ("gpu-heat", High));
        assert_eq!(f[0].detail, "O driver diz que ela teve de abrandar por calor em 20% do tempo. Chegou aos 84 °C.");
        assert!(ids(&with(|_, s| (s.gpu_temp, s.gpu_hot) = (Some(83.0), Some(false)))).is_empty());
        assert_eq!(ids(&with(|_, s| s.gpu_temp = Some(93.0))), ["gpu-heat"]);
        assert_eq!(ids(&with(|_, s| s.cpu_temp = Some(91.0))), ["cpu-heat"]); // Ryzen
        let mut intel = with(|_, s| s.cpu_temp = Some(91.0));
        intel.pc.cpu = "12th Gen Intel(R) Core(TM) i7-12700K".into();
        assert!(ids(&intel).is_empty());
    }

    #[test]
    fn a_slow_processor_only_counts_while_busy() {
        assert!(ids(&with(|_, s| (s.cpu_speed, s.cpu_core) = (Some(60.0), Some(20.0)))).is_empty());
        let f = findings(&with(|_, s| (s.cpu_speed, s.cpu_core) = (Some(60.0), Some(95.0))), &[]);
        assert_eq!(f[0].id, "cpu-slow");
        assert_eq!(f[0].detail, "Em 100% do tempo em que esteve ocupado, trabalhou abaixo da velocidade de base.");
    }

    #[test]
    fn memory_at_its_limit() {
        let c = with(|_, s| (s.ram_free_mb, s.commit, s.vram) = (Some(420.0), Some(94.0), Some(99.0)));
        assert_eq!(ids(&c), ["low-memory", "vram-full"]);
        let f = findings(&c, &[]);
        assert_eq!(f[0].detail, "Dos 32 GB, chegaram a sobrar só 420 MB. A RAM e o ficheiro de paginação juntos chegaram a 94%.");
        let mut fine = with(|_, s| (s.ram_free_mb, s.commit, s.vram) = (Some(9000.0), Some(60.0), Some(80.0)));
        assert!(ids(&fine).is_empty());
        // Windows itself complained, even if no reading caught it.
        fine.incidents = vec![Incident { time: 0.0, kind: IncidentKind::LowMemory, title: String::new(), detail: String::new(), app: None, module: None, code: None, count: 1 }];
        assert_eq!(ids(&fine), ["low-memory"]);
    }

    #[test]
    fn usb_devices_that_come_and_go() {
        let e = |t: f32, name: &str, connected| UsbEvent { t, name: name.into(), connected };
        let mut c = capture(Mode::Game);
        c.usb = vec![e(310.0, "MOZA R9 Base", false), e(311.0, "MOZA R9 Base", true)];
        let f = findings(&c, &[]);
        assert_eq!(f[0].title, "Há aparelhos USB a desligar-se");
        assert!(f[0].detail.contains("MOZA R9 Base (1 vez)"), "{}", f[0].detail);
        // The wheel restarts when the game takes hold of it, and when it lets go.
        c.usb = [8.0, 590.0].iter().flat_map(|t| [e(*t, "MOZA R9 Base", false), e(t + 1.0, "MOZA R9 Base", true)]).collect();
        assert!(ids(&c).is_empty());
        // Unplugged on purpose.
        c.usb = vec![e(310.0, "Pen USB", false)];
        assert!(ids(&c).is_empty());
        c.usb = ["Volante", "Pedais", "Manete"].map(|n| e(310.0, n, false)).to_vec();
        assert_eq!(findings(&c, &[])[0].title, "Vários aparelhos USB foram abaixo juntos");
    }

    #[test]
    fn errors_in_the_event_log() {
        let i = |kind, count| Incident { time: 0.0, kind, title: String::new(), detail: String::new(), app: None, module: None, code: None, count };
        let mut c = capture(Mode::Latency);
        c.incidents = vec![i(IncidentKind::HardwareCorrected, 14), i(IncidentKind::Disk, 2)];
        assert_eq!(ids(&c), ["hardware-corrected", "disk-errors"]);
        c.incidents.push(i(IncidentKind::Hardware, 1));
        assert_eq!(ids(&c), ["hardware-errors", "disk-errors"]);
    }

    /// LatencyMon readings of a real PC over 1 h 11 min: a few rare spikes.
    #[test]
    fn real_pc_with_rare_spikes() {
        let s = 4293.0;
        let mut c = capture(Mode::Latency);
        c.duration_s = s;
        c.drivers = vec![
            driver("dxgkrnl.sys", s, 0, 6.75, 20_000.0, 9),
            driver("nvlddmkm.sys", s, 1_000_000, 2.64, 60_000.0, 6),
            driver("wdf01000.sys", s, 11_288_615, 2.20, 0.09 * s * 1000.0, 4),
        ];
        let f = analyse(&c);
        assert_eq!(f[0].severity, Good, "{f:#?}");
        assert!(f.iter().any(|f| f.id == "driver-rare" && f.detail.contains("dxgkrnl.sys (6,75 ms)")), "{f:#?}");
    }

    /// The same PC later, with 17 500 USB interrupts per second: an 8000 Hz device.
    #[test]
    fn real_pc_with_an_8000_hz_device() {
        let s = 2174.0;
        let mut c = capture(Mode::Latency);
        c.duration_s = s;
        c.drivers = vec![
            driver("dxgkrnl.sys", s, 0, 1.98, 9_000.0, 3),
            driver("nvlddmkm.sys", s, 500_000, 2.08, 30_000.0, 3),
            driver("wdf01000.sys", s, 38_157_672, 2.65, 0.17 * s * 1000.0, 5),
        ];
        let f = analyse(&c);
        assert_eq!((f[0].id.as_str(), f[0].severity), ("usb-polling", Warning), "{f:#?}");
        assert!(f[0].detail.contains("17 600 interrupções") && f[0].detail.contains("17% de um núcleo"), "{}", f[0].detail);
    }

    #[test]
    fn a_driver_that_is_often_slow() {
        let mut c = capture(Mode::Latency);
        c.duration_s = 60.0;
        c.drivers = vec![driver("ndis.sys", 60.0, 100, 5.2, 9_000.0, 45), driver("ntoskrnl.exe", 60.0, 60_000, 0.2, 300.0, 0)];
        let f = findings(&c, &[]);
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(f[0].title, "Driver lento: placa de rede");
        assert_eq!(f[0].detail, "ndis.sys bloqueou um núcleo do processador durante 5,20 ms no pior caso. Passou de 1 ms em 45 ocasiões.");
        assert_eq!(f[0].actions[0], knowledge::actions(Area::Network)[0]);
    }
}
