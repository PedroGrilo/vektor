//! From numbers to causes. Every rule looks at one thing, says what it saw and
//! how sure it is; none of them guesses without evidence. Pure functions, so
//! each one is tested with made-up recordings.
//!
//! Texts are shown to the user (PT-PT).

mod crash;
mod health;
mod stutter;

pub use crash::{Ended, outcome};
pub use stutter::playing;

use super::knowledge::{self, Area};
use super::report::{Capture, Confidence, Finding, Mode, Outcome, Page, Severity, peak};

/// Everything the recording says, most important first.
pub fn analyse(c: &Capture) -> Vec<Finding> {
    let mut out = Vec::new();
    if c.mode != Mode::Latency {
        out.extend(crash::findings(c));
        out.extend(stutter::findings(c));
    }
    out.extend(health::findings(c, &out));
    let problems = out.iter().filter(|f| f.severity <= Severity::Warning).count();
    if problems == 0 {
        out.push(all_good(c));
    } else {
        out.extend(recent_changes(c));
    }
    // Stable: within the same level the order above holds.
    out.sort_by_key(|f| (f.severity, f.confidence));
    out
}

/// What this test could not measure, so silence is not mistaken for good news.
pub fn notes(c: &Capture) -> Vec<String> {
    let mut v = Vec::new();
    if c.mode != Mode::Latency {
        if c.frames.is_none() {
            v.push("FPS por medir: o Vektor só os vê em jogos com DirectX 10, 11 ou 12.".to_string());
        }
        if peak(&c.samples, |s| s.cpu_temp).is_none() {
            let power = if c.pc.gpu.to_uppercase().contains("NVIDIA") { " Desliga nele a leitura do consumo (Power), que causa engasgos em muitas NVIDIA." } else { "" };
            v.push(format!("Temperatura do processador por medir: o Windows não a dá. Abre o MSI Afterburner antes do próximo teste e o Vektor lê-a de lá.{power}"));
        }
        if peak(&c.samples, |s| s.gpu_temp).is_none() {
            v.push("Temperatura da gráfica por medir: o driver não a comunicou.".into());
        }
    }
    if c.drivers.is_empty() {
        v.push("Latência dos drivers por medir: o Windows não deixou iniciar essa captura.".into());
    } else if c.lost_events > 0 {
        v.push(format!("O PC esteve tão ocupado que {} registos de drivers se perderam: os números podem estar por baixo.", c.lost_events));
    }
    v
}

fn all_good(c: &Capture) -> Finding {
    if c.mode == Mode::Latency {
        let worst = c.drivers.iter().max_by(|a, b| a.max_ms.total_cmp(&b.max_ms));
        return match worst {
            Some(d) => Finding {
                detail: format!("O mais lento foi {} ({}), com {} no pior caso.", d.label, d.name, ms(d.max_ms)),
                ..good("Os drivers estão a responder bem")
            },
            // The capture failed: that is not good news about the drivers.
            None => Finding {
                id: "not-measured".into(),
                severity: Severity::Info,
                detail: "O Windows não deixou iniciar a captura. Fecha outros programas de medição, como o LatencyMon, e tenta outra vez.".into(),
                ..good("Não foi possível medir os drivers")
            },
        };
    }
    let mut seen = Vec::new();
    match &c.frames {
        Some(f) => {
            seen.push(count(f.stutters, "engasgo", "engasgos"));
            seen.push(format!("média de {} FPS", num(f.avg_fps)));
        }
        None => seen.push("nenhum erro registado".into()),
    }
    if let Some(t) = peak(&c.samples, |s| s.gpu_temp) {
        seen.push(format!("gráfica até {} °C", num(f64::from(t))));
    }
    if let Some(t) = peak(&c.samples, |s| s.cpu_temp) {
        seen.push(format!("processador até {} °C", num(f64::from(t))));
    }
    let detail = format!("Em {}: {}.", span(c.duration_s), seen.join(", "));
    Finding {
        detail,
        actions: vec!["Se o problema só aparece de vez em quando, deixa o diagnóstico ligado até voltar a acontecer.".into()],
        ..good(if c.frames.is_some() { "Sem sinais de problemas nesta sessão" } else { "Nenhuma falha, mas os engasgos ficaram por medir" })
    }
}

fn good(title: &str) -> Finding {
    Finding {
        id: "good".into(),
        severity: Severity::Good,
        confidence: Confidence::High,
        title: title.into(),
        detail: String::new(),
        actions: Vec::new(),
        page: None,
    }
}

/// Optimizations from the last days are worth a second look when something is wrong.
fn recent_changes(c: &Capture) -> Option<Finding> {
    if c.changes.is_empty() {
        return None;
    }
    let mut names: Vec<String> =
        c.changes.iter().rev().take(5).map(|x| if x.applied { x.title.clone() } else { format!("{} (revertida)", x.title) }).collect();
    if c.changes.len() > names.len() {
        names.push(format!("e mais {}", c.changes.len() - names.len()));
    }
    Some(Finding {
        id: "recent-changes".into(),
        severity: Severity::Info,
        confidence: Confidence::Low,
        title: "Houve mudanças recentes no Vektor".into(),
        detail: format!("Nos últimos 7 dias: {}.", names.join(", ")),
        actions: vec!["Se o problema começou depois delas, reverte-as uma a uma e repete o teste.".into()],
        page: Some(Page::Restore),
    })
}

// ---------- shared by the rules ----------

fn finding(id: &str, severity: Severity, confidence: Confidence, title: impl Into<String>, detail: impl Into<String>, area: Area) -> Finding {
    Finding {
        id: id.into(),
        severity,
        confidence,
        title: title.into(),
        detail: detail.into(),
        actions: knowledge::actions(area).iter().map(|a| a.to_string()).collect(),
        page: None,
    }
}

/// Decimal comma, and no more digits than the value deserves.
pub fn num(v: f64) -> String {
    let s = if v.abs() < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    let s = s.strip_suffix(".0").map(str::to_string).unwrap_or(s);
    s.replace('.', ",")
}

/// Milliseconds: short ones keep two decimals, like LatencyMon.
pub fn ms(v: f64) -> String {
    let s = if v < 10.0 { format!("{v:.2}").replace('.', ",") } else { num(v) };
    format!("{s} ms")
}

pub fn span(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, 0) => format!("{m} min"),
        (0, m, s) => format!("{m} min {s} s"),
        (h, 0, _) => format!("{h} h"),
        (h, m, _) => format!("{h} h {m} min"),
    }
}

pub fn count(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn percent(share: f64) -> String {
    format!("{:.0}%", share * 100.0)
}

/// The game ended badly.
fn went_wrong(o: Outcome) -> bool {
    matches!(o, Outcome::Crash | Outcome::Hang | Outcome::BlueScreen | Outcome::PowerLoss)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::report::tests::capture;
    use crate::diag::report::{Driver, RecentChange, Sample};
    use crate::fps::stats::Summary;

    #[test]
    fn numbers_read_well_in_portuguese() {
        assert_eq!((num(6.84).as_str(), num(143.6).as_str(), num(3.0).as_str()), ("6,8", "144", "3"));
        assert_eq!((ms(0.4), ms(12.4)), ("0,40 ms".into(), "12 ms".into()));
        assert_eq!([45.0, 60.0, 200.0, 3600.0, 4293.0].map(span), ["45 s", "1 min", "3 min 20 s", "1 h", "1 h 11 min"]);
        assert_eq!(count(1, "engasgo", "engasgos"), "1 engasgo");
    }

    #[test]
    fn a_clean_session_says_so() {
        let mut c = capture(Mode::Game);
        c.frames = Some(Summary { frames: 60_000, duration_s: 600.0, avg_fps: 144.0, p1_fps: 120.0, p01_fps: 95.0, stutters: 1 });
        c.samples = (0..600).map(|i| Sample { t: i as f32, focused: true, fps: Some(144.0), gpu_temp: Some(68.0), gpu_hot: Some(false), ..Default::default() }).collect();
        c.changes = vec![RecentChange { date: "x".into(), title: "HAGS".into(), applied: true }];
        let f = analyse(&c);
        assert_eq!(f[0].id, "good");
        assert_eq!(f[0].detail, "Em 10 min: 1 engasgo, média de 144 FPS, gráfica até 68 °C.");
        // Nothing to blame the changes for.
        assert!(f.iter().all(|f| f.id != "recent-changes"));
        // Without frames nobody can say the game ran well.
        c.frames = None;
        assert_eq!(analyse(&c)[0].title, "Nenhuma falha, mas os engasgos ficaram por medir");
    }

    #[test]
    fn a_latency_test_that_measured_nothing_is_not_good_news() {
        let mut c = capture(Mode::Latency);
        assert_eq!((analyse(&c)[0].id.as_str(), analyse(&c)[0].severity), ("not-measured", Severity::Info));
        c.drivers = vec![Driver { name: "ndis.sys".into(), label: "placa de rede".into(), max_ms: 0.31, ..Default::default() }];
        assert_eq!(analyse(&c)[0].severity, Severity::Good);
        assert!(analyse(&c)[0].detail.contains("0,31 ms"));
    }

    #[test]
    fn unmeasured_things_are_admitted() {
        let mut c = capture(Mode::Game);
        assert_eq!(notes(&c).len(), 4);
        c.drivers = vec![Driver { name: "a.sys".into(), ..Default::default() }];
        c.lost_events = 12;
        assert!(notes(&c).iter().any(|n| n.contains("12 registos")));
        c.mode = Mode::Latency;
        c.lost_events = 0;
        assert!(notes(&c).is_empty());
    }
}
