//! Frame times of the game being diagnosed: figures for each second of the
//! timeline and the list of frames that stuttered. Platform independent.
//!
//! Unlike the FPS monitor's counter (frames over 2.5x the median of the whole
//! recording), a stutter here is judged against the frames right before it, so
//! a menu at 400 FPS does not turn normal play at 120 FPS into stutter.

use crate::fps::stats::{Recorder, Summary};

/// Recent frames that define what is normal right now.
const WINDOW: usize = 120;
/// Frames between two updates of the baseline.
const REFRESH: u32 = 30;
/// A stutter takes this many times the recent typical frame...
const FACTOR: f32 = 2.5;
/// ...and at least this much longer: at 400 FPS a 6 ms frame is not something anyone sees.
const MIN_EXTRA_MS: f32 = 8.0;
/// Longer gaps are loading screens, alt-tab or a freeze, not frames.
const MAX_FRAME_MS: f32 = 1000.0;
/// This many slow frames in a row are a new frame rate, not separate stutters.
const REGIME: u32 = 4;
const MAX_STUTTERS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stutter {
    /// Tick at which the slow frame was presented.
    pub end: i64,
    pub ms: f32,
    /// Typical frame time just before it.
    pub base_ms: f32,
}

/// Totals since the last [`FrameLog::take_second`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Second {
    pub frames: u32,
    pub ms: f32,
    pub worst_ms: f32,
    pub stutters: u32,
}

impl Second {
    pub fn fps(&self) -> Option<f32> {
        (self.ms > 0.0).then(|| self.frames as f32 * 1000.0 / self.ms)
    }
}

pub struct FrameLog {
    recorder: Recorder,
    last: Option<i64>,
    window: Vec<f32>,
    next: usize,
    until_refresh: u32,
    base_ms: f32,
    /// Slow frames in a row, the current one included.
    run: u32,
    stutters: Vec<Stutter>,
    /// Gaps of over a second, in ticks (end of the gap) and seconds.
    freezes: Vec<(i64, f32)>,
    second: Second,
}

impl Default for FrameLog {
    fn default() -> Self {
        FrameLog {
            recorder: Recorder::default(),
            last: None,
            window: Vec::with_capacity(WINDOW),
            next: 0,
            until_refresh: 0,
            base_ms: 0.0,
            run: 0,
            stutters: Vec::new(),
            freezes: Vec::new(),
            second: Second::default(),
        }
    }
}

impl FrameLog {
    /// Record a present at `tick` on a clock of `freq` ticks per second.
    pub fn push(&mut self, tick: i64, freq: i64) {
        self.recorder.push(tick, freq);
        let Some(prev) = self.last.replace(tick) else { return };
        if freq <= 0 || tick <= prev {
            return;
        }
        let ms = ((tick - prev) as f64 * 1000.0 / freq as f64) as f32;
        if ms > MAX_FRAME_MS {
            self.freezes.push((tick, ms / 1000.0));
            self.restart_baseline();
            return;
        }
        self.second.frames += 1;
        self.second.ms += ms;
        self.second.worst_ms = self.second.worst_ms.max(ms);

        let slow = self.base_ms > 0.0 && ms > self.base_ms * FACTOR && ms - self.base_ms >= MIN_EXTRA_MS;
        if !slow {
            self.run = 0;
        } else {
            self.run += 1;
            if self.run >= REGIME {
                // Keep only the first of the run: the frame rate changed.
                let extra = (REGIME as usize - 2).min(self.stutters.len());
                self.stutters.truncate(self.stutters.len() - extra);
                self.second.stutters = self.second.stutters.saturating_sub(extra as u32);
                self.restart_baseline();
            } else if self.stutters.len() < MAX_STUTTERS {
                self.stutters.push(Stutter { end: tick, ms, base_ms: self.base_ms });
                self.second.stutters += 1;
            }
        }
        self.learn(ms);
    }

    fn restart_baseline(&mut self) {
        self.window.clear();
        self.next = 0;
        self.until_refresh = 0;
        self.base_ms = 0.0;
        self.run = 0;
    }

    fn learn(&mut self, ms: f32) {
        if self.window.len() < WINDOW {
            self.window.push(ms);
        } else {
            self.window[self.next] = ms;
            self.next = (self.next + 1) % WINDOW;
        }
        // No baseline until half the window is known.
        if self.window.len() < WINDOW / 2 {
            return;
        }
        if self.until_refresh == 0 {
            let mut v = self.window.clone();
            let mid = v.len() / 2;
            self.base_ms = *v.select_nth_unstable_by(mid, f32::total_cmp).1;
            self.until_refresh = REFRESH;
        }
        self.until_refresh -= 1;
    }

    pub fn take_second(&mut self) -> Second {
        std::mem::take(&mut self.second)
    }

    pub fn stutter_count(&self) -> usize {
        self.stutters.len()
    }

    pub fn stutters(&self) -> &[Stutter] {
        &self.stutters
    }

    pub fn freezes(&self) -> &[(i64, f32)] {
        &self.freezes
    }

    pub fn summary(&self) -> Option<Summary> {
        self.recorder.summary()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQ: i64 = 10_000_000;

    fn record(frames_ms: impl IntoIterator<Item = f64>) -> FrameLog {
        let mut log = FrameLog::default();
        let mut t = 1_000_000i64;
        log.push(t, FREQ);
        for ms in frames_ms {
            t += (ms * FREQ as f64 / 1000.0) as i64;
            log.push(t, FREQ);
        }
        log
    }

    #[test]
    fn steady_play_has_no_stutter() {
        assert_eq!(record(vec![6.9; 2000]).stutter_count(), 0);
    }

    #[test]
    fn isolated_spikes_are_counted() {
        let mut f = vec![6.9; 1000];
        for i in (200..1000).step_by(100) {
            f[i] = 45.0;
        }
        let log = record(f);
        assert_eq!(log.stutter_count(), 8);
        let s = log.stutters()[0];
        assert!((s.ms - 45.0).abs() < 0.1 && (s.base_ms - 6.9).abs() < 0.1, "{s:?}");
    }

    #[test]
    fn invisible_jitter_at_high_fps_is_ignored() {
        let mut f = vec![2.5; 1000];
        for i in (200..1000).step_by(50) {
            f[i] = 7.0;
        }
        assert_eq!(record(f).stutter_count(), 0);
    }

    #[test]
    fn a_new_frame_rate_is_not_a_row_of_stutters() {
        // Menu at 400 FPS, then a race at 60.
        let f = vec![2.5; 500].into_iter().chain(vec![16.7; 500]);
        assert_eq!(record(f).stutter_count(), 1);
        // And the 60 FPS part has its own baseline: a 60 ms frame there still counts.
        let f = vec![2.5; 500].into_iter().chain(vec![16.7; 500]).chain([60.0]).chain(vec![16.7; 100]);
        assert_eq!(record(f).stutter_count(), 2);
    }

    #[test]
    fn long_gaps_are_freezes_not_frames() {
        let f = vec![6.9; 300].into_iter().chain([4000.0]).chain(vec![6.9; 300]);
        let log = record(f);
        assert_eq!(log.stutter_count(), 0);
        assert_eq!(log.freezes().len(), 1);
        assert!((log.freezes()[0].1 - 4.0).abs() < 0.01);
    }

    #[test]
    fn seconds_are_drained() {
        let mut log = record(vec![10.0; 100]);
        let s = log.take_second();
        assert_eq!(s.frames, 100);
        assert!((s.fps().unwrap() - 100.0).abs() < 0.1);
        assert!((s.worst_ms - 10.0).abs() < 0.01);
        assert_eq!(log.take_second(), Second::default());
        assert_eq!(Second::default().fps(), None);
        let mut log = record(vec![7.0; 200].into_iter().chain([50.0]).chain(vec![7.0; 20]));
        assert_eq!(log.take_second().stutters, 1);
    }

    #[test]
    fn a_broken_clock_is_harmless() {
        let mut log = FrameLog::default();
        log.push(100, FREQ);
        log.push(50, FREQ);
        log.push(200, 0);
        assert_eq!(log.stutter_count(), 0);
        assert!(log.summary().is_none());
    }
}
