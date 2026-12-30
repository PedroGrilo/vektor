//! Time each driver spends in interrupts (ISR) and deferred calls (DPC): the
//! numbers LatencyMon shows. While one of these runs on a core, nothing else
//! does, so a long one delays the game's next frame.
//!
//! Platform independent: `kernel` feeds it with the raw events.

use super::frames::Stutter;

/// Calls at least this long are kept one by one, to match them with stutters.
const LONG_MS: f64 = 0.5;
const MAX_LONG: usize = 50_000;
/// Anything longer than this is a bad timestamp.
const ABSURD_S: i64 = 10;
/// A driver explains a stutter when its calls fill this share of the delay.
const EXPLAINS: f64 = 1.0 / 3.0;
pub const UNKNOWN: &str = "desconhecido";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Isr,
    Dpc,
}

/// A loaded kernel module (driver).
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub base: u64,
    pub end: u64,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DriverStat {
    /// File name, lowercase (e.g. "nvlddmkm.sys").
    pub name: String,
    pub path: String,
    pub isr: u64,
    pub dpc: u64,
    max: i64,
    total: i64,
    /// Calls of 1 ms or more.
    pub over_1ms: u32,
}

#[derive(Debug, Clone, Copy)]
struct Long {
    start: i64,
    end: i64,
    driver: usize,
    cpu: u16,
}

/// Totals since the last [`LatencyLog::take_second`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Second {
    pub worst_ms: f32,
    pub interrupts: u32,
}

#[derive(Clone)]
pub struct LatencyLog {
    freq: i64,
    /// (base, end, index in `drivers`), sorted by base
    ranges: Vec<(u64, u64, usize)>,
    /// The first entry collects addresses outside every known module.
    drivers: Vec<DriverStat>,
    long: Vec<Long>,
    second: Second,
    unknown: u64,
}

fn file_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase()
}

impl LatencyLog {
    pub fn new(freq: i64, modules: Vec<Module>) -> Self {
        let mut log = LatencyLog {
            freq: freq.max(1),
            ranges: Vec::new(),
            drivers: vec![DriverStat { name: UNKNOWN.into(), ..Default::default() }],
            long: Vec::new(),
            second: Second::default(),
            unknown: 0,
        };
        log.set_modules(modules);
        log
    }

    /// Replace the address map, keeping what was already counted per driver.
    pub fn set_modules(&mut self, modules: Vec<Module>) {
        self.ranges.clear();
        for m in modules.into_iter().filter(|m| m.base != 0 && m.end > m.base) {
            let name = file_name(&m.path);
            let i = self.drivers.iter().position(|d| d.name == name).unwrap_or_else(|| {
                self.drivers.push(DriverStat { name, path: m.path, ..Default::default() });
                self.drivers.len() - 1
            });
            self.ranges.push((m.base, m.end, i));
        }
        self.ranges.sort_unstable_by_key(|r| r.0);
    }

    fn driver_of(&self, address: u64) -> usize {
        let i = self.ranges.partition_point(|r| r.0 <= address);
        match i.checked_sub(1).map(|i| self.ranges[i]) {
            Some((_, end, driver)) if address < end => driver,
            _ => 0,
        }
    }

    pub fn record(&mut self, kind: Kind, cpu: u16, start: i64, end: i64, routine: u64) {
        let ticks = end.saturating_sub(start);
        if !(0..self.freq.saturating_mul(ABSURD_S)).contains(&ticks) {
            return;
        }
        let i = self.driver_of(routine);
        if i == 0 {
            self.unknown += 1;
        }
        let ms = self.ms(ticks);
        let d = &mut self.drivers[i];
        match kind {
            Kind::Isr => {
                d.isr += 1;
                self.second.interrupts += 1;
            }
            Kind::Dpc => d.dpc += 1,
        }
        d.max = d.max.max(ticks);
        d.total += ticks;
        d.over_1ms += u32::from(ms >= 1.0);
        self.second.worst_ms = self.second.worst_ms.max(ms as f32);
        if ms >= LONG_MS && self.long.len() < MAX_LONG {
            self.long.push(Long { start, end, driver: i, cpu });
        }
    }

    fn ms(&self, ticks: i64) -> f64 {
        ticks as f64 * 1000.0 / self.freq as f64
    }

    /// Calls outside every known module since the last call: a driver was
    /// probably loaded after the map was read (anti-cheats load with the game).
    pub fn take_unknown(&mut self) -> u64 {
        std::mem::take(&mut self.unknown)
    }

    pub fn take_second(&mut self) -> Second {
        std::mem::take(&mut self.second)
    }

    /// Drivers that ran, slowest single call first.
    pub fn drivers(&self) -> Vec<&DriverStat> {
        let mut v: Vec<&DriverStat> = self.drivers.iter().filter(|d| d.isr + d.dpc > 0).collect();
        v.sort_by_key(|d| std::cmp::Reverse(d.max));
        v
    }

    pub fn max_ms(&self, d: &DriverStat) -> f64 {
        self.ms(d.max)
    }

    pub fn total_ms(&self, d: &DriverStat) -> f64 {
        self.ms(d.total)
    }

    /// Slowest driver so far, for the live view.
    pub fn worst(&self) -> Option<(&str, f64)> {
        let d = self.drivers.iter().max_by_key(|d| d.max).filter(|d| d.max > 0)?;
        Some((&d.name, self.ms(d.max)))
    }

    /// How many of these stutters each driver explains, most first. A stutter
    /// counts when long calls inside that frame, on one core, add up to at
    /// least a third of the delay.
    pub fn explain(&self, stutters: &[Stutter]) -> Vec<(String, u32)> {
        let mut long = self.long.clone();
        long.sort_unstable_by_key(|l| l.end);
        let longest = long.iter().map(|l| l.end - l.start).max().unwrap_or(0);
        let mut hits = vec![0u32; self.drivers.len()];
        for s in stutters {
            let from = s.end - (f64::from(s.ms) * self.freq as f64 / 1000.0) as i64;
            let delay = f64::from(s.ms - s.base_ms);
            // (cpu, driver, ms)
            let mut inside: Vec<(u16, usize, f64)> = Vec::new();
            for l in &long[long.partition_point(|l| l.end <= from)..] {
                // Sorted by end: from here on every call starts after the frame.
                if l.end - longest > s.end {
                    break;
                }
                let overlap = l.end.min(s.end) - l.start.max(from);
                if overlap > 0 {
                    inside.push((l.cpu, l.driver, self.ms(overlap)));
                }
            }
            let busiest = inside.iter().map(|c| c.0).max_by(|a, b| {
                let sum = |cpu| inside.iter().filter(|c| c.0 == cpu).map(|c| c.2).sum::<f64>();
                sum(*a).total_cmp(&sum(*b))
            });
            let Some(cpu) = busiest else { continue };
            let on_cpu: Vec<_> = inside.iter().filter(|c| c.0 == cpu).collect();
            if on_cpu.iter().map(|c| c.2).sum::<f64>() < delay * EXPLAINS {
                continue;
            }
            let main = on_cpu.iter().map(|c| c.1).max_by(|a, b| {
                let sum = |d| on_cpu.iter().filter(|c| c.1 == d).map(|c| c.2).sum::<f64>();
                sum(*a).total_cmp(&sum(*b))
            });
            if let Some(d) = main {
                hits[d] += 1;
            }
        }
        let mut out: Vec<(String, u32)> =
            hits.into_iter().enumerate().filter(|(_, n)| *n > 0).map(|(i, n)| (self.drivers[i].name.clone(), n)).collect();
        out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQ: i64 = 10_000_000;
    const MS: i64 = FREQ / 1000;

    fn module(base: u64, size: u64, path: &str) -> Module {
        Module { base, end: base + size, path: path.into() }
    }

    fn log() -> LatencyLog {
        LatencyLog::new(
            FREQ,
            vec![
                module(0x5000, 0x1000, r"\SystemRoot\System32\drivers\NVLDDMKM.sys"),
                module(0x1000, 0x1000, r"\SystemRoot\system32\ntoskrnl.exe"),
            ],
        )
    }

    fn stutter(end: i64, ms: f32) -> Stutter {
        Stutter { end, ms, base_ms: 7.0 }
    }

    #[test]
    fn addresses_map_to_drivers() {
        let mut l = log();
        l.record(Kind::Dpc, 0, 0, MS, 0x5000);
        l.record(Kind::Dpc, 0, 0, MS, 0x5fff);
        l.record(Kind::Isr, 0, 0, MS, 0x6000); // just past the end
        l.record(Kind::Isr, 0, 0, MS, 0x10); // before every module
        let d = l.drivers();
        assert_eq!(d.iter().find(|d| d.name == "nvlddmkm.sys").unwrap().dpc, 2);
        assert_eq!(d.iter().find(|d| d.name == UNKNOWN).unwrap().isr, 2);
        assert_eq!(l.take_unknown(), 2);
        assert_eq!(l.take_unknown(), 0);
    }

    #[test]
    fn counts_and_durations() {
        let mut l = log();
        l.record(Kind::Dpc, 0, 100, 100 + MS / 2, 0x5000);
        l.record(Kind::Dpc, 0, 100, 100 + 3 * MS, 0x5000);
        l.record(Kind::Isr, 0, 100, 100 + MS / 100, 0x1000);
        let d = l.drivers()[0].clone();
        assert_eq!(d.name, "nvlddmkm.sys");
        assert!((l.max_ms(&d) - 3.0).abs() < 1e-6);
        assert!((l.total_ms(&d) - 3.5).abs() < 1e-6);
        assert_eq!(d.over_1ms, 1);
        assert_eq!(l.worst().map(|w| w.0), Some("nvlddmkm.sys"));
        let s = l.take_second();
        assert_eq!(s.interrupts, 1);
        assert!((s.worst_ms - 3.0).abs() < 1e-3);
        assert_eq!(l.take_second(), Second::default());
    }

    #[test]
    fn bad_timestamps_are_dropped() {
        let mut l = log();
        l.record(Kind::Dpc, 0, 500, 400, 0x5000);
        l.record(Kind::Dpc, 0, 0, FREQ * 60, 0x5000);
        assert!(l.drivers().is_empty());
        assert!(l.worst().is_none());
    }

    #[test]
    fn reloading_the_map_keeps_the_counts() {
        let mut l = log();
        l.record(Kind::Dpc, 0, 0, MS, 0x5000);
        l.set_modules(vec![module(0x9000, 0x1000, r"\SystemRoot\System32\drivers\nvlddmkm.sys"), module(0, 0x10, "zero")]);
        l.record(Kind::Dpc, 0, 0, MS, 0x9001);
        assert_eq!(l.drivers()[0].dpc, 2);
        assert_eq!(l.drivers().len(), 1);
    }

    #[test]
    fn explains_the_stutters_it_caused() {
        let mut l = log();
        // Frame of 27 ms ending at 100 ms; a 12 ms DPC sits inside it.
        l.record(Kind::Dpc, 2, 80 * MS, 92 * MS, 0x5000);
        // The same DPC long before another stutter explains nothing there.
        let s = [stutter(100 * MS, 27.0), stutter(500 * MS, 27.0)];
        assert_eq!(l.explain(&s), vec![("nvlddmkm.sys".to_string(), 1)]);
    }

    #[test]
    fn short_calls_do_not_take_the_blame() {
        let mut l = log();
        l.record(Kind::Dpc, 2, 80 * MS, 81 * MS, 0x5000); // 1 ms of a 20 ms delay
        assert!(l.explain(&[stutter(100 * MS, 27.0)]).is_empty());
    }

    #[test]
    fn time_on_different_cores_does_not_add_up() {
        let mut l = log();
        for cpu in 0..8 {
            l.record(Kind::Dpc, cpu, 80 * MS, 81 * MS, 0x5000);
        }
        assert!(l.explain(&[stutter(100 * MS, 27.0)]).is_empty());
        for i in 0..8 {
            l.record(Kind::Dpc, 1, (82 + i) * MS, (83 + i) * MS, 0x1000);
        }
        assert_eq!(l.explain(&[stutter(100 * MS, 27.0)]), vec![("ntoskrnl.exe".to_string(), 1)]);
    }
}
