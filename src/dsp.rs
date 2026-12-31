use crate::model::{
    DistortionSettings, EQ_FREQS, EqSettings, InstrumentKind, ReverbSettings, SR, VinylSettings,
};
use std::f32::consts::{PI, TAU};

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
        let pre = 1.0 + drive * 29.0;
        let post = 1.0 / (1.0 + drive * 3.2);
        let tone = s.tone.clamp(0.0, 1.0);
        let fc = 250.0 * (16_000.0f32 / 250.0).powf(tone);
        let a = 1.0 - (-TAU * fc / SR as f32).exp();
        let mix = s.mix.clamp(0.0, 1.0);
        let level = s.level.clamp(0.0, 1.0) * 1.5;
        for i in 0..l.len() {
            let dry_l = l[i];
            let dry_r = r[i];
            let wl = (dry_l * pre).tanh() * post;
            let wr = (dry_r * pre).tanh() * post;
            self.tone_l += a * (wl - self.tone_l);
            self.tone_r += a * (wr - self.tone_r);
            l[i] = (dry_l * (1.0 - mix) + self.tone_l * mix) * level;
            r[i] = (dry_r * (1.0 - mix) + self.tone_r * mix) * level;
        }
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

pub struct Reverb {
    pub settings: ReverbSettings,
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    aps_l: Vec<Allpass>,
    aps_r: Vec<Allpass>,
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
        Self {
            settings,
            combs_l: make_combs(0),
            combs_r: make_combs(STEREO_SPREAD),
            aps_l: make_aps(0),
            aps_r: make_aps(STEREO_SPREAD),
        }
    }

    pub fn set_settings(&mut self, settings: ReverbSettings) {
        self.settings = settings;
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let s = &self.settings;
        let mix = s.mix.clamp(0.0, 1.0);
        if s.bypass || mix <= 0.0001 {
            return;
        }
        let fb = 0.55 + s.decay.clamp(0.0, 1.0) * 0.39;
        let damp = s.damping.clamp(0.0, 1.0) * 0.65;
        for i in 0..l.len() {
            let dry_l = l[i];
            let dry_r = r[i];
            let input = (dry_l + dry_r) * 0.5 * 0.06;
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
            l[i] = dry_l * (1.0 - mix) + wl * mix;
            r[i] = dry_r * (1.0 - mix) + wr * mix;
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
