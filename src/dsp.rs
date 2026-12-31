use crate::model::{
    DOUBLE_DELAY_MS, DistortionSettings, DoubleSettings, EQ_FREQS, EqSettings, InstrumentKind,
    ModMode, ModSettings, ReverbMode, ReverbSettings, SR, VinylSettings,
};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

// ----------------------------------------------------------------- graphic eq

#[derive(Clone, Copy, Default)]
struct EqSection {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: [f32; 2],
    z2: [f32; 2],
}

fn peaking_coeffs(f0: f32, gain_db: f32, q: f32) -> (f32, f32, f32, f32, f32) {
    if gain_db.abs() < 1e-4 {
        return (1.0, 0.0, 0.0, 0.0, 0.0);
    }
    let a = 10.0f32.powf(gain_db / 40.0);
    let w0 = TAU * f0 / SR as f32;
    let alpha = w0.sin() / (2.0 * q);
    let b0 = 1.0 + alpha * a;
    let b1 = -2.0 * w0.cos();
    let b2 = 1.0 - alpha * a;
    let a0 = 1.0 + alpha / a;
    let a1 = -2.0 * w0.cos();
    let a2 = 1.0 - alpha / a;
    (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0)
}

/// Seven-band peaking graphic EQ (100 Hz … 6.4 kHz) plus output level trim.
pub struct GraphicEq {
    pub settings: EqSettings,
    sections: [EqSection; 7],
}

impl GraphicEq {
    pub fn new(settings: EqSettings) -> Self {
        let mut eq = Self {
            settings,
            sections: [EqSection::default(); 7],
        };
        eq.design();
        eq
    }

    pub fn set_settings(&mut self, settings: EqSettings) {
        self.settings = settings;
        self.design();
    }

    fn design(&mut self) {
        for (i, sec) in self.sections.iter_mut().enumerate() {
            let (b0, b1, b2, a1, a2) =
                peaking_coeffs(EQ_FREQS[i], self.settings.bands[i].clamp(-15.0, 15.0), 1.4);
            sec.b0 = b0;
            sec.b1 = b1;
            sec.b2 = b2;
            sec.a1 = a1;
            sec.a2 = a2;
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.settings.bypass {
            return;
        }
        let level = 10.0f32.powf(self.settings.level.clamp(-12.0, 12.0) / 20.0);
        if self.settings.bands.iter().all(|g| g.abs() < 0.005) && (level - 1.0).abs() < 1e-4 {
            return;
        }
        for (ch, buf) in [l, r].into_iter().enumerate() {
            for x in buf.iter_mut() {
                let mut v = *x;
                for sec in self.sections.iter_mut() {
                    let y = sec.b0 * v + sec.z1[ch];
                    sec.z1[ch] = sec.b1 * v - sec.a1 * y + sec.z2[ch];
                    sec.z2[ch] = sec.b2 * v - sec.a2 * y;
                    v = y;
                }
                *x = v * level;
            }
        }
    }
}

// ---------------------------------------------------------------- distortion

pub struct Distortion {
    pub settings: DistortionSettings,
    tone_l: f32,
    tone_r: f32,
}

impl Distortion {
    pub fn new(settings: DistortionSettings) -> Self {
        Self {
            settings,
            tone_l: 0.0,
            tone_r: 0.0,
        }
    }

    pub fn set_settings(&mut self, settings: DistortionSettings) {
        self.settings = settings;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.settings.bypass {
            return;
        }
        let s = &self.settings;
        let drive = s.drive.clamp(0.0, 1.0);
        let fuzz = s.fuzz.clamp(0.0, 1.0);
        let pre = 1.0 + drive * 29.0 + fuzz * 16.0;
        let post = 1.0 / (1.0 + drive * 3.2 + fuzz * 0.7);
        let tone = s.tone.clamp(0.0, 1.0);
        let fc = 250.0 * (16_000.0f32 / 250.0).powf(tone);
        let a = 1.0 - (-TAU * fc / SR as f32).exp();
        let mix = s.mix.clamp(0.0, 1.0);
        let level = s.level.clamp(0.0, 1.0) * 1.5;
        let bias = 0.25f32.tanh();
        let shape = |x: f32| -> f32 {
            let x = x * pre;
            let soft = x.tanh();
            let driven = if fuzz <= 0.0 {
                soft
            } else {
                // Asymmetric hard-clipped fuzz with zero DC on silence.
                let asym = (x * 1.6 + 0.25).tanh() - bias;
                let wall = (asym * 1.9).clamp(-1.0, 1.0);
                soft * (1.0 - fuzz) + wall * fuzz
            };
            driven * post
        };
        for i in 0..l.len() {
            let dry_l = l[i];
            let dry_r = r[i];
            let wl = shape(dry_l);
            let wr = shape(dry_r);
            self.tone_l += a * (wl - self.tone_l);
            self.tone_r += a * (wr - self.tone_r);
            l[i] = (dry_l * (1.0 - mix) + self.tone_l * mix) * level;
            r[i] = (dry_r * (1.0 - mix) + self.tone_r * mix) * level;
        }
    }
}

/// Granular delay-line pitch shifter. `base_delay` is in samples; the two
/// crossfaded taps advance at `ratio` relative to the input.
#[derive(Clone)]
pub struct PitchShift {
    buf: Vec<f32>,
    write: usize,
    phase: f32,
    offset: f32,
    ratio: f32,
    base_delay: f32,
    grain: usize,
}

impl PitchShift {
    pub fn new(
        ratio: f32,
        base_delay: f32,
        grain: usize,
        offset: f32,
        buf_len: usize,
    ) -> Self {
        Self {
            buf: vec![0.0; buf_len.max(grain * 2 + 16)],
            write: 0,
            phase: 0.0,
            offset,
            ratio,
            base_delay,
            grain: grain.max(2),
        }
    }

    pub fn configure(&mut self, ratio: f32, base_delay: f32) {
        self.ratio = ratio.clamp(0.25, 4.0);
        self.base_delay = base_delay.max(1.0);
    }

    pub fn reset(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
    }

    fn read_frac(&self, pos: f32) -> f32 {
        let n = self.buf.len();
        let p = pos.rem_euclid(n as f32);
        let i0 = p.floor() as usize % n;
        let i1 = (i0 + 1) % n;
        let frac = p - p.floor();
        self.buf[i0] * (1.0 - frac) + self.buf[i1] * frac
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let n = self.buf.len();
        self.buf[self.write] = x;
        let g = self.grain as f32;
        let mut out = 0.0;
        for k in 0..2 {
            let q = (self.phase + self.offset + 0.5 * k as f32).fract();
            let gain = (PI * q).sin();
            let gain = gain * gain;
            let delay = (self.base_delay + (1.0 - self.ratio) * q * g).max(1.0);
            let pos = self.write as f32 - delay;
            out += self.read_frac(pos) * gain;
        }
        self.write += 1;
        if self.write >= n {
            self.write = 0;
        }
        self.phase += 1.0 / g;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        out
    }
}

// ------------------------------------------------------------------- reverb

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            store: 0.0,
        }
    }

    fn process(&mut self, x: f32, fb: f32, damp: f32) -> f32 {
        let out = self.buf[self.idx];
        self.store = out * (1.0 - damp) + self.store * damp;
        self.buf[self.idx] = x + self.store * fb;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let out = -x + buf_out;
        self.buf[self.idx] = x + buf_out * 0.5;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

const COMB_LEN: [usize; 8] = [1215, 1293, 1390, 1476, 1548, 1623, 1695, 1760];
const ALLPASS_LEN: [f32; 4] = [605.0, 480.0, 371.0, 245.0];
const STEREO_SPREAD: usize = 25;

/// Reverse mode delays the dry signal by this fixed swell window so the
/// rising wet bloom lands on the note.
const REVERSE_SWELL_SECS: f32 = 0.16;

pub struct Reverb {
    pub settings: ReverbSettings,
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    aps_l: Vec<Allpass>,
    aps_r: Vec<Allpass>,
    // reverse mode
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    dry_idx: usize,
    in_env: f32,
    wet_env: f32,
    // gated mode
    gate_left: f32,
    prev_in_env: f32,
    // shimmer mode
    shim_l: PitchShift,
    shim_r: PitchShift,
}

impl Reverb {
    pub fn new(settings: ReverbSettings) -> Self {
        let make_combs = |spread: usize| {
            COMB_LEN
                .iter()
                .map(|&n| Comb::new(n + spread))
                .collect::<Vec<_>>()
        };
        let make_aps = |spread: usize| {
            ALLPASS_LEN
                .iter()
                .map(|&n| Allpass::new(n.round() as usize + spread))
                .collect::<Vec<_>>()
        };
        let rev_len = (REVERSE_SWELL_SECS * SR as f32) as usize + 8;
        let grain = 1024usize;
        Self {
            settings,
            combs_l: make_combs(0),
            combs_r: make_combs(STEREO_SPREAD),
            aps_l: make_aps(0),
            aps_r: make_aps(STEREO_SPREAD),
            dry_l: vec![0.0; rev_len],
            dry_r: vec![0.0; rev_len],
            dry_idx: 0,
            in_env: 0.0,
            wet_env: 0.0,
            gate_left: 0.0,
            prev_in_env: 0.0,
            // Octave-up wet layer; base delay keeps the read tap behind write.
            shim_l: PitchShift::new(
                2.0,
                grain as f32 + 12.0,
                grain,
                0.0,
                grain * 4 + 16,
            ),
            shim_r: PitchShift::new(
                2.0,
                grain as f32 + 12.0,
                grain,
                0.25,
                grain * 4 + 16,
            ),
        }
    }

    pub fn set_settings(&mut self, settings: ReverbSettings) {
        if self.settings.mode != settings.mode {
            self.reset_mode_state();
        }
        self.settings = settings;
    }

    fn reset_mode_state(&mut self) {
        for c in self.combs_l.iter_mut().chain(self.combs_r.iter_mut()) {
            c.buf.fill(0.0);
            c.idx = 0;
            c.store = 0.0;
        }
        for a in self.aps_l.iter_mut().chain(self.aps_r.iter_mut()) {
            a.buf.fill(0.0);
            a.idx = 0;
        }
        self.dry_l.fill(0.0);
        self.dry_r.fill(0.0);
        self.dry_idx = 0;
        self.in_env = 0.0;
        self.wet_env = 0.0;
        self.gate_left = 0.0;
        self.prev_in_env = 0.0;
        self.shim_l.reset();
        self.shim_r.reset();
    }

    fn reverb_sample(&mut self, input: f32, fb: f32, damp: f32) -> (f32, f32) {
        let mut wl = 0.0;
        let mut wr = 0.0;
        for c in self.combs_l.iter_mut() {
            wl += c.process(input, fb, damp);
        }
        for c in self.combs_r.iter_mut() {
            wr += c.process(input, fb, damp);
        }
        for a in self.aps_l.iter_mut() {
            wl = a.process(wl);
        }
        for a in self.aps_r.iter_mut() {
            wr = a.process(wr);
        }
        (wl, wr)
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mix = self.settings.mix.clamp(0.0, 1.0);
        if self.settings.bypass || mix <= 0.0001 {
            return;
        }
        let mode = self.settings.mode;
        let decay = self.settings.decay.clamp(0.0, 1.0);
        let fb = 0.55 + decay * 0.39;
        let damp = self.settings.damping.clamp(0.0, 1.0) * 0.65;
        match mode {
            ReverbMode::Hall => {
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    let input = (dry_l + dry_r) * 0.5 * 0.06;
                    let (wl, wr) = self.reverb_sample(input, fb, damp);
                    l[i] = dry_l * (1.0 - mix) + wl * mix;
                    r[i] = dry_r * (1.0 - mix) + wr * mix;
                }
            }
            ReverbMode::Reverse => {
                let swell = (REVERSE_SWELL_SECS * SR as f32) as usize;
                let buf_len = self.dry_l.len();
                let ramp = 1.0 / swell as f32;
                let in_att = 1.0 - (-1.0 / (0.004 * SR as f32)).exp();
                let in_rel = 1.0 - (-1.0 / ((0.12 + decay * 0.45) * SR as f32)).exp();
                let wet_rel = (-1.0 / ((0.25 + decay * 0.9) * SR as f32)).exp();
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    let input = (dry_l + dry_r) * 0.5 * 0.06;
                    let (wl, wr) = self.reverb_sample(input, fb, damp);
                    self.dry_l[self.dry_idx] = dry_l;
                    self.dry_r[self.dry_idx] = dry_r;
                    let read_idx = (self.dry_idx + buf_len - swell) % buf_len;
                    let delayed_l = self.dry_l[read_idx];
                    let delayed_r = self.dry_r[read_idx];
                    self.dry_idx = (self.dry_idx + 1) % buf_len;

                    let abs_in = (dry_l.abs() + dry_r.abs()) * 0.5;
                    if abs_in > self.in_env {
                        self.in_env += (abs_in - self.in_env) * in_att;
                    } else {
                        self.in_env += (abs_in - self.in_env) * in_rel;
                    }
                    if self.in_env > 0.002 {
                        self.wet_env = (self.wet_env + ramp).min(1.0);
                    } else {
                        self.wet_env *= wet_rel;
                        if self.wet_env < 1e-4 {
                            self.wet_env = 0.0;
                        }
                    }
                    l[i] = delayed_l * (1.0 - mix) + wl * self.wet_env * mix;
                    r[i] = delayed_r * (1.0 - mix) + wr * self.wet_env * mix;
                }
            }
            ReverbMode::Shimmer => {
                let oct_mix = 0.35 + 0.35 * decay;
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    let input = (dry_l + dry_r) * 0.5 * 0.06;
                    let (wl, wr) = self.reverb_sample(input, fb, damp);
                    let sl = self.shim_l.process(wl);
                    let sr = self.shim_r.process(wr);
                    let wet_l = wl + sl * oct_mix;
                    let wet_r = wr + sr * oct_mix;
                    l[i] = dry_l * (1.0 - mix) + wet_l * mix;
                    r[i] = dry_r * (1.0 - mix) + wet_r * mix;
                }
            }
            ReverbMode::Gated => {
                let gate_len = (self.settings.gate_seconds() * SR as f32).max(1.0);
                let fade = 0.015 * SR as f32;
                let in_rel = 1.0 - (-1.0 / (0.06 * SR as f32)).exp();
                let threshold = 0.02f32;
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    let input = (dry_l + dry_r) * 0.5 * 0.06;
                    let (wl, wr) = self.reverb_sample(input, fb, damp);
                    let abs_in = (dry_l.abs() + dry_r.abs()) * 0.5;
                    if abs_in > self.in_env {
                        // Instant peak attack so single transients open the gate.
                        self.in_env = abs_in;
                    } else {
                        self.in_env += (abs_in - self.in_env) * in_rel;
                    }
                    if self.in_env > threshold && self.prev_in_env <= threshold {
                        self.gate_left = gate_len;
                    }
                    self.prev_in_env = self.in_env;
                    let gate = if self.gate_left <= 0.0 {
                        0.0
                    } else if self.gate_left < fade {
                        self.gate_left / fade
                    } else {
                        1.0
                    };
                    if self.gate_left > 0.0 {
                        self.gate_left -= 1.0;
                    }
                    l[i] = dry_l * (1.0 - mix) + wl * gate * mix;
                    r[i] = dry_r * (1.0 - mix) + wr * gate * mix;
                }
            }
        }
    }
}

/// Constant-power stereo balance for a pan value in -1..=1, normalized so the
/// centre is unity on both channels (hard left/right is +3 dB on one side).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    let angle = (p + 1.0) * PI * 0.25;
    let root2 = 2.0f32.sqrt();
    ((angle.cos() * root2).clamp(0.0, 1.42), (angle.sin() * root2).clamp(0.0, 1.42))
}

// ------------------------------------------------------------ vinyl crackle

/// Adds a vinyl-surface bed to the track: filtered hiss plus random dust
/// clicks and pops. Amount drives both pop density and pop weight; Hiss is the
/// constant bed; Tone is the low-pass brightness of the whole layer.
pub struct VinylCrackle {
    pub settings: VinylSettings,
    rng: u32,
    lp: [f32; 2],
    pop: [f32; 2],
}

impl VinylCrackle {
    pub fn new(settings: VinylSettings) -> Self {
        Self {
            settings,
            rng: 0x9E37_79B9,
            lp: [0.0; 2],
            pop: [0.0; 2],
        }
    }

    pub fn set_settings(&mut self, settings: VinylSettings) {
        self.settings = settings;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let s = &self.settings;
        if s.bypass {
            return;
        }
        let amount = s.amount.clamp(0.0, 1.0);
        let hiss = s.hiss.clamp(0.0, 1.0);
        let tone = s.tone.clamp(0.0, 1.0);
        if amount <= 0.0001 && hiss <= 0.0001 {
            return;
        }
        let sr = SR as f32;
        let event_prob = (2.0 + amount * 34.0) / sr;
        let hiss_gain = hiss * 0.05;
        let fc = 400.0 * 2.0f32.powf(tone * 5.0);
        let a = 1.0 - (-TAU * fc / sr).exp();
        let pop_decay = 0.992;
        let pop_weight = 0.25 + 0.75 * amount;
        for i in 0..l.len() {
            let mut add = [0.0f32; 2];
            for ch in 0..2 {
                let n = next_rand(&mut self.rng);
                if 0.5 * (next_rand(&mut self.rng) + 1.0) < event_prob {
                    let r = 0.5 * (next_rand(&mut self.rng) + 1.0);
                    let sign = if next_rand(&mut self.rng) >= 0.0 { 1.0 } else { -1.0 };
                    let amp = (0.12 + 0.75 * r * r) * pop_weight;
                    self.pop[ch] += sign * amp;
                }
                self.pop[ch] *= pop_decay;
                let raw = n * hiss_gain + self.pop[ch];
                self.lp[ch] += a * (raw - self.lp[ch]);
                add[ch] = self.lp[ch] * 0.9;
            }
            l[i] += add[0];
            r[i] += add[1];
        }
    }
}

// --------------------------------------------------------------- modulation

const MOD_MAX_DELAY: usize = 4096;

/// Chorus, vibrato, tremolo and tape wobble in one modulation block.
pub struct Modulation {
    pub settings: ModSettings,
    dl: Vec<f32>,
    dr: Vec<f32>,
    write: usize,
    phase: f32,
    phase2: f32,
    lp_l: f32,
    lp_r: f32,
}

impl Modulation {
    pub fn new(settings: ModSettings) -> Self {
        Self {
            settings,
            dl: vec![0.0; MOD_MAX_DELAY],
            dr: vec![0.0; MOD_MAX_DELAY],
            write: 0,
            phase: 0.0,
            phase2: 0.0,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    pub fn set_settings(&mut self, settings: ModSettings) {
        if self.settings.mode != settings.mode {
            self.reset_state();
        }
        self.settings = settings;
    }

    fn reset_state(&mut self) {
        self.dl.fill(0.0);
        self.dr.fill(0.0);
        self.write = 0;
        self.phase = 0.0;
        self.phase2 = 0.0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    fn read_delay(buf: &[f32], write: usize, delay: f32) -> f32 {
        let n = buf.len();
        let pos = (write as f32 - delay.max(0.0)).rem_euclid(n as f32);
        let i0 = pos.floor() as usize % n;
        let i1 = (i0 + 1) % n;
        let frac = pos - pos.floor();
        buf[i0] * (1.0 - frac) + buf[i1] * frac
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.settings.bypass {
            return;
        }
        let mix = self.settings.mix.clamp(0.0, 1.0);
        if mix <= 0.0001 {
            return;
        }
        let mode = self.settings.mode;
        let depth = self.settings.depth.clamp(0.0, 1.0);
        let inc = self.settings.rate_hz() / SR as f32;
        let sr = SR as f32;
        match mode {
            ModMode::Chorus => {
                let base = 0.014 * sr;
                let swing = depth * 0.009 * sr;
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    self.dl[self.write] = dry_l;
                    self.dr[self.write] = dry_r;
                    let w = TAU * self.phase;
                    let dl = base + swing * (0.5 + 0.5 * w.sin());
                    let dr = base + swing * (0.5 + 0.5 * (w + FRAC_PI_2).sin());
                    let wl = Self::read_delay(&self.dl, self.write, dl);
                    let wr = Self::read_delay(&self.dr, self.write, dr);
                    l[i] = dry_l * (1.0 - mix) + wl * mix;
                    r[i] = dry_r * (1.0 - mix) + wr * mix;
                    self.write = (self.write + 1) % MOD_MAX_DELAY;
                    self.advance(inc);
                }
            }
            ModMode::Vibrato => {
                let base = 0.006 * sr;
                let swing = depth * 0.005 * sr;
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    self.dl[self.write] = dry_l;
                    self.dr[self.write] = dry_r;
                    let w = TAU * self.phase;
                    let d = base + swing * (0.5 + 0.5 * w.sin());
                    let wl = Self::read_delay(&self.dl, self.write, d);
                    let wr = Self::read_delay(&self.dr, self.write, d);
                    l[i] = dry_l * (1.0 - mix) + wl * mix;
                    r[i] = dry_r * (1.0 - mix) + wr * mix;
                    self.write = (self.write + 1) % MOD_MAX_DELAY;
                    self.advance(inc);
                }
            }
            ModMode::Tremolo => {
                for i in 0..l.len() {
                    let w = TAU * self.phase;
                    let lfo = 0.5 + 0.5 * w.sin();
                    let gain = 1.0 - depth * lfo;
                    l[i] = l[i] * (1.0 - mix) + l[i] * gain * mix;
                    r[i] = r[i] * (1.0 - mix) + r[i] * gain * mix;
                    self.advance(inc);
                }
            }
            ModMode::Tape => {
                let base = 0.007 * sr;
                let swing = depth * 0.0035 * sr;
                let a = 1.0 - (-TAU * 7000.0 / sr).exp();
                let flutter_inc = 6.3 / sr;
                for i in 0..l.len() {
                    let dry_l = l[i];
                    let dry_r = r[i];
                    self.dl[self.write] = dry_l;
                    self.dr[self.write] = dry_r;
                    let w = TAU * self.phase;
                    let slow = 0.5 + 0.5 * w.sin();
                    let flutter = (TAU * self.phase2).sin();
                    let d = base + swing * (0.8 * slow + 0.2 * flutter);
                    let wl = Self::read_delay(&self.dl, self.write, d);
                    let wr = Self::read_delay(&self.dr, self.write, d);
                    self.lp_l += a * (wl - self.lp_l);
                    self.lp_r += a * (wr - self.lp_r);
                    l[i] = dry_l * (1.0 - mix) + self.lp_l * mix;
                    r[i] = dry_r * (1.0 - mix) + self.lp_r * mix;
                    self.write = (self.write + 1) % MOD_MAX_DELAY;
                    self.phase2 += flutter_inc;
                    if self.phase2 >= 1.0 {
                        self.phase2 -= 1.0;
                    }
                    self.advance(inc);
                }
            }
        }
    }

    fn advance(&mut self, inc: f32) {
        self.phase += inc;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
    }
}

// ------------------------------------------------------------ double tracking

/// Tiny delay + detune applied to a doubled track before its effects.
pub struct DoubleTrack {
    settings: DoubleSettings,
    left: PitchShift,
    right: PitchShift,
}

impl DoubleTrack {
    pub fn new(settings: DoubleSettings) -> Self {
        let grain = 1024usize;
        let base = DOUBLE_DELAY_MS * SR as f32 / 1000.0;
        let mut d = Self {
            settings: settings.clone(),
            left: PitchShift::new(1.0, base, grain, 0.0, 8192),
            right: PitchShift::new(1.0, base, grain, 0.13, 8192),
        };
        d.configure(&settings);
        d
    }

    fn configure(&mut self, settings: &DoubleSettings) {
        let grain = self.left.grain as f32;
        let ratio = 2.0f32.powf(settings.detune_cents.clamp(-100.0, 100.0) / 1200.0);
        let drift = (ratio - 1.0).max(0.0) * grain;
        let base = (settings.delay_ms.clamp(0.0, 80.0) * SR as f32 / 1000.0)
            .max(drift + 2.0)
            .min(7000.0);
        self.left.configure(ratio, base);
        self.right.configure(ratio, base);
    }

    pub fn set_settings(&mut self, settings: DoubleSettings) {
        if self.settings != settings {
            self.configure(&settings);
            self.settings = settings;
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.settings.active() {
            return;
        }
        for i in 0..l.len() {
            let xl = l[i];
            let xr = r[i];
            l[i] = self.left.process(xl);
            r[i] = self.right.process(xr);
        }
    }
}

pub struct TrackPitch {
    semitones: i32,
    ratio: f32,
    base_start: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    counter: usize,
    ages: [usize; 2],
}

const TRACK_PITCH_GRAIN: usize = 4096;
const TRACK_PITCH_OVERLAP: usize = 512;
const TRACK_PITCH_HOP: usize = TRACK_PITCH_GRAIN - TRACK_PITCH_OVERLAP;
const TRACK_PITCH_BUF: usize = 8192;

impl TrackPitch {
    pub fn new(semitones: i32) -> Self {
        let mut p = Self {
            semitones: i32::MIN,
            ratio: 1.0,
            base_start: 4.0,
            buf_l: vec![0.0; TRACK_PITCH_BUF],
            buf_r: vec![0.0; TRACK_PITCH_BUF],
            write: 0,
            counter: 0,
            ages: [usize::MAX; 2],
        };
        p.set_semitones(semitones);
        p
    }

    pub fn set_semitones(&mut self, semitones: i32) {
        let s = semitones.clamp(-12, 12);
        if s == self.semitones {
            return;
        }
        self.semitones = s;
        self.ratio = 2.0f32.powf(s as f32 / 12.0);
        // Delay sweep stays in [4, base_start] for upward shifts, and
        // [4, 4 + drift] for downward shifts.
        self.base_start =
            4.0 + (self.ratio - 1.0).max(0.0) * TRACK_PITCH_GRAIN as f32;
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write = 0;
        self.counter = 0;
        self.ages = [usize::MAX; 2];
    }

    fn tap(buf: &[f32], write: usize, delay: f32) -> f32 {
        let n = buf.len();
        let pos = (write as f32 - delay.max(0.0)).rem_euclid(n as f32);
        let i0 = pos.floor() as usize % n;
        let i1 = (i0 + 1) % n;
        let frac = pos - pos.floor();
        buf[i0] * (1.0 - frac) + buf[i1] * frac
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.semitones == 0 {
            return;
        }
        let overlap = TRACK_PITCH_OVERLAP as f32;
        let hop = TRACK_PITCH_HOP as f32;
        let grain = TRACK_PITCH_GRAIN;
        for i in 0..l.len() {
            self.buf_l[self.write] = l[i];
            self.buf_r[self.write] = r[i];
            if self.counter == 0 {
                if let Some(slot) = self.ages.iter_mut().find(|a| **a == usize::MAX) {
                    *slot = 0;
                }
            }
            let mut yl = 0.0f32;
            let mut yr = 0.0f32;
            for slot in 0..2 {
                let age = self.ages[slot];
                if age == usize::MAX {
                    continue;
                }
                let gain = if age < TRACK_PITCH_OVERLAP {
                    0.5 - 0.5 * (PI * age as f32 / overlap).cos()
                } else if (age as f32) < hop {
                    1.0
                } else if age < grain {
                    0.5 + 0.5 * (PI * (age as f32 - hop) / overlap).cos()
                } else {
                    0.0
                };
                let delay = self.base_start + (1.0 - self.ratio) * age as f32;
                yl += Self::tap(&self.buf_l, self.write, delay) * gain;
                yr += Self::tap(&self.buf_r, self.write, delay) * gain;
                self.ages[slot] = if age + 1 >= grain {
                    usize::MAX
                } else {
                    age + 1
                };
            }
            l[i] = yl;
            r[i] = yr;
            self.write += 1;
            if self.write >= TRACK_PITCH_BUF {
                self.write = 0;
            }
            self.counter += 1;
            if self.counter >= TRACK_PITCH_HOP {
                self.counter = 0;
            }
        }
    }
}

// --------------------------------------------------------------- instruments

#[derive(Clone, Copy, Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn lowpass(&mut self, x: f32, cutoff: f32, q: f32) -> f32 {
        let g = (PI * cutoff.clamp(30.0, SR as f32 * 0.45) / SR as f32).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }
}

const MAX_VOICES: usize = 16;

#[derive(Clone)]
struct Voice {
    active: bool,
    pitch: u8,
    gate: bool,
    env: f32,
    attack_inc: f32,
    decay_coef: f32,
    sustain: f32,
    release_mul: f32,
    p1: f32,
    p2: f32,
    p3: f32,
    phase_inc: f32,
    lfo: f32,
    age: u64,
    rng: u32,
    filt: Svf,
    held: f32,
    hold_count: u32,
    sample_hold: f32,
    mult: f32,
    mult_count: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            pitch: 0,
            gate: false,
            env: 0.0,
            attack_inc: 0.01,
            decay_coef: 1.0,
            sustain: 0.8,
            release_mul: 0.999,
            p1: 0.0,
            p2: 0.0,
            p3: 0.0,
            phase_inc: 0.0,
            lfo: 0.0,
            age: 0,
            rng: 1,
            filt: Svf::default(),
            held: 0.0,
            hold_count: 0,
            sample_hold: 1.0,
            mult: 1.0,
            mult_count: 0,
        }
    }
}

fn midi_hz(pitch: u8) -> f32 {
    440.0 * 2.0f32.powf((pitch as f32 - 69.0) / 12.0)
}

fn next_rand(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state as f32 / u32::MAX as f32) * 2.0 - 1.0
}

fn saw_at(p: f32, dt: f32) -> f32 {
    let mut v = 2.0 * p - 1.0;
    let t = p;
    if t < dt {
        let x = t / dt;
        v -= 2.0 * x - x * x - 1.0;
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        v -= x * x + 2.0 * x + 1.0;
    }
    v
}

impl Voice {
    fn trigger(&mut self, pitch: u8, kind: InstrumentKind, params: &[f32; 3], age: u64) {
        let sr = SR as f32;
        let f = midi_hz(pitch);
        self.active = true;
        self.pitch = pitch;
        self.gate = true;
        self.env = 0.0;
        self.p1 = 0.0;
        self.p2 = 0.0;
        self.p3 = 0.0;
        self.lfo = 0.0;
        self.filt = Svf::default();
        self.held = 0.0;
        self.hold_count = 0;
        self.mult = 1.0;
        self.mult_count = 0;
        self.age = age;
        self.phase_inc = f / sr;
        self.rng = (pitch as u32 + 1).wrapping_mul(0x9E3779B9) ^ (age as u32).wrapping_mul(0x85EBCA6B);
        if self.rng == 0 {
            self.rng = 1;
        }
        let (attack, decay_secs, sustain, release) = match kind {
            InstrumentKind::Keys => (
                0.004,
                0.8 + params[1] * 3.5,
                0.20 + params[2] * 0.25,
                0.22,
            ),
            InstrumentKind::Violin => (0.075, 20.0, 0.88, 0.16),
            InstrumentKind::Harmonium => (0.035, 20.0, 0.92, 0.12),
            InstrumentKind::Synth => (0.006, 0.35, 0.72, 0.12),
            InstrumentKind::Pads => (
                0.08 + params[2] * 0.75,
                20.0,
                0.90,
                0.9 + params[2] * 0.5,
            ),
            InstrumentKind::Glitch => (0.002, 0.5, 0.78, 0.04),
        };
        self.attack_inc = 1.0 / (attack * sr);
        self.decay_coef = (-1.0 / (decay_secs * sr)).exp();
        self.sustain = sustain;
        self.release_mul = (-1.0 / (release * sr)).exp();
    }

    fn release(&mut self) {
        self.gate = false;
    }

    fn render(&mut self, kind: InstrumentKind, params: &[f32; 3]) -> f32 {
        if !self.active {
            return 0.0;
        }
        if self.gate {
            if self.env < 1.0 {
                self.env = (self.env + self.attack_inc).min(1.0);
            } else {
                self.env = self.sustain + (self.env - self.sustain) * self.decay_coef;
            }
        } else {
            self.env *= self.release_mul;
            if self.env < 0.0003 {
                self.active = false;
                return 0.0;
            }
        }
        let base_inc = self.phase_inc;
        let lfo_inc = 5.4 / SR as f32;
        self.lfo = (self.lfo + lfo_inc) % 1.0;
        let lfo = (self.lfo * TAU).sin();
        match kind {
            InstrumentKind::Keys => {
                let bright = params[0];
                let det = 0.003 + bright * 0.003;
                self.p1 = (self.p1 + base_inc) % 1.0;
                self.p2 = (self.p2 + base_inc * (1.0 + det)) % 1.0;
                let p1 = self.p1 * TAU;
                let p2 = self.p2 * TAU;
                let s = (p1.sin() * 0.62
                    + (p1 * 2.0).sin() * (0.20 + bright * 0.25)
                    + (p1 * 3.0).sin() * (0.06 + bright * 0.12)
                    + (p2 * 2.0).sin() * 0.16
                    + (p2 * 3.0).sin() * 0.05 * params[2])
                    * self.env
                    * 0.24;
                s
            }
            InstrumentKind::Violin => {
                let bow = params[0];
                let vib_depth = 0.002 + params[1] * 0.010;
                let f = base_inc * (1.0 + vib_depth * lfo);
                self.p1 = (self.p1 + f) % 1.0;
                self.p2 = (self.p2 + f * 1.0045) % 1.0;
                let saw1 = saw_at(self.p1, f);
                let saw2 = saw_at(self.p2, f * 1.0045);
                let noise = next_rand(&mut self.rng) * 0.10 * bow;
                let raw = saw1 * 0.58 + saw2 * 0.27 + noise;
                let cutoff = 800.0 + params[2] * 3200.0 + bow * 900.0 + self.env * 500.0;
                let lp = self.filt.lowpass(raw, cutoff, 1.1);
                (lp * 0.72 + raw * 0.16) * self.env * 0.27
            }
            InstrumentKind::Harmonium => {
                let reeds = params[0];
                let air = params[1];
                let trem = params[2];
                self.p1 = (self.p1 + base_inc) % 1.0;
                self.p2 = (self.p2 + base_inc * 1.006) % 1.0;
                self.p3 = (self.p3 + base_inc * 0.5) % 1.0;
                let raw = saw_at(self.p1, base_inc) * 0.50
                    + (saw_at(self.p2, base_inc * 1.006) - saw_at((self.p2 + 0.5) % 1.0, base_inc * 1.006)) * 0.22
                    + (saw_at(self.p3, base_inc * 0.5) * 0.30 - (self.p3 * TAU).sin() * 0.10) * reeds
                    + next_rand(&mut self.rng) * 0.035 * air;
                let cutoff = 1100.0 + air * 2800.0 + self.env * 400.0;
                let lp = self.filt.lowpass(raw, cutoff, 0.9);
                let tremolo = 1.0 - trem * 0.22 * (0.5 + 0.5 * (self.lfo * TAU * 1.2).sin());
                lp * self.env * tremolo * 0.26
            }
            InstrumentKind::Synth => {
                let cutoff = 95.0 * 2.0f32.powf(params[0] * 6.3) * (0.72 + self.env * 0.55);
                let q = 0.65 + params[1] * 5.5;
                let shape = params[2];
                self.p1 = (self.p1 + base_inc) % 1.0;
                self.p2 = (self.p2 + base_inc * 1.004) % 1.0;
                let saw = saw_at(self.p1, base_inc) * (1.0 - shape);
                let square = (saw_at(self.p1, base_inc) - saw_at((self.p1 + 0.5) % 1.0, base_inc)) * 0.7 * shape;
                let det = saw_at(self.p2, base_inc * 1.004) * 0.35;
                let sub = (self.p1 * PI).sin() * 0.28;
                let lp = self.filt.lowpass(saw + square + det + sub, cutoff, q);
                lp * self.env * 0.26
            }
            InstrumentKind::Pads => {
                let cutoff_lfo = 1.0 + params[1] * 0.002 * lfo;
                let f = base_inc * cutoff_lfo;
                let cents = 0.003 + params[1] * 0.010;
                self.p1 = (self.p1 + f * (1.0 - cents)) % 1.0;
                self.p2 = (self.p2 + f) % 1.0;
                self.p3 = (self.p3 + f * (1.0 + cents)) % 1.0;
                let raw = (saw_at(self.p1, base_inc) + saw_at(self.p2, base_inc) + saw_at(self.p3, base_inc)) * 0.30
                    + (self.p2 * PI).sin() * 0.22
                    + next_rand(&mut self.rng) * 0.015;
                let cutoff = 260.0 * 2.0f32.powf(params[0] * 4.6) * (0.72 + 0.28 * (self.lfo * TAU * 0.5).sin());
                let lp = self.filt.lowpass(raw, cutoff, 0.85);
                lp * self.env * 0.25
            }
            InstrumentKind::Glitch => {
                let crush = params[0];
                let warp = params[1];
                let gating = params[2];
                let step = 1 + (crush * 24.0) as u32;
                self.mult_count += 1;
                if self.mult_count > 2600 + (self.rng as u32 & 2047) {
                    self.mult_count = 0;
                    let r = next_rand(&mut self.rng);
                    self.mult = if r > 0.25 {
                        2.0f32.powf((r * 2.0).round() / 12.0 * 7.0 * (0.3 + warp))
                    } else {
                        1.0
                    };
                }
                let jump = 1.0 + warp * 0.06 * (self.lfo * TAU * 2.0).sin();
                let inc = base_inc * self.mult * jump;
                self.p1 = (self.p1 + inc) % 1.0;
                self.p2 = (self.p2 + inc * 0.5) % 1.0;
                let raw = saw_at(self.p1, inc) * 0.55
                    + (saw_at(self.p1, inc) - saw_at((self.p1 + 0.5) % 1.0, inc)) * 0.35
                    + (self.p2 * TAU).sin() * 0.25;
                self.hold_count += 1;
                if self.hold_count >= step {
                    self.hold_count = 0;
                    let bits = 2.0 + (1.0 - crush) * 6.0;
                    let levels = 2.0f32.powf(bits);
                    self.held = (raw * levels * 0.5).round() / (levels * 0.5);
                }
                let gate = if gating <= 0.02 {
                    1.0
                } else {
                    let rate = 5.0 + gating * 9.0;
                    let gphase = (self.lfo * 5.4 + (self.age as f32) * 0.0) * (rate / 5.4);
                    let gphase = (gphase.fract() + 1.0) % 1.0;
                    if gphase < 0.55 { 1.0 } else { 0.15 }
                };
                self.held * gate * self.env * 0.28
            }
        }
    }
}

pub struct Instrument {
    pub kind: InstrumentKind,
    pub params: [f32; 3],
    voices: Vec<Voice>,
    age: u64,
}

impl Instrument {
    pub fn new(kind: InstrumentKind) -> Self {
        Self {
            kind,
            params: kind.defaults(),
            voices: vec![Voice::default(); MAX_VOICES],
            age: 0,
        }
    }

    pub fn set_params(&mut self, params: [f32; 3]) {
        self.params = params;
    }

    pub fn note_on(&mut self, pitch: u8) {
        self.age = self.age.wrapping_add(1);
        let kind = self.kind;
        let params = self.params;
        let age = self.age;
        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });
        self.voices[idx].trigger(pitch, kind, &params, age);
    }

    pub fn note_off(&mut self, pitch: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.gate && v.pitch == pitch {
                v.release();
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active {
                v.release();
            }
        }
    }

    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        for v in self.voices.iter_mut() {
            if !v.active {
                continue;
            }
            let kind = self.kind;
            let params = self.params;
            for s in out.iter_mut() {
                *s += v.render(kind, &params);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distortion_bypass_is_bit_exact_and_driven_output_is_finite() {
        let dry: Vec<f32> = (0..2048).map(|i| (i as f32 * 0.05).sin() * 0.8).collect();
        let mut d = Distortion::new(DistortionSettings::default());
        let mut l = dry.clone();
        let mut r = dry.clone();
        d.process(&mut l, &mut r);
        assert_eq!(l, dry);
        d.set_settings(DistortionSettings {
            bypass: false,
            drive: 1.0,
            ..Default::default()
        });
        d.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite() && x.abs() < 10.0));
        assert!(l.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.05));
    }

    #[test]
    fn graphic_eq_boosts_and_cuts_bands_and_bypass_is_exact() {
        let dry_sine = |freq: f32| -> Vec<f32> {
            (0..9600)
                .map(|i| (TAU * freq * i as f32 / SR as f32).sin() * 0.2)
                .collect()
        };
        let rms = |v: &[f32]| (v[4800..].iter().map(|x| x * x).sum::<f32>() / 4800.0).sqrt();
        let dry = dry_sine(100.0);
        let mut eq = GraphicEq::new(EqSettings::default());
        let mut l = dry.clone();
        let mut r = dry.clone();
        eq.process(&mut l, &mut r);
        assert_eq!(l, dry, "bypass must be bit-exact");

        let run = |gain: f32, level: f32, freq: f32| {
            let mut s = EqSettings::default();
            s.bypass = false;
            s.bands[0] = gain;
            s.level = level;
            let mut eq = GraphicEq::new(s);
            let mut l = dry_sine(freq);
            let mut r = l.clone();
            eq.process(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()));
            rms(&l)
        };
        let base = rms(&dry);
        let boost = run(12.0, 0.0, 100.0);
        let cut = run(-12.0, 0.0, 100.0);
        assert!(boost > base * 2.5, "boost {boost} base {base}");
        assert!(cut < base * 0.5, "cut {cut} base {base}");
        let louder = run(0.0, 6.0, 100.0);
        assert!((louder / base - 1.995).abs() < 0.08, "level ratio {}", louder / base);
        // A 100 Hz band cut should barely touch 6.4 kHz content.
        let high_cut = run(-15.0, 0.0, 6400.0);
        let high_base = rms(&dry_sine(6400.0));
        assert!((high_cut / high_base - 1.0).abs() < 0.25, "high ratio {}", high_cut / high_base);
    }

    #[test]
    fn reverb_bypass_is_exact_and_tail_decays() {
        let dry = vec![0.0f32; 64];
        let mut rv = Reverb::new(ReverbSettings::default());
        let mut l = dry.clone();
        let mut r = dry.clone();
        rv.process(&mut l, &mut r);
        assert_eq!(l, dry);

        let mut rv = Reverb::new(ReverbSettings {
            bypass: false,
            decay: 0.2,
            damping: 0.5,
            mix: 1.0,
            ..Default::default()
        });
        let frames = SR as usize * 4;
        let mut l = vec![0.0f32; frames];
        let mut r = vec![0.0f32; frames];
        l[0] = 1.0;
        r[0] = 1.0;
        rv.process(&mut l, &mut r);
        let early: f32 = l[1000..4000].iter().map(|x| x.abs()).fold(0.0, f32::max);
        let late: f32 = l[frames - 4000..].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(early > 1e-5, "reverb produced no tail: {early}");
        assert!(late < early * 0.05, "tail did not decay: early {early}, late {late}");
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn pitch_shift_doubles_frequency_and_double_track_delays() {
        let mut ps = PitchShift::new(2.0, 1036.0, 1024, 0.0, 4096);
        let mut out = vec![0.0f32; 48000];
        for (i, s) in out.iter_mut().enumerate() {
            *s = ps.process((TAU * 440.0 * i as f32 / SR as f32).sin());
        }
        let tail = &out[8000..40000];
        let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let freq = crossings as f32 / (tail.len() as f32 / SR as f32);
        assert!((freq - 880.0).abs() < 80.0, "shifted freq {freq}");

        let mut d = DoubleTrack::new(DoubleSettings {
            delay_ms: 14.0,
            detune_cents: 0.0,
        });
        let mut l = vec![0.0f32; 2000];
        l[0] = 1.0;
        let mut r = l.clone();
        d.process(&mut l, &mut r);
        let peak = l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap())
            .unwrap();
        assert!((peak.0 as i32 - 672).abs() <= 2, "double delay peak {}", peak.0);
        assert!(peak.1.abs() > 0.9);

        let mut d = DoubleTrack::new(DoubleSettings {
            delay_ms: 14.0,
            detune_cents: 8.0,
        });
        let dry: Vec<f32> = (0..4800)
            .map(|i| (TAU * 220.0 * i as f32 / SR as f32).sin() * 0.4)
            .collect();
        let mut l = dry.clone();
        let mut r = dry.clone();
        d.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite()));
        assert!(l.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.01));
    }

    #[test]
    fn track_pitch_transposes_up_and_down_without_changing_length() {
        let sine = |freq: f32, n: usize| -> Vec<f32> {
            (0..n)
                .map(|i| (TAU * freq * i as f32 / SR as f32).sin() * 0.4)
                .collect()
        };
        let freq_of = |out: &[f32]| -> f32 {
            let tail = &out[6000..42000];
            let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
            crossings as f32 / (tail.len() as f32 / SR as f32)
        };
        let mut off = TrackPitch::new(0);
        let mut l = sine(440.0, 48000);
        let mut r = l.clone();
        let dry = l.clone();
        off.process(&mut l, &mut r);
        assert_eq!(l, dry, "zero transpose must be bit-exact");

        for (semi, want) in [
            (2i32, 440.0 * 2.0f32.powf(2.0 / 12.0)),
            (12, 880.0),
            (-12, 220.0),
        ] {
            let mut tp = TrackPitch::new(semi);
            let mut l = sine(440.0, 48000);
            let mut r = l.clone();
            tp.process(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()), "semi {semi} NaN");
            let got = freq_of(&l);
            assert!(
                (got - want).abs() / want < 0.06,
                "semi {semi}: got {got:.1} Hz, want {want:.1} Hz"
            );
        }
    }

    #[test]
    fn reverb_modes_produce_distinct_finite_tails() {
        let n = SR as usize * 3;
        // Reverse: dry/wet bloom rises through the swell window.
        let mut rv = Reverb::new(ReverbSettings {
            bypass: false,
            decay: 0.5,
            damping: 0.4,
            mix: 1.0,
            mode: ReverbMode::Reverse,
        });
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        rv.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.is_finite()));
        let early: f32 = l[1200..3500].iter().map(|x| x.abs()).sum();
        let swell: f32 = l[5000..7600].iter().map(|x| x.abs()).sum();
        assert!(swell > early, "reverse should swell: early {early}, swell {swell}");
        // Gated: loud wash inside the gate, silence once the gate closes.
        let mut rv = Reverb::new(ReverbSettings {
            bypass: false,
            decay: 0.5,
            damping: 0.4,
            mix: 1.0,
            mode: ReverbMode::Gated,
        });
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        rv.process(&mut l, &mut r);
        let inside: f32 = l[1500..12000].iter().map(|x| x.abs()).fold(0.0, f32::max);
        let after: f32 = l[SR as usize..].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(inside > 0.005, "gated reverb too quiet: {inside}");
        assert!(after < 1e-6, "gate stayed open: {after}");
        // Shimmer: finite, audible, octave layer stays within range.
        let mut rv = Reverb::new(ReverbSettings {
            bypass: false,
            decay: 0.5,
            damping: 0.4,
            mix: 1.0,
            mode: ReverbMode::Shimmer,
        });
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        rv.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let peak = l.iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(peak > 0.002 && peak < 2.0, "shimmer peak {peak}");
    }

    #[test]
    fn fuzz_adds_saturation_without_dc_offset() {
        let silent = vec![0.0f32; 2048];
        let mut d = Distortion::new(DistortionSettings {
            bypass: false,
            fuzz: 1.0,
            ..Default::default()
        });
        let mut l = silent.clone();
        let mut r = silent.clone();
        d.process(&mut l, &mut r);
        assert!(l.iter().all(|x| x.abs() < 1e-9), "fuzz should not add DC");
        let dry: Vec<f32> = (0..4096)
            .map(|i| (TAU * 220.0 * i as f32 / SR as f32).sin() * 0.15)
            .collect();
        let mut clean = Distortion::new(DistortionSettings {
            bypass: false,
            fuzz: 0.0,
            ..Default::default()
        });
        let mut fuzzy = Distortion::new(DistortionSettings {
            bypass: false,
            fuzz: 1.0,
            ..Default::default()
        });
        let mut l0 = dry.clone();
        let mut r0 = dry.clone();
        let mut l1 = dry.clone();
        let mut r1 = dry.clone();
        clean.process(&mut l0, &mut r0);
        fuzzy.process(&mut l1, &mut r1);
        assert!(l1.iter().all(|x| x.is_finite() && x.abs() < 2.0));
        assert!(l1.iter().zip(&l0).any(|(a, b)| (a - b).abs() > 0.02));
    }

    #[test]
    fn modulation_modes_shape_sound_and_tremolo_pulses() {
        let dry: Vec<f32> = (0..4096)
            .map(|i| (TAU * 330.0 * i as f32 / SR as f32).sin() * 0.25)
            .collect();
        let mut m = Modulation::new(ModSettings::default());
        let mut l = dry.clone();
        let mut r = dry.clone();
        m.process(&mut l, &mut r);
        assert_eq!(l, dry, "modulation bypass must be bit-exact");
        for mode in ModMode::ALL {
            let mut m = Modulation::new(ModSettings {
                bypass: false,
                mode,
                rate: 0.5,
                depth: 0.6,
                mix: 0.6,
            });
            let mut l = dry.clone();
            let mut r = dry.clone();
            m.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{mode:?} NaN");
            assert!(
                l.iter().zip(&dry).any(|(a, b)| (a - b).abs() > 0.005),
                "{mode:?} did nothing"
            );
        }
        let mut trem = Modulation::new(ModSettings {
            bypass: false,
            mode: ModMode::Tremolo,
            rate: 0.4,
            depth: 1.0,
            mix: 1.0,
        });
        let n = SR as usize * 2;
        let mut l = vec![1.0f32; n];
        let mut r = vec![1.0f32; n];
        trem.process(&mut l, &mut r);
        let hi = l.iter().copied().fold(f32::MIN, f32::max);
        let lo = l.iter().copied().fold(f32::MAX, f32::min);
        assert!(hi > 0.95 && lo < 0.05, "tremolo range {lo}..{hi}");
    }

    #[test]
    fn every_instrument_makes_finite_sound_and_releases() {
        for kind in InstrumentKind::ALL {
            let mut inst = Instrument::new(kind);
            inst.note_on(60);
            let mut buf = vec![0.0f32; 4096];
            inst.render(&mut buf);
            let peak = buf.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(peak > 0.005, "{} silent", kind.label());
            assert!(buf.iter().all(|x| x.is_finite()), "{} NaN", kind.label());
            inst.note_off(60);
            let mut tail = vec![0.0f32; SR as usize * 4];
            inst.render(&mut tail);
            let last = tail[tail.len() - 512..].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(last < 0.01, "{} did not release: {last}", kind.label());
        }
    }

    #[test]
    fn vinyl_bypass_is_exact_and_more_amount_means_more_crackle() {
        let dry: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.01).sin() * 0.2).collect();
        let mut v = VinylCrackle::new(VinylSettings::default());
        let mut l = dry.clone();
        let mut r = dry.clone();
        v.process(&mut l, &mut r);
        assert_eq!(l, dry);
        assert_eq!(r, dry);

        let run = |amount: f32| {
            let mut v = VinylCrackle::new(VinylSettings {
                bypass: false,
                amount,
                hiss: 0.0,
                tone: 0.6,
            });
            let n = SR as usize * 3;
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            v.process(&mut l, &mut r);
            assert!(l.iter().all(|x| x.is_finite()) && r.iter().all(|x| x.is_finite()));
            let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
            let energy: f32 = l.iter().chain(&r).map(|x| x * x).sum();
            (peak, energy)
        };
        let (low_peak, low_energy) = run(0.1);
        let (high_peak, high_energy) = run(0.9);
        assert!(low_energy > 0.0, "vinyl produced no crackle");
        assert!(high_energy > low_energy, "more amount should add more crackle");
        assert!(high_peak > low_peak);
        assert!(high_peak < 1.5, "crackle too hot: {high_peak}");

        // The hiss bed alone adds quiet noise to a silent stereo pair.
        let mut v = VinylCrackle::new(VinylSettings {
            bypass: false,
            amount: 0.0,
            hiss: 0.7,
            tone: 0.5,
        });
        let mut l = vec![0.0f32; 48000];
        let mut r = vec![0.0f32; 48000];
        v.process(&mut l, &mut r);
        let peak = l.iter().chain(&r).fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.005 && peak < 0.2, "hiss peak {peak}");
    }
}
