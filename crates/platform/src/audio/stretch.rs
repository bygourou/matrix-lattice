//! WSOLA time-stretching for mono `f32` samples at the output rate.
//!
//! The stretcher is pure DSP: it owns its preallocated working buffers and produces one
//! synthesis hop at a time from a source slice. Playback state (position, speed, seek) lives
//! in `stream`, so this module has no atomics or device code.
//!
//! A frame is about 30 ms (Hann window, 50% overlap). Frames are placed one synthesis hop
//! apart; the analysis hop is `synthesis_hop * speed`. Before placing a frame, the start in
//! the source is searched around the nominal analysis position for the best normalized
//! cross-correlation with the natural continuation of the previous frame, first on a
//! decimated grid and then at full resolution. The overlapping windows sum to one, so a
//! speed change or a seek only needs the normal overlap-add crossfade.

/// Frame parameters and preallocated buffers for one audio stream.
pub(crate) struct Stretcher {
    window_len: usize,
    hop: usize,
    search: usize,
    window: Vec<f32>,
    tail: Vec<f32>,
    out: Vec<f32>,
    nominal: f64,
    prev_chosen: Option<i64>,
    tail_active: bool,
    last_chosen: i64,
}

/// Where one generated hop sits in source time.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct HopInfo {
    /// Nominal source position of the first output sample of the hop.
    pub source_start: f64,
    /// Source samples consumed per output sample for this hop.
    pub speed: f32,
    /// The source ran out at (or before) the end of this hop.
    pub last: bool,
}

impl Stretcher {
    /// A stretcher for audio at `rate` Hz. Allocates its buffers once.
    pub(crate) fn new(rate: u32) -> Self {
        let rate = rate.max(1);
        let mut window_len = ((f64::from(rate) * 0.030).round() as usize).max(8);
        if !window_len.is_multiple_of(2) {
            window_len += 1;
        }
        let hop = window_len / 2;
        let search = (((f64::from(rate) * 0.010).round() as usize).max(1)).min(hop);
        let window: Vec<f32> = (0..window_len)
            .map(|n| {
                let phase = std::f64::consts::TAU * n as f64 / window_len as f64;
                (0.5 - 0.5 * phase.cos()) as f32
            })
            .collect();
        Self {
            window_len,
            hop,
            search,
            window,
            tail: vec![0.0; hop],
            out: vec![0.0; hop],
            nominal: 0.0,
            prev_chosen: None,
            tail_active: false,
            last_chosen: 0,
        }
    }

    /// Length of one synthesis hop in samples.
    pub(crate) fn hop(&self) -> usize {
        self.hop
    }

    /// Length of the analysis/synthesis window in samples.
    pub(crate) fn window_len(&self) -> usize {
        self.window_len
    }

    /// The most recently generated hop.
    pub(crate) fn out(&self) -> &[f32] {
        &self.out
    }

    /// Source position where a non-stretched continuation of the last frame starts.
    pub(crate) fn continuation(&self) -> f64 {
        self.last_chosen as f64 + self.hop as f64
    }

    /// Nominal source position of the next frame.
    pub(crate) fn nominal(&self) -> f64 {
        self.nominal
    }

    /// Forgets the overlap tail and starts a fresh playback at `pos`.
    pub(crate) fn reset(&mut self, pos: f64) {
        self.tail.fill(0.0);
        self.tail_active = false;
        self.prev_chosen = None;
        self.nominal = pos;
    }

    /// Starts a new run at `pos`, keeping the old tail for a crossfade when present.
    pub(crate) fn start_at(&mut self, pos: f64) {
        self.nominal = pos;
        self.prev_chosen = None;
    }

    /// Generates the next hop from `samples` at `speed` into `out`.
    ///
    /// `samples` are mono at the stretcher's rate; positions outside the clip read as silence.
    pub(crate) fn next_hop(&mut self, samples: &[f32], speed: f32) -> HopInfo {
        let len = samples.len() as f64;
        let hop = self.hop;
        let hop_f = hop as f64;
        let speed_f = f64::from(speed);
        let last = self.nominal + hop_f * speed_f >= len - 1e-9;

        let chosen = match self.prev_chosen {
            None => {
                let mut chosen = self.nominal.round() as i64;
                if last && speed > 1.0 && self.nominal + hop_f < len {
                    chosen = (len - hop_f).round() as i64;
                }
                chosen.max(0)
            }
            Some(prev) => {
                if last && self.nominal + hop_f < len {
                    ((len - hop_f).round() as i64).max(prev + 1)
                } else {
                    self.search(samples, prev)
                }
            }
        };

        let overlap = self.tail_active;
        for j in 0..hop {
            let head = sample(samples, chosen + j as i64);
            let next_tail = self.window[hop + j] * sample(samples, chosen + hop as i64 + j as i64);
            let old_tail = self.tail[j];
            self.out[j] = if overlap {
                old_tail + self.window[j] * head
            } else {
                head
            };
            self.tail[j] = next_tail;
        }
        self.tail_active = true;
        self.prev_chosen = Some(chosen);
        self.last_chosen = chosen;
        let info = HopInfo {
            source_start: self.nominal,
            speed,
            last,
        };
        self.nominal += hop_f * speed_f;
        info
    }

    /// Finds the best source start near `nominal` matching the continuation of `prev`.
    fn search(&self, samples: &[f32], prev: i64) -> i64 {
        let hop = self.hop;
        let base = self.nominal.round() as i64;
        let max_delta = self.search as i64;
        let lo = (-max_delta).max(-base);
        let hi = max_delta;
        if lo > hi || hop == 0 {
            return base.max(0);
        }
        let target_start = prev + hop as i64;
        let decim = 4usize.min(hop);

        let target_energy = |step: usize| -> f64 {
            (0..hop)
                .step_by(step)
                .map(|j| {
                    let v = f64::from(sample(samples, target_start + j as i64));
                    v * v
                })
                .sum()
        };
        let coarse_target = target_energy(decim).sqrt();
        if coarse_target <= 1e-12 {
            return base;
        }
        let score = |candidate: i64, step: usize, target_norm: f64| -> f64 {
            let mut cross = 0.0_f64;
            let mut energy = 0.0_f64;
            for j in (0..hop).step_by(step) {
                let a = f64::from(sample(samples, candidate + j as i64));
                let b = f64::from(sample(samples, target_start + j as i64));
                cross += a * b;
                energy += a * a;
            }
            if energy <= 1e-20 || target_norm <= 1e-12 {
                return 0.0;
            }
            cross / (energy.sqrt() * target_norm)
        };

        let mut best_delta = 0_i64;
        let mut best_score = score(base, decim, coarse_target);
        let mut delta = lo;
        while delta <= hi {
            if delta != 0 {
                let s = score(base + delta, decim, coarse_target);
                if s > best_score {
                    best_score = s;
                    best_delta = delta;
                }
            }
            delta += decim as i64;
        }

        let fine_target = target_energy(1).sqrt();
        if fine_target <= 1e-12 {
            return base + best_delta;
        }
        let mut fine_best = best_delta;
        let mut fine_score = score(base + fine_best, 1, fine_target);
        let from = (best_delta - decim as i64 + 1).max(lo);
        let to = (best_delta + decim as i64 - 1).min(hi);
        let mut d = from;
        while d <= to {
            if d != fine_best {
                let s = score(base + d, 1, fine_target);
                if s > fine_score {
                    fine_score = s;
                    fine_best = d;
                }
            }
            d += 1;
        }
        base + fine_best
    }
}

/// Sample at an integer source index, zero outside the clip.
#[inline]
fn sample(samples: &[f32], index: i64) -> f32 {
    if index < 0 {
        return 0.0;
    }
    samples.get(index as usize).copied().unwrap_or(0.0)
}
