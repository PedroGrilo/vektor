//! What the PC is doing right now: load, clocks, temperatures, memory and
//! disk. Read once a second while a game is being diagnosed, only through what
//! Windows and the graphics drivers expose; Vektor installs no driver for it.

mod afterburner;
#[cfg(windows)]
mod amd;
#[cfg(windows)]
mod counters;
#[cfg(windows)]
mod nvidia;

/// One reading of a graphics card. `None`: the driver does not report it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gpu {
    /// %
    pub usage: Option<f32>,
    /// °C
    pub temp: Option<f32>,
    pub hotspot: Option<f32>,
    pub mhz: Option<f32>,
    pub watts: Option<f32>,
    pub vram_used_mb: Option<f32>,
    pub vram_total_mb: Option<f32>,
    /// Slowing itself down because of heat.
    pub hot: Option<bool>,
}

/// Everything except the graphics card.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Machine {
    /// % of the whole processor
    pub cpu: Option<f32>,
    /// % of the busiest core
    pub cpu_core: Option<f32>,
    /// Speed of the fastest core, % of the processor's base speed.
    pub cpu_speed: Option<f32>,
    /// °C
    pub cpu_temp: Option<f32>,
    pub ram_free_mb: Option<f32>,
    /// Memory promised to programs, % of RAM plus page file.
    pub commit: Option<f32>,
    /// Pages read back from disk per second.
    pub paging: Option<f32>,
    /// Average time of a disk read in this second, slowest disk.
    pub disk_ms: Option<f32>,
    /// MSI Afterburner is polling the graphics card's power draw.
    pub gpu_power_polled: bool,
}

/// Index of the card that has done the most work so far: the one the game runs
/// on. Laptops and Ryzen desktops also have a graphics chip in the processor.
fn busiest(load: &mut Vec<f32>, now: &[Gpu]) -> Option<usize> {
    load.resize(now.len(), 0.0);
    for (total, gpu) in load.iter_mut().zip(now) {
        *total += gpu.usage.unwrap_or(0.0);
    }
    // The first one wins a tie.
    (0..load.len()).rev().max_by(|a, b| load[*a].total_cmp(&load[*b]))
}

#[cfg(windows)]
mod imp {
    use super::{Gpu, Machine, afterburner, amd, busiest, counters, nvidia};

    pub struct Sensors {
        nvidia: Option<nvidia::Nvml>,
        amd: Option<amd::PmLog>,
        counters: Option<counters::Counters>,
        load: Vec<f32>,
        /// Video memory of the main card according to Windows, MB.
        vram_mb: Option<f32>,
    }

    impl Sensors {
        /// Slow (loads the graphics drivers' libraries): call it before the game needs the PC.
        pub fn new(vram_mb: Option<u64>) -> Self {
            let nvidia = nvidia::Nvml::load();
            let amd = amd::PmLog::load();
            let no_driver = nvidia.is_none() && amd.is_none();
            Sensors { counters: counters::Counters::open(no_driver), nvidia, amd, load: Vec::new(), vram_mb: vram_mb.map(|v| v as f32) }
        }

        pub fn read(&mut self) -> (Machine, Option<Gpu>) {
            let mut machine = Machine::default();
            let mut from_windows = Gpu::default();
            if let Some(c) = &self.counters {
                (machine, from_windows) = c.read();
            }
            if let Some(a) = afterburner::read() {
                machine.cpu_temp = a.cpu_temp;
                machine.gpu_power_polled = a.reads_gpu_power;
            }

            let mut gpus = self.nvidia.as_ref().map(nvidia::Nvml::read).unwrap_or_default();
            gpus.extend(self.amd.as_ref().map(amd::PmLog::read).unwrap_or_default());
            let gpu = match busiest(&mut self.load, &gpus) {
                Some(i) => {
                    let mut g = gpus[i];
                    g.vram_used_mb = g.vram_used_mb.or(from_windows.vram_used_mb);
                    g.vram_total_mb = g.vram_total_mb.or(self.vram_mb);
                    Some(g)
                }
                None => from_windows.usage.is_some().then_some(Gpu { vram_total_mb: self.vram_mb, ..from_windows }),
            };
            (machine, gpu)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Whatever this PC has, asking must not fail and the numbers must make sense.
        #[test]
        fn readings_are_sane() {
            let mut s = Sensors::new(None);
            s.read();
            std::thread::sleep(std::time::Duration::from_millis(1100));
            let (m, g) = s.read();
            for v in [m.cpu, m.cpu_core, m.commit].into_iter().flatten() {
                assert!((0.0..=100.5).contains(&v), "{m:?}");
            }
            assert!(m.ram_free_mb.is_some_and(|v| v > 0.0), "{m:?}");
            // Wine has almost no counters; where there are some, the others must exist too.
            assert!(m.cpu.is_none() || m.paging.is_some(), "{m:?}");
            eprintln!("{m:?} {g:?}");
            assert!(g.and_then(|g| g.temp).is_none_or(|t| (1.0..130.0).contains(&t)), "{g:?}");
        }
    }
}

#[cfg(windows)]
pub use imp::Sensors;

#[cfg(test)]
mod tests {
    use super::*;

    fn at(usage: f32) -> Gpu {
        Gpu { usage: Some(usage), ..Default::default() }
    }

    #[test]
    fn follows_the_card_doing_the_work() {
        let mut load = Vec::new();
        assert_eq!(busiest(&mut load, &[]), None);
        assert_eq!(busiest(&mut load, &[at(0.0), at(0.0)]), Some(0));
        assert_eq!(busiest(&mut load, &[at(3.0), at(97.0)]), Some(1));
        // One idle second (a menu) does not switch cards.
        assert_eq!(busiest(&mut load, &[at(5.0), at(0.0)]), Some(1));
    }
}
