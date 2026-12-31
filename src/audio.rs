use crate::dsp::{
    Distortion, DoubleTrack, GraphicEq, Instrument, Modulation, Reverb, TrackPitch, VinylCrackle,
    pan_gains,
};
use crate::model::{
    ClipKind, DoubleSettings, EqSettings, InstrumentKind, ModSettings, Note, Project,
    ReverbSettings, SR, TrackId, TrackKind, VinylSettings, transpose_pitch,
};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

pub const ST_STOPPED: u8 = 0;
pub const ST_PLAYING: u8 = 1;
pub const ST_PAUSED: u8 = 2;
pub const ST_RECORDING: u8 = 3;

#[derive(Clone, Debug)]
pub struct AudioItem {
    pub start: u64,
    pub dur: u64,
    pub src_start: u64,
    pub reversed: bool,
    pub take: Arc<Vec<f32>>,
}

#[derive(Clone, Debug)]
pub struct NoteItem {
    pub start: u64,
    pub end: u64,
    pub pitch: u8,
}

#[derive(Clone, Debug)]
pub struct TrackPlan {
    pub track_id: TrackId,
    pub gain: f32,
    pub pan: f32,
    pub muted: bool,
    pub eq: EqSettings,
    pub dist: crate::model::DistortionSettings,
    pub rev: ReverbSettings,
    pub vinyl: VinylSettings,
    pub modulation: ModSettings,
    pub double: DoubleSettings,
    pub transpose: i32,
    pub instrument: Option<(InstrumentKind, [f32; 3])>,
    pub audio: Vec<AudioItem>,
    pub notes: Vec<NoteItem>,
}

#[derive(Clone, Debug, Default)]
pub struct PlaybackPlan {
    pub tracks: Vec<TrackPlan>,
}

impl PlaybackPlan {
    pub fn from_project(project: &Project, takes: &std::collections::HashMap<u64, Arc<Vec<f32>>>) -> Self {
        let mut tracks = Vec::new();
        for t in &project.tracks {
            let mut audio = Vec::new();
            let mut notes = Vec::new();
            let transpose = t.transpose.clamp(-12, 12);
            for c in project.track_clips(t.id) {
                match &c.kind {
                    ClipKind::Audio {
                        take,
                        src_start,
                        reversed,
                    } => {
                        if let Some(buf) = takes.get(take) {
                            let want = (*src_start as usize).min(buf.len());
                            let dur = (c.dur as usize).min(buf.len() - want) as u64;
                            if dur > 0 {
                                audio.push(AudioItem {
                                    start: c.start,
                                    dur,
                                    src_start: *src_start,
                                    reversed: *reversed,
                                    take: buf.clone(),
                                });
                            }
                        }
                    }
                    ClipKind::Instrument { notes: ns } => {
                        for n in ns {
                            notes.push(NoteItem {
                                start: c.start + n.start,
                                end: c.start + n.start + n.len,
                                pitch: transpose_pitch(n.pitch, transpose),
                            });
                        }
                    }
                }
            }
            tracks.push(TrackPlan {
                track_id: t.id,
                gain: t.gain,
                pan: t.pan,
                muted: t.muted,
                eq: t.eq.clone(),
                dist: t.distortion.clone(),
                rev: t.reverb.clone(),
                vinyl: t.vinyl.clone(),
                modulation: t.modulation.clone(),
                double: t.double.clone(),
                transpose,
                instrument: t.instrument().map(|k| (k, t.params)),
                audio,
                notes,
            });
        }
        Self { tracks }
    }
}

#[derive(Clone, Debug)]
pub struct LiveTrackSpec {
    pub track_id: TrackId,
    pub gain: f32,
    pub pan: f32,
    pub muted: bool,
    pub eq: EqSettings,
    pub dist: crate::model::DistortionSettings,
    pub rev: ReverbSettings,
    pub vinyl: VinylSettings,
    pub modulation: ModSettings,
    pub double: DoubleSettings,
    pub transpose: i32,
    pub instrument: Option<(InstrumentKind, [f32; 3])>,
    pub monitor: bool,
    pub preview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    Audio,
    Instrument,
}

#[derive(Clone, Debug)]
pub struct Recording {
    pub track: TrackId,
    pub kind: RecordKind,
    pub start: u64,
    pub dur: u64,
    pub samples: Vec<f32>,
    pub notes: Vec<Note>,
}

pub enum UiEvent {
    Recording(Recording),
}

#[derive(Debug)]
pub enum EngineCommand {
    Play { from: u64, plan: Arc<PlaybackPlan> },
    Pause,
    Stop,
    StartRecord { from: u64, plan: Arc<PlaybackPlan>, track: TrackId, kind: RecordKind },
    UpdateTrack(LiveTrackSpec),
    SetMasterGain(f32),
    NoteOn { pitch: u8 },
    NoteOff { pitch: u8 },
}

pub struct Shared {
    pub pos: AtomicU64,
    pub state: AtomicU8,
    pub error: Mutex<Option<String>>,
}

impl Shared {
    pub fn new() -> Self {
        Self {
            pos: AtomicU64::new(0),
            state: AtomicU8::new(ST_STOPPED),
            error: Mutex::new(None),
        }
    }
}

struct RtTrack {
    id: TrackId,
    gain: f32,
    pan: f32,
    muted: bool,
    eq: GraphicEq,
    dist: Distortion,
    rev: Reverb,
    vinyl: VinylCrackle,
    modulation: Modulation,
    double: DoubleTrack,
    pitch: TrackPitch,
    instrument: Option<Instrument>,
    audio: Vec<AudioItem>,
    notes: Vec<NoteItem>,
    pending_off: Vec<u8>,
}

struct RtTransport {
    tracks: Vec<RtTrack>,
}

impl RtTransport {
    fn new(plan: &PlaybackPlan, from: u64) -> Self {
        let tracks = plan
            .tracks
            .iter()
            .map(|tp| {
                let mut instrument = tp.instrument.map(|(k, _)| Instrument::new(k));
                if let (Some(inst), Some((_, params))) = (instrument.as_mut(), tp.instrument) {
                    inst.set_params(params);
                }
                if let Some(inst) = instrument.as_mut() {
                    for n in &tp.notes {
                        if n.start < from && n.end > from {
                            inst.note_on(n.pitch);
                        }
                    }
                }
                // Instrument notes are transposed in the plan; audio tracks are
                // shifted by the granular TrackPitch stage.
                let transpose = if instrument.is_some() {
                    0
                } else {
                    tp.transpose.clamp(-12, 12)
                };
                RtTrack {
                    id: tp.track_id,
                    gain: tp.gain,
                    pan: tp.pan,
                    muted: tp.muted,
                    eq: GraphicEq::new(tp.eq.clone()),
                    dist: Distortion::new(tp.dist.clone()),
                    rev: Reverb::new(tp.rev.clone()),
                    vinyl: VinylCrackle::new(tp.vinyl.clone()),
                    modulation: Modulation::new(tp.modulation.clone()),
                    double: DoubleTrack::new(tp.double.clone()),
                    pitch: TrackPitch::new(transpose),
                    instrument,
                    audio: tp.audio.clone(),
                    notes: tp.notes.clone(),
                    pending_off: Vec::new(),
                }
            })
            .collect();
        Self { tracks }
    }
}

struct Preview {
    spec: LiveTrackSpec,
    instrument: Option<Instrument>,
    eq: GraphicEq,
    dist: Distortion,
    rev: Reverb,
    vinyl: VinylCrackle,
    modulation: Modulation,
    double: DoubleTrack,
    pitch: TrackPitch,
}

impl Preview {
    fn new(spec: LiveTrackSpec) -> Self {
        let instrument = spec.instrument.map(|(k, p)| {
            let mut inst = Instrument::new(k);
            inst.set_params(p);
            inst
        });
        let transpose = if instrument.is_some() {
            0
        } else {
            spec.transpose.clamp(-12, 12)
        };
        Self {
            eq: GraphicEq::new(spec.eq.clone()),
            dist: Distortion::new(spec.dist.clone()),
            rev: Reverb::new(spec.rev.clone()),
            vinyl: VinylCrackle::new(spec.vinyl.clone()),
            modulation: Modulation::new(spec.modulation.clone()),
            double: DoubleTrack::new(spec.double.clone()),
            pitch: TrackPitch::new(transpose),
            instrument,
            spec,
        }
    }

    fn update(&mut self, spec: LiveTrackSpec) {
        let rebuild = self.spec.track_id != spec.track_id
            || self.spec.instrument.map(|(k, _)| k) != spec.instrument.map(|(k, _)| k);
        if rebuild {
            *self = Preview::new(spec);
        } else {
            if let (Some(inst), Some((_, p))) = (self.instrument.as_mut(), spec.instrument) {
                inst.set_params(p);
            }
            self.eq.set_settings(spec.eq.clone());
            self.dist.set_settings(spec.dist.clone());
            self.rev.set_settings(spec.rev.clone());
            self.vinyl.set_settings(spec.vinyl.clone());
            self.modulation.set_settings(spec.modulation.clone());
            self.double.set_settings(spec.double.clone());
            let transpose = if self.instrument.is_some() {
                0
            } else {
                spec.transpose.clamp(-12, 12)
            };
            self.pitch.set_semitones(transpose);
            self.spec = spec;
        }
    }
}

struct RecState {
    track: TrackId,
    kind: RecordKind,
    start: u64,
    open: Vec<(u8, u64)>,
    finished: Vec<Note>,
    samples: Vec<f32>,
}

struct Engine {
    shared: Arc<Shared>,
    commands: Arc<ArrayQueue<EngineCommand>>,
    input: Arc<ArrayQueue<f32>>,
    events: mpsc::Sender<UiEvent>,
    state: u8,
    pos: u64,
    master_gain: f32,
    transport: Option<RtTransport>,
    preview: Option<Preview>,
    rec: Option<RecState>,
}

impl Engine {
    fn set_state(&mut self, state: u8, pos: u64) {
        self.state = state;
        self.pos = pos;
        self.shared.state.store(state, Ordering::Relaxed);
        self.shared.pos.store(pos, Ordering::Relaxed);
    }

    fn finish_recording(&mut self) {
        let Some(mut rec) = self.rec.take() else { return };
        let start = rec.start;
        let done = match rec.kind {
            RecordKind::Audio => {
                let samples = std::mem::take(&mut rec.samples);
                let dur = samples.len() as u64;
                Recording {
                    track: rec.track,
                    kind: rec.kind,
                    start,
                    dur,
                    samples,
                    notes: Vec::new(),
                }
            }
            RecordKind::Instrument => {
                let stop_rel = self.pos.saturating_sub(start);
                let mut notes = std::mem::take(&mut rec.finished);
                for (pitch, ns) in rec.open.drain(..) {
                    let len = stop_rel.saturating_sub(ns);
                    if len > 0 {
                        notes.push(Note { pitch, start: ns, len });
                    }
                }
                let dur = if notes.is_empty() { 0 } else { stop_rel.max(1) };
                Recording {
                    track: rec.track,
                    kind: rec.kind,
                    start,
                    dur,
                    samples: Vec::new(),
                    notes,
                }
            }
        };
        let _ = self.events.send(UiEvent::Recording(done));
    }

    fn handle(&mut self, cmd: EngineCommand) {
        match cmd {
            EngineCommand::Play { from, plan } => {
                if self.state == ST_RECORDING {
                    return;
                }
                if let Some(p) = self.preview.as_mut() {
                    if let Some(i) = p.instrument.as_mut() {
                        i.all_notes_off();
                    }
                }
                self.transport = Some(RtTransport::new(&plan, from));
                self.set_state(ST_PLAYING, from);
            }
            EngineCommand::Pause => {
                if self.state == ST_PLAYING {
                    if let Some(tr) = self.transport.as_mut() {
                        for rt in tr.tracks.iter_mut() {
                            if let Some(i) = rt.instrument.as_mut() {
                                i.all_notes_off();
                            }
                        }
                    }
                    self.transport = None;
                    let pos = self.pos;
                    self.set_state(ST_PAUSED, pos);
                }
            }
            EngineCommand::Stop => {
                if self.state == ST_RECORDING {
                    self.finish_recording();
                }
                if let Some(tr) = self.transport.as_mut() {
                    for rt in tr.tracks.iter_mut() {
                        if let Some(i) = rt.instrument.as_mut() {
                            i.all_notes_off();
                        }
                    }
                }
                if let Some(p) = self.preview.as_mut() {
                    if let Some(i) = p.instrument.as_mut() {
                        i.all_notes_off();
                    }
                }
                self.transport = None;
                self.set_state(ST_STOPPED, 0);
            }
            EngineCommand::StartRecord {
                from,
                plan,
                track,
                kind,
            } => {
                if self.state == ST_RECORDING {
                    return;
                }
                while self.input.pop().is_some() {}
                self.transport = Some(RtTransport::new(&plan, from));
                self.rec = Some(RecState {
                    track,
                    kind,
                    start: from,
                    open: Vec::new(),
                    finished: Vec::new(),
                    samples: Vec::new(),
                });
                self.set_state(ST_RECORDING, from);
            }
            EngineCommand::UpdateTrack(spec) => {
                if spec.preview {
                    if let Some(p) = self.preview.as_mut() {
                        p.update(spec.clone());
                    } else {
                        self.preview = Some(Preview::new(spec.clone()));
                    }
                }
                if let Some(tr) = self.transport.as_mut() {
                    for rt in tr.tracks.iter_mut() {
                        if rt.id == spec.track_id {
                            rt.gain = spec.gain;
                            rt.pan = spec.pan;
                            rt.muted = spec.muted;
                            rt.eq.set_settings(spec.eq.clone());
                            rt.dist.set_settings(spec.dist.clone());
                            rt.rev.set_settings(spec.rev.clone());
                            rt.vinyl.set_settings(spec.vinyl.clone());
                            rt.modulation.set_settings(spec.modulation.clone());
                            rt.double.set_settings(spec.double.clone());
                            let transpose = if rt.instrument.is_some() {
                                0
                            } else {
                                spec.transpose.clamp(-12, 12)
                            };
                            rt.pitch.set_semitones(transpose);
                            if let (Some(inst), Some((_, p))) = (rt.instrument.as_mut(), spec.instrument) {
                                inst.set_params(p);
                            }
                        }
                    }
                }
            }
            EngineCommand::SetMasterGain(g) => {
                self.master_gain = g;
            }
            EngineCommand::NoteOn { pitch } => {
                let recording_here = self.state == ST_RECORDING
                    && self
                        .rec
                        .as_ref()
                        .map(|r| r.kind == RecordKind::Instrument && r.track == self.preview.as_ref().map(|p| p.spec.track_id).unwrap_or(0))
                        .unwrap_or(false);
                if let Some(p) = self.preview.as_mut() {
                    let played = if p.instrument.is_some() {
                        transpose_pitch(pitch, p.spec.transpose.clamp(-12, 12))
                    } else {
                        pitch
                    };
                    if let Some(i) = p.instrument.as_mut() {
                        i.note_on(played);
                    }
                }
                if recording_here {
                    if let Some(rec) = self.rec.as_mut() {
                        let rel = self.pos.saturating_sub(rec.start);
                        rec.open.push((pitch, rel));
                    }
                }
            }
            EngineCommand::NoteOff { pitch } => {
                if let Some(p) = self.preview.as_mut() {
                    let played = if p.instrument.is_some() {
                        transpose_pitch(pitch, p.spec.transpose.clamp(-12, 12))
                    } else {
                        pitch
                    };
                    if let Some(i) = p.instrument.as_mut() {
                        i.note_off(played);
                    }
                }
                if self.state == ST_RECORDING {
                    let is_inst = self
                        .rec
                        .as_ref()
                        .map(|r| r.kind == RecordKind::Instrument)
                        .unwrap_or(false);
                    if is_inst {
                        if let Some(rec) = self.rec.as_mut() {
                            let rel = self.pos.saturating_sub(rec.start);
                            if let Some(idx) = rec.open.iter().rposition(|(p, _)| *p == pitch) {
                                let (p, ns) = rec.open.remove(idx);
                                let len = rel.saturating_sub(ns).max(1);
                                rec.finished.push(Note { pitch: p, start: ns, len });
                            }
                        }
                    }
                }
            }
        }
    }

    fn render(&mut self, data: &mut [f32], channels: usize) {
        while let Some(cmd) = self.commands.pop() {
            self.handle(cmd);
        }
        let frames = data.len() / channels.max(1);
        if frames == 0 {
            return;
        }
        let mut in_buf = vec![0.0f32; frames];
        for s in in_buf.iter_mut() {
            *s = self.input.pop().unwrap_or(0.0);
        }
        if self.state == ST_RECORDING {
            if let Some(rec) = self.rec.as_mut() {
                if rec.kind == RecordKind::Audio {
                    rec.samples.extend_from_slice(&in_buf);
                }
            }
        }
        let mut master_l = vec![0.0f32; frames];
        let mut master_r = vec![0.0f32; frames];
        let pos = self.pos;
        if let Some(tr) = self.transport.as_mut() {
            let block_end = pos + frames as u64;
            for rt in tr.tracks.iter_mut() {
                if rt.muted {
                    continue;
                }
                let mut l = vec![0.0f32; frames];
                let mut r = vec![0.0f32; frames];
                for item in &rt.audio {
                    let is = item.start;
                    let ie = item.start + item.dur;
                    if ie <= pos || is >= block_end {
                        continue;
                    }
                    for i in 0..frames {
                        let f = pos + i as u64;
                        if f < is || f >= ie {
                            continue;
                        }
                        let off = f - is;
                        let src = if item.reversed {
                            item.src_start + item.dur - 1 - off
                        } else {
                            item.src_start + off
                        };
                        if let Some(&s) = item.take.get(src as usize) {
                            l[i] += s;
                            r[i] += s;
                        }
                    }
                }
                if let Some(inst) = rt.instrument.as_mut() {
                    // A note that starts and ends inside one audio block can't be
                    // released before it has made a sound; defer it one block.
                    for pitch in rt.pending_off.drain(..) {
                        inst.note_off(pitch);
                    }
                    for n in &rt.notes {
                        if n.start >= pos && n.start < block_end {
                            inst.note_on(n.pitch);
                            if n.end < block_end {
                                rt.pending_off.push(n.pitch);
                            }
                        } else if n.start < pos && n.end >= pos && n.end < block_end {
                            inst.note_off(n.pitch);
                        }
                    }
                    let mut mono = vec![0.0f32; frames];
                    inst.render(&mut mono);
                    for i in 0..frames {
                        l[i] += mono[i];
                        r[i] += mono[i];
                    }
                }
                rt.pitch.process(&mut l, &mut r);
                rt.double.process(&mut l, &mut r);
                rt.eq.process(&mut l, &mut r);
                rt.dist.process(&mut l, &mut r);
                rt.modulation.process(&mut l, &mut r);
                rt.rev.process(&mut l, &mut r);
                rt.vinyl.process(&mut l, &mut r);
                let g = rt.gain.clamp(0.0, 1.5);
                let (pg_l, pg_r) = pan_gains(rt.pan);
                for i in 0..frames {
                    master_l[i] += l[i] * g * pg_l;
                    master_r[i] += r[i] * g * pg_r;
                }
            }
        }
        if let Some(p) = self.preview.as_mut() {
            if !p.spec.muted && p.spec.gain > 0.0 {
                let mut mono = vec![0.0f32; frames];
                if let Some(inst) = p.instrument.as_mut() {
                    inst.render(&mut mono);
                }
                if p.spec.monitor {
                    for i in 0..frames {
                        mono[i] += in_buf[i];
                    }
                }
                let mut l = vec![0.0f32; frames];
                let mut r = vec![0.0f32; frames];
                for i in 0..frames {
                    l[i] = mono[i];
                    r[i] = mono[i];
                }
                p.pitch.process(&mut l, &mut r);
                p.double.process(&mut l, &mut r);
                p.eq.process(&mut l, &mut r);
                p.dist.process(&mut l, &mut r);
                p.modulation.process(&mut l, &mut r);
                p.rev.process(&mut l, &mut r);
                p.vinyl.process(&mut l, &mut r);
                let g = p.spec.gain.clamp(0.0, 1.5);
                let (pg_l, pg_r) = pan_gains(p.spec.pan);
                for i in 0..frames {
                    master_l[i] += l[i] * g * pg_l;
                    master_r[i] += r[i] * g * pg_r;
                }
            }
        }
        let mg = self.master_gain.clamp(0.0, 1.5);
        for (i, chunk) in data.chunks_mut(channels.max(1)).enumerate() {
            let l = master_l.get(i).copied().unwrap_or(0.0) * mg;
            let r = master_r.get(i).copied().unwrap_or(0.0) * mg;
            if channels == 1 {
                chunk[0] = (l + r) * 0.5;
            } else {
                for (c, s) in chunk.iter_mut().enumerate() {
                    *s = if c % 2 == 0 { l } else { r };
                }
            }
        }
        if self.state == ST_PLAYING || self.state == ST_RECORDING {
            self.pos += frames as u64;
            self.shared.pos.store(self.pos, Ordering::Relaxed);
        }
    }
}

pub struct AudioHandle {
    pub shared: Arc<Shared>,
    commands: Arc<ArrayQueue<EngineCommand>>,
    events: mpsc::Receiver<UiEvent>,
    pub input_ok: bool,
    _out: cpal::Stream,
    _input: Option<cpal::Stream>,
}

impl AudioHandle {
    pub fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let out_dev = host
            .default_output_device()
            .ok_or_else(|| "no default output device".to_string())?;
        let out_cfg = pick_config(&out_dev, false, 2)?;
        let out_fmt = out_cfg.sample_format();
        if out_fmt != SampleFormat::F32 {
            return Err(format!("output sample format {out_fmt:?} is not f32"));
        }
        let out_config: StreamConfig = out_cfg.config();
        let out_channels = out_config.channels as usize;

        let shared = Arc::new(Shared::new());
        let commands = Arc::new(ArrayQueue::new(2048));
        let input = Arc::new(ArrayQueue::new(SR as usize * 4));
        let (evt_tx, evt_rx) = mpsc::channel();
        let mut engine = Engine {
            shared: shared.clone(),
            commands: commands.clone(),
            input: input.clone(),
            events: evt_tx,
            state: ST_STOPPED,
            pos: 0,
            master_gain: 0.8,
            transport: None,
            preview: None,
            rec: None,
        };
        let err_shared = shared.clone();
        let out_stream = out_dev
            .build_output_stream::<f32, _, _>(
                out_config.clone(),
                move |data: &mut [f32], _| engine.render(data, out_channels),
                move |err| {
                    if let Ok(mut e) = err_shared.error.try_lock() {
                        *e = Some(format!("output: {err}"));
                    }
                },
                None,
            )
            .map_err(|e| format!("output stream: {e}"))?;

        let mut input_stream = None;
        let mut input_ok = false;
        if let Ok(in_dev) = host.default_input_device().ok_or(()) {
            if let Ok(in_cfg) = pick_config(&in_dev, true, 1) {
                if in_cfg.sample_format() == SampleFormat::F32 {
                    let cfg = in_cfg.config();
                    let ch = cfg.channels as usize;
                    let queue = input.clone();
                    let err_shared = shared.clone();
                    if let Ok(stream) = in_dev.build_input_stream::<f32, _, _>(
                        cfg,
                        move |data: &[f32], _| {
                            for frame in data.chunks(ch) {
                                let sum: f32 = frame.iter().sum();
                                let mono = sum / ch.max(1) as f32;
                                let _ = queue.push(mono);
                            }
                        },
                        move |err| {
                            if let Ok(mut e) = err_shared.error.try_lock() {
                                *e = Some(format!("input: {err}"));
                            }
                        },
                        None,
                    ) {
                        input_stream = Some(stream);
                        input_ok = true;
                    }
                }
            }
        }

        out_stream
            .play()
            .map_err(|e| format!("start output: {e}"))?;
        if let Some(s) = input_stream.as_ref() {
            let _ = s.play();
        }
        Ok(Self {
            shared,
            commands,
            events: evt_rx,
            input_ok,
            _out: out_stream,
            _input: input_stream,
        })
    }

    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.commands.push(cmd);
    }

    pub fn poll_event(&self) -> Option<UiEvent> {
        self.events.try_recv().ok()
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Clip, ClipKind, InstrumentKind, Note, Project, TrackKind};

    fn test_engine() -> (
        Engine,
        Arc<ArrayQueue<EngineCommand>>,
        Arc<ArrayQueue<f32>>,
        mpsc::Receiver<UiEvent>,
    ) {
        let shared = Arc::new(Shared::new());
        let commands = Arc::new(ArrayQueue::new(256));
        let input = Arc::new(ArrayQueue::new(200_000));
        let (tx, rx) = mpsc::channel();
        let engine = Engine {
            shared,
            commands: commands.clone(),
            input: input.clone(),
            events: tx,
            state: ST_STOPPED,
            pos: 0,
            master_gain: 0.8,
            transport: None,
            preview: None,
            rec: None,
        };
        (engine, commands, input, rx)
    }

    fn spec_for(track: &crate::model::Track, preview: bool) -> LiveTrackSpec {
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
            monitor: false,
            preview,
        }
    }

    #[test]
    fn engine_records_mouse_style_instrument_notes_and_releases() {
        let (mut e, cmds, _input, rx) = test_engine();
        let p = Project::default();
        let keys = p.tracks[1].clone();
        cmds.push(EngineCommand::UpdateTrack(spec_for(&keys, true))).unwrap();
        cmds.push(EngineCommand::StartRecord {
            from: 0,
            plan: Arc::new(PlaybackPlan::default()),
            track: keys.id,
            kind: RecordKind::Instrument,
        })
        .unwrap();
        let mut block = vec![0.0f32; 1024 * 2];
        e.render(&mut block, 2);
        assert_eq!(e.state, ST_RECORDING);
        assert!(block.iter().all(|x| x.abs() < 1e-6));
        cmds.push(EngineCommand::NoteOn { pitch: 60 }).unwrap();
        e.render(&mut block, 2);
        let energy: f32 = block.iter().map(|x| x.abs()).sum();
        assert!(energy > 0.05, "instrument preview should be audible while recording");
        e.render(&mut block, 2);
        cmds.push(EngineCommand::NoteOff { pitch: 60 }).unwrap();
        e.render(&mut block, 2);
        cmds.push(EngineCommand::Stop).unwrap();
        e.render(&mut block, 2);
        assert_eq!(e.state, ST_STOPPED);
        let ev = rx.try_recv().expect("recording event");
        let UiEvent::Recording(rec) = ev;
        assert_eq!(rec.kind, RecordKind::Instrument);
        assert_eq!(rec.track, keys.id);
        assert!(rec.dur > 0);
        assert_eq!(rec.notes.len(), 1, "notes: {:?}", rec.notes);
        let n = &rec.notes[0];
        assert_eq!(n.pitch, 60);
        assert_eq!(n.start, 1024);
        assert_eq!(n.len, 2048);
    }

    #[test]
    fn engine_captures_input_while_recording_audio() {
        let (mut e, cmds, input, rx) = test_engine();
        let p = Project::default();
        let audio_track = p.tracks[0].clone();
        cmds.push(EngineCommand::StartRecord {
            from: 0,
            plan: Arc::new(PlaybackPlan::default()),
            track: audio_track.id,
            kind: RecordKind::Audio,
        })
        .unwrap();
        let mut block = vec![0.0f32; 1024 * 2];
        e.render(&mut block, 2); // drains stale input, captures 1024 zeros
        for i in 0..1024 {
            input.push(((i as f32) * 0.001).sin() * 0.5).unwrap();
        }
        e.render(&mut block, 2);
        cmds.push(EngineCommand::Stop).unwrap();
        e.render(&mut block, 2);
        let UiEvent::Recording(rec) = rx.try_recv().unwrap();
        assert_eq!(rec.kind, RecordKind::Audio);
        assert_eq!(rec.samples.len(), 2048);
        assert!(rec.samples[..1024].iter().all(|x| *x == 0.0));
        assert!((rec.samples[1024] - 0.0).abs() < 1e-6);
        assert!((rec.samples[1024 + 100] - (100.0f32 * 0.001).sin() * 0.5).abs() < 1e-6);
        assert_eq!(rec.dur, 2048);
    }

    #[test]
    fn engine_plays_reversed_audio_and_scheduled_notes() {
        let (mut e, cmds, _input, _rx) = test_engine();
        let mut p = Project::default();
        p.tracks[0].gain = 1.0;
        p.tracks[1].gain = 1.0;
        p.tracks[0].distortion.bypass = true;
        p.tracks[0].reverb.bypass = true;
        p.clips.push(Clip {
            id: 100,
            track: p.tracks[0].id,
            start: 0,
            dur: 4,
            kind: ClipKind::Audio {
                take: 1,
                src_start: 0,
                reversed: true,
            },
        });
        p.clips.push(Clip {
            id: 101,
            track: p.tracks[1].id,
            start: 0,
            dur: 4800,
            kind: ClipKind::Instrument {
                notes: vec![Note { pitch: 67, start: 0, len: 4000 }],
            },
        });
        let mut takes = std::collections::HashMap::new();
        takes.insert(1u64, Arc::new(vec![1.0f32, 0.5, 0.25, 0.0]));
        let plan = Arc::new(PlaybackPlan::from_project(&p, &takes));
        cmds.push(EngineCommand::SetMasterGain(1.0)).unwrap();
        cmds.push(EngineCommand::Play { from: 0, plan }).unwrap();
        let mut block = vec![0.0f32; 4800 * 2];
        e.render(&mut block, 2);
        let peak: f32 = block.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.1, "expected audible mix, peak={peak}");
        // Reversed take is [0.0, 0.25, 0.5, 1.0]; the scheduled note adds a small amount.
        assert!((block[2] - 0.25).abs() < 0.01, "left[1]={}", block[2]);
        assert_eq!(e.shared.pos.load(Ordering::Relaxed), 4800);
        e.render(&mut block, 2);
        cmds.push(EngineCommand::Pause).unwrap();
        e.render(&mut block, 2);
        assert_eq!(e.state, ST_PAUSED);
        assert_eq!(e.pos, 9600);
    }

    #[test]
    fn engine_pan_places_track_left_or_right() {
        for (pan, expect_left) in [(-1.0f32, true), (1.0f32, false)] {
            let (mut e, cmds, _input, _rx) = test_engine();
            let mut p = Project::default();
            let audio_track = &mut p.tracks[0];
            audio_track.gain = 1.0;
            audio_track.pan = pan;
            audio_track.distortion.bypass = true;
            audio_track.reverb.bypass = true;
            audio_track.vinyl.bypass = true;
            p.clips.push(Clip {
                id: 300,
                track: audio_track.id,
                start: 0,
                dur: 1024,
                kind: ClipKind::Audio {
                    take: 5,
                    src_start: 0,
                    reversed: false,
                },
            });
            let mut takes = std::collections::HashMap::new();
            takes.insert(5u64, Arc::new(vec![0.5f32; 1024]));
            let plan = Arc::new(PlaybackPlan::from_project(&p, &takes));
            cmds.push(EngineCommand::SetMasterGain(1.0)).unwrap();
            cmds.push(EngineCommand::Play { from: 0, plan }).unwrap();
            let mut block = vec![0.0f32; 1024 * 2];
            e.render(&mut block, 2);
            let (peak_l, peak_r) = block
                .chunks(2)
                .fold((0.0f32, 0.0f32), |(l, r), f| (l.max(f[0].abs()), r.max(f[1].abs())));
            if expect_left {
                assert!(peak_l > 0.5, "pan -1 should fill left, got {peak_l}");
                assert!(peak_r < 1e-5, "pan -1 should silence right, got {peak_r}");
            } else {
                assert!(peak_r > 0.5, "pan +1 should fill right, got {peak_r}");
                assert!(peak_l < 1e-5, "pan +1 should silence left, got {peak_l}");
            }
        }
        // Centre is unity on both sides.
        let (l, r) = pan_gains(0.0);
        assert!((l - 1.0).abs() < 1e-4 && (r - 1.0).abs() < 1e-4);
    }

    #[test]
    fn playback_plan_applies_track_transpose() {
        let mut p = Project::default();
        p.tracks[0].transpose = -3;
        p.tracks[1].transpose = 5;
        let inst = p.tracks[1].id;
        p.clips.push(Clip {
            id: 900,
            track: inst,
            start: 0,
            dur: 4800,
            kind: ClipKind::Instrument {
                notes: vec![Note {
                    pitch: 60,
                    start: 0,
                    len: 2400,
                }],
            },
        });
        let takes = std::collections::HashMap::new();
        let plan = PlaybackPlan::from_project(&p, &takes);
        assert_eq!(plan.tracks[0].transpose, -3);
        assert_eq!(plan.tracks[1].transpose, 5);
        assert_eq!(plan.tracks[1].notes[0].pitch, 65);
    }

    #[test]
    fn engine_plays_transposed_audio_track() {
        let (mut e, cmds, _input, _rx) = test_engine();
        let mut p = Project::default();
        p.tracks[0].gain = 1.0;
        p.tracks[0].transpose = 12;
        let take: Vec<f32> = (0..48000)
            .map(|i| (i as f32 * 0.0576).sin() * 0.4)
            .collect();
        p.clips.push(Clip {
            id: 700,
            track: p.tracks[0].id,
            start: 0,
            dur: 48000,
            kind: ClipKind::Audio {
                take: 9,
                src_start: 0,
                reversed: false,
            },
        });
        let mut takes = std::collections::HashMap::new();
        takes.insert(9u64, Arc::new(take));
        let plan = Arc::new(PlaybackPlan::from_project(&p, &takes));
        cmds.push(EngineCommand::SetMasterGain(1.0)).unwrap();
        cmds.push(EngineCommand::Play { from: 0, plan }).unwrap();
        let mut block = vec![0.0f32; 48000 * 2];
        e.render(&mut block, 2);
        let left: Vec<f32> = block.chunks(2).map(|f| f[0]).collect();
        let tail = &left[12000..42000];
        let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let freq = crossings as f32 / (tail.len() as f32 / SR as f32);
        assert!((freq - 880.0).abs() < 60.0, "transposed track freq {freq}");
    }

    #[test]
    fn engine_transposes_live_preview_instrument_notes() {
        let run = |transpose: i32, pitch: u8| -> Vec<f32> {
            let (mut e, cmds, _input, _rx) = test_engine();
            let mut p = Project::default();
            p.tracks[1].transpose = transpose;
            let keys = p.tracks[1].clone();
            cmds.push(EngineCommand::UpdateTrack(spec_for(&keys, true))).unwrap();
            cmds.push(EngineCommand::NoteOn { pitch }).unwrap();
            let mut block = vec![0.0f32; 1024 * 2];
            e.render(&mut block, 2);
            block
        };
        let shifted = run(2, 60);
        let direct = run(0, 62);
        assert!(shifted.iter().any(|x| x.abs() > 0.01));
        assert_eq!(shifted, direct, "preview transpose should match playing the shifted pitch");
    }

    #[test]
    fn instrument_clips_play_through_track_effects() {
        for kind in InstrumentKind::ALL {
            let (mut e, cmds, _input, _rx) = test_engine();
            let mut p = Project::default();
            let t = &mut p.tracks[1];
            t.kind = TrackKind::Instrument(kind);
            t.params = kind.defaults();
            t.distortion.bypass = false;
            t.distortion.drive = 0.8;
            t.reverb.bypass = false;
            t.reverb.decay = 0.4;
            t.reverb.mix = 0.4;
            t.vinyl.bypass = false;
            t.vinyl.amount = 0.5;
            t.vinyl.hiss = 0.3;
            t.modulation.bypass = false;
            t.modulation.depth = 0.5;
            t.double = DoubleSettings {
                delay_ms: 14.0,
                detune_cents: 8.0,
            };
            p.clips.push(Clip {
                id: 200,
                track: t.id,
                start: 0,
                dur: 4800,
                kind: ClipKind::Instrument {
                    notes: vec![Note { pitch: 60, start: 0, len: 4000 }],
                },
            });
            let takes = std::collections::HashMap::new();
            let plan = Arc::new(PlaybackPlan::from_project(&p, &takes));
            cmds.push(EngineCommand::SetMasterGain(1.0)).unwrap();
            cmds.push(EngineCommand::Play { from: 0, plan }).unwrap();
            let mut block = vec![0.0f32; 4800 * 2];
            e.render(&mut block, 2);
            let peak: f32 = block.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(peak > 0.01, "{} silent through FX chain", kind.label());
            assert!(block.iter().all(|x| x.is_finite()), "{} NaN", kind.label());
        }
    }
}

fn pick_config(
    dev: &cpal::Device,
    input: bool,
    prefer_channels: u16,
) -> Result<cpal::SupportedStreamConfig, String> {
    let mut best: Option<cpal::SupportedStreamConfig> = None;
    let configs: Vec<cpal::SupportedStreamConfigRange> = if input {
        dev.supported_input_configs().map(|it| it.collect()).unwrap_or_default()
    } else {
        dev.supported_output_configs().map(|it| it.collect()).unwrap_or_default()
    };
    for r in configs {
        if r.sample_format() != SampleFormat::F32 {
            continue;
        }
        if r.min_sample_rate() > SR || r.max_sample_rate() < SR {
            continue;
        }
        if r.channels() > 2 || r.channels() == 0 {
            continue;
        }
        let cfg = r.with_sample_rate(SR);
        let score = if cfg.channels() == prefer_channels { 2 } else { 1 };
        if best.map(|b| score > if b.channels() == prefer_channels { 2 } else { 1 }).unwrap_or(true) {
            best = Some(cfg);
        }
    }
    if let Some(c) = best {
        return Ok(c);
    }
    let d = if input {
        dev.default_input_config()
    } else {
        dev.default_output_config()
    }
    .map_err(|e| format!("no f32 48k config ({e})"))?;
    Ok(d)
}
