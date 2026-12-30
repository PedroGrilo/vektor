//! Why the game, or the whole PC, went down.

use super::{Severity::*, count, finding, num, span};
use crate::diag::events::{Incident, IncidentKind};
use crate::diag::knowledge::{self, Area, Culprit};
use crate::diag::report::{Capture, Confidence::*, Finding, Outcome, Page, Sample, peak};

/// Exit code Windows gives a game it closed because it was not responding.
const HUNG: u32 = 0xCFFF_FFFF;
/// `abort()`: also how some engines quit after a fatal error of their own.
const ABORTED: u32 = 3;
/// A graphics reset this close to the end is what ended it.
const RELATED_S: f64 = 60.0;

/// How the recording came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The game's process ended.
    Exit,
    /// The user stopped it, or its time was up.
    Stopped,
    /// The PC restarted before the recording was finished.
    PcDown,
    /// Vektor was closed.
    VektorClosed,
}

/// Without a new image for this long before it ended, the game was stuck.
const FROZEN_S: usize = 10;

/// The game showed images, and then none until the end.
fn was_frozen(c: &Capture) -> bool {
    c.frames.is_some() && c.samples.len() > FROZEN_S && c.samples.iter().rev().take(FROZEN_S).all(|s| s.fps.is_none())
}

/// `error_window`: the game's own crash reporter showed up afterwards.
pub fn outcome(c: &Capture, ended: Ended, error_window: bool) -> Outcome {
    use IncidentKind::*;
    let (incidents, exe, end) = (&c.incidents, c.exe.as_deref(), c.started + c.duration_s);
    let of_game = |k| incidents.iter().any(|i| i.kind == k && i.app.is_some() && i.app.as_deref() == exe);
    match ended {
        Ended::Stopped => Outcome::Stopped,
        Ended::PcDown => {
            // What came first is what took the PC down; the rest are later restarts.
            let first = incidents.iter().find(|i| matches!(i.kind, BlueScreen | PowerLoss | Frozen | Restart));
            match first.map(|i| i.kind) {
                Some(BlueScreen) => Outcome::BlueScreen,
                Some(Restart) => Outcome::Restarted,
                _ => Outcome::PowerLoss,
            }
        }
        _ if of_game(AppCrash) => Outcome::Crash,
        _ if of_game(AppHang) => Outcome::Hang,
        Ended::VektorClosed => Outcome::Interrupted,
        Ended::Exit => {
            let reset = incidents.iter().any(|i| i.kind == GpuReset && (end - i.time).abs() <= RELATED_S);
            match c.exit_code {
                Some(HUNG) => Outcome::Hang,
                Some(code) if knowledge::exception(code).is_some() => Outcome::Crash,
                _ if reset || error_window => Outcome::Crash,
                // Closed from the task manager, because nothing else worked.
                Some(code) if code != 0 && was_frozen(c) => Outcome::Hang,
                _ => Outcome::Closed,
            }
        }
    }
}

pub fn findings(c: &Capture) -> Vec<Finding> {
    let mut out = Vec::new();
    match c.outcome {
        Outcome::BlueScreen => out.push(blue_screen(c)),
        Outcome::PowerLoss => out.push(power_loss(c)),
        Outcome::Crash => out.push(crash(c)),
        Outcome::Hang => out.push(hang(c)),
        Outcome::Restarted => out.push(Finding {
            actions: Vec::new(),
            ..finding(
                "restarted",
                Info,
                High,
                "O PC foi reiniciado durante o jogo",
                "O Windows registou um reinício normal, feito por alguém ou por uma atualização. Não foi uma falha.",
                Area::System,
            )
        }),
        Outcome::Closed if c.exit_code == Some(ABORTED) => out.push(Finding {
            actions: vec!["Se não foste tu a fechar o jogo, verifica os ficheiros dele na Steam ou no launcher e testa sem mods.".into()],
            ..finding(
                "aborted",
                Info,
                Low,
                "O jogo fechou-se a si próprio (código 3)",
                "Alguns motores de jogo, como o Unreal, usam este código depois de um erro grave, mas outros usam-no sempre que fecham.",
                Area::System,
            )
        }),
        Outcome::Closed | Outcome::Stopped | Outcome::Interrupted => {}
    }
    if out.iter().all(|f| f.id != "gpu-reset") {
        out.extend(gpu_resets(c));
    }
    if super::went_wrong(c.outcome) && knowledge::intel_vmin_shift(&c.pc.cpu) {
        out.push(intel(c));
    }
    out
}

fn blue_screen(c: &Capture) -> Finding {
    let code = c.incidents.iter().find(|i| i.kind == IncidentKind::BlueScreen).and_then(|i| i.code);
    let Some(code) = code else {
        return finding("blue-screen", Critical, Medium, "O PC teve um ecrã azul", "O Windows não guardou o código do erro.", Area::Driver);
    };
    let Some(b) = knowledge::bug_check(code) else {
        let detail = format!("Código do erro: 0x{code:X}. Procura-o no site da Microsoft para saber o que significa.");
        return finding("blue-screen", Critical, Low, "O PC teve um ecrã azul", detail, Area::Driver);
    };
    let (title, sure) = match b.area {
        Area::Gpu => ("Ecrã azul: a gráfica falhou", High),
        Area::Memory => ("Ecrã azul: erro de memória", Medium),
        Area::Cpu => ("Ecrã azul: falha de hardware", High),
        Area::Storage => ("Ecrã azul: o disco falhou", Medium),
        Area::Usb => ("Ecrã azul: o controlador USB falhou", High),
        _ => ("Ecrã azul: um driver falhou", Medium),
    };
    let mut detail = format!("{} Código: {} (0x{code:X}).", b.meaning, b.name);
    if matches!(b.area, Area::Gpu | Area::Cpu) {
        detail.push_str(&last_readings(c, c.duration_s));
    }
    finding("blue-screen", Critical, sure, title, detail, b.area)
}

fn power_loss(c: &Capture) -> Finding {
    let frozen = c.incidents.iter().any(|i| i.kind == IncidentKind::Frozen);
    let (title, what) = if frozen {
        ("O PC congelou", "Foi preciso desligá-lo no botão e o Windows não chegou a registar a causa.")
    } else {
        ("O PC desligou-se de repente", "O Windows não registou nenhum erro antes, o que aponta para falta de energia ou para um congelamento total.")
    };
    Finding {
        actions: [
            "Confirma que a fonte de alimentação chega para esta gráfica. Se puderes, testa com outra.",
            "Volta a encaixar os cabos da gráfica e do processador, um cabo da fonte por cada ficha.",
            "Baixa o limite de consumo da gráfica para 80% no MSI Afterburner e repete o teste. Se deixar de acontecer, é a alimentação.",
            "Tira o overclock e o XMP/EXPO na BIOS e testa.",
        ]
        .map(String::from)
        .to_vec(),
        ..finding("power-loss", Critical, Medium, title, format!("{what}{}", last_readings(c, c.duration_s)), Area::Power)
    }
}

/// Last crash record of the game itself.
fn game_crash(c: &Capture) -> Option<&Incident> {
    c.incidents.iter().rev().find(|i| i.kind == IncidentKind::AppCrash && i.app == c.exe)
}

fn crash(c: &Capture) -> Finding {
    let record = game_crash(c);
    let code = record.and_then(|r| r.code).or(c.exit_code);
    let exception = code.and_then(knowledge::exception);
    let mut evidence = Vec::new();
    if let Some(m) = record.and_then(|r| r.module.as_deref()) {
        evidence.push(format!("ficheiro {m}"));
    }
    if let (Some(code), Some(e)) = (code, &exception) {
        evidence.push(format!("código 0x{code:08X}, {}", e.meaning));
    }
    let evidence = match (evidence.is_empty(), record) {
        (true, _) => String::new(),
        (_, Some(_)) => format!(" Registo do Windows: {}.", evidence.join(", ")),
        // All there is comes from how the game's process ended.
        (_, None) => format!(" O jogo saiu com o {}.", evidence.join(", ")),
    };

    // A reset of the graphics driver explains any crash that follows it.
    let end = c.started + c.duration_s;
    let resets = |i: &&Incident| i.kind == IncidentKind::GpuReset && (end - i.time).abs() <= RELATED_S;
    if let Some(i) = c.incidents.iter().find(resets) {
        let at = (i.time - c.started).clamp(0.0, c.duration_s);
        let detail = format!(
            "Aos {} de jogo, o Windows teve de reiniciar o driver da gráfica e o jogo não aguentou.{}{evidence}",
            span(at),
            last_readings(c, at)
        );
        return finding("gpu-reset", Critical, High, "A gráfica deixou de responder e o jogo fechou", detail, Area::Gpu);
    }
    if out_of_memory(c) || exception.as_ref().and_then(|e| e.area) == Some(Area::Memory) {
        return Finding {
            page: Some(Page::Memory),
            actions: MORE_MEMORY.map(String::from).to_vec(),
            ..finding("out-of-memory", Critical, High, "O PC ficou sem memória e o jogo fechou", format!("{}{evidence}", memory_left(c)), Area::Memory)
        };
    }
    if let Some(area) = exception.as_ref().and_then(|e| e.area) {
        let title = match area {
            Area::Gpu => "O jogo perdeu a ligação à gráfica",
            Area::Storage => "O jogo não conseguiu ler um ficheiro do disco",
            _ => "O processador recusou uma instrução do jogo",
        };
        let sure = if area == Area::Gpu { High } else { Medium };
        return finding("crash", Critical, sure, title, format!("O erro aponta para o hardware ou o driver, não para o jogo.{evidence}"), area);
    }
    let game = c.game.as_deref().unwrap_or("O jogo");
    let own_files = || {
        vec![
            "Verifica os ficheiros do jogo na Steam ou no launcher.".to_string(),
            "Testa sem mods, sem conteúdo extra e com as definições de origem.".into(),
            "Se acontecer em vários jogos, desliga o XMP/EXPO na BIOS e corre o MemTest86.".into(),
        ]
    };
    match record.and_then(|r| r.module.as_deref()).map(knowledge::module_culprit) {
        Some(Culprit::GpuDriver) => finding(
            "crash",
            Critical,
            High,
            "O driver da gráfica fez o jogo fechar",
            format!("O erro aconteceu dentro do driver da gráfica.{evidence}{}", last_readings(c, c.duration_s)),
            Area::Gpu,
        ),
        Some(Culprit::Graphics) => {
            finding("crash", Critical, Medium, "O jogo fechou com um erro gráfico", format!("O erro aconteceu no DirectX ou no Vulkan.{evidence}"), Area::Gpu)
        }
        Some(Culprit::Overlay(name)) => Finding {
            actions: vec![
                format!("Desliga o {name}, ou só o overlay dele, e repete o teste."),
                "Se resolver, atualiza-o antes de o voltares a ligar.".into(),
            ],
            ..finding("crash", Critical, High, format!("O {name} fez o jogo fechar"), format!("O erro aconteceu num ficheiro que o {name} mete dentro do jogo.{evidence}"), Area::System)
        },
        Some(Culprit::AntiCheat) => {
            finding("crash", Critical, Medium, "O anti-cheat fez o jogo fechar", format!("O erro aconteceu num ficheiro do anti-cheat.{evidence}"), Area::Security)
        }
        Some(Culprit::Game) => Finding {
            actions: own_files(),
            ..finding("crash", Critical, Medium, "O erro foi do próprio jogo", format!("{game} fechou por um erro nos seus ficheiros ou num mod, e não num driver.{evidence}"), Area::System)
        },
        culprit => Finding {
            actions: own_files(),
            ..finding(
                "crash",
                Critical,
                Low,
                "O jogo fechou com um erro",
                match culprit {
                    Some(_) => format!("O Windows não diz quem o causou.{evidence} Se o próximo crash indicar outro ficheiro, isso ajuda a apontar o culpado."),
                    None => format!("O Windows não registou onde foi o erro, por isso não dá para saber quem o causou.{evidence}"),
                },
                Area::System,
            )
        },
    }
}

fn hang(c: &Capture) -> Finding {
    if let Some(r) = gpu_resets(c) {
        return Finding { severity: Critical, title: "O jogo congelou por causa da gráfica".into(), ..r };
    }
    let slow = peak(last(c, c.duration_s), |s| s.disk_ms).filter(|v| *v >= 200.0);
    if let Some(v) = slow {
        let detail = format!("Nos últimos segundos o disco demorou até {} ms a responder.", num(f64::from(v)));
        return finding("hang", Critical, Medium, "O jogo congelou à espera do disco", detail, Area::Storage);
    }
    Finding {
        actions: vec![
            "Verifica os ficheiros do jogo na Steam ou no launcher e testa sem mods.".into(),
            "Fecha overlays e programas que gravam o ecrã e repete o teste.".into(),
            "Se acontecer em vários jogos, corre o MemTest86 e vê a saúde do disco no CrystalDiskInfo.".into(),
        ],
        ..finding(
            "hang",
            Critical,
            Low,
            "O jogo deixou de responder",
            format!("O jogo ficou preso sem o Windows registar uma falha da gráfica ou do disco.{}", last_readings(c, c.duration_s)),
            Area::System,
        )
    }
}

/// Resets the game survived are a warning of what is coming.
fn gpu_resets(c: &Capture) -> Option<Finding> {
    let resets: Vec<&Incident> = c.incidents.iter().filter(|i| i.kind == IncidentKind::GpuReset).collect();
    let first = resets.first()?;
    let at = (first.time - c.started).clamp(0.0, c.duration_s);
    let detail = format!(
        "O Windows registou {} do driver durante o jogo, a primeira aos {}.{}",
        count(resets.len() as u64, "falha", "falhas"),
        span(at),
        last_readings(c, at)
    );
    Some(finding("gpu-reset", Warning, High, "O driver da gráfica falhou durante o jogo", detail, Area::Gpu))
}

fn intel(c: &Capture) -> Finding {
    Finding {
        actions: vec![
            "Atualiza a BIOS da placa-mãe para uma versão com o microcódigo 0x12B ou mais recente.".into(),
            "Na BIOS, escolhe as definições de origem da Intel (Intel Default Settings).".into(),
            "Se os erros continuarem, pede a troca do processador: a Intel aumentou a garantia destes modelos.".into(),
        ],
        ..finding(
            "intel-instability",
            Warning,
            Low,
            "Este processador tem um defeito conhecido",
            format!("{}: vários modelos Intel de 13.ª e 14.ª geração estragam-se com o tempo e fazem os jogos fechar, sobretudo com BIOS antigas. Pode não ser o teu caso.", c.pc.cpu),
            Area::Cpu,
        )
    }
}

pub const MORE_MEMORY: [&str; 3] = [
    "Fecha o browser e outros programas pesados antes de jogar.",
    "Deixa o Windows gerir o ficheiro de paginação e garante pelo menos 20 GB livres no disco do sistema.",
    "Se for frequente, junta mais RAM.",
];

fn out_of_memory(c: &Capture) -> bool {
    let end = last(c, c.duration_s);
    c.incidents.iter().any(|i| i.kind == IncidentKind::LowMemory) || peak(end, |s| s.commit).is_some_and(|v| v >= 97.0)
}

fn memory_left(c: &Capture) -> String {
    let end = last(c, c.duration_s);
    match (peak(end, |s| s.commit), end.iter().filter_map(|s| s.ram_free_mb).min_by(f32::total_cmp)) {
        (Some(commit), Some(free)) => {
            format!("Perto do fim, a RAM e o ficheiro de paginação estavam a {}% e só havia {} MB de RAM livres.", num(f64::from(commit)), num(f64::from(free)))
        }
        _ => "O Windows avisou que a memória estava a acabar.".into(),
    }
}

/// The 30 seconds before `t`.
fn last(c: &Capture, t: f64) -> &[Sample] {
    let from = c.samples.partition_point(|s| f64::from(s.t) < t - 30.0);
    let to = c.samples.partition_point(|s| f64::from(s.t) <= t);
    &c.samples[from..to.max(from)]
}

/// " Nessa altura a gráfica estava a 78 °C e a gastar 245 W." Empty without readings.
fn last_readings(c: &Capture, t: f64) -> String {
    let s = last(c, t);
    let mut parts = Vec::new();
    match (peak(s, |s| s.gpu_temp), peak(s, |s| s.gpu_watts)) {
        (Some(t), Some(w)) => parts.push(format!("a gráfica estava a {} °C e a gastar {} W", num(f64::from(t)), num(f64::from(w)))),
        (Some(t), None) => parts.push(format!("a gráfica estava a {} °C", num(f64::from(t)))),
        _ => {}
    }
    if let Some(t) = peak(s, |s| s.cpu_temp) {
        parts.push(format!("o processador a {} °C", num(f64::from(t))));
    }
    if parts.is_empty() { String::new() } else { format!(" Nessa altura {}.", parts.join(" e ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::report::Mode;
    use crate::diag::report::tests::capture;
    use crate::fps::stats::Summary;

    fn incident(at: f64, kind: IncidentKind) -> Incident {
        Incident { time: 1_798_660_800.0 + at, kind, title: String::new(), detail: String::new(), app: None, module: None, code: None, count: 1 }
    }

    fn crashed(module: &str, code: u32) -> Capture {
        let mut c = capture(Mode::Game);
        c.outcome = Outcome::Crash;
        c.exit_code = Some(code);
        c.incidents = vec![Incident { app: c.exe.clone(), module: Some(module.into()), code: Some(code), ..incident(600.0, IncidentKind::AppCrash) }];
        c
    }

    fn exit(code: u32, incidents: &[Incident]) -> Outcome {
        let mut c = capture(Mode::Game);
        c.exit_code = Some(code);
        c.incidents = incidents.to_vec();
        outcome(&c, Ended::Exit, false)
    }

    #[test]
    fn outcomes_of_a_game_that_ended() {
        assert_eq!(exit(0, &[]), Outcome::Closed);
        assert_eq!(exit(1, &[]), Outcome::Closed); // closed from the task manager
        assert_eq!(exit(0xC000_0005, &[]), Outcome::Crash);
        assert_eq!(exit(HUNG, &[]), Outcome::Hang);
        assert_eq!(exit(0, &[incident(590.0, IncidentKind::GpuReset)]), Outcome::Crash);
        assert_eq!(exit(0, &[incident(100.0, IncidentKind::GpuReset)]), Outcome::Closed);
        assert_eq!(outcome(&capture(Mode::Game), Ended::Exit, true), Outcome::Crash);
        // Another program's crash is not this game's.
        let other = Incident { app: Some("discord.exe".into()), ..incident(600.0, IncidentKind::AppCrash) };
        assert_eq!(exit(0, &[other]), Outcome::Closed);
    }

    #[test]
    fn a_stuck_game_killed_by_hand_is_a_freeze() {
        let mut c = capture(Mode::Game);
        c.frames = Some(Summary { frames: 60_000, duration_s: 580.0, avg_fps: 100.0, p1_fps: 80.0, p01_fps: 60.0, stutters: 0 });
        c.samples = (0..600).map(|i| Sample { t: i as f32, fps: (i < 585).then_some(100.0), ..Default::default() }).collect();
        c.exit_code = Some(1);
        assert_eq!(outcome(&c, Ended::Exit, false), Outcome::Hang);
        c.outcome = Outcome::Hang;
        assert_eq!(findings(&c)[0].title, "O jogo deixou de responder");
        // Slow to close, but it closed by itself.
        c.exit_code = Some(0);
        assert_eq!(outcome(&c, Ended::Exit, false), Outcome::Closed);
        // Killed while it was running fine.
        c.exit_code = Some(1);
        c.samples.iter_mut().for_each(|s| s.fps = Some(100.0));
        assert_eq!(outcome(&c, Ended::Exit, false), Outcome::Closed);
        // Vulkan: there never were any frames to miss.
        c.frames = None;
        c.samples.iter_mut().for_each(|s| s.fps = None);
        assert_eq!(outcome(&c, Ended::Exit, false), Outcome::Closed);
    }

    #[test]
    fn outcomes_of_a_pc_that_went_down() {
        let with = |v: &[Incident], ended| outcome(&Capture { incidents: v.to_vec(), ..capture(Mode::Game) }, ended, false);
        let down = |v: &[Incident]| with(v, Ended::PcDown);
        assert_eq!(down(&[incident(700.0, IncidentKind::BlueScreen)]), Outcome::BlueScreen);
        assert_eq!(down(&[incident(610.0, IncidentKind::Restart), incident(9000.0, IncidentKind::PowerLoss)]), Outcome::Restarted);
        assert_eq!(down(&[incident(700.0, IncidentKind::Frozen)]), Outcome::PowerLoss);
        assert_eq!(down(&[]), Outcome::PowerLoss);
        assert_eq!(with(&[], Ended::VektorClosed), Outcome::Interrupted);
        assert_eq!(with(&[], Ended::Stopped), Outcome::Stopped);
    }

    #[test]
    fn the_file_that_failed_names_the_culprit() {
        let one = |m, code| findings(&crashed(m, code)).remove(0);
        assert_eq!(one("nvwgf2umx.dll", 0xC000_0005).title, "O driver da gráfica fez o jogo fechar");
        assert_eq!(one("rtsshooks64.dll", 0xC000_0005).title, "O RivaTuner fez o jogo fechar");
        assert_eq!(one("acs.exe", 0xC000_0005).title, "O erro foi do próprio jogo");
        assert_eq!(one("ntdll.dll", 0xC000_0374).confidence, Low);
        // A graphics error code outweighs a generic file.
        assert_eq!(one("kernelbase.dll", 0x887A_0006).title, "O jogo perdeu a ligação à gráfica");
        assert!(one("nvwgf2umx.dll", 0xC000_0005).detail.contains("0xC0000005, acesso inválido à memória"));
    }

    #[test]
    fn a_graphics_reset_explains_the_crash() {
        let mut c = crashed("ntdll.dll", 0xC000_0005);
        c.incidents.insert(0, incident(596.0, IncidentKind::GpuReset));
        c.samples = (0..600).map(|i| Sample { t: i as f32, gpu_temp: Some(78.0), gpu_watts: Some(245.0), ..Default::default() }).collect();
        let f = findings(&c);
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!((f[0].id.as_str(), f[0].severity), ("gpu-reset", Critical));
        assert!(f[0].detail.contains("Aos 9 min 56 s"), "{}", f[0].detail);
        assert!(f[0].detail.contains("78 °C e a gastar 245 W"), "{}", f[0].detail);
    }

    #[test]
    fn survived_resets_are_a_warning() {
        let mut c = capture(Mode::Game);
        c.incidents = vec![incident(100.0, IncidentKind::GpuReset), incident(400.0, IncidentKind::GpuReset)];
        let f = findings(&c);
        assert_eq!((f.len(), f[0].severity), (1, Warning));
        assert!(f[0].detail.contains("2 falhas"), "{}", f[0].detail);
    }

    #[test]
    fn running_out_of_memory() {
        let mut c = crashed("ntdll.dll", 0xC000_0005);
        c.samples = (0..600).map(|i| Sample { t: i as f32, commit: Some(98.0), ram_free_mb: Some(120.0), ..Default::default() }).collect();
        let f = findings(&c);
        assert_eq!(f[0].id, "out-of-memory");
        assert_eq!(f[0].page, Some(Page::Memory));
        assert!(f[0].detail.contains("98%") && f[0].detail.contains("120 MB"), "{}", f[0].detail);
    }

    #[test]
    fn blue_screens() {
        let mut c = capture(Mode::Game);
        c.outcome = Outcome::BlueScreen;
        c.incidents = vec![Incident { code: Some(0x116), ..incident(700.0, IncidentKind::BlueScreen) }];
        assert_eq!(findings(&c)[0].title, "Ecrã azul: a gráfica falhou");
        c.incidents[0].code = Some(0xABCD);
        assert_eq!(findings(&c)[0].confidence, Low);
        c.incidents.clear();
        assert_eq!(findings(&c)[0].title, "O PC teve um ecrã azul");
    }

    #[test]
    fn power_loss_and_freeze_are_told_apart() {
        let mut c = capture(Mode::Game);
        c.outcome = Outcome::PowerLoss;
        assert_eq!(findings(&c)[0].title, "O PC desligou-se de repente");
        c.incidents = vec![incident(700.0, IncidentKind::Frozen)];
        assert_eq!(findings(&c)[0].title, "O PC congelou");
    }

    #[test]
    fn the_known_intel_defect_is_only_mentioned_after_a_crash() {
        let mut c = crashed("ntdll.dll", 0xC000_0005);
        c.pc.cpu = "13th Gen Intel(R) Core(TM) i9-13900K".into();
        assert!(findings(&c).iter().any(|f| f.id == "intel-instability"));
        c.outcome = Outcome::Closed;
        c.incidents.clear();
        assert!(findings(&c).is_empty());
    }

    #[test]
    fn a_normal_exit_finds_nothing() {
        assert!(findings(&capture(Mode::Game)).is_empty());
        let mut c = capture(Mode::Game);
        c.exit_code = Some(3);
        assert_eq!(findings(&c)[0].severity, Info);
    }
}
