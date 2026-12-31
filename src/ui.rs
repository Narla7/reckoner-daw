use crate::audio::{
    AudioHandle, EngineCommand, LiveTrackSpec, PlaybackPlan, RecordKind, Shared, UiEvent,
    ST_PAUSED, ST_PLAYING, ST_RECORDING, ST_STOPPED,
};
use crate::export;
use crate::import;
use crate::model::{
    Clip, ClipId, ClipKind, DOUBLE_DELAY_MS, DOUBLE_DETUNE_CENTS, DoubleSettings, EQ_LABELS,
    InstrumentKind, KeyboardMode, ModMode, Note, Project, ROOT_NAMES, ReverbMode, SR, ScaleKind,
    ThemeKind, Track, TrackId, TrackKind, smart_key_labels, smart_key_pitches,
};
use crate::storage;
use gpui::{
    BorderStyle, Bounds, ClickEvent, Context, ExternalPaths, FocusHandle, FontWeight,
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathBuilder, Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString, Window, canvas,
    div, point, prelude::*, px, rgb, size,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

// Themes. The default palette is shared with quickshell/Gruvbox.qml (+ the
// shell's existing error red); the active theme is a global switched by the
// project's ThemeKind so small paint helpers can read colors directly.
#[derive(Clone, Copy)]
struct Palette {
    bg: u32,
    row: u32,
    hover: u32,
    border: u32,
    fg: u32,
    muted: u32,
    accent: u32,
    red: u32,
    plugin_bg: u32,
    plugin_dim: u32,
}

const PALETTES: [Palette; 5] = [
    // gruvbox (Reckoner default)
    Palette {
        bg: 0x282828,
        row: 0x1d2021,
        hover: 0x3c3836,
        border: 0x504945,
        fg: 0xebdbb2,
        muted: 0xa89984,
        accent: 0x78824b,
        red: 0xf7768e,
        plugin_bg: 0x161819,
        plugin_dim: 0x3a3d3f,
    },
    // gruvbox mono (cream/charcoal, no green accent)
    Palette {
        bg: 0x282828,
        row: 0x1d2021,
        hover: 0x3c3836,
        border: 0x504945,
        fg: 0xebdbb2,
        muted: 0xa89984,
        accent: 0xd5c4a1,
        red: 0xfb4934,
        plugin_bg: 0x191919,
        plugin_dim: 0x3c3c3c,
    },
    // catppuccin mocha
    Palette {
        bg: 0x1e1e2e,
        row: 0x181825,
        hover: 0x313244,
        border: 0x45475a,
        fg: 0xcdd6f4,
        muted: 0xa6adc8,
        accent: 0xcba6f7,
        red: 0xf38ba8,
        plugin_bg: 0x11111b,
        plugin_dim: 0x313244,
    },
    // everforest dark
    Palette {
        bg: 0x2d353b,
        row: 0x232a2e,
        hover: 0x3d484d,
        border: 0x475258,
        fg: 0xd3c6aa,
        muted: 0x859289,
        accent: 0xa7c080,
        red: 0xe67e80,
        plugin_bg: 0x1e2326,
        plugin_dim: 0x3d484d,
    },
    // nord
    Palette {
        bg: 0x2e3440,
        row: 0x242933,
        hover: 0x3b4252,
        border: 0x4c566a,
        fg: 0xeceff4,
        muted: 0x8f9bb3,
        accent: 0x88c0d0,
        red: 0xbf616a,
        plugin_bg: 0x1f232b,
        plugin_dim: 0x3b4252,
    },
];

static ACTIVE_THEME: AtomicUsize = AtomicUsize::new(0);

fn theme_index(theme: ThemeKind) -> usize {
    theme.index().min(PALETTES.len() - 1)
}

fn set_active_theme(theme: ThemeKind) {
    ACTIVE_THEME.store(theme_index(theme), Ordering::Relaxed);
}

fn palette() -> Palette {
    PALETTES[ACTIVE_THEME.load(Ordering::Relaxed) % PALETTES.len()]
}

#[allow(non_snake_case)]
fn BG() -> u32 { palette().bg }
#[allow(non_snake_case)]
fn ROW() -> u32 { palette().row }
#[allow(non_snake_case)]
fn HOVER() -> u32 { palette().hover }
#[allow(non_snake_case)]
fn BORDER() -> u32 { palette().border }
#[allow(non_snake_case)]
fn FG() -> u32 { palette().fg }
#[allow(non_snake_case)]
fn MUTED() -> u32 { palette().muted }
#[allow(non_snake_case)]
fn ACCENT() -> u32 { palette().accent }
#[allow(non_snake_case)]
fn RED() -> u32 { palette().red }
#[allow(non_snake_case)]
fn PLUGIN_BG() -> u32 { palette().plugin_bg }
#[allow(non_snake_case)]
fn PLUGIN_DIM() -> u32 { palette().plugin_dim }

const RULER_H: f32 = 26.0;
const TRACK_H: f32 = 72.0;
const RAIL_W: f32 = 214.0;
const INSPECT_W: f32 = 314.0;
const HANDLE_W: f32 = 7.0;
const MIN_CLIP_FRAMES: u64 = (SR as u64) / 20; // 50 ms
const PEAK_BUCKET: usize = 512;
const KEY_H: f32 = 96.0;
const KEYBOARD_H: f32 = 140.0;
const FONT: &str = "JetBrains Mono";

/// Physical keys (and their shifted punctuation variants) for smart keys:
/// two rows continuing the selected scale across 22 white keys.
const SMART_KEYS: [&str; 22] = [
    "a", "s", "d", "f", "g", "h", "j", "k", "l", ";", "'", "\\", "z", "x", "c", "v", "b", "n",
    "m", ",", ".", "/",
];
const SMART_KEYS_SHIFTED: [&str; 22] = [
    "a", "s", "d", "f", "g", "h", "j", "k", "l", ":", "\"", "|", "z", "x", "c", "v", "b", "n",
    "m", "<", ">", "?",
];

fn smart_key_index(key: &str) -> Option<usize> {
    SMART_KEYS
        .iter()
        .position(|k| *k == key)
        .or_else(|| SMART_KEYS_SHIFTED.iter().position(|k| *k == key))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SliderTarget {
    Master,
    Gain(TrackId),
    Inst(TrackId, usize),
    Dist(TrackId, usize),
    Rev(TrackId, usize),
    Mod(TrackId, usize),
    Vinyl(TrackId, usize),
    Pan(TrackId),
    EqBand(TrackId, usize),
    EqLevel(TrackId),
}

#[derive(Clone)]
struct RenameState {
    track: TrackId,
    text: String,
}

#[derive(Clone)]
struct Notice {
    title: String,
    detail: String,
}

#[derive(Clone)]
struct ImportEntry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum MidiDragKind {
    Move,
    Resize,
}

#[derive(Clone)]
struct MidiDrag {
    note: usize,
    kind: MidiDragKind,
    grab_frame: f64,
    orig: Note,
    undo_pushed: bool,
}

struct MidiEditor {
    clip: ClipId,
    selected: Option<usize>,
    drag: Option<MidiDrag>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DragMode {
    Move,
    TrimL,
    TrimR,
}

#[derive(Clone)]
struct DragState {
    clip: u64,
    mode: DragMode,
    grab_frame: i64,
    origin: Clip,
    undo_pushed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct VDrag {
    target: SliderTarget,
    start_y: f32,
    start_value: f32,
}

#[derive(Clone)]
struct TimelineSnap {
    project: Project,
    takes: HashMap<u64, Arc<Vec<f32>>>,
    peaks: HashMap<u64, Arc<Vec<f32>>>,
    selected: Option<u64>,
    playhead: u64,
    zoom: f32,
    view_start: f64,
    state: u8,
}

pub struct DawApp {
    project: Project,
    takes: HashMap<u64, Arc<Vec<f32>>>,
    peaks: HashMap<u64, Arc<Vec<f32>>>,
    selected: Option<u64>,
    playhead: u64,
    zoom: f32,
    view_start: f64,
    piano_octave: i32,
    mouse_note: Option<u8>,
    key_notes: HashMap<String, u8>,
    focus_handle: FocusHandle,
    status: String,
    undo: Vec<Project>,
    redo: Vec<Project>,
    clipboard: Option<Clip>,
    drag: Option<DragState>,
    playhead_drag: bool,
    vdrag: Option<VDrag>,
    rename: Option<RenameState>,
    notice: Option<Notice>,
    import_open: bool,
    import_detect: bool,
    import_dir: PathBuf,
    import_entries: Vec<ImportEntry>,
    import_selected: Vec<PathBuf>,
    export_open: bool,
    export_dir: PathBuf,
    export_entries: Vec<ImportEntry>,
    export_name: String,
    export_overwrite: bool,
    export_replace: bool,
    midi: Option<MidiEditor>,
    midi_origin: Rc<Cell<Point<Pixels>>>,
    tl_origin: Rc<Cell<Point<Pixels>>>,
    tl_size: Rc<Cell<(f32, f32)>>,
    monitor: bool,
    last_engine_state: u8,
    audio: Option<AudioHandle>,
    audio_error: Option<String>,
}

impl DawApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut project = storage::load_project().unwrap_or_default();
        normalize_project(&mut project);
        set_active_theme(project.theme);
        let takes = storage::load_takes(&project);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        let import_dir = if home.join("Music").is_dir() {
            home.join("Music")
        } else {
            home
        };
        let mut app = Self {
            project,
            takes,
            peaks: HashMap::new(),
            selected: None,
            playhead: 0,
            zoom: 92.0,
            view_start: 0.0,
            piano_octave: 48,
            mouse_note: None,
            key_notes: HashMap::new(),
            focus_handle,
            status: String::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            clipboard: None,
            drag: None,
            playhead_drag: false,
            vdrag: None,
            rename: None,
            notice: None,
            import_open: false,
            import_detect: true,
            import_dir,
            import_entries: Vec::new(),
            import_selected: Vec::new(),
            export_open: false,
            export_dir: export::export_dir(),
            export_entries: Vec::new(),
            export_name: export::suggested_filename(),
            export_overwrite: false,
            export_replace: false,
            midi: None,
            midi_origin: Rc::new(Cell::new(Point::default())),
            tl_origin: Rc::new(Cell::new(Point::default())),
            tl_size: Rc::new(Cell::new((0.0, 0.0))),
            monitor: false,
            last_engine_state: ST_STOPPED,
            audio: None,
            audio_error: None,
        };
        let take_list: Vec<(u64, Arc<Vec<f32>>)> =
            app.takes.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (id, buf) in take_list {
            app.peaks.insert(id, Arc::new(compute_peaks(&buf)));
        }
        match AudioHandle::start() {
            Ok(audio) => {
                let input = if audio.input_ok { "input ready" } else { "no input device" };
                app.status = format!("audio ready · pipewire/alsa · {input}");
                audio.send(EngineCommand::SetMasterGain(app.project.master_gain));
                app.audio = Some(audio);
                app.push_active();
            }
            Err(e) => {
                app.audio_error = Some(e.clone());
                app.status = format!("audio unavailable: {e}");
            }
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(33)).await;
                let ok = this.update(cx, |app, cx| {
                    app.poll_audio();
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
        app
    }

    // ------------------------------------------------------------ audio glue

    fn engine_state(&self) -> u8 {
        self.audio
            .as_ref()
            .map(|a| a.shared.state.load(Ordering::Relaxed))
            .unwrap_or(ST_STOPPED)
    }

    fn is_running(&self) -> bool {
        matches!(self.engine_state(), ST_PLAYING | ST_RECORDING)
    }

    fn can_edit(&self) -> bool {
        !self.is_running()
    }

    fn spec_for(&self, track: &Track, preview: bool) -> LiveTrackSpec {
        let is_active = self.project.active == Some(track.id);
        LiveTrackSpec {
            track_id: track.id,
            gain: track.gain,
            pan: track.pan,
            muted: track.muted,
            eq: track.eq.clone(),
            dist: track.distortion.clone(),
            rev: track.reverb.clone(),
            vinyl: track.vinyl.clone(),
            modulation: track.modulation.clone(),
            double: track.double.clone(),
            transpose: track.transpose.clamp(-12, 12),
            instrument: track.instrument().map(|k| (k, track.params)),
            monitor: self.monitor
                && preview
                && is_active
                && self.project.armed == Some(track.id)
                && track.is_audio(),
            preview,
        }
    }

    fn push_spec(&self, id: TrackId, preview: bool) {
        if let (Some(audio), Some(track)) = (self.audio.as_ref(), self.project.track(id)) {
            audio.send(EngineCommand::UpdateTrack(self.spec_for(track, preview)));
        }
    }

    fn push_active(&self) {
        if let Some(id) = self.project.active_track_id() {
            self.push_spec(id, true);
        }
    }

    fn poll_audio(&mut self) {
        let (state, pos, events, err) = {
            let Some(audio) = self.audio.as_ref() else { return };
            let mut events = Vec::new();
            while let Some(ev) = audio.poll_event() {
                events.push(ev);
            }
            let err = audio
                .shared
                .error
                .try_lock()
                .ok()
                .and_then(|g| g.clone());
            (
                audio.shared.state.load(Ordering::Relaxed),
                audio.shared.pos.load(Ordering::Relaxed),
                events,
                err,
            )
        };
        if state == ST_PLAYING || state == ST_RECORDING {
            if !self.playhead_drag {
                self.playhead = pos;
                self.follow_playhead();
            }
        } else if state == ST_PAUSED && self.last_engine_state != ST_PAUSED {
            self.playhead = pos;
        } else if state == ST_STOPPED && self.last_engine_state != ST_STOPPED {
            self.playhead = 0;
        }
        self.last_engine_state = state;
        for ev in events {
            match ev {
                UiEvent::Recording(rec) => self.finish_recording(rec),
            }
        }
        if let Some(err) = err {
            if !self.status.contains(&err) {
                self.status = err;
            }
        }
    }

    fn finish_recording(&mut self, rec: crate::audio::Recording) {
        if self.project.track(rec.track).is_none() {
            return;
        }
        let kind_label = match rec.kind {
            RecordKind::Audio => "audio",
            RecordKind::Instrument => "instrument",
        };
        if rec.kind == RecordKind::Audio && rec.samples.is_empty() {
            self.status = "nothing recorded — check the input device".into();
            return;
        }
        if rec.kind == RecordKind::Instrument && rec.notes.is_empty() {
            self.status = "nothing recorded — hold keys on the keyboard while recording".into();
            return;
        }
        self.snapshot();
        let new_clip = match rec.kind {
            RecordKind::Audio => {
                let take_id = self.project.alloc_id();
                let _ = storage::save_take(take_id, &rec.samples);
                let buf = Arc::new(rec.samples);
                self.peaks.insert(take_id, Arc::new(compute_peaks(&buf)));
                self.takes.insert(take_id, buf);
                Clip {
                    id: 0,
                    track: rec.track,
                    start: rec.start,
                    dur: rec.dur,
                    kind: ClipKind::Audio {
                        take: take_id,
                        src_start: 0,
                        reversed: false,
                    },
                }
            }
            RecordKind::Instrument => Clip {
                id: 0,
                track: rec.track,
                start: rec.start,
                dur: rec.dur,
                kind: ClipKind::Instrument { notes: rec.notes },
            },
        };
        let dur = new_clip.dur;
        let start = new_clip.start;
        let id = self.project.add_clip_overwrite(new_clip);
        self.selected = Some(id);
        self.project.active = Some(rec.track);
        self.push_active();
        self.save();
        self.status = format!(
            "recorded {kind_label} · {} · {}",
            fmt_time(start),
            fmt_time(dur)
        );
    }

    fn held_pitches(&self) -> HashSet<u8> {
        let mut set: HashSet<u8> = self.key_notes.values().copied().collect();
        if let Some(p) = self.mouse_note {
            set.insert(p);
        }
        set
    }

    fn stop_pitch(&self, pitch: u8) {
        if let Some(audio) = self.audio.as_ref() {
            audio.send(EngineCommand::NoteOff { pitch });
        }
    }

    fn release_all_notes(&mut self) {
        let pitches = self.held_pitches();
        self.mouse_note = None;
        self.key_notes.clear();
        for pitch in pitches {
            self.stop_pitch(pitch);
        }
    }

    // --------------------------------------------------------------- actions

    fn snapshot(&mut self) {
        self.undo.push(self.project.clone());
        if self.undo.len() > 60 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn save(&mut self) {
        if let Err(e) = storage::save_project(&self.project) {
            self.status = format!("autosave failed: {e}");
        }
    }

    fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
    }

    fn select_track(&mut self, id: TrackId) {
        if self.engine_state() == ST_RECORDING {
            self.set_status("stop recording before switching tracks");
            return;
        }
        if self.project.track(id).is_some() && self.project.active != Some(id) {
            self.release_all_notes();
            self.project.active = Some(id);
            self.push_active();
        }
    }

    fn toggle_arm(&mut self, id: TrackId) {
        if self.engine_state() == ST_RECORDING {
            self.set_status("stop recording before changing the armed track");
            return;
        }
        if self.project.track(id).is_none() {
            return;
        }
        self.project.set_armed(id);
        self.push_active();
        self.save();
        let msg = if self.project.armed == Some(id) {
            "armed — record now plays the piano or captures the mic"
        } else {
            "disarmed"
        };
        self.set_status(msg);
    }

    fn toggle_mute(&mut self, id: TrackId) {
        let Some(t) = self.project.track_mut(id) else { return };
        t.muted = !t.muted;
        let muted = t.muted;
        let active = self.project.active == Some(id);
        self.push_spec(id, active);
        self.save();
        self.status = format!("{} {}", if muted { "muted" } else { "unmuted" }, id);
    }

    fn toggle_monitor(&mut self) {
        self.monitor = !self.monitor;
        self.push_active();
        self.set_status(if self.monitor {
            "input monitoring on — use headphones; arm an audio track"
        } else {
            "input monitoring off"
        });
    }

    fn add_track(&mut self, kind: TrackKind) {
        if !self.can_edit() {
            self.set_status("stop the transport before adding tracks");
            return;
        }
        self.release_all_notes();
        self.snapshot();
        self.project.add_track(kind);
        self.selected = None;
        self.push_active();
        self.save();
    }

    fn begin_rename(&mut self, id: TrackId) {
        if !self.can_edit() {
            self.set_status("stop the transport before renaming tracks");
            return;
        }
        let Some(text) = self.project.track(id).map(|t| t.name.clone()) else { return };
        self.release_all_notes();
        self.rename = Some(RenameState { track: id, text });
        self.set_status("renaming track · type a name, enter saves, esc cancels");
    }

    fn commit_rename(&mut self) {
        let Some(r) = self.rename.take() else { return };
        let name = r.text.trim().to_string();
        let Some(t) = self.project.track(r.track) else { return };
        if name.is_empty() {
            self.set_status("rename cancelled · empty name");
            return;
        }
        if t.name == name {
            self.set_status("name unchanged");
            return;
        }
        self.snapshot();
        if let Some(t) = self.project.track_mut(r.track) {
            t.name = name.clone();
        }
        self.save();
        self.set_status(format!("renamed track → {name}"));
    }

    fn cancel_rename(&mut self) {
        if self.rename.take().is_some() {
            self.set_status("rename cancelled");
        }
    }

    fn duplicate_track(&mut self, id: TrackId) {
        if !self.can_edit() {
            self.set_status("stop the transport before duplicating tracks");
            return;
        }
        self.release_all_notes();
        self.snapshot();
        match self.project.duplicate_track(id) {
            Some(new_id) => {
                self.selected = None;
                self.push_active();
                self.save();
                let name = self
                    .project
                    .track(new_id)
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                self.set_status(format!("duplicated track → {name}"));
            }
            None => self.set_status("select a track to duplicate"),
        }
    }

    /// One-click stereo double-tracking: original hard-left, copy hard-right
    /// with a tiny delay and detune.
    fn double_track(&mut self, id: TrackId) {
        if !self.can_edit() {
            self.set_status("stop the transport before double-tracking tracks");
            return;
        }
        let Some(orig_name) = self.project.track(id).map(|t| t.name.clone()) else {
            self.set_status("select a track to double-track");
            return;
        };
        let base = orig_name
            .strip_suffix(" L")
            .or_else(|| orig_name.strip_suffix(" R"))
            .unwrap_or(&orig_name)
            .trim_end()
            .to_string();
        let base = if base.is_empty() { "track".to_string() } else { base };
        self.release_all_notes();
        self.snapshot();
        let Some(copy_id) = self.project.duplicate_track(id) else {
            return;
        };
        if let Some(orig) = self.project.track_mut(id) {
            orig.name = format!("{base} L");
            orig.pan = -1.0;
            orig.double = DoubleSettings::default();
        }
        if let Some(copy) = self.project.track_mut(copy_id) {
            copy.name = format!("{base} R");
            copy.pan = 1.0;
            copy.double = DoubleSettings {
                delay_ms: DOUBLE_DELAY_MS,
                detune_cents: DOUBLE_DETUNE_CENTS,
            };
        }
        self.selected = None;
        self.push_active();
        self.save();
        self.set_status(format!(
            "double-tracked → {base} L / {base} R · hard L/R · {:.0} ms · {:+.0} ct",
            DOUBLE_DELAY_MS, DOUBLE_DETUNE_CENTS
        ));
    }

    fn clear_double(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        self.snapshot();
        if let Some(t) = self.project.track_mut(id) {
            t.double = DoubleSettings::default();
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("double-tracking cleared");
    }

    /// Transpose one track by semitones (−12..=+12). Instrument notes are
    /// shifted non-destructively; audio tracks are pitch-shifted preserving
    /// clip timing.
    fn set_transpose(&mut self, id: TrackId, semitones: i32) {
        if !self.can_edit() {
            self.set_status("stop the transport before transposing tracks");
            return;
        }
        let Some(track) = self.project.track(id) else {
            return;
        };
        let next = semitones.clamp(-12, 12);
        if track.transpose == next {
            return;
        }
        let is_audio = track.is_audio();
        let name = track.name.clone();
        self.release_all_notes();
        self.snapshot();
        if let Some(t) = self.project.track_mut(id) {
            t.transpose = next;
        }
        let active = self.project.active == Some(id);
        self.push_spec(id, active);
        self.save();
        let kind = if is_audio {
            "audio pitch-shifted"
        } else {
            "instrument notes shifted"
        };
        self.set_status(format!(
            "transposed {name} → {} · {kind}",
            transpose_label(next)
        ));
    }

    // ------------------------------------------------------------ midi editor

    /// Open the MIDI editor for the selected instrument clip, or fall back to
    /// the active instrument track's clip (at the playhead / first clip) and
    /// finally to any instrument clip in the project.
    fn open_midi_editor(&mut self) {
        if !self.can_edit() {
            self.set_status("pause or stop before editing notes");
            return;
        }
        let mut target: Option<ClipId> = None;
        if let Some(cid) = self.selected {
            if self.project.clip(cid).map(|c| !c.is_audio()).unwrap_or(false) {
                target = Some(cid);
            }
        }
        if target.is_none() {
            if let Some(active) = self.project.active_track_id() {
                let clips: Vec<&Clip> = self
                    .project
                    .track_clips(active)
                    .filter(|c| !c.is_audio())
                    .collect();
                target = clips
                    .iter()
                    .find(|c| self.playhead >= c.start && self.playhead < c.end())
                    .or_else(|| clips.first())
                    .map(|c| c.id);
            }
        }
        if target.is_none() {
            target = self.project.clips.iter().find(|c| !c.is_audio()).map(|c| c.id);
        }
        let Some(cid) = target else {
            self.notice = Some(Notice {
                title: "no instrument clip yet".to_string(),
                detail: "Record notes on an instrument track first (arm it, press record, play the keyboard), or import a MIDI clip. Then open the MIDI editor to move and resize notes.".to_string(),
            });
            return;
        };
        if let Some(c) = self.project.clip(cid) {
            let track = c.track;
            self.selected = Some(cid);
            self.project.active = Some(track);
        }
        self.release_all_notes();
        self.push_active();
        self.midi = Some(MidiEditor {
            clip: cid,
            selected: None,
            drag: None,
        });
        self.set_status("midi editor · drag note = move · drag right edge = resize · click empty grid = add · del = remove · esc = close");
    }

    fn close_midi_editor(&mut self) {
        if self.midi.take().is_some() {
            self.set_status("midi editor closed");
        }
    }

    fn midi_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        clip_id: ClipId,
        grid_w: f32,
        grid_h: f32,
        pitch_lo: i32,
        pitch_hi: i32,
    ) {
        let Some(mut ed) = self.midi.take() else { return };
        if ed.clip != clip_id {
            self.midi = Some(ed);
            return;
        }
        let origin = self.midi_origin.get();
        let lx = ((ev.position.x - origin.x).as_f32()).clamp(0.0, grid_w - 0.001);
        let ly = ((ev.position.y - origin.y).as_f32()).clamp(0.0, grid_h - 0.001);
        let Some(clip) = self.project.clip(clip_id).cloned() else {
            self.midi = Some(ed);
            return;
        };
        let ClipKind::Instrument { notes } = &clip.kind else {
            self.midi = Some(ed);
            return;
        };
        let dur = clip.dur.max(1);
        let rows = (pitch_hi - pitch_lo + 1).max(1) as f32;
        let row_h = grid_h / rows;
        let row = (ly / row_h).floor() as i32;
        let pitch = (pitch_hi - row).clamp(pitch_lo, pitch_hi) as u8;
        let frame = lx as f64 / grid_w as f64 * dur as f64;
        let mut hit: Option<(usize, MidiDragKind)> = None;
        for (idx, n) in notes.iter().enumerate().rev() {
            if n.pitch != pitch {
                continue;
            }
            let x0 = n.start as f32 / dur as f32 * grid_w;
            let x1 = (n.start + n.len) as f32 / dur as f32 * grid_w;
            if lx >= x0 - 1.0 && lx <= x1 + 1.0 {
                let zone = 7.0f32.min((x1 - x0).max(4.0) * 0.5);
                let kind = if lx >= x1 - zone {
                    MidiDragKind::Resize
                } else {
                    MidiDragKind::Move
                };
                hit = Some((idx, kind));
                break;
            }
        }
        match hit {
            Some((idx, kind)) => {
                let orig = notes[idx].clone();
                ed.selected = Some(idx);
                ed.drag = Some(MidiDrag {
                    note: idx,
                    kind,
                    grab_frame: frame,
                    orig,
                    undo_pushed: false,
                });
                self.status = format!(
                    "midi note {} · {} · drag {}",
                    note_name(pitch),
                    fmt_time(notes[idx].len),
                    if kind == MidiDragKind::Resize { "right edge to resize" } else { "to move time/pitch" }
                );
            }
            None => {
                let min_len = (SR as u64) / 40; // 25 ms
                let default_len = (SR as u64) / 4; // 0.25 s
                if dur >= min_len {
                    let start = (frame.round() as u64).min(dur - min_len);
                    let len = default_len.min(dur - start).max(min_len.min(dur - start));
                    let new_idx = notes.len();
                    self.snapshot();
                    if let Some(Clip {
                        kind: ClipKind::Instrument { notes },
                        ..
                    }) = self.project.clip_mut(clip_id)
                    {
                        notes.push(Note { pitch, start, len });
                    }
                    ed.selected = Some(new_idx);
                    ed.drag = None;
                    self.save();
                    self.status = format!(
                        "note added · {} at {} · {}",
                        note_name(pitch),
                        fmt_time(start),
                        fmt_time(len)
                    );
                }
            }
        }
        self.midi = Some(ed);
    }

    fn midi_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        clip_id: ClipId,
        grid_w: f32,
        grid_h: f32,
        pitch_lo: i32,
        pitch_hi: i32,
    ) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(mut ed) = self.midi.take() else { return };
        if ed.clip != clip_id {
            self.midi = Some(ed);
            return;
        }
        let Some(mut drag) = ed.drag.clone() else {
            self.midi = Some(ed);
            return;
        };
        let Some(clip) = self.project.clip(clip_id).cloned() else {
            self.midi = Some(ed);
            return;
        };
        let dur = clip.dur.max(1);
        let origin = self.midi_origin.get();
        let lx = ((ev.position.x - origin.x).as_f32()).clamp(0.0, grid_w);
        let ly = ((ev.position.y - origin.y).as_f32()).clamp(0.0, grid_h);
        let frame = lx as f64 / grid_w as f64 * dur as f64;
        let rows = (pitch_hi - pitch_lo + 1).max(1) as f32;
        let row_h = grid_h / rows;
        let row = (ly / row_h).floor() as i32;
        let target_pitch = (pitch_hi - row).clamp(pitch_lo, pitch_hi).clamp(0, 127) as u8;
        let min_len = (SR as u64) / 40;
        let mut new_note = drag.orig.clone();
        match drag.kind {
            MidiDragKind::Resize => {
                let min_end = drag.orig.start + min_len;
                let end = (frame.round() as i64).clamp(min_end.min(dur) as i64, dur as i64) as u64;
                new_note.len = end.saturating_sub(drag.orig.start).max(1);
            }
            MidiDragKind::Move => {
                let delta = frame - drag.grab_frame;
                let max_start = dur.saturating_sub(drag.orig.len);
                new_note.start =
                    ((drag.orig.start as f64 + delta).round() as i64).clamp(0, max_start as i64) as u64;
                new_note.pitch = target_pitch;
            }
        }
        let changed = new_note.start != drag.orig.start
            || new_note.len != drag.orig.len
            || new_note.pitch != drag.orig.pitch;
        if changed {
            if !drag.undo_pushed {
                self.snapshot();
                drag.undo_pushed = true;
                ed.drag = Some(drag.clone());
            }
            if let Some(Clip {
                kind: ClipKind::Instrument { notes },
                ..
            }) = self.project.clip_mut(clip_id)
            {
                if let Some(n) = notes.get_mut(drag.note) {
                    *n = new_note.clone();
                }
            }
            self.status = format!(
                "note {} · start {} · length {}",
                note_name(new_note.pitch),
                fmt_time(new_note.start),
                fmt_time(new_note.len)
            );
        }
        self.midi = Some(ed);
    }

    fn midi_drag_end(&mut self) {
        let pushed = self
            .midi
            .as_mut()
            .and_then(|ed| ed.drag.take())
            .map(|d| d.undo_pushed)
            .unwrap_or(false);
        if pushed {
            self.save();
            self.set_status("midi note updated");
        }
    }

    fn midi_delete_selected(&mut self) {
        let Some(ed) = self.midi.as_mut() else { return };
        let Some(idx) = ed.selected else {
            self.status = "click a note first, then delete it".to_string();
            return;
        };
        let cid = ed.clip;
        let exists = self
            .project
            .clip(cid)
            .and_then(|c| match &c.kind {
                ClipKind::Instrument { notes } => notes.get(idx).map(|n| note_name(n.pitch)),
                _ => None,
            });
        if exists.is_none() {
            ed.selected = None;
            return;
        }
        self.snapshot();
        if let Some(Clip {
            kind: ClipKind::Instrument { notes },
            ..
        }) = self.project.clip_mut(cid)
        {
            if idx < notes.len() {
                notes.remove(idx);
            }
        }
        if let Some(ed) = self.midi.as_mut() {
            ed.selected = None;
        }
        self.save();
        self.status = "midi note deleted".to_string();
    }

    fn import_default_dir() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));
        if home.join("Music").is_dir() {
            home.join("Music")
        } else {
            home
        }
    }

    fn import_refresh_dir(&mut self) {
        let dir = self.import_dir.clone();
        let mut entries = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(rd) => {
                for entry in rd.flatten() {
                    let path = entry.path();
                    let Some(name) = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string())
                    else {
                        continue;
                    };
                    if name.starts_with('.') {
                        continue;
                    }
                    if path.is_dir() {
                        entries.push(ImportEntry {
                            path,
                            name,
                            is_dir: true,
                        });
                    } else if import::is_audio_path(&path) {
                        entries.push(ImportEntry {
                            path,
                            name,
                            is_dir: false,
                        });
                    }
                }
                entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            Err(e) => {
                self.set_status(format!("cannot read {}: {e}", dir.display()));
            }
        }
        self.import_entries = entries;
        self.import_selected.clear();
    }

    /// Open the built-in file browser (no desktop portal needed), with the
    /// detect-scale toggle and multi-select import.
    fn open_import_options(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before importing");
            return;
        }
        if !self.import_dir.is_dir() {
            self.import_dir = Self::import_default_dir();
        }
        self.import_open = true;
        self.import_refresh_dir();
        self.set_status("import · pick audio files below, or drop audio files onto the window");
    }

    fn close_import(&mut self) {
        self.import_open = false;
        self.import_selected.clear();
        self.set_status("import cancelled");
    }

    fn import_browse_to(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.set_status(format!("not a folder: {}", dir.display()));
            return;
        }
        self.import_dir = dir;
        self.import_refresh_dir();
    }

    fn import_browse_up(&mut self) {
        if let Some(parent) = self.import_dir.parent() {
            let parent = parent.to_path_buf();
            self.import_browse_to(parent);
        }
    }

    fn import_toggle(&mut self, path: PathBuf) {
        if let Some(i) = self.import_selected.iter().position(|p| *p == path) {
            self.import_selected.remove(i);
        } else {
            self.import_selected.push(path);
        }
    }

    fn confirm_import(&mut self) {
        if !self.can_edit() {
            self.import_open = false;
            self.set_status("stop the transport before importing");
            return;
        }
        let paths = self.import_selected.clone();
        if paths.is_empty() {
            self.set_status("select at least one audio file to import");
            return;
        }
        self.import_open = false;
        self.import_selected.clear();
        self.import_paths(&paths);
    }

    fn import_paths(&mut self, paths: &[PathBuf]) {
        if !self.can_edit() {
            self.set_status("stop the transport before importing");
            return;
        }
        if let Some(parent) = paths.first().and_then(|p| p.parent()) {
            if parent.is_dir() {
                self.import_dir = parent.to_path_buf();
            }
        }
        let before = self.project.tracks.len();
        let mut detections = Vec::new();
        for path in paths {
            if let Some(line) = self.import_file(path, self.import_detect) {
                detections.push(line);
            }
        }
        let imported = self.project.tracks.len().saturating_sub(before);
        if imported > 1 {
            self.set_status(format!("imported {imported} audio files · new audio tracks"));
        }
        if !detections.is_empty() {
            self.notice = Some(Notice {
                title: "detected scale".into(),
                detail: detections.join("\n"),
            });
        }
    }

    /// Files dropped from Dolphin (or any file manager) become new audio tracks.
    fn handle_file_drop(&mut self, paths: &ExternalPaths) {
        if !self.can_edit() {
            self.set_status("stop the transport before importing");
            return;
        }
        let files = import::collect_audio_paths(paths.paths());
        if files.is_empty() {
            self.set_status("dropped items contain no supported audio files");
            return;
        }
        if self.import_open {
            self.import_open = false;
            self.import_selected.clear();
        }
        self.import_paths(&files);
    }

    fn import_file(&mut self, path: &Path, detect_scale: bool) -> Option<String> {
        if !self.can_edit() {
            self.set_status("stop the transport before importing");
            return None;
        }
        let samples = match import::load_audio_file(path) {
            Ok(s) => s,
            Err(e) => {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file");
                self.set_status(format!("import failed ({name}): {e}"));
                return None;
            }
        };
        let dur = samples.len() as u64;
        let track_name = import::display_name(path);
        let file_label = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("audio")
            .to_string();
        let is_wav = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("wav"))
            .unwrap_or(false);
        let detection = if detect_scale && is_wav {
            Some(match import::detect_scale(&samples, SR) {
                Some(key) => format!("{file_label}  →  {}", key.label()),
                None => format!("{file_label}  →  no clear major/minor key"),
            })
        } else {
            None
        };
        self.release_all_notes();
        self.snapshot();
        let take_id = self.project.alloc_id();
        let _ = storage::save_take(take_id, &samples);
        let buf = Arc::new(samples);
        self.peaks.insert(take_id, Arc::new(compute_peaks(&buf)));
        self.takes.insert(take_id, buf);
        let track_id = self.project.add_track(TrackKind::Audio);
        if let Some(t) = self.project.track_mut(track_id) {
            t.name = track_name;
        }
        let clip = Clip {
            id: 0,
            track: track_id,
            start: 0,
            dur,
            kind: ClipKind::Audio {
                take: take_id,
                src_start: 0,
                reversed: false,
            },
        };
        let clip_id = self.project.add_clip_overwrite(clip);
        self.selected = Some(clip_id);
        self.project.active = Some(track_id);
        self.push_active();
        self.save();
        self.status = format!("imported {file_label} · new audio track · {}", fmt_time(dur));
        detection
    }

    fn delete_track(&mut self, id: TrackId) {
        if !self.can_edit() {
            self.set_status("stop the transport before removing tracks");
            return;
        }
        if matches!(self.project.track(id).map(|t| t.is_audio()), None) {
            return;
        }
        self.snapshot();
        if let Some(c) = self.selected.and_then(|cid| self.project.clip(cid)) {
            if c.track == id {
                self.selected = None;
            }
        }
        self.release_all_notes();
        self.project.delete_track(id);
        self.push_active();
        self.save();
        self.set_status("track removed");
    }

    fn switch_instrument(&mut self, id: TrackId, kind: InstrumentKind) {
        if !self.can_edit() {
            self.set_status("stop the transport before changing instrument");
            return;
        }
        self.release_all_notes();
        self.snapshot();
        if let Some(t) = self.project.track_mut(id) {
            t.kind = TrackKind::Instrument(kind);
            t.params = kind.defaults();
        }
        self.selected = None;
        self.push_active();
        self.save();
        self.set_status(format!("instrument → {}", kind.label()));
    }

    fn play_pause(&mut self) {
        let st = self.engine_state();
        match st {
            ST_PLAYING => {
                self.release_all_notes();
                if let Some(a) = self.audio.as_ref() {
                    a.send(EngineCommand::Pause);
                }
                self.set_status("paused");
            }
            ST_RECORDING => self.set_status("stop recording first"),
            _ => {
                let Some(audio) = self.audio.as_ref() else { return };
                self.push_active();
                let plan = Arc::new(PlaybackPlan::from_project(&self.project, &self.takes));
                audio.send(EngineCommand::Play { from: self.playhead, plan });
                self.set_status("playing");
            }
        }
    }

    fn stop(&mut self) {
        self.drag = None;
        self.release_all_notes();
        if let Some(a) = self.audio.as_ref() {
            a.send(EngineCommand::Stop);
        }
        self.set_status("stopped");
    }

    fn record_toggle(&mut self) {
        let st = self.engine_state();
        if st == ST_RECORDING {
            self.release_all_notes();
            if let Some(a) = self.audio.as_ref() {
                a.send(EngineCommand::Stop);
            }
            return;
        }
        if st == ST_PLAYING {
            self.set_status("stop playback before recording (or press Record from stop/pause)");
            return;
        }
        let Some(audio) = self.audio.as_ref() else { return };
        let Some(track_id) = self.project.armed else {
            self.set_status("arm a track first (the `arm` button on its row)");
            return;
        };
        let Some(track) = self.project.track(track_id) else { return };
        let kind = if track.is_audio() {
            RecordKind::Audio
        } else {
            RecordKind::Instrument
        };
        self.push_active();
        let plan = Arc::new(PlaybackPlan::from_project(&self.project, &self.takes));
        audio.send(EngineCommand::StartRecord {
            from: self.playhead,
            plan,
            track: track_id,
            kind,
        });
        self.selected = None;
        self.set_status(match kind {
            RecordKind::Audio => "recording input — press Stop to finish the take",
            RecordKind::Instrument => "recording instrument — hold keys on the piano, Stop to finish",
        });
    }

    /// Refresh the built-in export browser's folder + existing `.wav` list.
    fn export_refresh_dir(&mut self) {
        let dir = self.export_dir.clone();
        let mut entries = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(rd) => {
                for entry in rd.flatten() {
                    let path = entry.path();
                    let Some(name) = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|s| s.to_string())
                    else {
                        continue;
                    };
                    if name.starts_with('.') {
                        continue;
                    }
                    if path.is_dir() {
                        entries.push(ImportEntry {
                            path,
                            name,
                            is_dir: true,
                        });
                    } else if path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("wav"))
                        .unwrap_or(false)
                    {
                        entries.push(ImportEntry {
                            path,
                            name,
                            is_dir: false,
                        });
                    }
                }
                entries.sort_by(|a, b| {
                    b.is_dir
                        .cmp(&a.is_dir)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
            }
            Err(e) => {
                self.set_status(format!("cannot read {}: {e}", dir.display()));
            }
        }
        self.export_entries = entries;
    }

    /// Open the built-in save browser (no desktop portal needed).
    fn open_export_options(&mut self) {
        if self.project.end_frame() == 0 {
            self.notice = Some(Notice {
                title: "nothing to export".to_string(),
                detail: "Record audio, record an instrument, or import a file first.".to_string(),
            });
            return;
        }
        if !self.export_dir.is_dir() {
            self.export_dir = export::export_dir();
        }
        if !self.export_dir.is_dir() {
            self.export_dir = PathBuf::from("/");
        }
        if self.export_name.trim().is_empty() {
            self.export_name = export::suggested_filename();
        }
        self.export_open = true;
        self.export_overwrite = false;
        self.export_replace = true;
        self.export_refresh_dir();
        self.set_status("export · choose folder + file name, then save wav");
    }

    fn close_export(&mut self) {
        self.export_open = false;
        self.export_overwrite = false;
        self.export_replace = false;
        self.set_status("export cancelled");
    }

    fn export_browse_to(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.set_status(format!("not a folder: {}", dir.display()));
            return;
        }
        self.export_dir = dir;
        self.export_overwrite = false;
        self.export_replace = false;
        self.export_refresh_dir();
    }

    fn export_browse_up(&mut self) {
        if let Some(parent) = self.export_dir.parent() {
            let parent = parent.to_path_buf();
            self.export_browse_to(parent);
        }
    }

    fn export_pick_name(&mut self, name: String) {
        self.export_name = name;
        self.export_overwrite = false;
        self.export_replace = false;
    }

    fn export_confirm(&mut self) {
        let name = export::normalized_wav_name(&self.export_name);
        self.export_name = name.clone();
        let path = self.export_dir.join(&name);
        if path.exists() && !self.export_overwrite {
            self.export_overwrite = true;
            self.set_status(format!(
                "{} already exists — press save again to overwrite",
                nice_path(&path)
            ));
            return;
        }
        let result = export::write_project_to(&self.project, &self.takes, &path);
        self.export_open = false;
        self.export_overwrite = false;
        self.export_replace = false;
        match result {
            Ok(()) => {
                let shown = path.display().to_string();
                self.status = format!("exported → {shown}");
                self.notice = Some(Notice {
                    title: "export complete".to_string(),
                    detail: format!("Saved WAV to:\n{shown}"),
                });
            }
            Err(e) => {
                self.status = format!("export failed: {e}");
                self.notice = Some(Notice {
                    title: "export failed".to_string(),
                    detail: e,
                });
            }
        }
    }

    /// Send a note-on to the active instrument. Returns false (with a status
    /// hint) when there is no instrument track or no audio device.
    fn pitch_on(&mut self, pitch: u8) -> bool {
        let Some(active) = self.project.active_track() else { return false };
        if active.instrument().is_none() {
            self.set_status("select an instrument track to play the keyboard");
            return false;
        }
        let Some(audio) = self.audio.as_ref() else { return false };
        audio.send(EngineCommand::NoteOn { pitch });
        true
    }

    fn note_on(&mut self, pitch: u8) {
        if self.held_pitches().contains(&pitch) || !self.pitch_on(pitch) {
            return;
        }
        if let Some(old) = self.mouse_note.replace(pitch) {
            self.stop_pitch(old);
        }
    }

    fn note_off(&mut self, pitch: u8) {
        if self.mouse_note != Some(pitch) {
            return;
        }
        self.mouse_note = None;
        if !self.key_notes.values().any(|p| *p == pitch) {
            self.stop_pitch(pitch);
        }
    }

    fn key_note_on(&mut self, key: &str, pitch: u8) {
        if self.key_notes.contains_key(key) || self.held_pitches().contains(&pitch) {
            return;
        }
        if self.pitch_on(pitch) {
            self.key_notes.insert(key.to_string(), pitch);
        }
    }

    fn key_note_off(&mut self, key: &str) {
        let Some(pitch) = self.key_notes.remove(key) else { return };
        if self.mouse_note != Some(pitch) && !self.key_notes.values().any(|p| *p == pitch) {
            self.stop_pitch(pitch);
        }
    }

    // -------------------------------------------------------- keyboard modes

    fn set_keyboard_mode(&mut self, mode: KeyboardMode) {
        if self.project.keyboard_mode == mode {
            return;
        }
        self.release_all_notes();
        self.project.keyboard_mode = mode;
        if mode == KeyboardMode::Smart {
            self.piano_octave = self.piano_octave.min(60);
        }
        self.save();
        self.set_status(match mode {
            KeyboardMode::Piano => "keyboard mode: piano — has black and white keys",
            KeyboardMode::Smart => {
                "keyboard mode: smart keys — a s d f g h j k l ; ' \\ + z x c v b n m , . / · shift+s splits"
            }
        });
    }

    fn change_scale_root(&mut self, delta: i32) {
        self.release_all_notes();
        let root = (self.project.scale_root as i32 + delta).rem_euclid(12) as u8;
        self.project.scale_root = root;
        self.save();
        self.set_status(format!(
            "scale: {} {}",
            ROOT_NAMES[root as usize],
            self.project.scale.label()
        ));
    }

    fn set_theme_kind(&mut self, theme: ThemeKind) {
        if self.project.theme == theme {
            return;
        }
        set_active_theme(theme);
        self.project.theme = theme;
        self.save();
        self.set_status(format!("theme → {}", theme.label()));
    }

    fn set_scale(&mut self, scale: ScaleKind) {
        if self.project.scale == scale {
            return;
        }
        self.release_all_notes();
        self.project.scale = scale;
        self.save();
        self.set_status(format!(
            "scale: {} {}",
            ROOT_NAMES[(self.project.scale_root % 12) as usize],
            scale.label()
        ));
    }

    fn change_octave(&mut self, delta: i32) {
        self.release_all_notes();
        let top = if self.project.keyboard_mode == KeyboardMode::Smart { 60 } else { 84 };
        self.piano_octave = (self.piano_octave + delta).clamp(24, top);
        self.set_status(format!("octave {}", octave_from(self.piano_octave)));
    }

    fn seek_by_secs(&mut self, secs: f64) {
        let target = self.playhead as f64 + secs * SR as f64;
        self.seek(target.max(0.0).round() as u64);
    }

    fn select_adjacent_track(&mut self, delta: i32) {
        if self.project.tracks.is_empty() {
            return;
        }
        let cur = self
            .project
            .active_track_id()
            .and_then(|id| self.project.tracks.iter().position(|t| t.id == id))
            .unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, self.project.tracks.len() as i32 - 1);
        let id = self.project.tracks[next as usize].id;
        self.select_track(id);
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent) {
        let ks = &ev.keystroke;
        let key = ks.key.as_str();
        let mods = ks.modifiers;

        // While the rename modal is open it owns the keyboard: plain typing
        // edits the name, Enter saves, Esc cancels; all DAW shortcuts pause.
        if self.rename.is_some() {
            if mods.control || mods.platform || mods.alt {
                return;
            }
            match key {
                "escape" => {
                    self.cancel_rename();
                    return;
                }
                "enter" => {
                    self.commit_rename();
                    return;
                }
                _ => {}
            }
            let mut r = self.rename.take().unwrap();
            if key == "backspace" {
                r.text.pop();
            } else if key == "space" {
                if r.text.chars().count() < 28 {
                    r.text.push(' ');
                }
            } else if let Some(ch) = ks.key_char.as_deref() {
                if let Some(c) = ch.chars().next() {
                    if !c.is_control() && r.text.chars().count() < 28 {
                        r.text.push(c);
                    }
                }
            }
            self.rename = Some(r);
            return;
        }

        // A result notice (export complete / detected scale) swallows keys
        // until dismissed; Enter, Esc or Space closes it.
        if self.notice.is_some() {
            if !mods.control && (key == "enter" || key == "escape" || key == "space") {
                self.notice = None;
            }
            return;
        }

        // Export save browser: modal owns typing/keys while open. Esc cancels,
        // Enter saves (second Enter confirms overwrite), Backspace edits name.
        if self.export_open {
            if mods.control || mods.platform || mods.alt {
                return;
            }
            match key {
                "escape" => self.close_export(),
                "enter" => self.export_confirm(),
                "backspace" => {
                    if self.export_replace {
                        self.export_name.clear();
                        self.export_replace = false;
                        self.export_overwrite = false;
                    } else if self.export_name.pop().is_some() {
                        self.export_overwrite = false;
                    }
                }
                "space" => {
                    if self.export_replace {
                        self.export_name.clear();
                        self.export_replace = false;
                    }
                    if self.export_name.chars().count() < 80 {
                        self.export_name.push(' ');
                        self.export_overwrite = false;
                    }
                }
                _ => {
                    if let Some(ch) = ks.key_char.as_deref() {
                        if let Some(c) = ch.chars().next() {
                            if !c.is_control()
                                && c != '/'
                                && c != '\\'
                                && self.export_name.chars().count() < 80
                            {
                                if self.export_replace {
                                    self.export_name.clear();
                                    self.export_replace = false;
                                }
                                self.export_name.push(c);
                                self.export_overwrite = false;
                            }
                        }
                    }
                }
            }
            return;
        }

        // Import browser modal: Esc cancels, Enter imports the selection,
        // Backspace goes up a folder. DAW shortcuts pause while it is open.
        if self.import_open {
            if !mods.control {
                match key {
                    "escape" => self.close_import(),
                    "enter" => self.confirm_import(),
                    "backspace" => self.import_browse_up(),
                    _ => {}
                }
            }
            return;
        }

        // MIDI editor modal: Esc closes; Delete/Backspace removes the selected
        // note; all DAW shortcuts pause while it is open.
        if self.midi.is_some() {
            if mods.control || mods.platform || mods.alt {
                return;
            }
            if key == "escape" {
                self.close_midi_editor();
            } else if (key == "delete" || key == "backspace") && !ev.is_held {
                self.midi_delete_selected();
            }
            return;
        }

        if mods.control {
            if ev.is_held {
                return;
            }
            match (key, mods.shift) {
                ("n", false) => {
                    let before = self.project.tracks.len();
                    self.add_track(TrackKind::Instrument(InstrumentKind::Keys));
                    if self.project.tracks.len() > before {
                        self.set_status("new instrument track · keys");
                    }
                }
                ("n", true) => {
                    let before = self.project.tracks.len();
                    self.add_track(TrackKind::Audio);
                    if self.project.tracks.len() > before {
                        self.set_status("new audio track");
                    }
                }
                ("c", _) => self.copy(),
                ("v", _) => self.paste(),
                ("x", _) => self.cut(),
                ("z", false) => self.undo(),
                ("z", true) | ("y", _) => self.redo(),
                ("s", _) => {
                    self.save();
                    if !self.status.starts_with("autosave failed") {
                        self.set_status("saved project");
                    }
                }
                ("e", _) => self.open_export_options(),
                ("i", _) => self.open_import_options(),
                ("m", _) => self.open_midi_editor(),
                ("-", _) | ("_", _) => self.seek(0),
                ("+", _) | ("=", _) => {
                    let end = self.project.end_frame();
                    self.seek(end);
                }
                _ => {}
            }
            return;
        }
        if mods.alt || mods.platform || ev.is_held {
            return;
        }

        // Smart keys: the home-row characters play the current scale. S is the
        // second scale note here, so split stays available on Shift+S.
        if self.project.keyboard_mode == KeyboardMode::Smart && !mods.shift {
            if let Some(idx) = smart_key_index(key) {
                let pitches = smart_key_pitches(
                    self.piano_octave,
                    self.project.scale_root,
                    self.project.scale,
                    SMART_KEYS.len(),
                );
                self.key_note_on(SMART_KEYS[idx], pitches[idx]);
                return;
            }
        }

        match key {
            "space" => self.play_pause(),
            "r" => self.record_toggle(),
            "s" => self.split(),
            "delete" | "backspace" => self.delete(),
            "left" => self.seek_by_secs(if mods.shift { -4.0 } else { -1.0 }),
            "right" => self.seek_by_secs(if mods.shift { 4.0 } else { 1.0 }),
            "up" => self.select_adjacent_track(-1),
            "down" => self.select_adjacent_track(1),
            "home" => self.seek(0),
            "end" => {
                let end = self.project.end_frame();
                self.seek(end);
            }
            "m" => {
                if let Some(id) = self.project.active_track_id() {
                    self.toggle_mute(id);
                }
            }
            "=" | "+" => self.zoom_by(1.25),
            "-" | "_" => self.zoom_by(0.8),
            _ => {}
        }
    }

    fn on_key_up(&mut self, ev: &KeyUpEvent) {
        if self.project.keyboard_mode != KeyboardMode::Smart {
            return;
        }
        if let Some(idx) = smart_key_index(&ev.keystroke.key) {
            self.key_note_off(SMART_KEYS[idx]);
        }
    }

    fn follow_playhead(&mut self) {
        let tl_w = self.tl_size.get().0;
        if tl_w > 0.0 {
            self.view_start = follow_playhead_view(self.view_start, self.playhead, self.zoom, tl_w);
        }
    }

    /// Move the playhead. Works stopped, paused, and while playing (playback
    /// restarts from the new frame); recording must be stopped first. The view
    /// scrolls to follow in both directions.
    fn seek(&mut self, frame: u64) {
        let state = self.engine_state();
        if state == ST_RECORDING {
            self.set_status("stop recording before moving the playhead");
            return;
        }
        self.playhead = frame;
        if state == ST_PLAYING {
            if let Some(audio) = self.audio.as_ref() {
                self.push_active();
                let plan = Arc::new(PlaybackPlan::from_project(&self.project, &self.takes));
                audio.send(EngineCommand::Play { from: frame, plan });
            }
        }
        self.follow_playhead();
    }

    fn zoom_by(&mut self, factor: f32) {
        self.zoom = (self.zoom * factor).clamp(28.0, 420.0);
    }

    fn selected_clip(&self) -> Option<&Clip> {
        self.selected.and_then(|id| self.project.clip(id))
    }

    fn split(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before editing");
            return;
        }
        let Some(cid) = self.selected else {
            self.set_status("select a clip, then split it at the playhead");
            return;
        };
        let Some(c) = self.project.clip(cid) else { return };
        if self.playhead <= c.start || self.playhead >= c.end() {
            self.set_status("playhead must sit inside the selected clip (click the ruler)");
            return;
        }
        self.snapshot();
        if let Some(right) = self.project.split_at(cid, self.playhead) {
            self.selected = Some(right);
            self.save();
            self.status = format!("split at {}", fmt_time(self.playhead));
        }
    }

    fn reverse(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before editing");
            return;
        }
        let Some(cid) = self.selected else {
            self.set_status("select an audio clip to reverse");
            return;
        };
        let Some(c) = self.project.clip(cid) else { return };
        let ClipKind::Audio { reversed: _, .. } = c.kind else {
            self.set_status("reverse works on audio clips only");
            return;
        };
        self.snapshot();
        if let Some(c) = self.project.clip_mut(cid) {
            if let ClipKind::Audio { reversed, .. } = &mut c.kind {
                *reversed = !*reversed;
            }
        }
        let now = self.project.clip(cid).map(|c| c.is_reversed()).unwrap_or(false);
        self.save();
        self.status = format!("clip {}", if now { "reversed" } else { "back to forward" });
    }

    fn copy(&mut self) {
        let Some(c) = self.selected_clip().cloned() else {
            self.set_status("select a clip to copy");
            return;
        };
        self.clipboard = Some(c);
        self.set_status("copied clip");
    }

    fn cut(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before editing");
            return;
        }
        let Some(c) = self.selected_clip().cloned() else {
            self.set_status("select a clip to cut");
            return;
        };
        self.clipboard = Some(c.clone());
        self.snapshot();
        self.project.clips.retain(|x| x.id != c.id);
        self.selected = None;
        self.save();
        self.set_status("cut clip to clipboard");
    }

    fn delete(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before editing");
            return;
        }
        let Some(cid) = self.selected else {
            self.set_status("select a clip to delete");
            return;
        };
        self.snapshot();
        self.project.clips.retain(|x| x.id != cid);
        self.selected = None;
        self.save();
        self.set_status("clip deleted");
    }

    fn paste(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before editing");
            return;
        }
        let Some(mut clip) = self.clipboard.clone() else {
            self.set_status("clipboard is empty — copy or cut a clip first");
            return;
        };
        let Some(track) = self.project.active_track().cloned() else {
            self.set_status("add a track first");
            return;
        };
        let compatible = match (&clip.kind, &track.kind) {
            (ClipKind::Audio { .. }, TrackKind::Audio) => true,
            (ClipKind::Instrument { .. }, TrackKind::Instrument(_)) => true,
            _ => false,
        };
        if !compatible {
            self.set_status(format!("cannot paste this clip on `{}` — select a matching track", track.name));
            return;
        }
        clip.track = track.id;
        clip.start = self.playhead;
        let overlapped = self.project.overlaps(track.id, clip.start, clip.dur, None);
        self.snapshot();
        let id = self.project.add_clip_overwrite(clip);
        self.selected = Some(id);
        self.save();
        self.set_status(format!(
            "pasted at {} on {}{}",
            fmt_time(self.playhead),
            track.name,
            if overlapped { " · overwrote overlap" } else { "" }
        ));
    }

    fn undo(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before undoing");
            return;
        }
        if let Some(prev) = self.undo.pop() {
            let cur = std::mem::replace(&mut self.project, prev);
            self.redo.push(cur);
            self.selected = None;
            normalize_project(&mut self.project);
            set_active_theme(self.project.theme);
            self.push_active();
            self.save();
            self.set_status("undo");
        } else {
            self.set_status("nothing to undo");
        }
    }

    fn redo(&mut self) {
        if !self.can_edit() {
            self.set_status("stop the transport before redoing");
            return;
        }
        if let Some(next) = self.redo.pop() {
            let cur = std::mem::replace(&mut self.project, next);
            self.undo.push(cur);
            self.selected = None;
            normalize_project(&mut self.project);
            set_active_theme(self.project.theme);
            self.push_active();
            self.save();
            self.set_status("redo");
        } else {
            self.set_status("nothing to redo");
        }
    }

    fn set_slider(&mut self, target: SliderTarget, value: f32) {
        let v = value.clamp(0.0, 1.0);
        match target {
            SliderTarget::Master => {
                self.project.master_gain = v;
                if let Some(a) = self.audio.as_ref() {
                    a.send(EngineCommand::SetMasterGain(v));
                }
            }
            SliderTarget::Gain(id) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    t.gain = v;
                }
                self.push_spec(id, active);
            }
            SliderTarget::Inst(id, idx) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    if idx < 3 {
                        t.params[idx] = v;
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::Dist(id, field) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    let d = &mut t.distortion;
                    match field {
                        0 => d.drive = v,
                        1 => d.tone = v,
                        2 => d.mix = v,
                        3 => d.level = v,
                        _ => d.fuzz = v,
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::Rev(id, field) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    let r = &mut t.reverb;
                    match field {
                        0 => r.decay = v,
                        1 => r.damping = v,
                        _ => r.mix = v,
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::Mod(id, field) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    let m = &mut t.modulation;
                    match field {
                        0 => m.rate = v,
                        1 => m.depth = v,
                        _ => m.mix = v,
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::Vinyl(id, field) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    let x = &mut t.vinyl;
                    match field {
                        0 => x.amount = v,
                        1 => x.hiss = v,
                        _ => x.tone = v,
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::Pan(id) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    t.pan = (v * 2.0 - 1.0).clamp(-1.0, 1.0);
                }
                self.push_spec(id, active);
            }
            SliderTarget::EqBand(id, band) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    if band < 7 {
                        t.eq.bands[band] = (v * 30.0 - 15.0).clamp(-15.0, 15.0);
                    }
                }
                self.push_spec(id, active);
            }
            SliderTarget::EqLevel(id) => {
                let active = self.project.active == Some(id);
                if let Some(t) = self.project.track_mut(id) {
                    t.eq.level = (v * 24.0 - 12.0).clamp(-12.0, 12.0);
                }
                self.push_spec(id, active);
            }
        }
        self.save();
    }

    fn slider_value(&self, target: SliderTarget) -> f32 {
        let get_track = |id: TrackId| self.project.track(id);
        match target {
            SliderTarget::Master => self.project.master_gain,
            SliderTarget::Gain(id) => get_track(id).map(|t| t.gain).unwrap_or(0.0),
            SliderTarget::Inst(id, i) => get_track(id).map(|t| t.params[i]).unwrap_or(0.0),
            SliderTarget::Dist(id, f) => get_track(id)
                .map(|t| match f {
                    0 => t.distortion.drive,
                    1 => t.distortion.tone,
                    2 => t.distortion.mix,
                    3 => t.distortion.level,
                    _ => t.distortion.fuzz,
                })
                .unwrap_or(0.0),
            SliderTarget::Rev(id, f) => get_track(id)
                .map(|t| match f {
                    0 => t.reverb.decay,
                    1 => t.reverb.damping,
                    _ => t.reverb.mix,
                })
                .unwrap_or(0.0),
            SliderTarget::Mod(id, f) => get_track(id)
                .map(|t| match f {
                    0 => t.modulation.rate,
                    1 => t.modulation.depth,
                    _ => t.modulation.mix,
                })
                .unwrap_or(0.0),
            SliderTarget::Vinyl(id, f) => get_track(id)
                .map(|t| match f {
                    0 => t.vinyl.amount,
                    1 => t.vinyl.hiss,
                    _ => t.vinyl.tone,
                })
                .unwrap_or(0.0),
            SliderTarget::Pan(id) => get_track(id)
                .map(|t| (t.pan.clamp(-1.0, 1.0) + 1.0) * 0.5)
                .unwrap_or(0.5),
            SliderTarget::EqBand(id, band) => get_track(id)
                .map(|t| (t.eq.bands.get(band).copied().unwrap_or(0.0).clamp(-15.0, 15.0) + 15.0) / 30.0)
                .unwrap_or(0.5),
            SliderTarget::EqLevel(id) => get_track(id)
                .map(|t| (t.eq.level.clamp(-12.0, 12.0) + 12.0) / 24.0)
                .unwrap_or(0.5),
        }
    }

    /// Vertical drag gesture: up increases the parameter, down decreases it.
    fn begin_vdrag(&mut self, target: SliderTarget, start_y: f32) {
        self.vdrag = Some(VDrag {
            target,
            start_y,
            start_value: self.slider_value(target),
        });
    }

    fn drag_vertical(&mut self, ev: &MouseMoveEvent) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let Some(d) = self.vdrag else { return };
        // Touching an effect control switches that effect on, so a drag always
        // changes what you hear (even if the card was bypassed beforehand).
        match d.target {
            SliderTarget::Dist(id, _) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.distortion.bypass = false;
                }
            }
            SliderTarget::Rev(id, _) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.reverb.bypass = false;
                }
            }
            SliderTarget::Mod(id, _) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.modulation.bypass = false;
                }
            }
            SliderTarget::Vinyl(id, _) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.vinyl.bypass = false;
                }
            }
            SliderTarget::EqBand(id, _) | SliderTarget::EqLevel(id) => {
                if let Some(t) = self.project.track_mut(id) {
                    t.eq.bypass = false;
                }
            }
            _ => {}
        }
        let delta = (d.start_y - ev.position.y.as_f32()) / 140.0;
        self.set_slider(d.target, (d.start_value + delta).clamp(0.0, 1.0));
    }

    fn end_vdrag(&mut self) {
        self.vdrag = None;
    }

    fn toggle_distortion(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.distortion.bypass = !t.distortion.bypass;
        }
        self.push_spec(id, active);
        self.save();
    }

    fn toggle_reverb(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.reverb.bypass = !t.reverb.bypass;
        }
        self.push_spec(id, active);
        self.save();
    }

    fn toggle_vinyl(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.vinyl.bypass = !t.vinyl.bypass;
        }
        self.push_spec(id, active);
        self.save();
    }

    fn toggle_eq(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.eq.bypass = !t.eq.bypass;
        }
        self.push_spec(id, active);
        self.save();
    }

    fn reset_eq(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.eq = crate::model::EqSettings {
                bypass: false,
                ..Default::default()
            };
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("graphic eq reset to defaults · on");
    }

    fn reset_distortion(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.distortion = crate::model::DistortionSettings {
                bypass: false,
                ..Default::default()
            };
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("distortion reset to defaults · on");
    }

    fn reset_reverb(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.reverb = crate::model::ReverbSettings {
                bypass: false,
                ..Default::default()
            };
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("reverb reset to defaults (hall) · on");
    }

    fn set_reverb_mode(&mut self, id: TrackId, mode: ReverbMode) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.reverb.mode = mode;
            t.reverb.bypass = false;
        }
        self.push_spec(id, active);
        self.save();
        self.set_status(format!("reverb → {} · on", mode.label()));
    }

    fn toggle_mod(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.modulation.bypass = !t.modulation.bypass;
        }
        self.push_spec(id, active);
        self.save();
    }

    fn reset_mod(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.modulation = crate::model::ModSettings {
                bypass: false,
                ..Default::default()
            };
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("modulation reset to defaults (chorus) · on");
    }

    fn set_mod_mode(&mut self, id: TrackId, mode: ModMode) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.modulation.mode = mode;
            t.modulation.bypass = false;
        }
        self.push_spec(id, active);
        self.save();
        self.set_status(format!("modulation → {} · on", mode.label()));
    }

    fn reset_vinyl(&mut self, id: TrackId) {
        let active = self.project.active == Some(id);
        if let Some(t) = self.project.track_mut(id) {
            t.vinyl = crate::model::VinylSettings {
                bypass: false,
                ..Default::default()
            };
        }
        self.push_spec(id, active);
        self.save();
        self.set_status("vinyl reset to defaults · on");
    }

    // ------------------------------------------------------ timeline geometry

    fn frame_to_x(&self, frame: u64) -> f32 {
        ((frame as f64 / SR as f64) - self.view_start) as f32 * self.zoom
    }

    fn x_to_frame(&self, x: f32) -> u64 {
        let secs = self.view_start + (x as f64 / self.zoom as f64);
        (secs.max(0.0) * SR as f64).round() as u64
    }

    fn lane_at(&self, y: f32) -> Option<usize> {
        if y < RULER_H {
            None
        } else {
            let i = ((y - RULER_H) / TRACK_H) as usize;
            if i < self.project.tracks.len() { Some(i) } else { None }
        }
    }

    fn near_playhead(&self, lx: f32) -> bool {
        let x = self.frame_to_x(self.playhead);
        let max_x = self.tl_size.get().0;
        (lx - x).abs() <= 6.0 && x >= -2.0 && x <= max_x + 2.0
    }

    fn playhead_down(&mut self, ev: &MouseDownEvent) {
        if self.engine_state() == ST_RECORDING {
            return;
        }
        let origin = self.tl_origin.get();
        let lx = (ev.position.x - origin.x).as_f32();
        self.drag = None;
        self.playhead_drag = true;
        self.seek(self.x_to_frame(lx.max(0.0)));
    }

    fn playhead_move(&mut self, ev: &MouseMoveEvent) {
        if !self.playhead_drag || ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        let origin = self.tl_origin.get();
        let lx = (ev.position.x - origin.x).as_f32();
        self.seek(self.x_to_frame(lx.max(0.0)));
    }

    fn timeline_mouse_down(&mut self, ev: &MouseDownEvent) {
        if self.engine_state() == ST_RECORDING {
            return;
        }
        let can_edit = self.can_edit();
        let origin = self.tl_origin.get();
        let lx = (ev.position.x - origin.x).as_f32();
        let ly = (ev.position.y - origin.y).as_f32();
        if lx < 0.0 || ly < 0.0 {
            return;
        }
        // The white playhead line is a horizontal drag handle; ruler clicks
        // also start a drag so the playhead can be scrubbed in one gesture.
        if self.near_playhead(lx) || ly < RULER_H {
            self.playhead_down(ev);
            return;
        }
        let lane = self.lane_at(ly);
        let frame = self.x_to_frame(lx);
        let hit = lane.and_then(|l| {
            let tid = self.project.tracks[l].id;
            self.project.clip_at(tid, frame).cloned()
        });
        match hit {
            Some(clip) if !can_edit => {
                let _ = clip;
                self.set_status("pause or stop before editing clips");
            }
            Some(clip) => {
                // Double-clicking an instrument clip opens the MIDI editor.
                if ev.click_count >= 2 && !clip.is_audio() {
                    self.selected = Some(clip.id);
                    self.project.active = Some(clip.track);
                    self.drag = None;
                    self.push_active();
                    self.open_midi_editor();
                    return;
                }
                let (x0, x1) = (self.frame_to_x(clip.start), self.frame_to_x(clip.end()));
                let mode = if lx - x0 <= HANDLE_W {
                    DragMode::TrimL
                } else if x1 - lx <= HANDLE_W {
                    DragMode::TrimR
                } else {
                    DragMode::Move
                };
                self.selected = Some(clip.id);
                self.project.active = Some(clip.track);
                self.push_active();
                self.drag = Some(DragState {
                    clip: clip.id,
                    mode,
                    grab_frame: frame as i64,
                    origin: clip,
                    undo_pushed: false,
                });
            }
            None => {
                // Empty timeline: move the playhead there, clear clip selection,
                // and (when over a track lane) make that track active.
                self.selected = None;
                self.drag = None;
                self.playhead_drag = false;
                if let Some(l) = lane {
                    let tid = self.project.tracks[l].id;
                    self.select_track(tid);
                }
                self.seek(frame);
            }
        }
    }

    fn timeline_mouse_move(&mut self, ev: &MouseMoveEvent) {
        if ev.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if self.playhead_drag {
            self.playhead_move(ev);
            return;
        }
        let Some(drag) = self.drag.clone() else { return };
        let origin = self.tl_origin.get();
        let lx = (ev.position.x - origin.x).as_f32();
        let ly = (ev.position.y - origin.y).as_f32();
        let pointer = self.x_to_frame(lx.max(0.0)) as i64;
        let delta = pointer - drag.grab_frame;
        let orig = &drag.origin;
        let mut new_clip = orig.clone();
        match drag.mode {
            DragMode::Move => {
                let start = (orig.start as i64 + delta).max(0) as u64;
                let lane = self.lane_at(ly).unwrap_or_else(|| {
                    self.project.tracks.iter().position(|t| t.id == orig.track).unwrap_or(0)
                });
                let mut target_track = self.project.tracks[lane].id;
                let compatible = match (&orig.kind, &self.project.tracks[lane].kind) {
                    (ClipKind::Audio { .. }, TrackKind::Audio) => true,
                    (ClipKind::Instrument { .. }, TrackKind::Instrument(_)) => true,
                    _ => false,
                };
                if !compatible {
                    target_track = orig.track;
                }
                if self.project.overlaps(target_track, start, orig.dur, Some(drag.clip)) {
                    return;
                }
                new_clip.start = start;
                new_clip.track = target_track;
            }
            DragMode::TrimL => {
                let end = orig.end();
                let max_start = end.saturating_sub(MIN_CLIP_FRAMES).max(orig.start);
                let ns = (pointer.max(orig.start as i64) as u64).min(max_start);
                new_clip = crate::model::trimmed_clip(orig, ns, end);
            }
            DragMode::TrimR => {
                let min_end = (orig.start + MIN_CLIP_FRAMES).min(orig.end());
                let ne = (pointer.max(0) as u64).clamp(min_end, orig.end());
                new_clip = crate::model::trimmed_clip(orig, orig.start, ne);
            }
        }
        let changed = new_clip.start != orig.start
            || new_clip.dur != orig.dur
            || new_clip.track != orig.track
            || !same_clip_kind(&new_clip.kind, &orig.kind);
        if !changed {
            return;
        }
        if !drag.undo_pushed {
            self.snapshot();
            if let Some(d) = self.drag.as_mut() {
                d.undo_pushed = true;
            }
            self.selected = Some(drag.clip);
        }
        if let Some(c) = self.project.clip_mut(drag.clip) {
            c.start = new_clip.start;
            c.dur = new_clip.dur;
            c.track = new_clip.track;
            c.kind = new_clip.kind;
        }
    }

    fn timeline_drag_end(&mut self) {
        self.playhead_drag = false;
        let Some(drag) = self.drag.take() else { return };
        if drag.undo_pushed {
            if let Some(c) = self.project.clip(drag.clip) {
                let tid = c.track;
                self.project.active = Some(tid);
                self.push_active();
            }
            self.save();
            if let Some(c) = self.project.clip(drag.clip) {
                self.status = format!("moved clip to {} · {}", fmt_time(c.start), fmt_time(c.dur));
            }
        }
    }

    fn timeline_scroll(&mut self, ev: &ScrollEvent) {
        let (dx, dy) = match ev.delta {
            ScrollDelta::Pixels(p) => (p.x.as_f32() as f64, p.y.as_f32() as f64),
            ScrollDelta::Lines(p) => (p.x as f64 * 28.0, p.y as f64 * 28.0),
        };
        let delta = if dx.abs() > 0.01 { -dx } else { -dy };
        self.view_start = (self.view_start + delta / self.zoom as f64).max(0.0);
    }

    fn can_play_keyboard(&self) -> bool {
        self.project
            .active_track()
            .map(|t| t.instrument().is_some())
            .unwrap_or(false)
    }

    fn snap_timeline(&self) -> TimelineSnap {
        TimelineSnap {
            project: self.project.clone(),
            takes: self.takes.clone(),
            peaks: self.peaks.clone(),
            selected: self.selected,
            playhead: self.playhead,
            zoom: self.zoom,
            view_start: self.view_start,
            state: self.engine_state(),
        }
    }
}

fn normalize_project(p: &mut Project) {
    if p.tracks.is_empty() {
        *p = Project::default();
        return;
    }
    if p.active.map(|id| p.track(id).is_none()).unwrap_or(true) {
        p.active = p.tracks.first().map(|t| t.id);
    }
    if p.armed.map(|id| p.track(id).is_none()).unwrap_or(false) {
        p.armed = None;
    }
    for t in &mut p.tracks {
        t.transpose = t.transpose.clamp(-12, 12);
    }
    p.scale_root %= 12;
}

fn same_clip_kind(a: &ClipKind, b: &ClipKind) -> bool {
    match (a, b) {
        (
            ClipKind::Audio {
                take: ta,
                src_start: sa,
                reversed: ra,
            },
            ClipKind::Audio {
                take: tb,
                src_start: sb,
                reversed: rb,
            },
        ) => ta == tb && sa == sb && ra == rb,
        (ClipKind::Instrument { notes: na }, ClipKind::Instrument { notes: nb }) => {
            na.len() == nb.len()
                && na.iter().zip(nb).all(|(x, y)| {
                    x.pitch == y.pitch && x.start == y.start && x.len == y.len
                })
        }
        _ => false,
    }
}

fn compute_peaks(samples: &[f32]) -> Vec<f32> {
    samples
        .chunks(PEAK_BUCKET)
        .map(|chunk| chunk.iter().fold(0.0f32, |a, x| a.max(x.abs())))
        .collect()
}

fn fmt_time(frames: u64) -> String {
    let secs = frames as f64 / SR as f64;
    let mins = (secs / 60.0) as u64;
    let s = secs - mins as f64 * 60.0;
    format!("{mins:02}:{s:04.1}")
}

fn transpose_label(semitones: i32) -> String {
    let s = semitones.clamp(-12, 12);
    if s == 0 {
        "0 semitones".to_string()
    } else if s.abs() == 12 {
        format!("{s:+} semitones · octave")
    } else {
        format!("{s:+} semitones · C→{}", ROOT_NAMES[s.rem_euclid(12) as usize])
    }
}

fn nice_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        if let Ok(rest) = path.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rest.display())
            };
        }
    }
    path.display().to_string()
}

// --------------------------------------------------------------- UI helpers

fn paint_quad_solid(
    window: &mut Window,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    fill: u32,
    alpha: f32,
    border: u32,
    border_w: f32,
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    window.paint_quad(gpui::quad(
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(w), px(h)),
        },
        px(0.0),
        rgb(fill).alpha(alpha),
        px(border_w),
        rgb(border),
        BorderStyle::default(),
    ));
}

fn button<L: Into<SharedString>, F: Fn(&mut DawApp, &mut Context<DawApp>) + 'static>(
    id: (&'static str, usize),
    label: L,
    active: bool,
    enabled: bool,
    cx: &mut Context<DawApp>,
    action: F,
) -> impl IntoElement + use<L, F> {
    let fg = if !enabled {
        BORDER()
    } else if active {
        FG()
    } else {
        MUTED()
    };
    let mut el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(22.0))
        .px(px(6.0))
        .border_1()
        .border_color(rgb(if active { ACCENT() } else { BORDER() }))
        .bg(rgb(if active { HOVER() } else { BG() }))
        .text_color(rgb(fg))
        .text_size(px(10.0))
        .child(label.into());
    if enabled {
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER())))
            .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                action(this, cx);
                cx.notify();
            }));
    }
    el
}

fn slider(
    id: (&'static str, usize),
    label: &'static str,
    value: f32,
    target: SliderTarget,
    cx: &mut Context<DawApp>,
) -> impl IntoElement + use<> {
    let v = value.clamp(0.0, 1.0);
    let origin: Rc<Cell<Point<Pixels>>> = Rc::new(Cell::new(Point::default()));
    let width: Rc<Cell<f32>> = Rc::new(Cell::new(100.0));
    let o1 = origin.clone();
    let w1 = width.clone();
    let o2 = origin.clone();
    let w2 = width.clone();
    let o3 = origin.clone();
    let w3 = width.clone();
    let canvas_el = canvas(
        move |bounds: Bounds<Pixels>, _window, _cx| {
            o1.set(bounds.origin);
            w1.set(bounds.size.width.as_f32());
        },
        move |bounds: Bounds<Pixels>, _state, window, _cx| {
            let x = bounds.origin.x.as_f32();
            let y = bounds.origin.y.as_f32() + 3.0;
            let w = bounds.size.width.as_f32();
            paint_quad_solid(window, x, y, w, 8.0, ROW(), 1.0, BORDER(), 1.0);
            paint_quad_solid(window, x + 1.0, y + 1.0, (w - 2.0).max(0.0) * v, 6.0, ACCENT(), 1.0, ACCENT(), 0.0);
        },
    )
    .size(px(10.0))
    .w_full();
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .justify_between()
                .w_full()
                .text_size(px(9.5))
                .text_color(rgb(MUTED()))
                .child(label)
                .child(format!("{:.0}", v * 100.0)),
        )
        .child(
            div()
                .w_full()
                .h(px(14.0))
                .cursor_pointer()
                .child(canvas_el)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        let x = (ev.position.x.as_f32() - o2.get().x.as_f32()) / w2.get().max(1.0);
                        this.set_slider(target, x);
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let x = (ev.position.x.as_f32() - o3.get().x.as_f32()) / w3.get().max(1.0);
                        this.set_slider(target, x);
                        cx.notify();
                    }
                })),
        )
}

fn pan_label(pan: f32) -> String {
    let p = pan.clamp(-1.0, 1.0);
    if p.abs() < 0.005 {
        "center".to_string()
    } else if p < 0.0 {
        format!("L {:.0}", -p * 100.0)
    } else {
        format!("R {:.0}", p * 100.0)
    }
}

/// Horizontal pan control: -1 = hard left, 0 = centre, +1 = hard right.
fn pan_slider(
    id: (&'static str, usize),
    track: TrackId,
    pan: f32,
    cx: &mut Context<DawApp>,
) -> impl IntoElement + use<> {
    let v = ((pan.clamp(-1.0, 1.0) + 1.0) * 0.5).clamp(0.0, 1.0);
    let origin: Rc<Cell<Point<Pixels>>> = Rc::new(Cell::new(Point::default()));
    let width: Rc<Cell<f32>> = Rc::new(Cell::new(100.0));
    let o1 = origin.clone();
    let w1 = width.clone();
    let o2 = origin.clone();
    let w2 = width.clone();
    let o3 = origin;
    let w3 = width;
    let canvas_el = canvas(
        move |bounds: Bounds<Pixels>, _window, _cx| {
            o1.set(bounds.origin);
            w1.set(bounds.size.width.as_f32());
        },
        move |bounds: Bounds<Pixels>, _state, window, _cx| {
            let x = bounds.origin.x.as_f32();
            let y = bounds.origin.y.as_f32() + 3.0;
            let w = bounds.size.width.as_f32();
            paint_quad_solid(window, x, y, w, 8.0, ROW(), 1.0, BORDER(), 1.0);
            let inner_x = x + 1.0;
            let inner_w = (w - 2.0).max(0.0);
            let center = inner_x + inner_w * 0.5;
            let pos_x = inner_x + inner_w * v;
            if pos_x >= center {
                paint_quad_solid(window, center, y + 1.0, pos_x - center, 6.0, ACCENT(), 1.0, ACCENT(), 0.0);
            } else {
                paint_quad_solid(window, pos_x, y + 1.0, center - pos_x, 6.0, ACCENT(), 1.0, ACCENT(), 0.0);
            }
            paint_quad_solid(window, center - 0.5, y, 1.0, 8.0, MUTED(), 0.8, MUTED(), 0.0);
            paint_quad_solid(window, pos_x - 1.0, y - 1.0, 3.0, 10.0, FG(), 1.0, FG(), 0.0);
        },
    )
    .size(px(10.0))
    .w_full();
    div()
        .id(id)
        .w_full()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .justify_between()
                .w_full()
                .text_size(px(9.5))
                .text_color(rgb(MUTED()))
                .child("pan")
                .child(pan_label(pan)),
        )
        .child(
            div()
                .w_full()
                .h(px(14.0))
                .cursor_pointer()
                .child(canvas_el)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        let x = (ev.position.x.as_f32() - o2.get().x.as_f32()) / w2.get().max(1.0);
                        this.set_slider(SliderTarget::Pan(track), x.clamp(0.0, 1.0));
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        let x = (ev.position.x.as_f32() - o3.get().x.as_f32()) / w3.get().max(1.0);
                        this.set_slider(SliderTarget::Pan(track), x.clamp(0.0, 1.0));
                        cx.notify();
                    }
                })),
        )
}

fn section_title(text: &'static str) -> impl IntoElement {
    div()
        .text_size(px(10.0))
        .font_weight(FontWeight::BOLD)
        .text_color(rgb(ACCENT()))
        .child(text)
}

fn pill_badge(text: &'static str) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .h(px(28.0))
        .px(px(14.0))
        .rounded(px(14.0))
        .bg(rgb(0x24272a))
        .border_1()
        .border_color(rgb(0x514c46))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(rgb(FG()))
                .child(text),
        )
        .child(
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    paint_chevrons(window, bounds);
                },
            )
            .w(px(10.0))
            .h(px(14.0)),
        )
}

fn paint_chevrons(window: &mut Window, bounds: Bounds<Pixels>) {
    let x = bounds.origin.x.as_f32();
    let y = bounds.origin.y.as_f32();
    let mut up = PathBuilder::stroke(px(1.25));
    up.move_to(point(px(x + 0.5), px(y + 4.0)));
    up.line_to(point(px(x + 5.5), px(y)));
    up.line_to(point(px(x + 10.5), px(y + 4.0)));
    if let Ok(path) = up.build() {
        window.paint_path(path, rgb(MUTED()));
    }
    let mut down = PathBuilder::stroke(px(1.25));
    down.move_to(point(px(x + 0.5), px(y + 10.0)));
    down.line_to(point(px(x + 5.5), px(y + 14.0)));
    down.line_to(point(px(x + 10.5), px(y + 10.0)));
    if let Ok(path) = down.build() {
        window.paint_path(path, rgb(MUTED()));
    }
}

fn paint_circle(window: &mut Window, cx: f32, cy: f32, radius: f32, alpha: f32) {
    if radius <= 0.5 || alpha <= 0.001 {
        return;
    }
    let mut b = PathBuilder::stroke(px(1.0));
    let steps = 56;
    for i in 0..steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let p = point(px(cx + radius * a.cos()), px(cy + radius * a.sin()));
        if i == 0 {
            b.move_to(p);
        } else {
            b.line_to(p);
        }
    }
    b.close();
    if let Ok(path) = b.build() {
        window.paint_path(path, rgb(MUTED()).alpha(alpha));
    }
}

/// Distortion display: jagged sine whose amplitude/ripple tracks drive, tone,
/// mix, volume and fuzz/wall saturation.
fn paint_distortion_visual(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    drive: f32,
    tone: f32,
    mix: f32,
    level: f32,
    fuzz: f32,
    on: bool,
) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let center = oy + h * 0.5;
    paint_quad_solid(window, ox, oy, w, h, PLUGIN_BG(), 1.0, PLUGIN_BG(), 0.0);
    paint_quad_solid(window, ox, center, w, 1.0, PLUGIN_DIM(), 0.35, PLUGIN_DIM(), 0.0);
    let amp = (10.0 + 14.0 * drive + 4.0 * fuzz) * (0.50 + 0.60 * level);
    let jag_amp = 2.0 + 4.0 * tone + 5.0 * mix + 5.0 * fuzz;
    let mut b = PathBuilder::stroke(px(1.35));
    let steps = 180;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = ox + 4.0 + (w - 8.0) * t;
        let phase = t * std::f32::consts::TAU * 2.1;
        let base = phase.sin();
        let jag = ((phase * 10.5) + 0.4).sin() * (0.22 + 0.78 * drive);
        let square = base.tanh() * (0.4 + 1.4 * fuzz) - base * 1.4 * fuzz;
        let y = center - (base * (1.0 - fuzz) + square * fuzz) * amp + jag * jag_amp;
        if i == 0 {
            b.move_to(point(px(x), px(y)));
        } else {
            b.line_to(point(px(x), px(y)));
        }
    }
    if let Ok(path) = b.build() {
        let color = if on { rgb(FG()).alpha(0.92) } else { rgb(MUTED()).alpha(0.24) };
        window.paint_path(path, color);
    }
}

/// Modulation display: oscillating wave whose amplitude/speed track depth/rate.
fn paint_modulation_visual(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    mode: usize,
    rate: f32,
    depth: f32,
    mix: f32,
    on: bool,
) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let center = oy + h * 0.5;
    paint_quad_solid(window, ox, oy, w, h, PLUGIN_BG(), 1.0, PLUGIN_BG(), 0.0);
    paint_quad_solid(window, ox, center, w, 1.0, PLUGIN_DIM(), 0.35, PLUGIN_DIM(), 0.0);
    let cycles = 0.75 + rate * 2.75;
    let amp = (4.0 + depth * 22.0) * (0.65 + 0.35 * mix);
    let mut b = PathBuilder::stroke(px(1.35));
    let steps = 180;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = ox + 4.0 + (w - 8.0) * t;
        let phase = t * std::f32::consts::TAU * cycles;
        let y = if mode == 2 {
            // Tremolo: dotted amplitude envelope.
            let e = 0.5 + 0.5 * phase.sin();
            center - (e * 2.0 - 1.0) * amp
        } else {
            let wobble = if mode == 3 {
                0.15 * (phase * 5.7).sin()
            } else {
                0.0
            };
            center - (phase + wobble).sin() * amp
        };
        if i == 0 {
            b.move_to(point(px(x), px(y)));
        } else {
            b.line_to(point(px(x), px(y)));
        }
    }
    // A second faint wave gives chorus/tape modes visible stereo width.
    if mode == 0 || mode == 3 {
        let mut c = PathBuilder::stroke(px(1.0));
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = ox + 4.0 + (w - 8.0) * t;
            let phase = t * std::f32::consts::TAU * cycles + 1.1;
            let y = center - phase.sin() * amp * 0.65;
            if i == 0 {
                c.move_to(point(px(x), px(y)));
            } else {
                c.line_to(point(px(x), px(y)));
            }
        }
        if let Ok(path2) = c.build() {
            let color2 = if on { rgb(ACCENT()).alpha(0.55) } else { rgb(MUTED()).alpha(0.16) };
            window.paint_path(path2, color2);
        }
    }
    if let Ok(path) = b.build() {
        let color = if on { rgb(FG()).alpha(0.92) } else { rgb(MUTED()).alpha(0.24) };
        window.paint_path(path, color);
    }
}

/// Reverb display: concentric ripples that brighten/spread with Amount and Decay.
fn paint_reverb_visual(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    mix: f32,
    decay: f32,
    damping: f32,
    on: bool,
) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    paint_quad_solid(window, ox, oy, w, h, PLUGIN_BG(), 1.0, PLUGIN_BG(), 0.0);
    paint_quad_solid(window, ox, cy, w, 1.0, PLUGIN_DIM(), 0.35, PLUGIN_DIM(), 0.0);
    let lit = if on { 1.0 } else { 0.22 };
    let strength = 0.06 + 0.50 * mix;
    let breath = 0.55 + 0.45 * decay;
    let spread = 0.72 + 0.28 * (0.55 * mix + 0.45 * decay);
    let damping_k = 1.20 - 0.25 * damping;
    let max_r = (h * 0.5 - 4.0).min(36.0);
    for k in 0..5 {
        let radius = (8.0 + k as f32 * (max_r - 8.0) / 4.0) * spread;
        let alpha = lit * strength * breath * damping_k * (1.05 - 0.09 * k as f32);
        paint_circle(window, cx, cy, radius, alpha);
    }
    paint_circle(window, cx, cy, 4.0, (lit * (0.08 + 0.35 * mix)).min(0.9));
}

/// Vinyl display: groove rings with dust specks whose density follows crackle.
fn paint_vinyl_visual(window: &mut Window, bounds: Bounds<Pixels>, amount: f32, hiss: f32, tone: f32, on: bool) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let cx = ox + w * 0.5;
    let cy = oy + h * 0.5;
    paint_quad_solid(window, ox, oy, w, h, PLUGIN_BG(), 1.0, PLUGIN_BG(), 0.0);
    paint_quad_solid(window, ox, cy, w, 1.0, PLUGIN_DIM(), 0.35, PLUGIN_DIM(), 0.0);
    let lit = if on { 1.0 } else { 0.25 };
    // Grooves of the record.
    for (k, radius) in [33.0f32, 29.5, 26.0, 22.5, 19.0, 15.5, 12.0, 8.5].iter().enumerate() {
        let alpha = lit
            * (0.06 + 0.05 * k as f32 * 0.3 + 0.10 * (1.0 - amount) + 0.08 * hiss)
            * (0.65 + 0.35 * tone);
        paint_circle(window, cx, cy, *radius, alpha);
    }
    // Centre hole.
    paint_circle(window, cx, cy, 3.5, lit * 0.25);
    // Dust specks / crackle marks, deterministic positions.
    let specks = (10.0 + 46.0 * amount) as usize;
    for k in 0..specks {
        let a = k as f32 * 2.399_963;
        let rr = 10.0 + ((k * 37) % 23) as f32;
        let sx = cx + rr * a.cos();
        let sy = cy + rr * a.sin();
        paint_quad_solid(window, sx, sy, 1.4, 1.4, if on { FG() } else { MUTED() }, lit * (0.25 + 0.5 * amount), FG(), 0.0);
    }
}

/// Piano-roll grid for the MIDI editor modal: pitch rows, time lines, note bars.
fn paint_midi_roll(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    dur: u64,
    notes: &[Note],
    pitch_lo: i32,
    pitch_hi: i32,
    selected: Option<usize>,
) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    paint_quad_solid(window, ox, oy, w, h, PLUGIN_BG(), 1.0, PLUGIN_BG(), 0.0);
    let rows = (pitch_hi - pitch_lo + 1).max(1) as f32;
    let row_h = h / rows;
    for r in 0..rows as usize {
        let y = oy + r as f32 * row_h;
        let pitch = pitch_hi - r as i32;
        let fill = if pitch % 12 == 0 { 0x232527 } else if r % 2 == 0 { 0x1a1c1d } else { 0x151718 };
        paint_quad_solid(window, ox, y, w, row_h, fill, 1.0, fill, 0.0);
        paint_quad_solid(window, ox, y + row_h - 1.0, w, 1.0, BORDER(), 0.28, BORDER(), 0.0);
    }
    let dur_max = dur.max(1);
    let secs = dur_max as f32 / SR as f32;
    let px_per_sec = w / secs.max(0.01);
    let step = [0.05f32, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0]
        .iter()
        .copied()
        .find(|s| *s * px_per_sec >= 44.0)
        .unwrap_or(120.0);
    let mut t = 0.0f32;
    while t <= secs + 1e-4 {
        let x = ox + (t / secs) * w;
        paint_quad_solid(window, x, oy, 1.0, h, BORDER(), 0.30, BORDER(), 0.0);
        t += step;
    }
    let nh = (row_h - 2.0).max(2.5);
    for (idx, n) in notes.iter().enumerate() {
        let p = n.pitch as i32;
        if p < pitch_lo || p > pitch_hi {
            continue;
        }
        let x0 = ox + (n.start.min(dur_max) as f32 / dur_max as f32) * w;
        let x1 = ox + ((n.start + n.len).min(dur_max) as f32 / dur_max as f32) * w;
        let row = (pitch_hi - p) as f32;
        let y = oy + row * row_h + (row_h - nh).max(0.0) * 0.5;
        let sel = selected == Some(idx);
        if sel {
            paint_quad_solid(window, x0, y, (x1 - x0).max(3.0), nh, ACCENT(), 1.0, FG(), 2.0);
            paint_quad_solid(window, (x1 - 3.0).max(x0), y, 3.0, nh, FG(), 0.95, FG(), 0.0);
        } else {
            paint_quad_solid(window, x0, y, (x1 - x0).max(3.0), nh, ACCENT(), 0.55, ACCENT(), 1.0);
        }
    }
}

fn drag_field(
    id_key: usize,
    label: &'static str,
    value: String,
    target: SliderTarget,
    cx: &mut Context<DawApp>,
) -> impl IntoElement + use<> {
    div()
        .id(("vf", id_key))
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(1.0))
        .border_l_1()
        .border_color(rgb(PLUGIN_DIM()))
        .pl(px(8.0))
        .cursor_row_resize()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                this.begin_vdrag(target, ev.position.y.as_f32());
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
            this.drag_vertical(ev);
            cx.notify();
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                this.end_vdrag();
                cx.notify();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                this.end_vdrag();
                cx.notify();
            }),
        )
        .child(
            div()
                .text_size(px(8.5))
                .text_color(rgb(MUTED()))
                .child(label),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(rgb(FG()))
                .child(value),
        )
}

fn fx_toggle<F: Fn(&mut DawApp, &mut Context<DawApp>) + 'static>(
    id_key: usize,
    on: bool,
    cx: &mut Context<DawApp>,
    action: F,
) -> impl IntoElement + use<F> {
    let knob_margin = if on { 13.0 } else { 2.0 };
    div()
        .id(("fxt", id_key))
        .flex()
        .items_center()
        .w(px(30.0))
        .h(px(16.0))
        .rounded(px(8.0))
        .bg(rgb(if on { ACCENT() } else { HOVER() }))
        .border_1()
        .border_color(rgb(BORDER()))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
            action(this, cx);
            cx.notify();
        }))
        .child(
            div()
                .ml(px(knob_margin))
                .w(px(10.0))
                .h(px(10.0))
                .rounded(px(5.0))
                .bg(rgb(if on { FG() } else { MUTED() })),
        )
}

// ----------------------------------------------------------------- rendering

impl Render for DawApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp_h = window.viewport_size().height.as_f32();
        let vp_w = window.viewport_size().width.as_f32();
        let state = self.engine_state();
        let running = self.is_running();
        let recording = state == ST_RECORDING;
        let playing = state == ST_PLAYING;
        let can_edit = self.can_edit();
        let active_id = self.project.active_track_id();
        let tracks = self.project.tracks.clone();
        let clips = self.project.clips.clone();
        let selected = self.selected;
        let playhead = self.playhead;
        let zoom = self.zoom;
        let view_start = self.view_start;
        let has_undo = !self.undo.is_empty();
        let has_redo = !self.redo.is_empty();
        let has_sel = self.selected_clip().is_some();
        let sel_is_audio = self.selected_clip().map(|c| c.is_audio()).unwrap_or(false);
        let time_txt = fmt_time(playhead);
        let kb_enabled = self.can_play_keyboard() && self.audio.is_some();
        let held = self.held_pitches();
        let octave = self.piano_octave;
        let keyboard_mode = self.project.keyboard_mode;
        let scale_root = (self.project.scale_root % 12) as u8;
        let scale = self.project.scale;
        let smart_pitch_list = smart_key_pitches(octave, scale_root, scale, SMART_KEYS.len());
        let smart_label_list = smart_key_labels(scale_root, scale, SMART_KEYS.len());

        let mut theme_btns: Vec<gpui::AnyElement> = Vec::new();
        for theme in ThemeKind::ALL {
            theme_btns.push(
                button(
                    ("b", 60 + theme.index()),
                    theme.short_label(),
                    self.project.theme == theme,
                    true,
                    cx,
                    move |app, _cx| app.set_theme_kind(theme),
                )
                .into_any_element(),
            );
        }

        // ---- top row: title + transport + themes + master + export
        let mut top = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .h(px(42.0))
            .px(px(12.0))
            .bg(rgb(BG()))
            .border_b_1()
            .border_color(rgb(BORDER()))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(ACCENT()))
                    .mr(px(8.0))
                    .child("reckoner daw"),
            )
            .child(button(
                ("b", 1),
                "record",
                recording,
                self.audio.is_some() && !playing,
                cx,
                |app, _cx| app.record_toggle(),
            ))
            .child(button(
                ("b", 2),
                if playing { "pause" } else { "play" },
                playing,
                self.audio.is_some() && !recording,
                cx,
                |app, _cx| app.play_pause(),
            ))
            .child(button(
                ("b", 3),
                "stop",
                false,
                self.audio.is_some() && (running || state == ST_PAUSED),
                cx,
                |app, _cx| app.stop(),
            ))
            .child(
                div()
                    .ml(px(8.0))
                    .text_size(px(12.0))
                    .text_color(rgb(if recording { RED() } else { FG() }))
                    .child(time_txt),
            )
            .child(
                div()
                    .text_size(px(9.5))
                    .text_color(rgb(MUTED()))
                    .ml(px(2.0))
                    .child(match state {
                        ST_PLAYING => "playing",
                        ST_PAUSED => "paused",
                        ST_RECORDING => "recording",
                        _ => "stopped",
                    }),
            )
            .child(
                div()
                    .ml(px(6.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(3.0))
                    .children(theme_btns),
            )
            .child(div().flex_1())
            .child(
                div().w(px(120.0)).child(slider(
                    ("sld", 0),
                    "master",
                    self.project.master_gain,
                    SliderTarget::Master,
                    cx,
                )),
            )
            .child(button(
                ("b", 4),
                "export wav",
                false,
                self.project.end_frame() > 0,
                cx,
                |app, _cx| app.open_export_options(),
            ));
        let _ = &mut top;

        // ---- second row: edit tools + zoom + track adders
        let edit_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .h(px(34.0))
            .px(px(12.0))
            .bg(rgb(BG()))
            .border_b_1()
            .border_color(rgb(BORDER()))
            .child(button(
                ("b", 10),
                "split",
                false,
                can_edit && has_sel,
                cx,
                |app, _cx| app.split(),
            ))
            .child(button(
                ("b", 11),
                "cut",
                false,
                can_edit && has_sel,
                cx,
                |app, _cx| app.cut(),
            ))
            .child(button(
                ("b", 12),
                "copy",
                false,
                has_sel,
                cx,
                |app, _cx| app.copy(),
            ))
            .child(button(
                ("b", 13),
                "paste",
                false,
                can_edit && self.clipboard.is_some(),
                cx,
                |app, _cx| app.paste(),
            ))
            .child(button(
                ("b", 14),
                "reverse",
                sel_is_audio,
                can_edit && sel_is_audio,
                cx,
                |app, _cx| app.reverse(),
            ))
            .child(button(
                ("b", 15),
                "delete",
                false,
                can_edit && has_sel,
                cx,
                |app, _cx| app.delete(),
            ))
            .child(button(
                ("b", 25),
                "midi editor",
                false,
                can_edit,
                cx,
                |app, _cx| app.open_midi_editor(),
            ))
            .child(div().w(px(8.0)))
            .child(button(
                ("b", 16),
                "undo",
                false,
                can_edit && has_undo,
                cx,
                |app, _cx| app.undo(),
            ))
            .child(button(
                ("b", 17),
                "redo",
                false,
                can_edit && has_redo,
                cx,
                |app, _cx| app.redo(),
            ))
            .child(div().w(px(8.0)))
            .child(button(("b", 18), "zoom -", false, true, cx, |app, _cx| app.zoom_by(0.8)))
            .child(button(("b", 19), "zoom +", false, true, cx, |app, _cx| app.zoom_by(1.25)))
            .child(div().w(px(8.0)))
            .child(button(
                ("b", 22),
                "+ audio",
                false,
                can_edit,
                cx,
                |app, _cx| app.add_track(TrackKind::Audio),
            ))
            .child(button(
                ("b", 23),
                "+ instrument",
                false,
                can_edit,
                cx,
                |app, _cx| app.add_track(TrackKind::Instrument(InstrumentKind::Keys)),
            ))
            .child(button(
                ("b", 24),
                "import",
                false,
                can_edit,
                cx,
                |app, _cx| app.open_import_options(),
            ));

        // ---- track rail
        let mut rail_children: Vec<gpui::AnyElement> = Vec::new();
        rail_children.push(
            div()
                .h(px(RULER_H))
                .px(px(10.0))
                .flex()
                .items_center()
                .text_size(px(9.5))
                .text_color(rgb(MUTED()))
                .border_b_1()
                .border_color(rgb(BORDER()))
                .child("tracks")
                .into_any_element(),
        );
        for t in &tracks {
            let id = t.id;
            let active = active_id == Some(id);
            let armed = self.project.armed == Some(id);
            let kind_txt = match &t.kind {
                TrackKind::Audio => "audio · mic".to_string(),
                TrackKind::Instrument(k) => format!("instrument · {}", k.label()),
            };
            let mut head = div()
                .id(("track", id as usize))
                .relative()
                .h(px(TRACK_H))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .px(px(10.0))
                .py(px(6.0))
                .bg(rgb(if active { HOVER() } else { BG() }))
                .border_b_1()
                .border_color(rgb(BORDER()))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, _window, cx| {
                        this.select_track(id);
                        cx.notify();
                    }),
                );
            if active {
                head = head.border_l_2().border_color(rgb(ACCENT()));
            }
            head = head
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(if active { FG() } else { MUTED() }))
                                .child(t.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(9.0))
                                .text_color(rgb(MUTED()))
                                .child(format!("{:.0}%", t.gain * 100.0)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .text_color(rgb(MUTED()))
                        .child(kind_txt),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .mt(px(1.0))
                        .child(
                            div()
                                .id(("armbtn", id as usize))
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(18.0))
                                .px(px(6.0))
                                .border_1()
                                .border_color(rgb(if armed { RED() } else { BORDER() }))
                                .bg(rgb(if armed { HOVER() } else { ROW() }))
                                .text_size(px(9.0))
                                .text_color(rgb(if armed { RED() } else { MUTED() }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(HOVER())))
                                .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                                    this.toggle_arm(id);
                                    cx.notify();
                                }))
                                .child(if armed { "armed ●" } else { "arm" }),
                        )
                        .child(
                            div()
                                .id(("mutebtn", id as usize))
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(18.0))
                                .px(px(6.0))
                                .border_1()
                                .border_color(rgb(if t.muted { BORDER() } else { BORDER() }))
                                .bg(rgb(if t.muted { HOVER() } else { ROW() }))
                                .text_size(px(9.0))
                                .text_color(rgb(if t.muted { FG() } else { MUTED() }))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(HOVER())))
                                .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                                    this.toggle_mute(id);
                                    cx.notify();
                                }))
                                .child(if t.muted { "muted" } else { "mute" }),
                        )
                        .when(t.is_audio(), |d| {
                            d.child(
                                div()
                                    .id(("monbtn", id as usize))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(18.0))
                                    .px(px(6.0))
                                    .border_1()
                                    .border_color(rgb(BORDER()))
                                    .bg(rgb(if self.monitor { HOVER() } else { ROW() }))
                                    .text_size(px(9.0))
                                    .text_color(rgb(if self.monitor { FG() } else { MUTED() }))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(HOVER())))
                                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                                        this.toggle_monitor();
                                        cx.notify();
                                    }))
                                    .child(if self.monitor { "mon on" } else { "mon" }),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .id(("rmbtn", id as usize))
                                .flex()
                                .items_center()
                                .justify_center()
                                .h(px(18.0))
                                .px(px(5.0))
                                .border_1()
                                .border_color(rgb(BORDER()))
                                .bg(rgb(ROW()))
                                .text_size(px(9.0))
                                .text_color(rgb(MUTED()))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(HOVER())))
                                .on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                                    this.delete_track(id);
                                    cx.notify();
                                }))
                                .child("x"),
                        ),
                );
            rail_children.push(head.into_any_element());
        }
        let rail = div()
            .relative()
            .flex()
            .flex_col()
            .w(px(RAIL_W))
            .flex_none()
            .border_r_1()
            .border_color(rgb(BORDER()))
            .children(rail_children);

        // ---- timeline canvas
        let snap = self.snap_timeline();
        let tl_h = (vp_h - 42.0 - 34.0 - KEYBOARD_H - 20.0)
            .max(RULER_H + tracks.len() as f32 * TRACK_H)
            .max(300.0);
        let origin_cell = self.tl_origin.clone();
        let size_cell = self.tl_size.clone();
        let canvas_el = canvas(
            {
                let origin_cell = origin_cell.clone();
                let size_cell = size_cell.clone();
                move |bounds: Bounds<Pixels>, _window, _cx| {
                    origin_cell.set(bounds.origin);
                    size_cell.set((bounds.size.width.as_f32(), bounds.size.height.as_f32()));
                }
            },
            move |bounds: Bounds<Pixels>, _state, window, _cx| {
                paint_timeline(window, bounds, &snap);
            },
        )
        .size_full();

        // overlay labels (absolutely positioned, clipped by the timeline wrapper)
        let tl_w = self.tl_size.get().0;
        let mut labels: Vec<gpui::Div> = Vec::new();
        // ruler ticks
        let step = tick_step(self.zoom);
        let first = (view_start / step).floor() * step;
        let max_t = view_start + tl_w as f64 / zoom as f64 + step;
        let mut sec = first.max(0.0);
        while sec <= max_t {
            let x = ((sec - view_start) * zoom as f64) as f32;
            if x >= 0.0 && x <= tl_w {
                labels.push(
                    div()
                        .absolute()
                        .left(px(x + 4.0))
                        .top(px(5.0))
                        .text_size(px(9.0))
                        .text_color(rgb(MUTED()))
                        .child(fmt_ruler(sec)),
                );
            }
            sec += step;
        }
        // clip labels
        for c in &clips {
            let Some(lane) = tracks.iter().position(|t| t.id == c.track) else { continue };
            let x0 = ((c.start as f64 / SR as f64 - view_start) * zoom as f64) as f32;
            let x1 = ((c.end() as f64 / SR as f64 - view_start) * zoom as f64) as f32;
            if x1 < 0.0 || x0 > tl_w + 20.0 {
                continue;
            }
            let y = RULER_H + lane as f32 * TRACK_H + 7.0;
            let name = tracks[lane].name.clone();
            let suffix = match &c.kind {
                ClipKind::Audio { reversed, .. } => {
                    if *reversed { format!("{name} · rev") } else { name }
                }
                ClipKind::Instrument { notes } => format!("{name} · {} notes", notes.len()),
            };
            labels.push(
                div()
                    .absolute()
                    .left(px((x0 + 6.0).max(4.0)))
                    .top(px(y + 3.0))
                    .text_size(px(9.0))
                    .text_color(rgb(if selected == Some(c.id) { FG() } else { MUTED() }))
                    .child(suffix),
            );
        }
        let ph_x = ((playhead as f64 / SR as f64) - view_start) as f32 * zoom;
        let ph_visible = state != ST_RECORDING && ph_x >= -2.0 && ph_x <= tl_w + 2.0;
        let ph_handle = div()
            .id("playhead_grab")
            .occlude()
            .absolute()
            .left(px(ph_x - 6.0))
            .top(px(0.0))
            .w(px(12.0))
            .h(px(tl_h))
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    this.playhead_down(ev);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.playhead_move(ev);
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.timeline_drag_end();
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.timeline_drag_end();
                    cx.notify();
                }),
            );
        let timeline = div()
            .id("timeline")
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(tl_h))
            .overflow_hidden()
            .bg(rgb(BG()))
            .cursor_crosshair()
            .child(canvas_el)
            .children(labels)
            .when(ph_visible, |d| d.child(ph_handle))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    this.timeline_mouse_down(ev);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                if this.drag.is_some() || this.playhead_drag {
                    this.timeline_mouse_move(ev);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.timeline_drag_end();
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseUpEvent, _window, cx| {
                    this.timeline_drag_end();
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _window, cx| {
                this.timeline_scroll(ev);
                cx.notify();
            }));

        // ---- inspector
        let mut insp_children: Vec<gpui::Div> = Vec::new();
        if let Some(t) = self.project.active_track().cloned() {
            let tid = t.id;
            insp_children.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(5.0))
                    .h(px(22.0))
                    .child(section_title("track"))
                    .child(div().flex_1())
                    .child(button(
                        ("ren_t", tid as usize),
                        "rename",
                        false,
                        can_edit,
                        cx,
                        move |app, _cx| app.begin_rename(tid),
                    ))
                    .child(button(
                        ("dup_t", tid as usize),
                        "duplicate",
                        false,
                        can_edit,
                        cx,
                        move |app, _cx| app.duplicate_track(tid),
                    ))
                    .child(button(
                        ("dbl_t", tid as usize),
                        "double",
                        false,
                        can_edit,
                        cx,
                        move |app, _cx| app.double_track(tid),
                    )),
            );
            insp_children.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(FG()))
                            .child(t.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(9.0))
                            .text_color(rgb(MUTED()))
                            .child(match &t.kind {
                                TrackKind::Audio => "audio · mic".to_string(),
                                TrackKind::Instrument(k) => format!("instrument · {}", k.label()),
                            }),
                    ),
            );
            if t.double.active() {
                insp_children.push(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .w_full()
                        .child(
                            div()
                                .text_size(px(9.0))
                                .text_color(rgb(ACCENT()))
                                .child(format!(
                                    "double-tracked · {:.0} ms · {:+.0} ct",
                                    t.double.delay_ms, t.double.detune_cents
                                )),
                        )
                        .child(div().flex_1())
                        .child(button(
                            ("clr_dt", tid as usize),
                            "clear",
                            false,
                            can_edit,
                            cx,
                            move |app, _cx| app.clear_double(tid),
                        )),
                );
            }
            // whole-track transposition: instrument notes shift, audio is pitch-shifted
            let tr = t.transpose.clamp(-12, 12);
            insp_children.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .w_full()
                    .h(px(16.0))
                    .child(
                        div()
                            .text_size(px(9.5))
                            .text_color(rgb(MUTED()))
                            .child("transpose"),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(10.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(if tr == 0 { MUTED() } else { ACCENT() }))
                            .child(transpose_label(tr)),
                    ),
            );
            let mut tr_btns: Vec<gpui::AnyElement> = Vec::new();
            for (i, (label, delta, absolute)) in [
                ("-12", -12, false),
                ("-1", -1, false),
                ("0", 0, true),
                ("+1", 1, false),
                ("+12", 12, false),
            ]
            .into_iter()
            .enumerate()
            {
                let target = if absolute {
                    0
                } else {
                    (tr + delta).clamp(-12, 12)
                };
                let enabled = can_edit && target != tr;
                let active = absolute && tr == 0;
                let mut b = div()
                    .id(("trbtn", (tid as usize) * 8 + i))
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(px(19.0))
                    .px(px(2.0))
                    .border_1()
                    .border_color(rgb(if active { ACCENT() } else { BORDER() }))
                    .bg(rgb(if active { HOVER() } else { ROW() }))
                    .text_size(px(9.5))
                    .text_color(rgb(if active {
                        FG()
                    } else if !enabled {
                        BORDER()
                    } else {
                        MUTED()
                    }))
                    .child(label);
                if enabled {
                    b = b.cursor_pointer().hover(|s| s.bg(rgb(HOVER()))).on_click(cx.listener(
                        move |this, _ev: &ClickEvent, _window, cx| {
                            this.set_transpose(tid, target);
                            cx.notify();
                        },
                    ));
                }
                tr_btns.push(b.into_any_element());
            }
            insp_children.push(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(3.0))
                    .w_full()
                    .children(tr_btns),
            );
            if let TrackKind::Instrument(kind) = t.kind {
                let mut inst_btns: Vec<gpui::AnyElement> = Vec::new();
                for (i, k) in InstrumentKind::ALL.iter().enumerate() {
                    let k = *k;
                    let sel = k == kind;
                    let mut b = div()
                        .id(("instbtn", i))
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(19.0))
                        .px(px(4.0))
                        .border_1()
                        .border_color(rgb(if sel { ACCENT() } else { BORDER() }))
                        .bg(rgb(if sel { HOVER() } else { ROW() }))
                        .text_size(px(8.5))
                        .text_color(rgb(if sel { FG() } else { MUTED() }))
                        .child(k.label());
                    if can_edit {
                        b = b.cursor_pointer().hover(|s| s.bg(rgb(HOVER()))).on_click(cx.listener(move |this, _ev: &ClickEvent, _window, cx| {
                            this.switch_instrument(tid, k);
                            cx.notify();
                        }));
                    }
                    inst_btns.push(b.into_any_element());
                }
                insp_children.push(div().flex().flex_row().gap(px(2.0)).children(inst_btns));
                let labels = kind.param_labels();
                for (i, label) in labels.iter().enumerate() {
                    insp_children.push(
                        div().w_full().child(slider(
                            ("sldinst", (tid as usize) * 4 + i),
                            label,
                            t.params[i],
                            SliderTarget::Inst(tid, i),
                            cx,
                        )),
                    );
                }
            } else {
                insp_children.push(
                    div()
                        .text_size(px(9.5))
                        .text_color(rgb(MUTED()))
                        .child(if self.audio.as_ref().map(|a| a.input_ok).unwrap_or(false) {
                            "audio · default mic/line input · 48 kHz"
                        } else {
                            "audio · no input device found"
                        }),
                );
            }
            insp_children.push(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(10.0))
                    .w_full()
                    .child(
                        div().flex_1().min_w_0().child(slider(
                            ("sldgain", tid as usize),
                            "gain",
                            t.gain,
                            SliderTarget::Gain(tid),
                            cx,
                        )),
                    )
                    .child(
                        div().flex_1().min_w_0().child(pan_slider(
                            ("sldpan", tid as usize),
                            tid,
                            t.pan,
                            cx,
                        )),
                    ),
            );

            // graphic eq plugin card (7 vertical bands + level knob)
            let eq = t.eq.clone();
            let eq_on = !eq.bypass;
            let eq_header = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(fx_toggle((tid as usize) * 16 + 4, eq_on, cx, move |app, _cx| {
                    app.toggle_eq(tid)
                }))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if eq_on { FG() } else { MUTED() }))
                        .child("graphic eq"),
                )
                .child(div().flex_1())
                .child(button(
                    ("rst_eq", tid as usize),
                    "reset",
                    false,
                    true,
                    cx,
                    move |app, _cx| app.reset_eq(tid),
                ))
                .child(
                    div()
                        .text_size(px(8.5))
                        .text_color(rgb(MUTED()))
                        .child(if eq_on { "on" } else { "bypass" }),
                );
            let mut band_cols: Vec<gpui::AnyElement> = Vec::new();
            for i in 0..7 {
                let g = eq.bands[i].clamp(-15.0, 15.0);
                let v = ((g + 15.0) / 30.0).clamp(0.0, 1.0);
                let handle_top = (1.0 - v) * (64.0 - 11.0);
                let col = div()
                    .id(("eqb", (tid as usize) * 8 + i))
                    .occlude()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.0))
                    .cursor_row_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                            this.begin_vdrag(SliderTarget::EqBand(tid, i), ev.position.y.as_f32());
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                        this.drag_vertical(ev);
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                            this.end_vdrag();
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                            this.end_vdrag();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(64.0))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .relative()
                                    .w(px(7.0))
                                    .h_full()
                                    .rounded(px(4.0))
                                    .bg(rgb(0x0c0d0e))
                                    .border_1()
                                    .border_color(rgb(PLUGIN_DIM()))
                                    .child(
                                        div()
                                            .absolute()
                                            .left(px(-6.5))
                                            .top(px(handle_top))
                                            .w(px(20.0))
                                            .h(px(11.0))
                                            .rounded(px(3.0))
                                            .bg(rgb(0x2c2f31))
                                            .border_1()
                                            .border_color(rgb(if eq_on { 0x6a645d } else { PLUGIN_DIM() }))
                                            .child(
                                                div()
                                                    .absolute()
                                                    .left(px(5.0))
                                                    .top(px(4.0))
                                                    .w(px(8.0))
                                                    .h(px(2.0))
                                                    .bg(rgb(if eq_on { FG() } else { MUTED() })),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h(px(11.0))
                            .flex()
                            .items_center()
                            .text_size(px(8.5))
                            .text_color(rgb(MUTED()))
                            .child(EQ_LABELS[i]),
                    );
                band_cols.push(col.into_any_element());
            }
            let eq_sliders = div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(1.0))
                .w_full()
                .child(
                    div()
                        .w(px(22.0))
                        .h(px(64.0))
                        .flex()
                        .flex_col()
                        .justify_between()
                        .items_end()
                        .pr(px(3.0))
                        .text_size(px(7.5))
                        .text_color(rgb(MUTED()))
                        .child("+15")
                        .child("0")
                        .child("-15"),
                )
                .children(band_cols);
            let eq_level = div().w_full().flex().justify_center().child(
                div()
                    .id(("eq_lvl", tid as usize))
                    .occlude()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(3.0))
                    .cursor_row_resize()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                            this.begin_vdrag(SliderTarget::EqLevel(tid), ev.position.y.as_f32());
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                        this.drag_vertical(ev);
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                            this.end_vdrag();
                            cx.notify();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                            this.end_vdrag();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(30.0))
                            .h(px(30.0))
                            .rounded(px(15.0))
                            .bg(rgb(FG()))
                            .border_1()
                            .border_color(rgb(if eq_on { FG() } else { MUTED() }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(div().w(px(4.0)).h(px(4.0)).rounded(px(2.0)).bg(rgb(BG()))),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(MUTED()))
                            .child(format!("level  {:+.1} dB", eq.level)),
                    ),
            );
            insp_children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .bg(rgb(PLUGIN_BG()))
                    .border_1()
                    .border_color(rgb(if eq_on { BORDER() } else { PLUGIN_DIM() }))
                    .overflow_hidden()
                    .child(eq_header)
                    .child(eq_sliders)
                    .child(eq_level),
            );

            // distortion plugin card
            let d = t.distortion.clone();
            let d_on = !d.bypass;
            let dist_header = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(fx_toggle((tid as usize) * 16, d_on, cx, move |app, _cx| {
                    app.toggle_distortion(tid)
                }))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if d_on { FG() } else { MUTED() }))
                        .child("distortion"),
                )
                .child(div().flex_1())
                .child(button(
                    ("rst_d", tid as usize),
                    "reset",
                    false,
                    true,
                    cx,
                    move |app, _cx| app.reset_distortion(tid),
                ))
                .child(
                    div()
                        .text_size(px(8.5))
                        .text_color(rgb(MUTED()))
                        .child(if d_on { "on" } else { "bypass" }),
                );
            let (d_drive, d_tone, d_mix, d_level, d_fuzz) =
                (d.drive, d.tone, d.mix, d.level, d.fuzz);
            let dist_area = div()
                .id(("fx_area_d", tid as usize))
                .relative()
                .w_full()
                .h(px(74.0))
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                        this.begin_vdrag(SliderTarget::Dist(tid, 0), ev.position.y.as_f32());
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                    this.drag_vertical(ev);
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .child(
                    div().absolute().size_full().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                paint_distortion_visual(
                                    window, bounds, d_drive, d_tone, d_mix, d_level, d_fuzz, d_on,
                                );
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(30.0))
                        .text_size(px(11.0))
                        .text_color(rgb(if d_on { FG() } else { MUTED() }))
                        .child(format!("{:.1}", d.drive * 10.0)),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pill_badge("Drive")),
                );
            let dist_fields = div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .w_full()
                .child(drag_field(
                    (tid as usize) * 16,
                    "Tone",
                    format!(
                        "{:.0} Hz",
                        250.0 * (16_000.0f32 / 250.0).powf(d.tone)
                    ),
                    SliderTarget::Dist(tid, 1),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 1,
                    "Volume",
                    format!("{:.1}", d.level * 10.0),
                    SliderTarget::Dist(tid, 3),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 2,
                    "Mix",
                    format!("{:.0} %", d.mix * 100.0),
                    SliderTarget::Dist(tid, 2),
                    cx,
                ));
            let dist_fuzz_row = div().flex().flex_row().w_full().child(drag_field(
                (tid as usize) * 16 + 3,
                "Fuzz / wall",
                format!("{:.0} %", d.fuzz * 100.0),
                SliderTarget::Dist(tid, 4),
                cx,
            ));
            insp_children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .bg(rgb(PLUGIN_BG()))
                    .border_1()
                    .border_color(rgb(if d_on { BORDER() } else { PLUGIN_DIM() }))
                    .overflow_hidden()
                    .child(dist_header)
                    .child(dist_area)
                    .child(dist_fields)
                    .child(dist_fuzz_row),
            );

            // modulation plugin card: chorus / vibrato / tremolo / tape wobble
            let md = t.modulation.clone();
            let m_on = !md.bypass;
            let mod_header = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(fx_toggle((tid as usize) * 16 + 2, m_on, cx, move |app, _cx| {
                    app.toggle_mod(tid)
                }))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if m_on { FG() } else { MUTED() }))
                        .child("modulation"),
                )
                .child(div().flex_1())
                .child(button(
                    ("rst_m", tid as usize),
                    "reset",
                    false,
                    true,
                    cx,
                    move |app, _cx| app.reset_mod(tid),
                ))
                .child(
                    div()
                        .text_size(px(8.5))
                        .text_color(rgb(MUTED()))
                        .child(if m_on { "on" } else { "bypass" }),
                );
            let mut mod_mode_btns: Vec<gpui::AnyElement> = Vec::new();
            for (mi, mode) in ModMode::ALL.iter().copied().enumerate() {
                let sel = md.mode == mode;
                let mut b = div()
                    .id(("modbtn", (tid as usize) * 4 + mi))
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(px(19.0))
                    .px(px(4.0))
                    .border_1()
                    .border_color(rgb(if sel { ACCENT() } else { BORDER() }))
                    .bg(rgb(if sel { HOVER() } else { ROW() }))
                    .text_size(px(8.5))
                    .text_color(rgb(if sel { FG() } else { MUTED() }))
                    .child(mode.label());
                if can_edit {
                    b = b.cursor_pointer().hover(|s| s.bg(rgb(HOVER()))).on_click(cx.listener(
                        move |this, _ev: &ClickEvent, _window, cx| {
                            this.set_mod_mode(tid, mode);
                            cx.notify();
                        },
                    ));
                }
                mod_mode_btns.push(b.into_any_element());
            }
            let mod_modes = div().flex().flex_row().gap(px(2.0)).w_full().children(mod_mode_btns);
            let (md_rate, md_depth, md_mix, md_mode) = (md.rate, md.depth, md.mix, md.mode);
            let md_rate_hz = md.rate_hz();
            let mod_area = div()
                .id(("fx_area_m", tid as usize))
                .relative()
                .w_full()
                .h(px(74.0))
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                        this.begin_vdrag(SliderTarget::Mod(tid, 1), ev.position.y.as_f32());
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                    this.drag_vertical(ev);
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .child(
                    div().absolute().size_full().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                paint_modulation_visual(
                                    window,
                                    bounds,
                                    md_mode.index(),
                                    md_rate,
                                    md_depth,
                                    md_mix,
                                    m_on,
                                );
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(30.0))
                        .text_size(px(11.0))
                        .text_color(rgb(if m_on { FG() } else { MUTED() }))
                        .child(format!("{:.0} %", md.depth * 100.0)),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pill_badge("Depth")),
                );
            let mod_fields = div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .w_full()
                .child(drag_field(
                    (tid as usize) * 16 + 9,
                    "Rate",
                    format!("{:.2} Hz", md_rate_hz),
                    SliderTarget::Mod(tid, 0),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 10,
                    "Depth",
                    format!("{:.0} %", md_depth * 100.0),
                    SliderTarget::Mod(tid, 1),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 11,
                    "Mix",
                    format!("{:.0} %", md_mix * 100.0),
                    SliderTarget::Mod(tid, 2),
                    cx,
                ));
            insp_children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .bg(rgb(PLUGIN_BG()))
                    .border_1()
                    .border_color(rgb(if m_on { BORDER() } else { PLUGIN_DIM() }))
                    .overflow_hidden()
                    .child(mod_header)
                    .child(mod_modes)
                    .child(mod_area)
                    .child(mod_fields),
            );

            // reverb plugin card; drag Amount up/down
            let rv = t.reverb.clone();
            let r_on = !rv.bypass;
            let rev_header = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(fx_toggle((tid as usize) * 16 + 1, r_on, cx, move |app, _cx| {
                    app.toggle_reverb(tid)
                }))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if r_on { FG() } else { MUTED() }))
                        .child("reverb"),
                )
                .child(div().flex_1())
                .child(button(
                    ("rst_r", tid as usize),
                    "reset",
                    false,
                    true,
                    cx,
                    move |app, _cx| app.reset_reverb(tid),
                ))
                .child(
                    div()
                        .text_size(px(8.5))
                        .text_color(rgb(MUTED()))
                        .child(if r_on { "on" } else { "bypass" }),
                );
            let mut rev_mode_btns: Vec<gpui::AnyElement> = Vec::new();
            for (ri, mode) in ReverbMode::ALL.iter().copied().enumerate() {
                let sel = rv.mode == mode;
                let mut b = div()
                    .id(("revbtn", (tid as usize) * 4 + ri))
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .h(px(19.0))
                    .px(px(4.0))
                    .border_1()
                    .border_color(rgb(if sel { ACCENT() } else { BORDER() }))
                    .bg(rgb(if sel { HOVER() } else { ROW() }))
                    .text_size(px(8.5))
                    .text_color(rgb(if sel { FG() } else { MUTED() }))
                    .child(mode.label());
                if can_edit {
                    b = b.cursor_pointer().hover(|s| s.bg(rgb(HOVER()))).on_click(cx.listener(
                        move |this, _ev: &ClickEvent, _window, cx| {
                            this.set_reverb_mode(tid, mode);
                            cx.notify();
                        },
                    ));
                }
                rev_mode_btns.push(b.into_any_element());
            }
            let rev_modes = div().flex().flex_row().gap(px(2.0)).w_full().children(rev_mode_btns);
            let (rv_mix, rv_decay, rv_damping) = (rv.mix, rv.decay, rv.damping);
            let rev_area = div()
                .id(("fx_area_r", tid as usize))
                .relative()
                .w_full()
                .h(px(78.0))
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                        this.begin_vdrag(SliderTarget::Rev(tid, 2), ev.position.y.as_f32());
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                    this.drag_vertical(ev);
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .child(
                    div().absolute().size_full().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                paint_reverb_visual(
                                    window, bounds, rv_mix, rv_decay, rv_damping, r_on,
                                );
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(32.0))
                        .text_size(px(11.0))
                        .text_color(rgb(if r_on { FG() } else { MUTED() }))
                        .child(format!("{:.1} %", rv.mix * 100.0)),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pill_badge("Amount")),
                );
            let rev_fields = div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .w_full()
                .child(drag_field(
                    (tid as usize) * 16 + 4,
                    "Decay",
                    format!("{:.1} s", 0.3 + rv.decay * 4.0),
                    SliderTarget::Rev(tid, 0),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 5,
                    "Damping",
                    format!("{:.0} %", rv.damping * 100.0),
                    SliderTarget::Rev(tid, 1),
                    cx,
                ));
            insp_children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .bg(rgb(PLUGIN_BG()))
                    .border_1()
                    .border_color(rgb(if r_on { BORDER() } else { PLUGIN_DIM() }))
                    .overflow_hidden()
                    .child(rev_header)
                    .child(rev_modes)
                    .child(rev_area)
                    .child(rev_fields),
            );

            // vinyl crackle — third plugin card; drag Crackle up/down for more/less
            let vn = t.vinyl.clone();
            let v_on = !vn.bypass;
            let vinyl_header = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .child(fx_toggle((tid as usize) * 16 + 3, v_on, cx, move |app, _cx| {
                    app.toggle_vinyl(tid)
                }))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if v_on { FG() } else { MUTED() }))
                        .child("vinyl"),
                )
                .child(div().flex_1())
                .child(button(
                    ("rst_v", tid as usize),
                    "reset",
                    false,
                    true,
                    cx,
                    move |app, _cx| app.reset_vinyl(tid),
                ))
                .child(
                    div()
                        .text_size(px(8.5))
                        .text_color(rgb(MUTED()))
                        .child(if v_on { "on" } else { "bypass" }),
                );
            let (vn_amount, vn_hiss, vn_tone) = (vn.amount, vn.hiss, vn.tone);
            let vinyl_area = div()
                .id(("fx_area_v", tid as usize))
                .relative()
                .w_full()
                .h(px(78.0))
                .cursor_row_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                        this.begin_vdrag(SliderTarget::Vinyl(tid, 0), ev.position.y.as_f32());
                        cx.notify();
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                    this.drag_vertical(ev);
                    cx.notify();
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                        this.end_vdrag();
                        cx.notify();
                    }),
                )
                .child(
                    div().absolute().size_full().child(
                        canvas(
                            |_, _, _| {},
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                paint_vinyl_visual(window, bounds, vn_amount, vn_hiss, vn_tone, v_on);
                            },
                        )
                        .size_full(),
                    ),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(8.0))
                        .top(px(32.0))
                        .text_size(px(11.0))
                        .text_color(rgb(if v_on { FG() } else { MUTED() }))
                        .child(format!("{:.0} %", vn.amount * 100.0)),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(pill_badge("Crackle")),
                );
            let vinyl_fields = div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .w_full()
                .child(drag_field(
                    (tid as usize) * 16 + 6,
                    "Hiss",
                    format!("{:.0} %", vn.hiss * 100.0),
                    SliderTarget::Vinyl(tid, 1),
                    cx,
                ))
                .child(drag_field(
                    (tid as usize) * 16 + 7,
                    "Tone",
                    format!("{:.0} Hz", 400.0 * 2.0f32.powf(vn.tone * 5.0)),
                    SliderTarget::Vinyl(tid, 2),
                    cx,
                ));
            insp_children.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(10.0))
                    .bg(rgb(PLUGIN_BG()))
                    .border_1()
                    .border_color(rgb(if v_on { BORDER() } else { PLUGIN_DIM() }))
                    .overflow_hidden()
                    .child(vinyl_header)
                    .child(vinyl_area)
                    .child(vinyl_fields),
            );
        } else {
            insp_children.push(div().flex().items_center().child(section_title("track")));
            insp_children.push(div().text_size(px(10.0)).text_color(rgb(MUTED())).child("no track selected"));
        }
        let inspector = div()
            .id("inspector")
            .w(px(INSPECT_W))
            .flex_none()
            .h_full()
            .p(px(10.0))
            .bg(rgb(BG()))
            .border_l_1()
            .border_color(rgb(ACCENT()))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(5.0))
                    .w_full()
                    .children(insp_children),
            );

        let workspace = div()
            .id("workspace")
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .bg(rgb(BG()))
            .child(rail)
            .child(timeline)
            .child(inspector);

        // ---- bottom keyboard: regular piano or scale-only smart keys
        let mut white_specs: Vec<(u8, String, String, f32, f32)> = Vec::new();
        let mut black_specs: Vec<(u8, String, f32, f32)> = Vec::new();
        let kb_width: f32;
        if keyboard_mode == KeyboardMode::Piano {
            // Regular piano: 3 octaves + the closing C = 22 white keys, spread
            // across the full keyboard width just like smart keys.
            const OCTAVES: i32 = 3;
            let piano_whites = (OCTAVES * 7 + 1) as f32;
            let piano_w = ((vp_w - 24.0).max(440.0)) / piano_whites;
            let black_w = (piano_w * 0.58).clamp(18.0, 42.0);
            let white_offsets = [0i32, 2, 4, 5, 7, 9, 11];
            let black_pos = [(0usize, 1i32), (1, 3), (3, 6), (4, 8), (5, 10)];
            for o in 0..OCTAVES {
                for (wi, off) in white_offsets.iter().enumerate() {
                    let midi = (octave + o * 12 + *off) as u8;
                    white_specs.push((
                        midi,
                        note_name(midi).to_string(),
                        String::new(),
                        (o as usize * 7 + wi) as f32 * piano_w,
                        piano_w - 1.0,
                    ));
                }
                for (wi, sem) in black_pos.iter().copied() {
                    let midi = (octave + o * 12 + sem) as u8;
                    let boundary = (o as usize * 7 + wi + 1) as f32;
                    black_specs.push((
                        midi,
                        note_name(midi).to_string(),
                        boundary * piano_w - black_w * 0.5,
                        black_w,
                    ));
                }
            }
            // Closing top C.
            let top_midi = (octave + OCTAVES * 12) as u8;
            white_specs.push((
                top_midi,
                note_name(top_midi).to_string(),
                String::new(),
                (piano_whites - 1.0) * piano_w,
                piano_w - 1.0,
            ));
            kb_width = piano_whites * piano_w - 1.0;
        } else {
            // Smart keys fill the whole keyboard row: 22 white keys across the
            // available width, continuing the scale through both physical rows.
            let smart_w = ((vp_w - 24.0).max(440.0)) / SMART_KEYS.len() as f32;
            for i in 0..SMART_KEYS.len() {
                white_specs.push((
                    smart_pitch_list[i],
                    smart_label_list[i].clone(),
                    SMART_KEYS[i].to_string(),
                    i as f32 * smart_w,
                    smart_w - 1.0,
                ));
            }
            kb_width = smart_w * SMART_KEYS.len() as f32 - 1.0;
        }

        let mut white_keys: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
        let mut black_keys: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
        for (midi, note_label, hint, left, width) in white_specs {
            let is_held = held.contains(&midi);
            let key_enabled = kb_enabled;
            let is_smart = !hint.is_empty();
            let mut key = div()
                .id(("white", midi as usize))
                .absolute()
                .left(px(left))
                .top(px(0.0))
                .w(px(width))
                .h(px(KEY_H))
                .border_1()
                .border_color(rgb(BORDER()))
                .bg(rgb(if is_held { ACCENT() } else { FG() }))
                .flex()
                .flex_col()
                .items_center()
                .justify_between()
                .py(px(6.0))
                .child(
                    div()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if is_held { BG() } else if is_smart { ROW() } else { BG() }))
                        .child(hint),
                )
                .child(
                    div()
                        .text_size(px(if is_smart { 12.5 } else { 9.0 }))
                        .font_weight(if is_smart { FontWeight::BOLD } else { FontWeight::NORMAL })
                        .text_color(rgb(if is_held { BG() } else if is_smart { ROW() } else { MUTED() }))
                        .child(note_label),
                );
            if key_enabled {
                key = key.cursor_pointer().occlude().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, _window, cx| {
                        this.note_on(midi);
                        cx.notify();
                    }),
                ).on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseUpEvent, _window, cx| {
                        this.note_off(midi);
                        cx.notify();
                    }),
                ).on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseUpEvent, _window, cx| {
                        this.note_off(midi);
                        cx.notify();
                    }),
                );
            }
            white_keys.push(key);
        }
        for (midi, label, left, width) in black_specs {
            let is_held = held.contains(&midi);
            let key_enabled = kb_enabled;
            let mut key = div()
                .id(("black", midi as usize))
                .occlude()
                .absolute()
                .left(px(left))
                .top(px(0.0))
                .w(px(width))
                .h(px(58.0))
                .border_1()
                .border_color(rgb(BORDER()))
                .bg(rgb(if is_held { ACCENT() } else { ROW() }))
                .text_size(px(8.0))
                .text_color(rgb(if is_held { FG() } else { MUTED() }))
                .flex()
                .items_end()
                .justify_center()
                .pb(px(4.0))
                .child(label);
            if key_enabled {
                key = key.cursor_pointer().hover(|s| s.bg(rgb(HOVER()))).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, _window, cx| {
                        this.note_on(midi);
                        cx.notify();
                    }),
                ).on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseUpEvent, _window, cx| {
                        this.note_off(midi);
                        cx.notify();
                    }),
                ).on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseUpEvent, _window, cx| {
                        this.note_off(midi);
                        cx.notify();
                    }),
                );
            }
            black_keys.push(key);
        }

        let instrument_txt = match self.project.active_track() {
            Some(t) => format!(
                "{} · {}",
                t.name,
                match &t.kind {
                    TrackKind::Audio => "no instrument".to_string(),
                    TrackKind::Instrument(k) => k.label().to_string(),
                }
            ),
            None => "no track".to_string(),
        };
        let keyboard = div()
            .h(px(KEYBOARD_H))
            .px(px(12.0))
            .py(px(8.0))
            .flex()
            .flex_col()
            .gap(px(5.0))
            .bg(rgb(BG()))
            .border_t_1()
            .border_color(rgb(BORDER()))
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(22.0))
                    .gap(px(5.0))
                    .child(section_title("keyboard"))
                    .child(button(
                        ("b", 42),
                        "piano",
                        keyboard_mode == KeyboardMode::Piano,
                        true,
                        cx,
                        |app, _cx| app.set_keyboard_mode(KeyboardMode::Piano),
                    ))
                    .child(button(
                        ("b", 43),
                        "smart keys",
                        keyboard_mode == KeyboardMode::Smart,
                        true,
                        cx,
                        |app, _cx| app.set_keyboard_mode(KeyboardMode::Smart),
                    ))
                    .child(
                        div()
                            .ml(px(4.0))
                            .text_size(px(9.5))
                            .text_color(rgb(if kb_enabled { FG() } else { MUTED() }))
                            .child(instrument_txt),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(9.0))
                            .text_color(rgb(MUTED()))
                            .child("key"),
                    )
                    .child(button(("b", 44), "key -", false, true, cx, |app, _cx| {
                        app.change_scale_root(-1)
                    }))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .w(px(24.0))
                            .text_size(px(10.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(FG()))
                            .child(ROOT_NAMES[scale_root as usize]),
                    )
                    .child(button(("b", 45), "key +", false, true, cx, |app, _cx| {
                        app.change_scale_root(1)
                    }))
                    .child(button(
                        ("b", 46),
                        "major",
                        scale == ScaleKind::Major,
                        true,
                        cx,
                        |app, _cx| app.set_scale(ScaleKind::Major),
                    ))
                    .child(button(
                        ("b", 47),
                        "minor",
                        scale == ScaleKind::Minor,
                        true,
                        cx,
                        |app, _cx| app.set_scale(ScaleKind::Minor),
                    ))
                    .child(button(
                        ("b", 48),
                        "pentatonic",
                        scale == ScaleKind::Pentatonic,
                        true,
                        cx,
                        |app, _cx| app.set_scale(ScaleKind::Pentatonic),
                    ))
                    .child(div().w(px(6.0)))
                    .child(button(("b", 49), "oct -", false, true, cx, |app, _cx| {
                        app.change_octave(-12)
                    }))
                    .child(button(("b", 50), "oct +", false, true, cx, |app, _cx| {
                        app.change_octave(12)
                    }))
                    .child(
                        div()
                            .text_size(px(9.0))
                            .text_color(rgb(MUTED()))
                            .child(octave_from(octave)),
                    ),
            )
            .child(
                div()
                    .relative()
                    .w(px(kb_width))
                    .h(px(KEY_H))
                    .flex_none()
                    .children(white_keys)
                    .children(black_keys),
            );

        // ---- status bar
        let status = div()
            .h(px(20.0))
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .bg(rgb(ROW()))
            .border_t_1()
            .border_color(rgb(BORDER()))
            .text_size(px(9.5))
            .text_color(rgb(MUTED()))
            .child(if self.status.is_empty() {
                "keyboard + mouse ready".to_string()
            } else {
                self.status.clone()
            })
            .child(format!(
                "{} tracks · {} clips · zoom {:.0}px/s · view {:.1}s",
                self.project.tracks.len(),
                self.project.clips.len(),
                self.zoom,
                self.view_start
            ));

        let rename_overlay: Option<gpui::AnyElement> = self.rename.as_ref().map(|r| {
            let text = r.text.clone();
            div()
                .id("rename_backdrop")
                .occlude()
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x000000).alpha(0.62))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseDownEvent, window, cx| {
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .occlude()
                        .w(px(380.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(rgb(PLUGIN_BG()))
                        .border_1()
                        .border_color(rgb(ACCENT()))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(ACCENT()))
                                .child("rename track"),
                        )
                        .child(
                            div()
                                .h(px(36.0))
                                .px(px(9.0))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(4.0))
                                .bg(rgb(ROW()))
                                .border_1()
                                .border_color(rgb(BORDER()))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(rgb(FG()))
                                        .child(text),
                                )
                                .child(div().w(px(7.0)).h(px(15.0)).bg(rgb(FG()))),
                        )
                        .child(
                            div()
                                .text_size(px(9.0))
                                .text_color(rgb(MUTED()))
                                .child("type to edit · enter saves · esc cancels · shortcuts pause while renaming"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .gap(px(6.0))
                                .child(button(("ren_cancel", 0), "cancel", false, true, cx, |app, _cx| {
                                    app.cancel_rename()
                                }))
                                .child(button(("ren_save", 0), "save", true, true, cx, |app, _cx| {
                                    app.commit_rename()
                                })),
                        ),
                )
                .into_any_element()
        });

        let notice_overlay: Option<gpui::AnyElement> = self.notice.as_ref().map(|n| {
            let title = n.title.clone();
            let detail = n.detail.clone();
            let is_error = title.to_lowercase().contains("fail") || title.to_lowercase().contains("nothing");
            div()
                .id("notice_backdrop")
                .occlude()
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(0x000000).alpha(0.62))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev: &MouseDownEvent, window, cx| {
                        this.notice = None;
                        window.focus(&this.focus_handle, cx);
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .occlude()
                        .w(px(440.0))
                        .flex()
                        .flex_col()
                        .gap(px(11.0))
                        .p(px(14.0))
                        .rounded(px(10.0))
                        .bg(rgb(PLUGIN_BG()))
                        .border_1()
                        .border_color(rgb(if is_error { RED() } else { ACCENT() }))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(if is_error { RED() } else { ACCENT() }))
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(rgb(FG()))
                                .child(detail),
                        )
                        .child(
                            div().flex().flex_row().justify_end().child(button(
                                ("notice_ok", 0),
                                "ok",
                                true,
                                true,
                                cx,
                                |app, _cx| app.notice = None,
                            )),
                        ),
                )
                .into_any_element()
        });
        let import_overlay: Option<gpui::AnyElement> = if self.import_open {
            let detect = self.import_detect;
            let cur_dir = self.import_dir.clone();
            let entries = self.import_entries.clone();
            let selected = self.import_selected.clone();
            let selected_count = selected.len();
            let imp_w = (vp_w - 48.0).clamp(360.0, 640.0);
            let imp_h = (vp_h - 96.0).clamp(340.0, 540.0);
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            let mut loc_btns: Vec<gpui::AnyElement> = Vec::new();
            for (li, (label, path)) in [
                ("home", home.clone()),
                ("music", home.join("Music")),
                ("downloads", home.join("Downloads")),
                ("/", PathBuf::from("/")),
            ]
            .into_iter()
            .enumerate()
            {
                if !path.is_dir() {
                    continue;
                }
                loc_btns.push(
                    button(
                        ("imp_loc", li),
                        label,
                        cur_dir == path,
                        true,
                        cx,
                        move |app, _cx| app.import_browse_to(path.clone()),
                    )
                    .into_any_element(),
                );
            }
            let has_parent = cur_dir.parent().is_some();
            let mut rows: Vec<gpui::AnyElement> = Vec::new();
            for (idx, ent) in entries.iter().enumerate() {
                let path = ent.path.clone();
                let is_dir = ent.is_dir;
                let is_sel = selected.iter().any(|p| *p == ent.path);
                let marker = if is_dir {
                    "dir"
                } else if is_sel {
                    "[x]"
                } else {
                    "[ ]"
                };
                let row = div()
                    .id(("imp_row", idx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .w_full()
                    .min_h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(if is_sel { HOVER() } else { PLUGIN_BG() }))
                    .hover(|s| s.bg(rgb(HOVER())))
                    .text_size(px(10.5))
                    .text_color(rgb(if is_dir {
                        ACCENT()
                    } else if is_sel {
                        FG()
                    } else {
                        MUTED()
                    }))
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_none()
                            .text_color(rgb(if is_dir { ACCENT() } else { MUTED() }))
                            .child(marker),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(ent.name.clone()),
                    )
                    .child(if is_dir {
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(MUTED()))
                            .child("open")
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        if is_dir {
                            this.import_browse_to(path.clone());
                        } else {
                            this.import_toggle(path.clone());
                        }
                        cx.notify();
                    }));
                rows.push(row.into_any_element());
            }
            if rows.is_empty() {
                rows.push(
                    div()
                        .p(px(10.0))
                        .text_size(px(10.0))
                        .text_color(rgb(MUTED()))
                        .child("no folders or audio files here")
                        .into_any_element(),
                );
            }
            let list = div()
                .id("import_list")
                .flex()
                .flex_col()
                .gap(px(1.0))
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .w_full()
                        .children(rows),
                );
            let path_txt = nice_path(&cur_dir);
            Some(
                div()
                    .id("import_backdrop")
                    .occlude()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x000000).alpha(0.62))
                    .child(
                        div()
                            .occlude()
                            .w(px(imp_w))
                            .h(px(imp_h))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .p(px(14.0))
                            .rounded(px(10.0))
                            .bg(rgb(PLUGIN_BG()))
                            .border_1()
                            .border_color(rgb(ACCENT()))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT()))
                                            .child("import audio"),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_size(px(8.5))
                                            .text_color(rgb(MUTED()))
                                            .child("click files to select · drag audio from Dolphin onto the window"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .w_full()
                                    .child(button(
                                        ("imp_up", 0),
                                        "up",
                                        false,
                                        has_parent,
                                        cx,
                                        |app, _cx| app.import_browse_up(),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_size(px(9.5))
                                            .text_color(rgb(FG()))
                                            .child(path_txt),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.0))
                                    .w_full()
                                    .children(loc_btns),
                            )
                            .child(list)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .w_full()
                                    .child(button(
                                        ("imp_det", 0),
                                        if detect {
                                            "detect scale: on"
                                        } else {
                                            "detect scale: off"
                                        },
                                        detect,
                                        true,
                                        cx,
                                        |app, _cx| {
                                            app.import_detect = !app.import_detect;
                                        },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(8.5))
                                            .text_color(rgb(MUTED()))
                                            .child("WAV only · major/minor · never pentatonic"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(9.0))
                                            .text_color(rgb(if selected_count > 0 {
                                                ACCENT()
                                            } else {
                                                MUTED()
                                            }))
                                            .child(format!("{selected_count} selected")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .justify_end()
                                    .gap(px(6.0))
                                    .child(button(
                                        ("imp_cancel", 0),
                                        "cancel",
                                        false,
                                        true,
                                        cx,
                                        |app, _cx| app.close_import(),
                                    ))
                                    .child(button(
                                        ("imp_import", 0),
                                        if selected_count > 0 {
                                            format!("import {selected_count}")
                                        } else {
                                            "import".to_string()
                                        },
                                        selected_count > 0,
                                        selected_count > 0,
                                        cx,
                                        |app, _cx| app.confirm_import(),
                                    )),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };
        let export_overlay: Option<gpui::AnyElement> = if self.export_open {
            let exp_dir = self.export_dir.clone();
            let exp_entries = self.export_entries.clone();
            let exp_name = self.export_name.clone();
            let final_name = export::normalized_wav_name(&exp_name);
            let target = exp_dir.join(&final_name);
            let exists = target.exists();
            let overwrite = self.export_overwrite;
            let exp_w = (vp_w - 48.0).clamp(360.0, 640.0);
            let exp_h = (vp_h - 96.0).clamp(340.0, 540.0);
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            let mut exp_locs: Vec<gpui::AnyElement> = Vec::new();
            for (li, (label, path)) in [
                ("home", home.clone()),
                ("music", home.join("Music")),
                ("downloads", home.join("Downloads")),
                ("/", PathBuf::from("/")),
            ]
            .into_iter()
            .enumerate()
            {
                if !path.is_dir() {
                    continue;
                }
                exp_locs.push(
                    button(
                        ("exp_loc", li),
                        label,
                        exp_dir == path,
                        true,
                        cx,
                        move |app, _cx| app.export_browse_to(path.clone()),
                    )
                    .into_any_element(),
                );
            }
            let has_parent = exp_dir.parent().is_some();
            let mut exp_rows: Vec<gpui::AnyElement> = Vec::new();
            for (idx, ent) in exp_entries.iter().enumerate() {
                let path = ent.path.clone();
                let file_name = ent.name.clone();
                let is_dir = ent.is_dir;
                let selected_file =
                    !is_dir && file_name.eq_ignore_ascii_case(&final_name);
                let marker = if is_dir { "dir" } else { "wav" };
                let row = div()
                    .id(("exp_row", idx))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .w_full()
                    .min_h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(if selected_file { HOVER() } else { PLUGIN_BG() }))
                    .hover(|s| s.bg(rgb(HOVER())))
                    .text_size(px(10.5))
                    .text_color(rgb(if is_dir {
                        ACCENT()
                    } else if selected_file {
                        FG()
                    } else {
                        MUTED()
                    }))
                    .child(
                        div()
                            .w(px(28.0))
                            .flex_none()
                            .text_color(rgb(if is_dir { ACCENT() } else { MUTED() }))
                            .child(marker),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(file_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(8.5))
                            .text_color(rgb(MUTED()))
                            .child(if is_dir {
                                "open"
                            } else if selected_file {
                                "target"
                            } else {
                                ""
                            }),
                    )
                    .on_click(cx.listener(move |this, _ev: &ClickEvent, _w, cx| {
                        if is_dir {
                            this.export_browse_to(path.clone());
                        } else {
                            this.export_pick_name(file_name.clone());
                        }
                        cx.notify();
                    }));
                exp_rows.push(row.into_any_element());
            }
            if exp_rows.is_empty() {
                exp_rows.push(
                    div()
                        .p(px(10.0))
                        .text_size(px(10.0))
                        .text_color(rgb(MUTED()))
                        .child("no folders or .wav files here")
                        .into_any_element(),
                );
            }
            let exp_list = div()
                .id("export_list")
                .flex()
                .flex_col()
                .gap(px(1.0))
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .w_full()
                        .children(exp_rows),
                );
            let exp_path_txt = nice_path(&exp_dir);
            let info = if exists && overwrite {
                "file exists — press overwrite to replace it".to_string()
            } else if exists {
                "file exists — press save again to overwrite".to_string()
            } else if final_name != exp_name.trim() {
                format!("will save as {final_name}")
            } else {
                String::new()
            };
            let info_color = if exists { RED() } else { MUTED() };
            let save_label = if exists && overwrite {
                "overwrite".to_string()
            } else {
                "save wav".to_string()
            };
            Some(
                div()
                    .id("export_backdrop")
                    .occlude()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x000000).alpha(0.62))
                    .child(
                        div()
                            .occlude()
                            .w(px(exp_w))
                            .h(px(exp_h))
                            .flex()
                            .flex_col()
                            .gap(px(7.0))
                            .p(px(14.0))
                            .rounded(px(10.0))
                            .bg(rgb(PLUGIN_BG()))
                            .border_1()
                            .border_color(rgb(ACCENT()))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(ACCENT()))
                                            .child("export wav"),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_size(px(8.5))
                                            .text_color(rgb(MUTED()))
                                            .child("click folders · type to rename · Enter saves · Esc cancels"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .w_full()
                                    .child(button(
                                        ("exp_up", 0),
                                        "up",
                                        false,
                                        has_parent,
                                        cx,
                                        |app, _cx| app.export_browse_up(),
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_size(px(9.5))
                                            .text_color(rgb(FG()))
                                            .child(exp_path_txt),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(3.0))
                                    .w_full()
                                    .children(exp_locs),
                            )
                            .child(exp_list)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .text_size(px(9.5))
                                            .text_color(rgb(MUTED()))
                                            .child("file name"),
                                    )
                                    .child(
                                        div()
                                            .id("exp_name_field")
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(24.0))
                                            .px(px(6.0))
                                            .bg(rgb(ROW()))
                                            .border_1()
                                            .border_color(rgb(ACCENT()))
                                            .text_size(px(11.0))
                                            .text_color(rgb(if exp_name.is_empty() { MUTED() } else { FG() }))
                                            .child(if exp_name.is_empty() {
                                                "reckoner-daw.wav".to_string()
                                            } else {
                                                exp_name.clone()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .w_full()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .text_size(px(9.0))
                                            .text_color(rgb(info_color))
                                            .child(info),
                                    )
                                    .child(button(
                                        ("exp_cancel", 0),
                                        "cancel",
                                        false,
                                        true,
                                        cx,
                                        |app, _cx| app.close_export(),
                                    ))
                                    .child(button(
                                        ("exp_save", 0),
                                        save_label,
                                        true,
                                        true,
                                        cx,
                                        |app, _cx| app.export_confirm(),
                                    )),
                            ),
                    )
                    .into_any_element(),
            )
        } else {
            None
        };
        // MIDI editor modal: click empty grid to add, drag a note to move it in
        // time/pitch, drag its right edge to resize, Delete removes it.
        let midi_state = self.midi.as_ref().map(|ed| (ed.clip, ed.selected));
        let midi_overlay: Option<gpui::AnyElement> = if let Some((cid, sel_note)) = midi_state {
            match self.project.clip(cid).cloned() {
                Some(clip) => match clip.kind {
                    ClipKind::Instrument { notes } => {
                        let track_name = self
                            .project
                            .track(clip.track)
                            .map(|t| t.name.clone())
                            .unwrap_or_default();
                        let mut lo_i = 127i32;
                        let mut hi_i = 0i32;
                        for n in &notes {
                            lo_i = lo_i.min(n.pitch as i32);
                            hi_i = hi_i.max(n.pitch as i32);
                        }
                        if notes.is_empty() {
                            lo_i = 60;
                            hi_i = 71;
                        }
                        let mut lo = (lo_i - 2).max(0);
                        let mut hi = (hi_i + 2).min(127);
                        while hi - lo < 11 {
                            if lo > 0 {
                                lo -= 1;
                            } else if hi < 127 {
                                hi += 1;
                            } else {
                                break;
                            }
                        }
                        let rows = (hi - lo + 1) as usize;
                        let modal_w = (vp_w - 80.0).clamp(760.0, 1080.0);
                        let modal_h = (vp_h - 90.0).clamp(470.0, 650.0);
                        let grid_h = modal_h - 116.0;
                        let label_w = 46.0f32;
                        let grid_w = modal_w - 28.0 - label_w;
                        let row_h = grid_h / rows as f32;
                        let label_size = (row_h * 0.68).clamp(6.5, 9.0);
                        let mut pitch_labels: Vec<gpui::AnyElement> = Vec::new();
                        for r in 0..rows {
                            let p = hi - r as i32;
                            pitch_labels.push(
                                div()
                                    .h(px(row_h))
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .pr(px(5.0))
                                    .text_size(px(label_size))
                                    .text_color(rgb(if p % 12 == 0 { FG() } else { MUTED() }))
                                    .child(note_name(p as u8))
                                    .into_any_element(),
                            );
                        }
                        let origin_cell = self.midi_origin.clone();
                        let origin_pre = origin_cell.clone();
                        let paint_notes = notes.clone();
                        let dur = clip.dur.max(1);
                        let canvas_el = canvas(
                            move |bounds: Bounds<Pixels>, _w, _cx| {
                                origin_pre.set(bounds.origin);
                            },
                            move |bounds: Bounds<Pixels>, _, window, _| {
                                paint_midi_roll(
                                    window,
                                    bounds,
                                    dur,
                                    &paint_notes,
                                    lo,
                                    hi,
                                    sel_note,
                                );
                            },
                        )
                        .size_full();
                        let grid = div()
                            .id("midi_grid")
                            .relative()
                            .w(px(grid_w))
                            .h(px(grid_h))
                            .cursor_crosshair()
                            .occlude()
                            .child(canvas_el)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                                    this.midi_mouse_down(ev, cid, grid_w, grid_h, lo, hi);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _w, cx| {
                                this.midi_mouse_move(ev, cid, grid_w, grid_h, lo, hi);
                                cx.notify();
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                                    this.midi_drag_end();
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|this, _ev: &MouseUpEvent, _w, cx| {
                                    this.midi_drag_end();
                                    cx.notify();
                                }),
                            );
                        let panel = div()
                            .occlude()
                            .w(px(modal_w))
                            .h(px(modal_h))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .p(px(14.0))
                            .rounded(px(10.0))
                            .bg(rgb(PLUGIN_BG()))
                            .border_1()
                            .border_color(rgb(ACCENT()))
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .h(px(22.0))
                                    .child(section_title("midi editor"))
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .text_size(px(9.5))
                                            .text_color(rgb(MUTED()))
                                            .child(format!("{} · {} notes", track_name, notes.len())),
                                    )
                                    .child(button(("midi_close", 0), "close", false, true, cx, |app, _cx| {
                                        app.close_midi_editor()
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .w_full()
                                    .h(px(grid_h))
                                    .child(
                                        div()
                                            .w(px(label_w))
                                            .h(px(grid_h))
                                            .flex()
                                            .flex_col()
                                            .overflow_hidden()
                                            .children(pitch_labels),
                                    )
                                    .child(grid),
                            )
                            .child(
                                div()
                                    .h(px(12.0))
                                    .flex()
                                    .items_center()
                                    .overflow_hidden()
                                    .text_size(px(9.0))
                                    .text_color(rgb(MUTED()))
                                    .child("drag note = move (time + pitch) · drag right edge = resize · click empty grid = add · del/backspace = delete selected · esc = close"),
                            );
                        Some(
                            div()
                                .id("midi_backdrop")
                                .occlude()
                                .absolute()
                                .left(px(0.0))
                                .top(px(0.0))
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(rgb(0x000000).alpha(0.62))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _ev: &MouseDownEvent, window, cx| {
                                        window.focus(&this.focus_handle, cx);
                                        cx.notify();
                                    }),
                                )
                                .child(panel)
                                .into_any_element(),
                        )
                    }
                    _ => {
                        self.midi = None;
                        None
                    }
                },
                None => {
                    self.midi = None;
                    None
                }
            }
        } else {
            None
        };
        let modal_overlay = rename_overlay
            .or(notice_overlay)
            .or(import_overlay)
            .or(export_overlay)
            .or(midi_overlay);

        div()
            .id("daw-root")
            .relative()
            .track_focus(&self.focus_handle)
            .on_drop::<ExternalPaths>(cx.listener(
                |this, paths: &ExternalPaths, _window, cx| {
                    this.handle_file_drop(paths);
                    cx.notify();
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _window, cx| {
                this.on_key_down(ev);
                cx.notify();
            }))
            .on_key_up(cx.listener(|this, ev: &KeyUpEvent, _window, cx| {
                this.on_key_up(ev);
                cx.notify();
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BG()))
            .font_family(FONT)
            .text_color(rgb(FG()))
            .child(top)
            .child(edit_row)
            .child(workspace)
            .child(keyboard)
            .child(status)
            .when_some(modal_overlay, |d, overlay| d.child(overlay))
    }
}

/// Keep the playhead inside the visible follow band while moving in either
/// direction. Forward: once the playhead passes 75% of the viewport the view
/// scrolls to keep it pinned at 75%. Backward: once it passes 15% (and the
/// view is scrolled past zero) the view scrolls back to pin it at 15%.
fn follow_playhead_view(view_start: f64, playhead_frame: u64, zoom: f32, width: f32) -> f64 {
    if width <= 0.0 || zoom <= 0.0 {
        return view_start;
    }
    let ph_sec = playhead_frame as f64 / SR as f64;
    let ph_x = (ph_sec - view_start) * zoom as f64;
    let left_margin = width as f64 * 0.15;
    let right_margin = width as f64 * 0.75;
    if ph_x > right_margin {
        (ph_sec - right_margin / zoom as f64).max(0.0)
    } else if ph_x < left_margin && view_start > 0.0 {
        (ph_sec - left_margin / zoom as f64).max(0.0)
    } else {
        view_start
    }
}

fn octave_from(midi: i32) -> String {
    // C3 = MIDI 48 (Yamaha convention)
    let oct = midi / 12 - 1;
    format!("C{oct}")
}

fn note_name(midi: u8) -> &'static str {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    N[(midi % 12) as usize]
}

fn tick_step(zoom: f32) -> f64 {
    for s in [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0] {
        if s * zoom as f64 >= 78.0 {
            return s;
        }
    }
    120.0
}

fn fmt_ruler(sec: f64) -> String {
    let m = (sec / 60.0) as u64;
    let s = sec - m as f64 * 60.0;
    if (s - s.round()).abs() < 0.01 {
        format!("{}:{:02}", m, s.round() as u64)
    } else {
        format!("{}:{:04.1}", m, s)
    }
}

fn paint_timeline(window: &mut Window, bounds: Bounds<Pixels>, snap: &TimelineSnap) {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let zoom = snap.zoom;
    let view = snap.view_start;
    let fx = |frame: u64| -> f32 { ((frame as f64 / SR as f64) - view) as f32 * zoom };
    let f_from_x = |x: f32| -> u64 { ((view + x as f64 / zoom as f64).max(0.0) * SR as f64).round() as u64 };

    paint_quad_solid(window, ox, oy, w, h, BG(), 1.0, BG(), 0.0);

    // lanes
    for (i, t) in snap.project.tracks.iter().enumerate() {
        let y = oy + RULER_H + i as f32 * TRACK_H;
        paint_quad_solid(window, ox, y, w, TRACK_H, ROW(), 1.0, ROW(), 0.0);
        paint_quad_solid(window, ox, y + TRACK_H - 1.0, w, 1.0, BORDER(), 0.55, BORDER(), 0.0);
    }
    // ruler
    paint_quad_solid(window, ox, oy, w, RULER_H, BG(), 1.0, BG(), 0.0);
    paint_quad_solid(window, ox, oy + RULER_H - 1.0, w, 1.0, BORDER(), 1.0, BORDER(), 0.0);

    // vertical grid + ruler ticks
    let step = tick_step(zoom);
    let first = (view / step).floor() * step;
    let mut sec = first.max(0.0);
    while sec <= view + w as f64 / zoom as f64 + step {
        let x = ox + ((sec - view) * zoom as f64) as f32;
        if x >= ox && x <= ox + w {
            paint_quad_solid(window, x, oy, 1.0, h, BORDER(), 0.25, BORDER(), 0.0);
            paint_quad_solid(window, x, oy + RULER_H - 7.0, 1.0, 7.0, MUTED(), 0.7, BORDER(), 0.0);
        }
        sec += step;
    }

    // clips
    for c in &snap.project.clips {
        let Some(lane) = snap.project.tracks.iter().position(|t| t.id == c.track) else { continue };
        let x0 = ox + fx(c.start);
        let x1 = ox + fx(c.end());
        if x1 < ox || x0 > ox + w {
            continue;
        }
        let y = oy + RULER_H + lane as f32 * TRACK_H + 7.0;
        let ch = TRACK_H - 14.0;
        let sel = snap.selected == Some(c.id);
        let bg = if sel { HOVER() } else { ROW() };
        paint_quad_solid(window, x0, y, (x1 - x0).max(2.0), ch, bg, 1.0, if sel { ACCENT() } else { BORDER() }, if sel { 2.0 } else { 1.0 });
        let pad = 3.0;
        match &c.kind {
            ClipKind::Audio { take, src_start, reversed } => {
                if let Some(peaks) = snap.peaks.get(take) {
                    let center = y + ch * 0.53;
                    let half = ch * 0.36;
                    let step_px = 2.0f32;
                    let mut px_x = x0 + 2.0;
                    let end_x = x1 - 2.0;
                    while px_x < end_x {
                        if px_x >= ox && px_x <= ox + w {
                            let frac = ((px_x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0) as f64;
                            let audible = (frac * c.dur as f64) as u64;
                            let src = if *reversed {
                                src_start + c.dur.saturating_sub(audible + 1)
                            } else {
                                src_start + audible
                            };
                            let bucket = (src as usize) / PEAK_BUCKET;
                            let amp = peaks.get(bucket).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                            let a = (amp.sqrt() * half).max(0.5);
                            paint_quad_solid(window, px_x, center - a, 1.5, a * 2.0, if sel { FG() } else { MUTED() }, if sel { 0.8 } else { 0.55 }, BORDER(), 0.0);
                        }
                        px_x += step_px;
                    }
                }
            }
            ClipKind::Instrument { notes } => {
                let inner_y = y + pad + 10.0;
                let avail = ch - 14.0 - pad * 2.0;
                for n in notes {
                    let nx0 = x0 + (n.start as f32 / c.dur.max(1) as f32) * (x1 - x0);
                    let nx1 = x0 + ((n.start + n.len) as f32 / c.dur.max(1) as f32) * (x1 - x0);
                    if nx1 < ox || nx0 > ox + w {
                        continue;
                    }
                    let row = ((n.pitch % 12) as f32 / 12.0).clamp(0.0, 1.0);
                    let ny = inner_y + (1.0 - row) * (avail - 3.0).max(0.0);
                    paint_quad_solid(window, nx0.max(x0 + 2.0), ny, (nx1 - nx0).max(1.5), 3.0, if sel { FG() } else { ACCENT() }, 0.95, ACCENT(), 0.0);
                }
            }
        }
        if c.is_reversed() {
            // small rev marker at the top right inside the clip
            paint_quad_solid(window, (x1 - 26.0).max(x0 + 2.0), y + 2.0, 24.0, 2.0, FG(), 0.7, FG(), 0.0);
        }
    }

    // drag handles on selected clip
    if let Some(cid) = snap.selected {
        if let Some(c) = snap.project.clip(cid) {
            let Some(lane) = snap.project.tracks.iter().position(|t| t.id == c.track) else { return };
            let x0 = ox + fx(c.start);
            let x1 = ox + fx(c.end());
            let y = oy + RULER_H + lane as f32 * TRACK_H + 7.0;
            let ch = TRACK_H - 14.0;
            paint_quad_solid(window, x0, y, 3.0, ch, ACCENT(), 0.95, ACCENT(), 0.0);
            paint_quad_solid(window, x1 - 3.0, y, 3.0, ch, ACCENT(), 0.95, ACCENT(), 0.0);
        }
    }

    // playhead
    let phx = ox + fx(snap.playhead);
    if phx >= ox && phx <= ox + w {
        let color = if snap.state == ST_RECORDING { RED() } else { FG() };
        paint_quad_solid(window, phx, oy, 1.0, h, color, 0.95, color, 0.0);
        paint_quad_solid(window, phx - 3.0, oy, 7.0, 4.0, color, 1.0, color, 0.0);
    }
    let _ = f_from_x;
}

#[cfg(test)]
mod follow_tests {
    use super::*;

    #[test]
    fn auto_scroll_follows_playhead_forward_and_backward() {
        // 600px at 100px/s shows 6s; follow band is 0.9s..4.5s.
        assert_eq!(follow_playhead_view(0.0, 2 * SR as u64, 100.0, 600.0), 0.0);
        let v = follow_playhead_view(0.0, 5 * SR as u64, 100.0, 600.0);
        assert!((v - 0.5).abs() < 1e-9, "view_start {v}");
        // Pinned at 75%: advancing 0.1s moves the view 0.1s too.
        let v2 = follow_playhead_view(v, 51 * (SR as u64) / 10, 100.0, 600.0);
        assert!((v2 - 0.6).abs() < 1e-6, "view_start {v2}");
        // Stepping backward past the left follow line scrolls the view back.
        let back = follow_playhead_view(5.0, 58 * (SR as u64) / 10, 100.0, 600.0);
        assert!((back - 4.9).abs() < 1e-9, "view_start {back}");
        let back2 = follow_playhead_view(back, 48 * (SR as u64) / 10, 100.0, 600.0);
        assert!((back2 - 3.9).abs() < 1e-9, "view_start {back2}");
        // Far behind the visible window still lands on the left follow line.
        let behind = follow_playhead_view(20.0, 2 * SR as u64, 100.0, 600.0);
        assert!((behind - 1.1).abs() < 1e-9, "view_start {behind}");
        // Never scroll before zero.
        let start = follow_playhead_view(5.0, 0, 100.0, 600.0);
        assert_eq!(start, 0.0);
    }
}
