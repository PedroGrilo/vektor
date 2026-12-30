//! What Windows itself wrote down: crashes, graphics driver resets, blue
//! screens, hardware and disk errors, read from the System and Application
//! event logs. Parsing and classification are platform independent.

use serde::{Deserialize, Serialize};

use super::knowledge;

/// One log record, reduced to what the rules need.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Event {
    /// Unix seconds.
    pub time: f64,
    pub provider: String,
    pub id: u32,
    /// `<Data>` values in order, with their name when the record has one.
    pub data: Vec<(String, String)>,
}

impl Event {
    fn at(&self, i: usize) -> &str {
        self.data.get(i).map(|d| d.1.trim()).unwrap_or_default()
    }

    /// Value by name, or by position on Windows versions that do not name them.
    fn get(&self, name: &str, i: usize) -> &str {
        self.data.iter().find(|d| d.0 == name).map(|d| d.1.trim()).unwrap_or_else(|| self.at(i))
    }

    fn named(&self, name: &str) -> Option<&str> {
        self.data.iter().find(|d| d.0 == name).map(|d| d.1.trim())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IncidentKind {
    AppCrash,
    AppHang,
    /// The graphics driver stopped responding or reported an error.
    GpuReset,
    BlueScreen,
    /// The PC went down without Windows noticing why.
    PowerLoss,
    /// Switched off by holding the power button: it was probably frozen.
    Frozen,
    /// Hardware error that Windows could not correct.
    Hardware,
    /// Hardware error that was corrected.
    HardwareCorrected,
    Usb,
    Disk,
    LowMemory,
    CpuLimited,
    /// Somebody (or an update) restarted or shut down the PC.
    Restart,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    /// Unix seconds.
    pub time: f64,
    pub kind: IncidentKind,
    /// PT-PT, one line.
    pub title: String,
    /// Technical detail: provider, codes, modules.
    pub detail: String,
    /// Executable concerned, lowercase.
    pub app: Option<String>,
    pub module: Option<String>,
    pub code: Option<u32>,
    /// Repeated records merged into this one.
    pub count: u32,
}

// ---------- XML ----------

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let decoded = match &rest[1..end] {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e => e
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| e.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Attributes and text of the next `<tag ...>` in `xml`, and what follows it.
fn element<'a>(xml: &'a str, tag: &str) -> Option<(&'a str, &'a str, &'a str)> {
    let mut from = 0;
    loop {
        let open = from + xml[from..].find('<')?;
        let after = &xml[open + 1..];
        from = open + 1;
        let Some(body) = after.strip_prefix(tag) else { continue };
        if !body.starts_with(['>', ' ', '/', '\t', '\r', '\n']) {
            continue;
        }
        let close = body.find('>')?;
        let attrs = &body[..close];
        let rest = &body[close + 1..];
        if attrs.ends_with('/') {
            return Some((attrs.trim_end_matches('/'), "", rest));
        }
        let end = rest.find(&format!("</{tag}>"))?;
        return Some((attrs, &rest[..end], &rest[end..]));
    }
}

fn attribute(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(i) = rest.find(name) {
        let standalone = rest[..i].ends_with([' ', '\t', '\r', '\n']) || i == 0;
        rest = &rest[i + name.len()..];
        if let Some(v) = rest.trim_start().strip_prefix('=').map(str::trim_start)
            && standalone
            && let Some(q) = v.chars().next().filter(|c| *c == '\'' || *c == '"')
        {
            let v = &v[1..];
            return v.find(q).map(|e| unescape(&v[..e]));
        }
    }
    None
}

/// Unix seconds of an ISO 8601 UTC time ("2026-12-30T15:51:12.1234567Z").
pub fn parse_time(iso: &str) -> Option<f64> {
    let (date, time) = iso.trim().trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':');
    let (h, min) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let s: f64 = t.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || !(0..24).contains(&h) || !(0..60).contains(&min) || !(0.0..61.0).contains(&s) {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + h * 3600 + min * 60) as f64 + s)
}

pub fn parse_event(xml: &str) -> Option<Event> {
    let (_, system, _) = element(xml, "System")?;
    let provider = attribute(element(system, "Provider")?.0, "Name")?;
    let id = element(system, "EventID")?.1.trim().parse().ok()?;
    let time = parse_time(&attribute(element(system, "TimeCreated")?.0, "SystemTime")?)?;
    let mut data = Vec::new();
    if let Some((_, mut body, _)) = element(xml, "EventData") {
        while let Some((attrs, text, rest)) = element(body, "Data") {
            data.push((attribute(attrs, "Name").unwrap_or_default(), unescape(text)));
            body = rest;
        }
    }
    Some(Event { time, provider, id, data })
}

// ---------- classification ----------

fn hex(s: &str) -> Option<u32> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(t, 16).ok()
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase()
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

fn blue_screen(time: f64, code: u32, source: &str) -> Incident {
    let known = knowledge::bug_check(code);
    Incident {
        time,
        kind: IncidentKind::BlueScreen,
        title: match &known {
            Some(b) => format!("Ecrã azul {} (0x{code:X})", b.name),
            None => format!("Ecrã azul 0x{code:X}"),
        },
        detail: source.to_string(),
        app: None,
        module: None,
        code: Some(code),
        count: 1,
    }
}

/// Turn a record into an incident, or `None` when it is not a sign of trouble.
pub fn classify(ev: &Event) -> Option<Incident> {
    use IncidentKind::*;
    let provider = ev.provider.to_lowercase();
    let provider = provider.strip_prefix("microsoft-windows-").unwrap_or(&provider);
    let source = format!("{} {}", ev.provider, ev.id);
    let simple = |kind, title: &str| {
        Some(Incident { time: ev.time, kind, title: title.into(), detail: source.clone(), app: None, module: None, code: None, count: 1 })
    };
    match (provider, ev.id) {
        ("application error", 1000) => {
            let app = file_name(ev.get("AppName", 0));
            let module = file_name(ev.get("ModuleName", 3));
            let code = hex(ev.get("ExceptionCode", 6));
            Some(Incident {
                time: ev.time,
                kind: AppCrash,
                title: format!("{app} crashou"),
                detail: format!("{source} · módulo {module} · código 0x{:08X}", code.unwrap_or(0)),
                app: some(&app),
                module: some(&module),
                code,
                count: 1,
            })
        }
        ("application hang", 1002) => {
            let app = file_name(ev.get("AppName", 0));
            Some(Incident {
                time: ev.time,
                kind: AppHang,
                title: format!("{app} deixou de responder"),
                detail: source,
                app: some(&app),
                module: None,
                code: None,
                count: 1,
            })
        }
        // Reports without a crash of their own: kernel "live dumps" and blue screens.
        // The event name is the 3rd value and the stop code the 6th.
        ("windows error reporting", 1001) => {
            let code = hex(ev.get("P1", 5));
            match ev.get("EventName", 2).to_lowercase().as_str() {
                "livekernelevent" => {
                    let code = code?;
                    let area = knowledge::bug_check(code).map(|b| b.area);
                    let (kind, title) = match area {
                        Some(knowledge::Area::Gpu) => (GpuReset, "A gráfica deixou de responder"),
                        Some(knowledge::Area::Usb) => (Usb, "Erro no controlador USB"),
                        _ => return None,
                    };
                    Some(Incident {
                        time: ev.time,
                        kind,
                        title: title.into(),
                        detail: format!("LiveKernelEvent {code:X}"),
                        app: None,
                        module: None,
                        code: Some(code),
                        count: 1,
                    })
                }
                "bluescreen" => Some(blue_screen(ev.time, code?, "Windows Error Reporting")),
                _ => None,
            }
        }
        ("display", 4101) => simple(GpuReset, "O driver da gráfica deixou de responder e foi reiniciado"),
        ("nvlddmkm", 0 | 13 | 14 | 153) => simple(GpuReset, "Erro do driver da gráfica NVIDIA"),
        ("amdkmdag" | "amdkmdap" | "amdwddmg" | "atikmdag", _) => simple(GpuReset, "Erro do driver da gráfica AMD"),
        ("wer-systemerrorreporting" | "bugcheck", 1001) => {
            // "0x00000116 (0xffff..., 0x..., ...)"
            let code = hex(ev.get("param1", 0).split([' ', '(']).next()?)?;
            Some(blue_screen(ev.time, code, &source))
        }
        ("kernel-power", 41) => {
            let code: u32 = ev.named("BugcheckCode").unwrap_or_else(|| ev.at(0)).parse().unwrap_or(0);
            if code != 0 {
                return Some(blue_screen(ev.time, code, &source));
            }
            let held = ev.named("LongPowerButtonPressDetected") == Some("true")
                || ev.named("PowerButtonTimestamp").is_some_and(|t| t != "0" && !t.is_empty());
            if held { simple(Frozen, "O PC foi desligado no botão") } else { simple(PowerLoss, "O PC desligou-se sem aviso") }
        }
        ("eventlog", 6008) => simple(PowerLoss, "O PC desligou-se sem aviso"),
        ("user32", 1074) => simple(Restart, "O PC foi reiniciado ou desligado normalmente"),
        ("whea-logger", 1 | 18 | 20 | 46) => simple(Hardware, "Erro de hardware (WHEA)"),
        ("whea-logger", 17 | 19 | 47) => simple(HardwareCorrected, "Erro de hardware corrigido (WHEA)"),
        ("disk", 7 | 11 | 51 | 52 | 153 | 154) => simple(Disk, "Erro no disco"),
        ("stornvme" | "storahci" | "iastora" | "iastorac" | "iastoravc" | "iastorvd", 11 | 129) => {
            simple(Disk, "O disco deixou de responder por momentos")
        }
        ("ntfs", 55 | 137 | 140) => simple(Disk, "Erro no sistema de ficheiros"),
        ("resource-exhaustion-detector", 2004) => simple(LowMemory, "O Windows ficou sem memória"),
        ("kernel-processor-power", 37) => simple(CpuLimited, "A placa-mãe está a limitar o processador"),
        _ => None,
    }
}

/// Incidents in time order, with repeats within a minute merged into the first.
pub fn incidents(events: &[Event]) -> Vec<Incident> {
    const SAME_S: f64 = 60.0;
    const DOWN_S: f64 = 600.0;
    let mut all: Vec<Incident> = events.iter().filter_map(classify).collect();
    all.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut out: Vec<Incident> = Vec::new();
    for i in all {
        // Windows reports one blue screen or power cut through several providers at the
        // next start, minutes apart; the same code (or none) is the same event.
        let window = if matches!(i.kind, IncidentKind::BlueScreen | IncidentKind::PowerLoss) { DOWN_S } else { SAME_S };
        let same = |o: &&mut Incident| o.kind == i.kind && o.app == i.app && o.code == i.code && i.time - o.time <= window;
        match out.iter_mut().rev().find(same) {
            Some(o) => o.count += 1,
            None => out.push(i),
        }
    }
    // Both also show up as an unexpected shutdown: keep the record that says why.
    let why = |i: &Incident| matches!(i.kind, IncidentKind::BlueScreen | IncidentKind::Frozen);
    let known: Vec<f64> = out.iter().filter(|i| why(i)).map(|i| i.time).collect();
    out.retain(|i| i.kind != IncidentKind::PowerLoss || !known.iter().any(|t| (t - i.time).abs() <= DOWN_S));
    out
}

/// Records of the System and Application logs between two Unix times.
pub fn read(since: f64, until: f64) -> Vec<Event> {
    let mut v = imp::read(since, until);
    v.sort_by(|a, b| a.time.total_cmp(&b.time));
    v
}

#[cfg(windows)]
mod imp {
    use windows::Win32::System::EventLog::{
        EVT_HANDLE, EvtClose, EvtNext, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection, EvtRender, EvtRenderEventXml,
    };
    use windows::core::HSTRING;

    use super::{Event, parse_event};

    /// Newest records kept per log.
    const MAX_EVENTS: usize = 1000;
    const BATCH: usize = 32;
    const TIMEOUT_MS: u32 = 2000;

    struct Handle(EVT_HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: handle returned by the Evt* API and closed once.
            unsafe {
                let _ = EvtClose(self.0);
            }
        }
    }

    fn render(event: &Handle) -> Option<String> {
        let (mut used, mut props) = (0u32, 0u32);
        // First call only asks for the size.
        // SAFETY: valid handle and out-pointers.
        unsafe {
            let _ = EvtRender(None, event.0, EvtRenderEventXml.0, 0, None, &mut used, &mut props);
        }
        if used == 0 {
            return None;
        }
        let mut buf = vec![0u16; (used as usize).div_ceil(2)];
        let bytes = (buf.len() * 2) as u32;
        // SAFETY: `buf` holds `bytes` bytes.
        unsafe { EvtRender(None, event.0, EvtRenderEventXml.0, bytes, Some(buf.as_mut_ptr().cast()), &mut used, &mut props) }.ok()?;
        let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }

    fn query(channel: &str, filter: &str, out: &mut Vec<Event>) {
        let flags = EvtQueryChannelPath.0 | EvtQueryReverseDirection.0;
        // SAFETY: both strings outlive the call.
        let Ok(results) = (unsafe { EvtQuery(None, &HSTRING::from(channel), &HSTRING::from(filter), flags) }) else { return };
        let results = Handle(results);
        let mut seen = 0;
        while seen < MAX_EVENTS {
            let mut batch = [0isize; BATCH];
            let mut n = 0u32;
            // SAFETY: `batch` is a writable array and `n` an out-pointer.
            if unsafe { EvtNext(results.0, &mut batch, TIMEOUT_MS, 0, &mut n) }.is_err() || n == 0 {
                break;
            }
            for h in batch.iter().take(n as usize) {
                let event = Handle(EVT_HANDLE(*h));
                out.extend(render(&event).as_deref().and_then(parse_event));
            }
            seen += n as usize;
        }
    }

    pub fn read(since: f64, until: f64) -> Vec<Event> {
        let iso = |t: f64| crate::memory::iso8601_from_unix(t.max(0.0) as u64);
        let time = format!("TimeCreated[@SystemTime>='{}' and @SystemTime<='{}']", iso(since), iso(until + 1.0));
        let mut out = Vec::new();
        // Errors and warnings, plus "User32 1074" (somebody restarted the PC), which is informational.
        query("System", &format!("*[System[(Level=1 or Level=2 or Level=3 or EventID=1074) and {time}]]"), &mut out);
        let crash = "Provider[@Name='Application Error' or @Name='Application Hang' or @Name='Windows Error Reporting']";
        query("Application", &format!("*[System[{crash} and {time}]]"), &mut out);
        out
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn read(_: f64, _: f64) -> Vec<super::Event> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xml(provider: &str, id: &str, time: &str, data: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System><Provider Name='{provider}' Guid='{{a0e9b465-b939-57d7-b27d-95d8e925ff57}}'/>{id}<Version>0</Version><Level>2</Level><Task>100</Task><TimeCreated SystemTime='{time}'/><EventRecordID>7</EventRecordID><Channel>Application</Channel><Computer>PC</Computer><Security/></System><EventData>{data}</EventData></Event>"
        )
    }

    fn ev(provider: &str, id: u32, data: &[(&str, &str)]) -> Event {
        Event { time: 1000.0, provider: provider.into(), id, data: data.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect() }
    }

    const CRASH: &[(&str, &str)] = &[
        ("", "acs.exe"), ("", "1.16.4.0"), ("", "5f5b2a1c"), ("", "nvwgf2umx.dll"), ("", "32.0.15.6614"), ("", "6712"), ("", "c0000005"),
        ("", "00000000001a2b3c"), ("", "0x2f10"), ("", "0x1db5"), ("", "D:\\Steam\\acs.exe"), ("", "C:\\Windows\\nvwgf2umx.dll"),
    ];

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_time("2026-10-15T17:24:24Z"), Some(1_792_085_064.0));
        assert!((parse_time("2026-10-15T17:24:24.5000000Z").unwrap() - 1_792_085_064.5).abs() < 1e-6);
        for bad in ["", "2026-10-15", "2026-13-01T00:00:00Z", "xT:", "2026-10-15T25:00:00Z"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn parses_named_and_positional_data() {
        let named = xml(
            "Application Error",
            "<EventID>1000</EventID>",
            "2026-12-30T15:51:12.1234567Z",
            "<Data Name='AppName'>acs.exe</Data><Data Name='AppVersion'>1.0</Data><Data Name='ModuleName'>a &amp; b&#x2E;dll</Data><Data Name='ExceptionCode'>c0000005</Data><Data/>",
        );
        let e = parse_event(&named).unwrap();
        assert_eq!((e.provider.as_str(), e.id), ("Application Error", 1000));
        assert_eq!(e.get("ModuleName", 3), "a & b.dll");
        assert_eq!(e.data.len(), 5);
        let i = classify(&e).unwrap();
        assert_eq!(i.app.as_deref(), Some("acs.exe"));
        assert_eq!(i.code, Some(0xC000_0005));

        let positional = xml(
            "Microsoft-Windows-Kernel-Power",
            "<EventID Qualifiers='0'>41</EventID>",
            "2026-12-30T15:51:12Z",
            "<Data>278</Data><Data>0x0</Data>",
        );
        let i = classify(&parse_event(&positional).unwrap()).unwrap();
        assert_eq!((i.kind, i.code), (IncidentKind::BlueScreen, Some(278)));
    }

    /// Whatever is in this PC's log, reading it must not fail.
    #[test]
    fn reading_the_log_is_harmless() {
        let v = read(0.0, 4_000_000_000.0);
        assert!(v.windows(2).all(|w| w[0].time <= w[1].time));
        incidents(&v);
    }

    #[test]
    fn garbage_xml_is_none() {
        for bad in ["", "<", "<Event>", "<Event><System></System></Event>", "<Event><System><Provider Name='x'/><EventID>a</EventID>"] {
            assert_eq!(parse_event(bad), None, "{bad}");
        }
        assert_eq!(unescape("a &bad; & b &#99999999; &lt"), "a &bad; & b &#99999999; &lt");
    }

    #[test]
    fn game_crash() {
        let i = classify(&ev("Application Error", 1000, CRASH)).unwrap();
        assert_eq!(i.kind, IncidentKind::AppCrash);
        assert_eq!(i.module.as_deref(), Some("nvwgf2umx.dll"));
        assert_eq!(i.code, Some(0xC000_0005));
    }

    #[test]
    fn live_kernel_events() {
        let wer = |name, p1| ev("Windows Error Reporting", 1001, &[("", ""), ("", "0"), ("", name), ("", "x"), ("", "0"), ("", p1)]);
        assert_eq!(classify(&wer("LiveKernelEvent", "141")).unwrap().kind, IncidentKind::GpuReset);
        assert_eq!(classify(&wer("LiveKernelEvent", "144")).unwrap().kind, IncidentKind::Usb);
        assert_eq!(classify(&wer("LiveKernelEvent", "15e")), None);
        assert_eq!(classify(&wer("APPCRASH", "acs.exe")), None);
        assert_eq!(classify(&wer("BlueScreen", "116")).unwrap().code, Some(0x116));
    }

    #[test]
    fn power_problems() {
        let kp = |data| classify(&ev("Microsoft-Windows-Kernel-Power", 41, data)).unwrap();
        assert_eq!(kp(&[("BugcheckCode", "0"), ("PowerButtonTimestamp", "0")]).kind, IncidentKind::PowerLoss);
        assert_eq!(kp(&[("BugcheckCode", "0"), ("PowerButtonTimestamp", "133")]).kind, IncidentKind::Frozen);
        assert_eq!(kp(&[("BugcheckCode", "0"), ("LongPowerButtonPressDetected", "true")]).kind, IncidentKind::Frozen);
        let bc = ev("Microsoft-Windows-WER-SystemErrorReporting", 1001, &[("param1", "0x00000124 (0x0000000000000000, 0xffff)"), ("param2", "C:\\Windows\\MEMORY.DMP")]);
        assert_eq!(classify(&bc).unwrap().code, Some(0x124));
    }

    #[test]
    fn routine_records_are_ignored() {
        for (p, id) in [("Service Control Manager", 7031), ("nvlddmkm", 1), ("disk", 1), ("Microsoft-Windows-WHEA-Logger", 5), ("DCOM", 10016)] {
            assert_eq!(classify(&ev(p, id, &[])), None, "{p} {id}");
        }
    }

    #[test]
    fn repeats_are_merged() {
        let at = |t: f64, p: &str, id| Event { time: t, ..ev(p, id, &[]) };
        let v = incidents(&[at(105.0, "nvlddmkm", 153), at(100.0, "nvlddmkm", 153), at(106.0, "Display", 4101), at(900.0, "nvlddmkm", 153)]);
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].time, v[0].count), (100.0, 3));
    }

    #[test]
    fn the_record_that_says_why_hides_the_power_loss() {
        let v = incidents(&[
            Event { time: 100.0, ..ev("EventLog", 6008, &[]) },
            Event { time: 101.0, ..ev("Microsoft-Windows-Kernel-Power", 41, &[("BugcheckCode", "278")]) },
            Event { time: 130.0, ..ev("Microsoft-Windows-WER-SystemErrorReporting", 1001, &[("param1", "0x00000116 (0x0)")]) },
        ]);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].kind, v[0].count), (IncidentKind::BlueScreen, 2));

        let v = incidents(&[
            Event { time: 100.0, ..ev("EventLog", 6008, &[]) },
            Event { time: 101.0, ..ev("Microsoft-Windows-Kernel-Power", 41, &[("BugcheckCode", "0"), ("PowerButtonTimestamp", "133")]) },
        ]);
        assert_eq!(v.iter().map(|i| i.kind).collect::<Vec<_>>(), [IncidentKind::Frozen]);
    }
}
