use serde::{Deserialize, Serialize};

pub const SR: u32 = 48_000;

pub type TrackId = u64;
pub type ClipId = u64;
pub type TakeId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstrumentKind {
    Keys,
    Violin,
    Harmonium,
    Synth,
    Pads,
    Glitch,
}

impl InstrumentKind {
    pub const ALL: [InstrumentKind; 6] = [
        Self::Keys,
        Self::Violin,
        Self::Harmonium,
        Self::Synth,
        Self::Pads,
        Self::Glitch,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Violin => "violin",
            Self::Harmonium => "harmonium",
            Self::Synth => "synth",
            Self::Pads => "pads",
            Self::Glitch => "glitch",
        }
    }

    pub fn defaults(self) -> [f32; 3] {
        match self {
            Self::Keys => [0.55, 0.45, 0.50],
            Self::Violin => [0.55, 0.35, 0.50],
            Self::Harmonium => [0.50, 0.45, 0.35],
            Self::Synth => [0.52, 0.35, 0.40],
            Self::Pads => [0.50, 0.55, 0.45],
            Self::Glitch => [0.55, 0.45, 0.50],
        }
    }

    pub fn param_labels(self) -> [&'static str; 3] {
        match self {
            Self::Keys => ["bright", "decay", "tone"],
            Self::Violin => ["bow", "vibrato", "body"],
            Self::Harmonium => ["reeds", "air", "tremor"],
            Self::Synth => ["cutoff", "reso", "shape"],
            Self::Pads => ["cutoff", "detune", "attack"],
            Self::Glitch => ["crush", "warp", "gate"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ScaleKind {
    #[default]
    Major,
    Minor,
    Pentatonic,
}

impl ScaleKind {
    pub const ALL: [ScaleKind; 3] = [Self::Major, Self::Minor, Self::Pentatonic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Major => "major",
            Self::Minor => "minor",
            Self::Pentatonic => "pentatonic",
        }
    }

    /// Semitones above the root, one octave of the scale.
    pub fn intervals(self) -> &'static [i32] {
        match self {
            Self::Major => &[0, 2, 4, 5, 7, 9, 11],
            Self::Minor => &[0, 2, 3, 5, 7, 8, 10],
            Self::Pentatonic => &[0, 2, 4, 7, 9],
        }
    }

    /// Letter-name steps above the root, used to spell scale notes correctly.
    pub fn letter_steps(self) -> &'static [usize] {
        match self {
            Self::Major | Self::Minor => &[0, 1, 2, 3, 4, 5, 6],
            Self::Pentatonic => &[0, 1, 2, 4, 5],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum KeyboardMode {
    #[default]
    Piano,
    Smart,
}

impl KeyboardMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Piano => "piano",
            Self::Smart => "smart keys",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeKind {
    #[default]
    Gruvbox,
    GruvboxMono,
    Catppuccin,
    Everforest,
    Nord,
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 5] = [
        Self::Gruvbox,
        Self::GruvboxMono,
        Self::Catppuccin,
        Self::Everforest,
        Self::Nord,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::Gruvbox => 0,
            Self::GruvboxMono => 1,
            Self::Catppuccin => 2,
            Self::Everforest => 3,
            Self::Nord => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gruvbox => "gruvbox",
            Self::GruvboxMono => "gruvbox mono",
            Self::Catppuccin => "catppuccin",
            Self::Everforest => "everforest",
            Self::Nord => "nord",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Gruvbox => "gruvbox",
            Self::GruvboxMono => "mono",
            Self::Catppuccin => "catppuccin",
            Self::Everforest => "everforest",
            Self::Nord => "nord",
        }
    }
}

/// Flat-preferring chromatic root names: C Db D Eb E F Gb G Ab A Bb B.
pub const ROOT_NAMES: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
const ROOT_LETTERS: [usize; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
const LETTER_NAMES: [&str; 7] = ["C", "D", "E", "F", "G", "A", "B"];
const NATURAL_PCS: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

/// Spell a scale degree (0-based, wraps by scale length) from the root.
pub fn scale_note_label(root: u8, scale: ScaleKind, degree: usize) -> String {
    let steps = scale.letter_steps();
    let intervals = scale.intervals();
    let degree = degree % steps.len();
    let letter = (ROOT_LETTERS[(root % 12) as usize] + steps[degree]) % 7;
    let target = (root as i32 + intervals[degree]).rem_euclid(12);
    let diff = (target - NATURAL_PCS[letter] + 6).rem_euclid(12) - 6;
    let mut name = LETTER_NAMES[letter].to_string();
    if diff > 0 {
        name.push_str(&"#".repeat(diff as usize));
    } else if diff < 0 {
        name.push_str(&"b".repeat((-diff) as usize));
    }
    name
}

/// Any number of consecutive smart-key notes, starting on the selected root
/// in the given C-based octave (48 = C3) and walking the scale across octaves.
pub fn smart_key_pitches(base_c: i32, root: u8, scale: ScaleKind, count: usize) -> Vec<u8> {
    let intervals = scale.intervals();
    let n = intervals.len();
    (0..count)
        .map(|i| {
            let v = base_c + (root % 12) as i32 + (i / n) as i32 * 12 + intervals[i % n];
            v.clamp(0, 127) as u8
        })
        .collect()
}

/// Note labels matching [`smart_key_pitches`].
pub fn smart_key_labels(root: u8, scale: ScaleKind, count: usize) -> Vec<String> {
    let n = scale.intervals().len();
    (0..count)
        .map(|i| scale_note_label(root, scale, i % n))
        .collect()
}

/// The original 12-note smart-key set (kept for callers/tests that want one
/// physical keyboard row).
pub fn smart_pitches(base_c: i32, root: u8, scale: ScaleKind) -> [u8; 12] {
    let v = smart_key_pitches(base_c, root, scale, 12);
    std::array::from_fn(|i| v[i])
}

/// 12 note labels matching [`smart_pitches`].
pub fn smart_labels(root: u8, scale: ScaleKind) -> [String; 12] {
    let v = smart_key_labels(root, scale, 12);
    std::array::from_fn(|i| v[i].clone())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DistortionSettings {
    pub bypass: bool,
    pub drive: f32,
    pub tone: f32,
    pub mix: f32,
    pub level: f32,
    /// Extra fuzz / wall-of-sound saturation, 0..=1.
    #[serde(default)]
    pub fuzz: f32,
}

impl Default for DistortionSettings {
    fn default() -> Self {
        Self {
            bypass: true,
            drive: 0.45,
            tone: 0.55,
            mix: 0.70,
            level: 0.65,
            fuzz: 0.35,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ReverbMode {
    #[default]
    Hall,
    Reverse,
    Shimmer,
    Gated,
}

impl ReverbMode {
    pub const ALL: [ReverbMode; 4] = [Self::Hall, Self::Reverse, Self::Shimmer, Self::Gated];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hall => "hall",
            Self::Reverse => "reverse",
            Self::Shimmer => "shimmer",
            Self::Gated => "gated",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReverbSettings {
    pub bypass: bool,
    pub decay: f32,
    pub damping: f32,
    pub mix: f32,
    #[serde(default)]
    pub mode: ReverbMode,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            bypass: true,
            decay: 0.50,
            damping: 0.45,
            mix: 0.30,
            mode: ReverbMode::Hall,
        }
    }
}

impl ReverbSettings {
    pub fn tail_seconds(&self) -> f32 {
        if self.bypass || self.mix <= 0.01 {
            return 0.0;
        }
        match self.mode {
            ReverbMode::Hall => 0.3 + self.decay * 4.0,
            ReverbMode::Reverse => 0.25 + self.decay * 4.2,
            ReverbMode::Shimmer => 0.5 + self.decay * 4.5,
            ReverbMode::Gated => 0.2 + self.decay * 0.9,
        }
    }

    /// Gated mode reverb gate length in seconds.
    pub fn gate_seconds(&self) -> f32 {
        0.12 + self.decay.clamp(0.0, 1.0) * 0.9
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ModMode {
    #[default]
    Chorus,
    Vibrato,
    Tremolo,
    Tape,
}

impl ModMode {
    pub const ALL: [ModMode; 4] = [Self::Chorus, Self::Vibrato, Self::Tremolo, Self::Tape];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chorus => "chorus",
            Self::Vibrato => "vibrato",
            Self::Tremolo => "tremolo",
            Self::Tape => "wobble",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Chorus => 0,
            Self::Vibrato => 1,
            Self::Tremolo => 2,
            Self::Tape => 3,
        }
    }

    pub fn rate_hz(self, rate: f32) -> f32 {
        let r = rate.clamp(0.0, 1.0);
        match self {
            Self::Chorus => 0.08 * 50.0f32.powf(r),   // 0.08 .. 4 Hz
            Self::Vibrato => 0.2 * 40.0f32.powf(r),   // 0.2 .. 8 Hz
            Self::Tremolo => 0.3 * 30.0f32.powf(r),   // 0.3 .. 9 Hz
            Self::Tape => 0.05 * 30.0f32.powf(r),     // 0.05 .. 1.5 Hz
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModSettings {
    pub bypass: bool,
    #[serde(default)]
    pub mode: ModMode,
    pub rate: f32,
    pub depth: f32,
    pub mix: f32,
}

impl Default for ModSettings {
    fn default() -> Self {
        Self {
            bypass: true,
            mode: ModMode::Chorus,
            rate: 0.35,
            depth: 0.45,
            mix: 0.55,
        }
    }
}

impl ModSettings {
    pub fn rate_hz(&self) -> f32 {
        self.mode.rate_hz(self.rate)
    }
}

/// Per-track automatic double-tracking: a tiny delay plus detune applied to
/// the track source before its effect chain.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DoubleSettings {
    #[serde(default)]
    pub delay_ms: f32,
    #[serde(default)]
    pub detune_cents: f32,
}

pub const DOUBLE_DELAY_MS: f32 = 14.0;
pub const DOUBLE_DETUNE_CENTS: f32 = 8.0;

impl DoubleSettings {
    pub fn active(&self) -> bool {
        self.delay_ms > 0.01 || self.detune_cents.abs() > 0.01
    }

    pub fn tail_seconds(&self) -> f32 {
        if self.active() {
            self.delay_ms.clamp(0.0, 80.0) / 1000.0 + 0.02
        } else {
            0.0
        }
    }
}

pub const EQ_FREQS: [f32; 7] = [100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0, 6400.0];
pub const EQ_LABELS: [&str; 7] = ["100", "200", "400", "800", "1.6k", "3.2k", "6.4k"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EqSettings {
    pub bypass: bool,
    /// Seven band gains in dB, -15..=+15.
    pub bands: [f32; 7],
    /// Overall EQ output level in dB, -12..=+12.
    pub level: f32,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            bypass: true,
            bands: [0.0; 7],
            level: 0.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VinylSettings {
    pub bypass: bool,
    pub amount: f32,
    pub hiss: f32,
    pub tone: f32,
}

impl Default for VinylSettings {
    fn default() -> Self {
        Self {
            bypass: true,
            amount: 0.45,
            hiss: 0.35,
            tone: 0.55,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TrackKind {
    Audio,
    Instrument(InstrumentKind),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub kind: TrackKind,
    pub gain: f32,
    #[serde(default)]
    pub pan: f32,
    pub muted: bool,
    pub params: [f32; 3],
    #[serde(default)]
    pub distortion: DistortionSettings,
    #[serde(default)]
    pub reverb: ReverbSettings,
    #[serde(default)]
    pub vinyl: VinylSettings,
    #[serde(default)]
    pub eq: EqSettings,
    #[serde(default)]
    pub modulation: ModSettings,
    #[serde(default)]
    pub double: DoubleSettings,
    /// Whole-track chromatic transposition in semitones, -12..=12.
    #[serde(default)]
    pub transpose: i32,
}

/// Shift a MIDI pitch by `semitones`, clamped to the legal 0..=127 range.
pub fn transpose_pitch(pitch: u8, semitones: i32) -> u8 {
    (pitch as i32 + semitones).clamp(0, 127) as u8
}

impl Track {
    pub fn is_audio(&self) -> bool {
        matches!(self.kind, TrackKind::Audio)
    }

    pub fn instrument(&self) -> Option<InstrumentKind> {
        match self.kind {
            TrackKind::Instrument(k) => Some(k),
            TrackKind::Audio => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub pitch: u8,
    pub start: u64,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipKind {
    Audio {
        take: TakeId,
        src_start: u64,
        reversed: bool,
    },
    Instrument {
        notes: Vec<Note>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Clip {
    pub id: ClipId,
    pub track: TrackId,
    pub start: u64,
    pub dur: u64,
    pub kind: ClipKind,
}

impl Clip {
    pub fn end(&self) -> u64 {
        self.start + self.dur
    }

    pub fn is_audio(&self) -> bool {
        matches!(self.kind, ClipKind::Audio { .. })
    }

    pub fn is_reversed(&self) -> bool {
        matches!(self.kind, ClipKind::Audio { reversed: true, .. })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub tracks: Vec<Track>,
    pub clips: Vec<Clip>,
    pub next_id: u64,
    pub master_gain: f32,
    pub armed: Option<TrackId>,
    pub active: Option<TrackId>,
    #[serde(default)]
    pub scale_root: u8,
    #[serde(default)]
    pub scale: ScaleKind,
    #[serde(default)]
    pub keyboard_mode: KeyboardMode,
    #[serde(default)]
    pub theme: ThemeKind,
}

impl Default for Project {
    fn default() -> Self {
        let mut p = Self {
            tracks: Vec::new(),
            clips: Vec::new(),
            next_id: 1,
            master_gain: 0.8,
            armed: None,
            active: None,
            scale_root: 0,
            scale: ScaleKind::Major,
            keyboard_mode: KeyboardMode::Piano,
            theme: ThemeKind::Gruvbox,
        };
        let audio = p.add_track(TrackKind::Audio);
        let keys = p.add_track(TrackKind::Instrument(InstrumentKind::Keys));
        p.active = Some(keys);
        p.armed = None;
        let _ = audio;
        p
    }
}

impl Project {
    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn active_track(&self) -> Option<&Track> {
        self.active.and_then(|id| self.track(id)).or(self.tracks.first())
    }

    pub fn active_track_id(&self) -> Option<TrackId> {
        self.active_track().map(|t| t.id)
    }

    pub fn add_track(&mut self, kind: TrackKind) -> TrackId {
        let id = self.alloc_id();
        let count = self
            .tracks
            .iter()
            .filter(|t| match (&t.kind, &kind) {
                (TrackKind::Audio, TrackKind::Audio) => true,
                (TrackKind::Instrument(a), TrackKind::Instrument(b)) => a == b,
                _ => false,
            })
            .count()
            + 1;
        let params = match kind {
            TrackKind::Audio => [0.0; 3],
            TrackKind::Instrument(k) => k.defaults(),
        };
        let name = match &kind {
            TrackKind::Audio => format!("audio {count}"),
            TrackKind::Instrument(k) => {
                if count == 1 {
                    k.label().to_string()
                } else {
                    format!("{} {count}", k.label())
                }
            }
        };
        self.tracks.push(Track {
            id,
            name,
            kind,
            gain: 0.8,
            pan: 0.0,
            muted: false,
            params,
            distortion: DistortionSettings::default(),
            reverb: ReverbSettings::default(),
            vinyl: VinylSettings::default(),
            eq: EqSettings::default(),
            modulation: ModSettings::default(),
            double: DoubleSettings::default(),
            transpose: 0,
        });
        self.active = Some(id);
        id
    }

    pub fn delete_track(&mut self, id: TrackId) {
        self.tracks.retain(|t| t.id != id);
        self.clips.retain(|c| c.track != id);
        if self.armed == Some(id) {
            self.armed = None;
        }
        if self.active == Some(id) {
            self.active = self.tracks.first().map(|t| t.id);
        }
    }

    /// Clone a track's settings and all of its clips directly below it.
    /// Fresh ids are allocated; audio clips share the immutable take buffers.
    pub fn duplicate_track(&mut self, id: TrackId) -> Option<TrackId> {
        let index = self.tracks.iter().position(|t| t.id == id)?;
        let mut copy = self.tracks[index].clone();
        let new_id = self.alloc_id();
        copy.id = new_id;
        copy.name = format!("{} copy", copy.name);
        copy.muted = false;
        let new_clips: Vec<Clip> = self
            .clips
            .iter()
            .filter(|c| c.track == id)
            .cloned()
            .collect();
        self.tracks.insert(index + 1, copy);
        for mut c in new_clips {
            c.id = self.alloc_id();
            c.track = new_id;
            self.clips.push(c);
        }
        self.active = Some(new_id);
        Some(new_id)
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        self.clips.iter_mut().find(|c| c.id == id)
    }

    pub fn track_clips(&self, track: TrackId) -> impl Iterator<Item = &Clip> {
        self.clips.iter().filter(move |c| c.track == track)
    }

    pub fn overlaps(&self, track: TrackId, start: u64, dur: u64, ignore: Option<ClipId>) -> bool {
        let end = start + dur;
        self.clips.iter().any(|c| {
            c.track == track
                && Some(c.id) != ignore
                && start < c.end()
                && c.start < end
                && dur > 0
        })
    }

    pub fn end_frame(&self) -> u64 {
        self.clips.iter().map(|c| c.end()).max().unwrap_or(0)
    }

    pub fn clip_at(&self, track: TrackId, frame: u64) -> Option<&Clip> {
        self.clips
            .iter()
            .find(|c| c.track == track && frame >= c.start && frame < c.end())
    }

    pub fn set_armed(&mut self, track: TrackId) {
        self.armed = if self.armed == Some(track) {
            None
        } else {
            Some(track)
        };
        self.active = Some(track);
    }

    /// Insert a new clip, overwriting the span it covers on its track by splitting
    /// existing clips around it. The new clip must get a fresh id before calling.
    pub fn add_clip_overwrite(&mut self, mut new_clip: Clip) -> ClipId {
        new_clip.id = self.alloc_id();
        let id = new_clip.id;
        let ns = new_clip.start;
        let ne = new_clip.end();
        let track = new_clip.track;
        let mut kept: Vec<Clip> = Vec::with_capacity(self.clips.len() + 2);
        let old = std::mem::take(&mut self.clips);
        for c in old {
            if c.track != track || ne <= c.start || ns >= c.end() {
                kept.push(c);
                continue;
            }
            if c.start < ns {
                kept.push(trimmed_clip(&c, c.start, ns));
            }
            if c.end() > ne {
                let mut r = trimmed_clip(&c, ne, c.end());
                r.id = self.alloc_id();
                kept.push(r);
            }
        }
        kept.push(new_clip);
        self.clips = kept;
        id
    }

    pub fn split_at(&mut self, clip_id: ClipId, at: u64) -> Option<ClipId> {
        let orig = self.clip(clip_id)?.clone();
        if at <= orig.start || at >= orig.end() {
            return None;
        }
        let (mut left, mut right) = split_clip(&orig, at);
        let new_id = self.alloc_id();
        right.id = new_id;
        left.id = orig.id;
        if let Some(c) = self.clip_mut(clip_id) {
            *c = left;
        }
        self.clips.push(right);
        Some(new_id)
    }
}

/// Trim a clip to `[new_start, new_end)`, a sub-range of its current span.
/// Audio source ranges and reversed playback order, plus instrument notes, are preserved.
pub fn trimmed_clip(orig: &Clip, new_start: u64, new_end: u64) -> Clip {
    let old_end = orig.end();
    let ns = new_start.clamp(orig.start, old_end);
    let ne = new_end.clamp(ns, old_end);
    let head = ns - orig.start;
    let dur = ne - ns;
    let kind = match &orig.kind {
        ClipKind::Audio {
            take,
            src_start,
            reversed,
        } => {
            let src = if *reversed {
                src_start + orig.dur - head - dur
            } else {
                src_start + head
            };
            ClipKind::Audio {
                take: *take,
                src_start: src,
                reversed: *reversed,
            }
        }
        ClipKind::Instrument { notes } => {
            let mut out = Vec::new();
            for n in notes {
                let n0 = n.start.max(head);
                let n1 = (n.start + n.len).min(head + dur);
                if n1 > n0 {
                    out.push(Note {
                        pitch: n.pitch,
                        start: n0 - head,
                        len: n1 - n0,
                    });
                }
            }
            ClipKind::Instrument { notes: out }
        }
    };
    Clip {
        id: orig.id,
        track: orig.track,
        start: ns,
        dur,
        kind,
    }
}

/// Split a clip at an absolute frame strictly inside it. The returned right clip
/// has the same id as the original; the caller assigns it a fresh id.
pub fn split_clip(orig: &Clip, at: u64) -> (Clip, Clip) {
    let left_dur = at.saturating_sub(orig.start).min(orig.dur);
    let right_dur = orig.dur - left_dur;
    let (lkind, rkind) = match &orig.kind {
        ClipKind::Audio {
            take,
            src_start,
            reversed,
        } => {
            if *reversed {
                (
                    ClipKind::Audio {
                        take: *take,
                        src_start: src_start + orig.dur - left_dur,
                        reversed: true,
                    },
                    ClipKind::Audio {
                        take: *take,
                        src_start: *src_start,
                        reversed: true,
                    },
                )
            } else {
                (
                    ClipKind::Audio {
                        take: *take,
                        src_start: *src_start,
                        reversed: false,
                    },
                    ClipKind::Audio {
                        take: *take,
                        src_start: src_start + left_dur,
                        reversed: false,
                    },
                )
            }
        }
        ClipKind::Instrument { notes } => {
            let mut l = Vec::new();
            let mut r = Vec::new();
            for n in notes {
                let ns = n.start;
                let ne = n.start + n.len;
                if ne <= left_dur {
                    l.push(n.clone());
                } else if ns >= left_dur {
                    r.push(Note {
                        pitch: n.pitch,
                        start: ns - left_dur,
                        len: n.len,
                    });
                } else {
                    if left_dur > ns {
                        l.push(Note {
                            pitch: n.pitch,
                            start: ns,
                            len: left_dur - ns,
                        });
                    }
                    if ne > left_dur {
                        r.push(Note {
                            pitch: n.pitch,
                            start: 0,
                            len: ne - left_dur,
                        });
                    }
                }
            }
            (
                ClipKind::Instrument { notes: l },
                ClipKind::Instrument { notes: r },
            )
        }
    };
    (
        Clip {
            id: orig.id,
            track: orig.track,
            start: orig.start,
            dur: left_dur,
            kind: lkind,
        },
        Clip {
            id: orig.id,
            track: orig.track,
            start: at,
            dur: right_dur,
            kind: rkind,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio_clip() -> Clip {
        Clip {
            id: 10,
            track: 1,
            start: 100,
            dur: 50,
            kind: ClipKind::Audio {
                take: 7,
                src_start: 30,
                reversed: true,
            },
        }
    }

    #[test]
    fn split_and_trim_keep_reversed_audio_in_order() {
        let c = audio_clip();
        let (l, r) = split_clip(&c, 120);
        // Audible order is source 79..30 backwards. First 20 samples are 79..60.
        assert_eq!(l.start, 100);
        assert_eq!(l.dur, 20);
        assert_eq!(
            l.kind,
            ClipKind::Audio {
                take: 7,
                src_start: 60,
                reversed: true
            }
        );
        assert_eq!(r.start, 120);
        assert_eq!(r.dur, 30);
        assert_eq!(
            r.kind,
            ClipKind::Audio {
                take: 7,
                src_start: 30,
                reversed: true
            }
        );
        let head = trimmed_clip(&c, 110, 150);
        assert_eq!(head.dur, 40);
        assert_eq!(
            head.kind,
            ClipKind::Audio {
                take: 7,
                src_start: 30,
                reversed: true
            }
        );
        let tail = trimmed_clip(&c, 100, 130);
        assert_eq!(tail.dur, 30);
        assert_eq!(
            tail.kind,
            ClipKind::Audio {
                take: 7,
                src_start: 50,
                reversed: true
            }
        );
    }

    #[test]
    fn split_slices_notes_and_trim_clamps_them() {
        let c = Clip {
            id: 1,
            track: 1,
            start: 0,
            dur: 100,
            kind: ClipKind::Instrument {
                notes: vec![
                    Note { pitch: 60, start: 10, len: 20 },
                    Note { pitch: 64, start: 40, len: 40 },
                    Note { pitch: 67, start: 80, len: 10 },
                ],
            },
        };
        let (l, r) = split_clip(&c, 60);
        let ClipKind::Instrument { notes: ln } = &l.kind else { panic!() };
        let ClipKind::Instrument { notes: rn } = &r.kind else { panic!() };
        assert_eq!(ln.len(), 2);
        assert_eq!((ln[1].pitch, ln[1].start, ln[1].len), (64, 40, 20));
        assert_eq!(rn.len(), 2);
        assert_eq!((rn[0].pitch, rn[0].start, rn[0].len), (64, 0, 20));
        assert_eq!((rn[1].pitch, rn[1].start, rn[1].len), (67, 20, 10));
        let t = trimmed_clip(&c, 45, 95);
        let ClipKind::Instrument { notes: tn } = &t.kind else { panic!() };
        assert_eq!((tn[0].pitch, tn[0].start, tn[0].len), (64, 0, 35));
        assert_eq!((tn[1].pitch, tn[1].start, tn[1].len), (67, 35, 10));
    }

    #[test]
    fn recording_overwrites_only_the_covered_span() {
        let mut p = Project::default();
        let t = 1;
        let existing = Clip {
            id: 100,
            track: t,
            start: 0,
            dur: 1000,
            kind: ClipKind::Audio { take: 1, src_start: 0, reversed: false },
        };
        p.clips.push(existing);
        let new_clip = Clip {
            id: 0,
            track: t,
            start: 200,
            dur: 300,
            kind: ClipKind::Audio { take: 2, src_start: 0, reversed: false },
        };
        p.add_clip_overwrite(new_clip);
        let mut cs: Vec<_> = p.track_clips(t).map(|c| (c.start, c.end())).collect();
        cs.sort();
        assert_eq!(cs, vec![(0, 200), (200, 500), (500, 1000)]);
    }

    #[test]
    fn smart_keys_follow_root_scale_and_spell_notes() {
        let c_major = smart_pitches(48, 0, ScaleKind::Major);
        assert_eq!(
            c_major,
            [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67]
        );
        let names = |root, scale| smart_labels(root, scale).into_iter().collect::<Vec<_>>();
        assert_eq!(
            names(0, ScaleKind::Major).join(" "),
            "C D E F G A B C D E F G"
        );
        // G major starts on G: G A B C D E F# ...
        let g_major = smart_pitches(48, 7, ScaleKind::Major);
        assert_eq!(g_major[..8], [55, 57, 59, 60, 62, 64, 66, 67]);
        assert_eq!(names(7, ScaleKind::Major)[..8].join(" "), "G A B C D E F# G");
        // C minor uses the right black-key spellings.
        let c_minor = smart_pitches(48, 0, ScaleKind::Minor);
        assert_eq!(c_minor[..8], [48, 50, 51, 53, 55, 56, 58, 60]);
        assert_eq!(names(0, ScaleKind::Minor)[..8].join(" "), "C D Eb F G Ab Bb C");
        // F major spells Bb, not A#.
        assert_eq!(names(5, ScaleKind::Major)[..8].join(" "), "F G A Bb C D E F");
        // Pentatonic = major pentatonic (1 2 3 5 6): C D E G A.
        let c_pent = smart_pitches(48, 0, ScaleKind::Pentatonic);
        assert_eq!(c_pent, [48, 50, 52, 55, 57, 60, 62, 64, 67, 69, 72, 74]);
        assert_eq!(names(0, ScaleKind::Pentatonic)[..8].join(" "), "C D E G A C D E");

        // The extra ZXCV row continues the scale seamlessly for 22 total keys.
        let all = smart_key_pitches(48, 0, ScaleKind::Major, 22);
        assert_eq!(
            &all[..],
            &[48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71, 72, 74, 76, 77, 79, 81, 83, 84]
        );
        let all_names = smart_key_labels(0, ScaleKind::Major, 22);
        assert_eq!(all_names[12..].join(" "), "A B C D E F G A B C");
        let g = smart_key_pitches(48, 7, ScaleKind::Major, 22);
        assert_eq!(&g[12..], &[76, 78, 79, 81, 83, 84, 86, 88, 90, 91]); // E F# G A B C D E F# G
    }

    #[test]
    fn theme_choice_survives_json_roundtrip() {
        for theme in ThemeKind::ALL {
            let mut p = Project::default();
            p.theme = theme;
            let json = serde_json::to_string(&p).unwrap();
            let back: Project = serde_json::from_str(&json).unwrap();
            assert_eq!(back.theme, theme);
        }
    }

    #[test]
    fn older_projects_load_with_new_effect_defaults() {
        let t: Track = serde_json::from_str(
            r#"{"id":1,"name":"old","kind":"Audio","gain":0.8,"muted":false,"params":[0,0,0],
                "distortion":{"bypass":true,"drive":0.45,"tone":0.55,"mix":0.7,"level":0.65},
                "reverb":{"bypass":true,"decay":0.5,"damping":0.45,"mix":0.3}}"#,
        )
        .unwrap();
        assert_eq!(t.modulation, ModSettings::default());
        assert!(!t.double.active());
        assert_eq!(t.reverb.mode, ReverbMode::Hall);
        assert_eq!(t.distortion.fuzz, 0.0);
        assert_eq!(t.transpose, 0);
    }

    #[test]
    fn duplicating_track_copies_settings_and_clips_below_it() {
        let mut p = Project::default();
        let src = p.tracks[1].id;
        let t = p.track_mut(src).unwrap();
        t.name = "lead".into();
        t.gain = 0.42;
        t.pan = -0.6;
        t.params = [0.1, 0.2, 0.3];
        t.vinyl.bypass = false;
        t.transpose = -3;
        p.clips.push(Clip {
            id: 0,
            track: src,
            start: 100,
            dur: 500,
            kind: ClipKind::Instrument {
                notes: vec![Note { pitch: 60, start: 0, len: 500 }],
            },
        });
        let clip_id = p.alloc_id();
        p.clip_mut(0).unwrap().id = clip_id;
        let new_id = p.duplicate_track(src).unwrap();
        assert_ne!(new_id, src);
        assert_eq!(p.tracks[1].id, src);
        assert_eq!(p.tracks[2].id, new_id, "copy sits directly below its source");
        let copy = p.track(new_id).unwrap();
        assert_eq!(copy.name, "lead copy");
        assert!((copy.gain - 0.42).abs() < 1e-6);
        assert!((copy.pan + 0.6).abs() < 1e-6);
        assert_eq!(copy.params, [0.1, 0.2, 0.3]);
        assert!(!copy.vinyl.bypass);
        assert_eq!(copy.transpose, -3);
        let copies: Vec<_> = p.track_clips(new_id).collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(copies[0].start, 100);
        assert_eq!(copies[0].dur, 500);
        assert_ne!(copies[0].id, clip_id);
        assert_eq!(p.active, Some(new_id));
    }
}
