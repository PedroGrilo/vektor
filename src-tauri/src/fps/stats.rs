//! Frame-time statistics. Platform independent: fed with present timestamps.
//!
//! Whole-session numbers come from a frame-time histogram (fixed ~24 KB, O(1)
//! per frame, cheap to summarise while the game runs); only the last 30 s of
//! raw frame times are kept, for the live graph.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Gaps longer than this (alt-tab, loading screen) are not frames.
const MAX_FRAME_MS: f64 = 1000.0;
/// Histogram: 0.01 ms bins up to 50 ms, then 1 ms bins up to 1000 ms.
const FINE_MS: f64 = 50.0;
const FINE_STEP: f64 = 0.01;
const FINE_BINS: usize = 5000;
const COARSE_BINS: usize = 951;
/// Width of one point of the live graph.
const BUCKET_MS: f32 = 250.0;
/// Span of the live graph.
const GRAPH_MS: f32 = 30_000.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub frames: u64,
    pub duration_s: f64,
    pub avg_fps: f64,
    /// FPS at the 99th percentile frame time.
    pub p1_fps: f64,
    /// FPS at the 99.9th percentile frame time.
    pub p01_fps: f64,
    /// Frames that took over 2.5x the median frame time.
    pub stutters: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GraphPoint {
    pub fps: f32,
    /// Worst frame time in the bucket, ms.
    pub max_ms: f32,
}

fn bin(ms: f64) -> usize {
    if ms < FINE_MS {
        ((ms / FINE_STEP) as usize).min(FINE_BINS - 1)
    } else {
        FINE_BINS + ((ms - FINE_MS) as usize).min(COARSE_BINS - 1)
    }
}

/// Representative frame time of a bin (its centre).
fn bin_ms(i: usize) -> f64 {
    if i < FINE_BINS { (i as f64 + 0.5) * FINE_STEP } else { FINE_MS + (i - FINE_BINS) as f64 + 0.5 }
}

pub struct Recorder {
    hist: Vec<u32>,
    count: u64,
    total_ms: f64,
    recent: VecDeque<f32>,
    recent_ms: f32,
    last_tick: Option<i64>,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder {
            hist: vec![0; FINE_BINS + COARSE_BINS],
            count: 0,
            total_ms: 0.0,
            recent: VecDeque::new(),
            recent_ms: 0.0,
            last_tick: None,
        }
    }
}

impl Recorder {
    /// Record a present at `tick` on a clock of `freq` ticks per second.
    pub fn push(&mut self, tick: i64, freq: i64) {
        let Some(prev) = self.last_tick.replace(tick) else { return };
        if freq <= 0 || tick <= prev {
            return;
        }
        let ms = (tick - prev) as f64 * 1000.0 / freq as f64;
        if ms > MAX_FRAME_MS {
            return;
        }
        let b = &mut self.hist[bin(ms)];
        *b = b.saturating_add(1);
        self.count += 1;
        self.total_ms += ms;
        self.recent.push_back(ms as f32);
        self.recent_ms += ms as f32;
        while self.recent_ms > GRAPH_MS
            && let Some(old) = self.recent.pop_front()
        {
            self.recent_ms -= old;
        }
    }

    /// FPS over the last second.
    pub fn fps_now(&self) -> f64 {
        let (mut ms, mut n) = (0.0f32, 0u32);
        for &f in self.recent.iter().rev() {
            if ms + f > 1000.0 {
                break;
            }
            ms += f;
            n += 1;
        }
        if ms > 0.0 { n as f64 * 1000.0 / ms as f64 } else { 0.0 }
    }

    /// Last 30 s in 250 ms buckets, oldest first.
    pub fn graph(&self) -> Vec<GraphPoint> {
        let mut out = Vec::new();
        let (mut ms, mut n, mut worst) = (0.0f32, 0u32, 0.0f32);
        for &f in self.recent.iter().rev() {
            ms += f;
            n += 1;
            worst = worst.max(f);
            if ms >= BUCKET_MS {
                out.push(GraphPoint { fps: n as f32 * 1000.0 / ms, max_ms: worst });
                (ms, n, worst) = (0.0, 0, 0.0);
            }
        }
        out.reverse();
        out
    }

    fn percentile_ms(&self, p: f64) -> f64 {
        let target = ((self.count as f64 - 1.0) * p).round() as u64;
        let mut seen = 0u64;
        for (i, &c) in self.hist.iter().enumerate() {
            seen += c as u64;
            if seen > target {
                return bin_ms(i);
            }
        }
        bin_ms(self.hist.len() - 1)
    }

    /// Whole-session statistics; None with too few frames to mean anything.
    pub fn summary(&self) -> Option<Summary> {
        if self.count < 10 {
            return None;
        }
        let fps = |ms: f64| if ms > 0.0 { 1000.0 / ms } else { 0.0 };
        let limit = self.percentile_ms(0.5) * 2.5;
        let stutters = self.hist.iter().enumerate().filter(|&(i, _)| bin_ms(i) > limit).map(|(_, &c)| c as u64).sum();
        Some(Summary {
            frames: self.count,
            duration_s: self.total_ms / 1000.0,
            avg_fps: self.count as f64 * 1000.0 / self.total_ms,
            p1_fps: fps(self.percentile_ms(0.99)),
            p01_fps: fps(self.percentile_ms(0.999)),
            stutters,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQ: i64 = 10_000_000;

    fn record(frames_ms: &[f64]) -> Recorder {
        let mut r = Recorder::default();
        let mut t = 1_000_000i64;
        r.push(t, FREQ);
        for ms in frames_ms {
            t += (ms * FREQ as f64 / 1000.0) as i64;
            r.push(t, FREQ);
        }
        r
    }

    #[test]
    fn steady_200_fps() {
        let r = record(&vec![5.0; 2000]);
        let s = r.summary().unwrap();
        assert_eq!(s.frames, 2000);
        assert!((s.avg_fps - 200.0).abs() < 0.5, "avg {}", s.avg_fps);
        assert!((s.p1_fps - 200.0).abs() < 0.5, "p1 {}", s.p1_fps);
        assert_eq!(s.stutters, 0);
        assert!((r.fps_now() - 200.0).abs() < 0.5);
        assert!((s.duration_s - 10.0).abs() < 0.01);
    }

    #[test]
    fn spikes_drag_the_lows_not_the_average() {
        let mut f = vec![4.0; 1000];
        for i in (0..1000).step_by(50) {
            f[i] = 40.0; // 20 spikes = 2%
        }
        let s = record(&f).summary().unwrap();
        assert!(s.avg_fps > 200.0, "avg {}", s.avg_fps);
        assert!((s.p1_fps - 25.0).abs() < 0.5, "p1 {}", s.p1_fps);
        assert_eq!(s.stutters, 20);
    }

    #[test]
    fn slow_frames_use_coarse_bins() {
        let s = record(&vec![120.0; 50]).summary().unwrap();
        assert!((s.p1_fps - 1000.0 / 120.5).abs() < 0.1, "p1 {}", s.p1_fps);
    }

    #[test]
    fn pauses_are_not_frames() {
        let r = record(&[5.0, 5.0, 3000.0, 5.0]);
        assert_eq!(r.count, 3);
    }

    #[test]
    fn backwards_clock_is_ignored() {
        let mut r = Recorder::default();
        r.push(100, FREQ);
        r.push(50, FREQ);
        r.push(60_000, FREQ);
        assert_eq!(r.count, 1);
    }

    #[test]
    fn graph_keeps_last_30_seconds() {
        let r = record(&vec![5.0; 10_000]); // 50 s
        let g = r.graph();
        assert_eq!(g.len(), 120);
        assert!(g.iter().all(|p| (p.fps - 200.0).abs() < 1.0 && (p.max_ms - 5.0).abs() < 0.01));
        assert_eq!(r.summary().unwrap().frames, 10_000);
    }

    #[test]
    fn too_few_frames() {
        assert!(record(&[5.0; 5]).summary().is_none());
        assert_eq!(Recorder::default().fps_now(), 0.0);
        assert!(Recorder::default().graph().is_empty());
    }
}
