//! Why frames came late. A cause has to be there when the stutters happen
//! clearly more often than during the rest of the game; being present all the
//! time proves nothing.

use super::{Severity::*, count, crash::MORE_MEMORY, finding, ms, num, percent, span};
use crate::diag::knowledge::{self, Area};
use crate::diag::report::{Capture, Confidence, Confidence::*, Driver, Finding, Page, Sample, peak};

/// Fewer coincidences than this are chance.
const MIN_HITS: usize = 4;
/// Share of the stutters a cause has to be present in...
const MIN_SHARE: f64 = 0.25;
/// ...and how many times more often than in the game as a whole.
const MIN_LIFT: f64 = 1.5;

/// Stutters per minute nobody would notice.
const FINE_PER_MIN: f64 = 1.0;

const SLOW_DISK_MS: f32 = 25.0;
const HEAVY_PAGING: f32 = 2000.0;
/// % of the whole processor.
const BUSY_PROGRAM: f32 = 8.0;
const FULL_CPU: f32 = 95.0;
const FULL_VRAM: f32 = 97.0;

pub fn findings(c: &Capture) -> Vec<Finding> {
    let play = playing(&c.samples);
    let total = c.stutters.len() as f64;
    // Time with the game showing images: a menu or another window in front has no stutters.
    let played = c.frames.as_ref().map_or(c.duration_s, |f| f.duration_s);
    let per_min = total / (played / 60.0).max(1.0);
    let mut out = Vec::new();
    if c.frames.is_none() {
        return out;
    }
    if c.stutters.len() >= MIN_HITS && per_min >= FINE_PER_MIN / 2.0 {
        out.extend(drivers(c));
        out.extend(coincidences(c, &play));
        out.extend(periodic(c));
        out.extend(early(c));
        let unknown = out.is_empty() && per_min >= FINE_PER_MIN && total >= 10.0;
        out.extend(power_polling(c));
        if unknown {
            out.push(unexplained(c, played, per_min));
        }
    }
    out.extend(limit(c, &play));
    out
}

// ---------- drivers ----------

/// Direct evidence: the driver held a core during the very frames that came late.
fn drivers(c: &Capture) -> Vec<Finding> {
    let total = c.stutters.len() as f64;
    c.drivers
        .iter()
        .filter(|d| d.stutters >= 3 && f64::from(d.stutters) / total >= 0.15)
        .map(|d| {
            let share = f64::from(d.stutters) / total;
            let (area, _) = knowledge::driver(&d.name);
            finding(
                &format!("driver-stutter-{}", d.name),
                Warning,
                if share >= 0.4 { High } else { Medium },
                format!("Driver por trás dos engasgos: {}", d.label),
                format!(
                    "Em {} dos engasgos, {} estava a ocupar um núcleo do processador durante o frame que se atrasou. Demorou até {} seguidos.",
                    percent(share),
                    d.name,
                    ms(d.max_ms)
                ),
                area,
            )
        })
        .collect()
}

// ---------- coincidences ----------

/// How a condition relates to the stutters.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Match {
    /// Seconds with stutter in which it was present.
    hits: usize,
    /// Share of those seconds.
    share: f64,
    /// Share of the seconds without stutter.
    base: f64,
}

impl Match {
    fn convincing(self) -> bool {
        // Beyond what a random spread would give. Three standard deviations, because
        // several conditions are tried and one of them could always look good.
        let n = self.hits as f64 / self.share.max(f64::MIN_POSITIVE);
        let expected = n * self.base;
        let chance = expected + 3.0 * (expected * (1.0 - self.base)).sqrt();
        self.hits >= MIN_HITS && self.share >= MIN_SHARE && self.share >= self.base * MIN_LIFT && self.hits as f64 >= chance
    }

    fn confidence(self) -> Confidence {
        if self.share >= 0.6 && self.share >= self.base * 3.0 {
            High
        } else if self.share >= 0.4 {
            Medium
        } else {
            Low
        }
    }

    fn evidence(self) -> String {
        format!("Aconteceu em {} dos momentos com engasgos, mas só em {} do resto do jogo.", percent(self.share), percent(self.base))
    }
}

/// For each second, whether the user was really playing. Changing windows makes
/// any game hiccup, so the seconds around it do not count. Being behind another
/// window is fine while the game keeps its pace: sim racers do it all the time.
pub fn playing(samples: &[Sample]) -> Vec<bool> {
    let usual = median(samples.iter().filter(|s| s.focused).filter_map(|s| s.fps).collect());
    (0..samples.len())
        .map(|i| {
            let s = &samples[i];
            let same_window = |j: Option<usize>| j.and_then(|j| samples.get(j)).is_none_or(|n| n.focused == s.focused);
            same_window(i.checked_sub(1)) && same_window(Some(i + 1)) && (s.focused || s.fps.is_some_and(|v| v >= usual * 0.7))
        })
        .collect()
}

/// `present[i]`: the condition held in second `i`. Its neighbours count too:
/// readings are averages of the second before.
fn relate(c: &Capture, play: &[bool], present: &[bool]) -> Option<Match> {
    let near = |i: usize| (i.saturating_sub(1)..=(i + 1).min(present.len() - 1)).any(|j| present[j]);
    let (bad, calm): (Vec<usize>, Vec<usize>) = (0..present.len()).filter(|&i| play[i]).partition(|&i| c.samples[i].stutters > 0);
    if bad.is_empty() || calm.is_empty() {
        return None;
    }
    let hits = bad.iter().filter(|&&i| near(i)).count();
    let base = calm.iter().filter(|&&i| near(i)).count() as f64 / calm.len() as f64;
    let m = Match { hits, share: hits as f64 / bad.len() as f64, base };
    m.convincing().then_some(m)
}

fn when(c: &Capture, test: impl Fn(&Sample) -> bool) -> Vec<bool> {
    c.samples.iter().map(test).collect()
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

fn coincidences(c: &Capture, play: &[bool]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |present: Vec<bool>, build: &dyn Fn(Match) -> Finding| {
        if let Some(m) = relate(c, play, &present) {
            let f = build(m);
            out.push(Finding { confidence: m.confidence(), detail: format!("{} {}", f.detail, m.evidence()).trim().to_string(), ..f });
        }
    };
    let top = |f: fn(&Sample) -> Option<f32>| num(f64::from(peak(&c.samples, f).unwrap_or(0.0)));
    let base = |id: &str, title: String, detail: String, area| finding(id, Warning, Medium, title, detail, area);

    // Memory first: running out of it also keeps the disk busy.
    let usual = median(c.samples.iter().filter_map(|s| s.paging).collect());
    let paging = when(c, |s| s.paging.is_some_and(|v| v >= HEAVY_PAGING.max(usual * 5.0)));
    let short_of_ram = relate(c, play, &paging).is_some();
    add(paging, &|_| Finding {
        page: Some(Page::Memory),
        actions: MORE_MEMORY.map(String::from).to_vec(),
        ..base(
            "paging-stutter",
            "Engasgos por falta de RAM".into(),
            format!("O Windows teve de ir ao disco buscar dados que já não cabiam na RAM (até {} páginas por segundo).", top(|s| s.paging)),
            Area::Memory,
        )
    });
    if !short_of_ram {
        add(when(c, |s| s.disk_ms.is_some_and(|v| v >= SLOW_DISK_MS)), &|_| Finding {
            actions: vec![
                "Instala o jogo num SSD, se ainda estiver num disco rígido.".into(),
                "Pausa downloads, atualizações e cópias enquanto jogas.".into(),
                "Vê o estado do disco (SMART) com o CrystalDiskInfo.".into(),
            ],
            ..base("disk-stutter", "Engasgos à espera do disco".into(), format!("Houve leituras do disco que demoraram até {} ms.", top(|s| s.disk_ms)), Area::Storage)
        });
    }
    if let Some(name) = busiest_program(c, play) {
        let label = knowledge::process_label(&name).map_or_else(|| name.clone(), |l| format!("{l} ({name})"));
        let most = c.samples.iter().filter_map(|s| s.other.as_ref()).filter(|o| o.0 == name).map(|o| o.1).fold(0.0, f32::max);
        add(when(c, |s| s.other.as_ref().is_some_and(|o| o.0 == name && o.1 >= BUSY_PROGRAM)), &|_| Finding {
            actions: if knowledge::is_windows_process(&name) {
                vec![
                    "É uma parte do Windows: não a feches. Deixa acabar as verificações e atualizações antes de jogar.".into(),
                    "Se for o Windows Defender, marca a verificação para uma hora em que não jogas.".into(),
                ]
            } else {
                vec![format!("Fecha {label} antes de jogar e repete o teste."), "Se resolver, tira-o do arranque do Windows.".into()]
            },
            page: Some(if knowledge::is_windows_process(&name) { Page::Optimize } else { Page::Startup }),
            ..base("program-stutter", format!("Programa por trás dos engasgos: {label}"), format!("Chegou a usar {}% do processador.", num(f64::from(most))), Area::System)
        });
    }
    add(when(c, |s| s.cpu.is_some_and(|v| v >= FULL_CPU)), &|_| Finding {
        actions: vec![
            "Fecha o que não precisas enquanto jogas: browser, gravações, launchers.".into(),
            "Põe um limite de FPS um pouco abaixo do que tens agora.".into(),
            "Baixa as definições que pesam no processador: distância de visão, multidões, física, número de adversários.".into(),
        ],
        page: Some(Page::Game),
        ..base("cpu-stutter", "Engasgos com o processador no máximo".into(), String::new(), Area::Cpu)
    });
    add(when(c, |s| s.vram.is_some_and(|v| v >= FULL_VRAM)), &|_| Finding {
        actions: LESS_VRAM.map(String::from).to_vec(),
        ..base("vram-stutter", "Engasgos com a memória da gráfica cheia".into(), String::new(), Area::Gpu)
    });
    add(when(c, |s| s.gpu_hot == Some(true)), &|_| {
        base("heat-stutter", "Engasgos quando a gráfica abranda por calor".into(), format!("Chegou aos {} °C.", top(|s| s.gpu_temp)), Area::Gpu)
    });
    add(when(c, |s| s.purged), &|_| Finding {
        actions: vec!["Sobe o limite a partir do qual a limpeza automática atua, ou desliga-a, e repete o teste.".into()],
        page: Some(Page::Memory),
        ..base("purge-stutter", "Engasgos quando o Vektor limpa a memória".into(), String::new(), Area::Memory)
    });
    let near_usb = when(c, |s| c.usb.iter().any(|u| (u.t - s.t).abs() <= 1.5));
    add(near_usb, &|_| {
        base("usb-stutter", "Engasgos quando um aparelho USB se desliga ou liga".into(), String::new(), Area::Usb)
    });
    out
}

pub const LESS_VRAM: [&str; 3] = [
    "Baixa a qualidade das texturas um nível. É o que mais memória ocupa e pouco pesa nos FPS.",
    "Fecha o browser e outros programas que usam a gráfica.",
    "Baixa a resolução ou usa DLSS/FSR.",
];

/// Program seen most often working hard while the game stuttered.
fn busiest_program(c: &Capture, play: &[bool]) -> Option<String> {
    let mut seen: Vec<(&str, u32)> = Vec::new();
    for s in c.samples.iter().zip(play).filter(|(s, p)| **p && s.stutters > 0).map(|x| x.0) {
        if let Some((name, _)) = s.other.as_ref().filter(|o| o.1 >= BUSY_PROGRAM) {
            match seen.iter_mut().find(|x| x.0 == name) {
                Some(x) => x.1 += 1,
                None => seen.push((name, 1)),
            }
        }
    }
    seen.into_iter().max_by_key(|x| x.1).map(|x| x.0.to_string())
}

// ---------- patterns in time ----------

/// Moments with stutter, a second or more apart.
fn moments(c: &Capture) -> Vec<f32> {
    let mut v: Vec<f32> = Vec::new();
    for (t, _) in &c.stutters {
        if v.last().is_none_or(|l| t - l > 1.0) {
            v.push(*t);
        }
    }
    v
}

/// Something that works on a timer: monitoring, RGB, synchronisation.
fn periodic(c: &Capture) -> Option<Finding> {
    let m = moments(c);
    if m.len() < 9 {
        return None;
    }
    let gaps: Vec<f32> = m.windows(2).map(|w| w[1] - w[0]).collect();
    let every = median(gaps.clone());
    let slack = (every * 0.08).max(0.3);
    let regular = gaps.iter().filter(|g| (**g - every).abs() <= slack).count();
    // Timers rarely run slower than once a minute, and longer periods are laps:
    // a game that always stutters in the same corner.
    if !(2.0..=62.0).contains(&every) || regular < 8 || (regular as f64) < gaps.len() as f64 * 0.6 {
        return None;
    }
    let could_be_a_lap = every > 35.0;
    let sure = match regular as f64 / gaps.len() as f64 {
        _ if could_be_a_lap => Low,
        share if share >= 0.8 => High,
        _ => Medium,
    };
    let why = if could_be_a_lap {
        "Pode ser um programa que acorda sempre ao mesmo ritmo. Num jogo de corridas, pode ser sempre a mesma curva: vê se acontece noutra pista."
    } else {
        "Um jogo não costuma fazer isto sozinho: deve ser um programa que acorda sempre ao mesmo ritmo."
    };
    Some(finding(
        "periodic-stutter",
        Warning,
        sure,
        format!("Engasgos a intervalos certos, de {} em {} s", num(f64::from(every)), num(f64::from(every))),
        format!("{regular} dos {} intervalos entre engasgos são iguais. {why}", gaps.len()),
        Area::Monitoring,
    ))
}

/// Shaders are compiled the first time each effect shows up.
fn early(c: &Capture) -> Option<Finding> {
    if c.duration_s < 300.0 || c.stutters.len() < 10 {
        return None;
    }
    let start = c.duration_s as f32 / 4.0;
    let share = c.stutters.iter().filter(|(t, _)| *t <= start).count() as f64 / c.stutters.len() as f64;
    (share >= 0.7).then(|| Finding {
        actions: vec![
            "Deixa o jogo acabar de compilar os shaders no menu antes de começares.".into(),
            "No painel da NVIDIA, põe o tamanho da cache de shaders em 10 GB ou mais.".into(),
            "Repete o mesmo percurso uma segunda vez: se já não engasgar, era isto.".into(),
        ],
        page: Some(Page::Nvidia),
        ..finding(
            "early-stutter",
            Info,
            Medium,
            "Engasgos sobretudo no início",
            format!("{} dos engasgos foram nos primeiros {}. É o normal quando o jogo compila shaders ou carrega o mapa pela primeira vez.", percent(share), span(f64::from(start))),
            Area::Gpu,
        )
    })
}

/// A known cause that leaves no other trace: Vektor can see it is possible, not that it happened.
fn power_polling(c: &Capture) -> Option<Finding> {
    (c.gpu_power_polled && c.pc.gpu.to_uppercase().contains("NVIDIA")).then(|| Finding {
        actions: vec![
            "Nas definições do MSI Afterburner, em Monitorização, desliga os gráficos \"Power\" e \"Power percent\".".into(),
            "Repete o mesmo percurso e compara o número de engasgos.".into(),
        ],
        ..finding(
            "afterburner-power",
            Warning,
            Low,
            "O MSI Afterburner está a ler o consumo da gráfica",
            "Em muitas gráficas NVIDIA, essa leitura basta para causar engasgos. Não é certo que seja o teu caso, mas testa-se num minuto.",
            Area::Monitoring,
        )
    })
}

fn unexplained(c: &Capture, played: f64, per_min: f64) -> Finding {
    let mut fine = Vec::new();
    if !c.drivers.is_empty() {
        fine.push("os drivers");
    }
    for (name, seen) in [
        ("o disco", c.samples.iter().any(|s| s.disk_ms.is_some())),
        ("a RAM", c.samples.iter().any(|s| s.paging.is_some())),
        ("a temperatura da gráfica", c.samples.iter().any(|s| s.gpu_hot.is_some())),
    ] {
        if seen {
            fine.push(name);
        }
    }
    let ruled_out = match fine.split_last() {
        Some((last, [])) => format!(" Nos engasgos, {last} não mostrou nada de anormal."),
        Some((last, rest)) => format!(" Nos engasgos, {} e {last} não mostraram nada de anormal.", rest.join(", ")),
        None => String::new(),
    };
    Finding {
        actions: vec![
            "Põe um limite de FPS que o PC aguente sempre, por exemplo 3 abaixo dos Hz do monitor.".into(),
            "Testa sem overlays nem gravação (Discord, NVIDIA, Steam, Xbox Game Bar).".into(),
            "Atualiza o driver da gráfica, ou volta ao anterior se começou depois de uma atualização.".into(),
            "Se só acontece neste jogo, procura o nome dele com a palavra stutter: pode ser um defeito conhecido.".into(),
        ],
        ..finding(
            "unexplained-stutter",
            Warning,
            Low,
            "Há engasgos, mas nenhuma causa se destaca",
            format!("{} em {}, cerca de {} por minuto.{ruled_out}", count(c.stutters.len() as u64, "engasgo", "engasgos"), span(played), num(per_min)),
            Area::System,
        )
    }
}

// ---------- what limits the frame rate ----------

/// Not a problem: tells which upgrade or setting would give more FPS.
fn limit(c: &Capture, play: &[bool]) -> Option<Finding> {
    let play: Vec<&Sample> = c.samples.iter().zip(play).filter(|(s, p)| **p && s.fps.is_some()).map(|x| x.0).collect();
    let mean = |f: fn(&Sample) -> Option<f32>| {
        let v: Vec<f32> = play.iter().filter_map(|s| f(s)).collect();
        (v.len() >= 30).then(|| f64::from(v.iter().sum::<f32>()) / v.len() as f64)
    };
    let gpu = mean(|s| s.gpu)?;
    let core = mean(|s| s.cpu_core);
    let info = |id: &str, title: String, detail: String, action: &str| Finding {
        actions: vec![action.into()],
        ..finding(id, Info, Medium, title, detail, Area::System)
    };
    if gpu >= 93.0 {
        return Some(info(
            "limit-gpu",
            "Quem limita os FPS é a gráfica".into(),
            format!("Esteve a {}% em média. É o normal num jogo exigente.", num(gpu)),
            "Para mais FPS, baixa a resolução, as sombras ou usa DLSS/FSR.",
        ));
    }
    if let Some(cap) = fps_cap(&play) {
        return Some(info(
            "limit-cap",
            format!("Os FPS estão limitados a {}", num(cap)),
            format!("Mantiveram-se sempre nesse valor, com a gráfica a {}%. É um limite do jogo, do driver ou do V-Sync.", num(gpu)),
            "Se não foste tu a pô-lo, vê o limite de FPS e o V-Sync no jogo e no painel da gráfica.",
        ));
    }
    let core = core.filter(|v| *v >= 85.0)?;
    (gpu < 85.0).then(|| {
        info(
            "limit-cpu",
            "Quem limita os FPS é o processador".into(),
            format!("O núcleo mais ocupado esteve a {}% em média e a gráfica só a {}%.", num(core), num(gpu)),
            "Para mais FPS, baixa as definições que pesam no processador: distância de visão, física, número de adversários.",
        )
    })
}

/// The value the FPS never move away from, if there is one.
fn fps_cap(play: &[&Sample]) -> Option<f64> {
    let fps: Vec<f32> = play.iter().filter_map(|s| s.fps).collect();
    if fps.len() < 60 {
        return None;
    }
    let mid = median(fps.clone());
    let steady = fps.iter().filter(|v| (**v - mid).abs() <= mid * 0.015).count();
    (mid > 0.0 && steady as f64 >= fps.len() as f64 * 0.8).then_some(f64::from(mid))
}

/// Used by the health rules, which speak up when no stutter was linked to a driver.
pub fn blamed(d: &Driver, earlier: &[Finding]) -> bool {
    let id = format!("driver-stutter-{}", d.name);
    earlier.iter().any(|f| f.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::report::Mode;
    use crate::diag::report::tests::capture;
    use crate::diag::usb::UsbEvent;
    use crate::fps::stats::Summary;

    /// Ten minutes at 120 FPS with stutters at the given seconds.
    fn session(at: &[usize]) -> Capture {
        let mut c = capture(Mode::Game);
        c.frames = Some(Summary { frames: 72_000, duration_s: 600.0, avg_fps: 120.0, p1_fps: 90.0, p01_fps: 40.0, stutters: at.len() as u64 });
        c.samples = (0..600)
            .map(|i| Sample {
                t: i as f32,
                focused: true,
                // Moves around, so it does not look capped.
                fps: Some(110.0 + (i % 21) as f32),
                stutters: u32::from(at.contains(&i)),
                gpu: Some(88.0),
                cpu: Some(45.0),
                disk_ms: Some(1.0),
                paging: Some(20.0),
                ..Default::default()
            })
            .collect();
        c.stutters = at.iter().map(|&i| (i as f32 + 0.5, 60.0)).collect();
        c
    }

    /// Irregular moments, so no other pattern shows up.
    const AT: [usize; 14] = [23, 61, 118, 149, 201, 222, 280, 331, 352, 419, 455, 471, 533, 590];

    fn ids(c: &Capture) -> Vec<String> {
        findings(c).into_iter().map(|f| f.id).collect()
    }

    #[test]
    fn a_slow_disk_at_the_right_moments() {
        let mut c = session(&AT);
        for i in AT {
            c.samples[i].disk_ms = Some(180.0);
        }
        let f = findings(&c);
        assert_eq!(f[0].id, "disk-stutter");
        assert_eq!(f[0].confidence, High);
        assert_eq!(f[0].detail, "Houve leituras do disco que demoraram até 180 ms. Aconteceu em 100% dos momentos com engasgos, mas só em 5% do resto do jogo.");
    }

    #[test]
    fn a_condition_that_is_always_there_proves_nothing() {
        let mut c = session(&AT);
        for s in &mut c.samples {
            s.disk_ms = Some(60.0);
            s.other = Some(("chrome.exe".into(), 15.0));
            s.vram = Some(99.0);
        }
        assert_eq!(ids(&c), ["unexplained-stutter"]);
    }

    #[test]
    fn two_coincidences_are_chance() {
        let mut c = session(&AT);
        c.samples[23].disk_ms = Some(300.0);
        c.samples[118].disk_ms = Some(300.0);
        assert_eq!(ids(&c), ["unexplained-stutter"]);
    }

    #[test]
    fn memory_is_named_instead_of_the_disk_it_keeps_busy() {
        let mut c = session(&AT);
        for i in AT {
            c.samples[i].disk_ms = Some(90.0);
            c.samples[i].paging = Some(9000.0);
        }
        assert_eq!(ids(&c), ["paging-stutter"]);
    }

    #[test]
    fn a_program_that_wakes_up() {
        let mut c = session(&AT);
        for i in AT.iter().take(10) {
            c.samples[*i].other = Some(("MsMpEng.exe".into(), 31.0));
        }
        let f = findings(&c);
        assert_eq!(f[0].title, "Programa por trás dos engasgos: Windows Defender (MsMpEng.exe)");
        assert!(f[0].detail.starts_with("Chegou a usar 31% do processador."), "{}", f[0].detail);
        assert!(f[0].actions[0].contains("não a feches"));
        for s in &mut c.samples {
            s.other = s.other.take().map(|o| ("chrome.exe".into(), o.1));
        }
        assert_eq!(findings(&c)[0].page, Some(Page::Startup));
    }

    #[test]
    fn drivers_are_blamed_with_direct_evidence() {
        let mut c = session(&AT);
        c.drivers = vec![
            Driver { name: "ndis.sys".into(), label: "placa de rede".into(), max_ms: 11.3, stutters: 9, ..Default::default() },
            Driver { name: "nvlddmkm.sys".into(), label: "driver da gráfica NVIDIA".into(), max_ms: 0.4, stutters: 1, ..Default::default() },
        ];
        let f = findings(&c);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].title, "Driver por trás dos engasgos: placa de rede");
        assert_eq!(f[0].confidence, High);
        assert!(f[0].detail.contains("64%") && f[0].detail.contains("11 ms"), "{}", f[0].detail);
        assert!(blamed(&c.drivers[0], &f) && !blamed(&c.drivers[1], &f));
    }

    #[test]
    fn regular_intervals() {
        let at: Vec<usize> = (1..40).map(|i| i * 15).collect();
        let f = findings(&session(&at));
        assert_eq!(f[0].title, "Engasgos a intervalos certos, de 15 em 15 s");
        assert_eq!(f[0].confidence, High);
        // Once a lap is the track, not a timer; in between it could be either.
        let every = |s: usize, long: usize| {
            let at: Vec<usize> = (1..=long / s).map(|i| i * s).filter(|t| *t < 600).collect();
            let mut c = session(&at);
            // Enough laps for the rule to have an opinion.
            c.stutters = (1..=14).map(|i| ((i * s) as f32, 60.0)).collect();
            periodic(&c).map(|f| f.confidence)
        };
        assert_eq!((every(92, 600), every(45, 600)), (None, Some(Low)));
        assert!(!ids(&session(&AT)).contains(&"periodic-stutter".to_string()));
    }

    #[test]
    fn stutters_only_at_the_start() {
        let at: Vec<usize> = [5, 9, 14, 31, 33, 47, 58, 66, 71, 90, 97, 400].to_vec();
        let f = findings(&session(&at));
        assert_eq!((f[0].id.as_str(), f[0].severity), ("early-stutter", Info));
    }

    #[test]
    fn a_handful_of_stutters_is_normal() {
        assert!(ids(&session(&[50, 200, 400])).is_empty());
        assert!(ids(&session(&[])).is_empty());
        let mut c = session(&AT);
        c.frames = None;
        assert!(ids(&c).is_empty());
    }

    #[test]
    fn afterburner_reading_the_power_draw() {
        let mut c = session(&AT);
        c.gpu_power_polled = true;
        assert_eq!(ids(&c), ["afterburner-power", "unexplained-stutter"]);
        c.pc.gpu = "AMD Radeon RX 7800 XT".into();
        assert_eq!(ids(&c), ["unexplained-stutter"]);
        let mut fine = session(&[]);
        fine.gpu_power_polled = true;
        assert!(ids(&fine).is_empty());
    }

    #[test]
    fn changing_windows_does_not_count() {
        let mut c = session(&AT);
        for i in AT {
            c.samples[i].focused = false;
            c.samples[i].disk_ms = Some(180.0);
        }
        assert!(!ids(&c).contains(&"disk-stutter".to_string()));
    }

    #[test]
    fn a_game_behind_another_window_is_still_played() {
        // The telemetry program has the focus from the first minute on.
        let mut c = session(&AT);
        for (i, s) in c.samples.iter_mut().enumerate() {
            s.focused = i < 60;
        }
        for i in AT {
            c.samples[i].disk_ms = Some(180.0);
        }
        assert_eq!(ids(&c), ["disk-stutter"]);
        // Minimised, a game that slows down to 30 FPS is not being played.
        for s in c.samples.iter_mut().skip(60) {
            s.fps = Some(30.0);
        }
        assert_eq!(playing(&c.samples).iter().filter(|p| **p).count(), 59);
        assert!(playing(&[]).is_empty());
    }

    #[test]
    fn usb_changes_and_our_own_cleaner() {
        let mut c = session(&AT);
        c.usb = AT.iter().take(9).map(|i| UsbEvent { t: *i as f32 + 0.4, name: "MOZA R9".into(), connected: false }).collect();
        assert_eq!(ids(&c), ["usb-stutter"]);
        let mut c = session(&AT);
        for i in AT {
            c.samples[i].purged = true;
        }
        let f = findings(&c);
        assert_eq!((f[0].id.as_str(), f[0].page), ("purge-stutter", Some(Page::Memory)));
    }

    #[test]
    fn what_limits_the_frame_rate() {
        let with = |gpu: f32, core: f32, fps: Option<f32>| {
            let mut c = session(&[]);
            for s in &mut c.samples {
                s.gpu = Some(gpu);
                s.cpu_core = Some(core);
                s.fps = fps.or(s.fps);
            }
            ids(&c)
        };
        assert_eq!(with(98.0, 60.0, None), ["limit-gpu"]);
        assert_eq!(with(55.0, 97.0, None), ["limit-cpu"]);
        assert_eq!(with(55.0, 40.0, Some(144.0)), ["limit-cap"]);
        assert!(with(88.0, 60.0, None).is_empty());
    }
}
