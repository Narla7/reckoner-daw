use crate::dsp::{
    Distortion, DoubleTrack, GraphicEq, Instrument, Modulation, Reverb, TrackPitch, VinylCrackle,
    pan_gains,
};
use crate::model::{ClipKind, Project, SR, TrackKind, transpose_pitch};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Offline mixdown of the whole project, including effects and reverb tails.
pub fn render_mix(
    project: &Project,
    takes: &HashMap<u64, Arc<Vec<f32>>>,
    master_gain: f32,
) -> (Vec<f32>, Vec<f32>) {
    let end = project.end_frame();
    let tail_secs = project
        .tracks
        .iter()
        .filter(|t| !t.muted)
        .map(|t| {
            let pitch_tail = if matches!(&t.kind, TrackKind::Audio) && t.transpose.clamp(-12, 12) != 0
            {
                0.09
            } else {
                0.0
            };
            t.double.tail_seconds() + t.reverb.tail_seconds() + pitch_tail
        })
        .fold(0.0f32, f32::max);
    let tail_frames = (tail_secs * SR as f32).ceil() as u64;
    let total = if end == 0 { 0 } else { (end + tail_frames) as usize };
    let mut mix_l = vec![0.0f32; total];
    let mut mix_r = vec![0.0f32; total];
    if total == 0 {
        return (mix_l, mix_r);
    }
    for t in &project.tracks {
        if t.muted || t.gain <= 0.0001 {
            continue;
        }
        let transpose = t.transpose.clamp(-12, 12);
        let mut l = vec![0.0f32; total];
        let mut r = vec![0.0f32; total];
        match &t.kind {
            TrackKind::Audio => {
                for c in project.track_clips(t.id) {
                    if let ClipKind::Audio {
                        take,
                        src_start,
                        reversed,
                    } = &c.kind
                    {
                        let Some(buf) = takes.get(take) else { continue };
                        for i in 0..c.dur {
                            let f = c.start + i;
                            if f as usize >= total {
                                break;
                            }
                            let src = if *reversed {
                                src_start + c.dur - 1 - i
                            } else {
                                src_start + i
                            };
                            if let Some(&s) = buf.get(src as usize) {
                                l[f as usize] += s;
                                r[f as usize] += s;
                            }
                        }
                    }
                }
            }
            TrackKind::Instrument(kind) => {
                let mut inst = Instrument::new(*kind);
                inst.set_params(t.params);
                let mut notes: Vec<(u64, u64, u8)> = Vec::new();
                for c in project.track_clips(t.id) {
                    if let ClipKind::Instrument { notes: ns } = &c.kind {
                        for n in ns {
                            notes.push((
                                c.start + n.start,
                                c.start + n.start + n.len,
                                transpose_pitch(n.pitch, transpose),
                            ));
                        }
                    }
                }
                let block = 128usize;
                let mut mono = vec![0.0f32; block];
                let mut pos = 0u64;
                let mut pending_off: Vec<u8> = Vec::new();
                while pos < total as u64 {
                    let frames = block.min(total - pos as usize);
                    let block_end = pos + frames as u64;
                    for pitch in pending_off.drain(..) {
                        inst.note_off(pitch);
                    }
                    for &(ns, ne, pitch) in &notes {
                        if ns >= pos && ns < block_end {
                            inst.note_on(pitch);
                            if ne < block_end {
                                pending_off.push(pitch);
                            }
                        } else if ns < pos && ne >= pos && ne < block_end {
                            inst.note_off(pitch);
                        }
                    }
                    mono.fill(0.0);
                    inst.render(&mut mono[..frames]);
                    for i in 0..frames {
                        l[pos as usize + i] += mono[i];
                        r[pos as usize + i] += mono[i];
                    }
                    pos += frames as u64;
                }
            }
        }
        if t.is_audio() {
            let mut pitch = TrackPitch::new(transpose);
            pitch.process(&mut l, &mut r);
        }
        let mut double = DoubleTrack::new(t.double.clone());
        double.process(&mut l, &mut r);
        let mut eq = GraphicEq::new(t.eq.clone());
        eq.process(&mut l, &mut r);
        let mut dist = Distortion::new(t.distortion.clone());
        dist.process(&mut l, &mut r);
        let mut modulation = Modulation::new(t.modulation.clone());
        modulation.process(&mut l, &mut r);
        let mut rev = Reverb::new(t.reverb.clone());
        rev.process(&mut l, &mut r);
        let mut vinyl = VinylCrackle::new(t.vinyl.clone());
        vinyl.process(&mut l, &mut r);
        let g = t.gain.clamp(0.0, 1.5);
        let (pg_l, pg_r) = pan_gains(t.pan);
        for i in 0..total {
            mix_l[i] += l[i] * g * pg_l;
            mix_r[i] += r[i] * g * pg_r;
        }
    }
    let mg = master_gain.clamp(0.0, 1.5);
    for i in 0..total {
        mix_l[i] *= mg;
        mix_r[i] *= mg;
    }
    (mix_l, mix_r)
}

pub fn write_wav(path: &Path, l: &[f32], r: &[f32], sr: u32) -> io::Result<()> {
    let frames = l.len().min(r.len()) as u32;
    let data_len = frames * 4;
    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&sr.to_le_bytes())?;
    f.write_all(&(sr * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    let mut buf = Vec::with_capacity(frames as usize * 4);
    for i in 0..frames as usize {
        let a = to_i16(l[i]);
        let b = to_i16(r[i]);
        buf.extend_from_slice(&a.to_le_bytes());
        buf.extend_from_slice(&b.to_le_bytes());
    }
    f.write_all(&buf)?;
    Ok(())
}

fn to_i16(x: f32) -> i16 {
    let x = if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
    (x * 32767.0).round() as i16
}

/// Starting folder for the export save dialog (`~/Music` when it exists).
pub fn export_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let music = home.join("Music");
    if music.is_dir() { music } else { home }
}

pub fn suggested_filename() -> String {
    "reckoner-daw.wav".to_string()
}

/// Make a typed save name into a safe single `.wav` filename. Path separators
/// are neutralised so `export_dir.join(name)` can never escape the chosen folder.
pub fn normalized_wav_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| if c == '/' || c == '\\' || c == '\0' { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim();
    let base = if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        "reckoner-daw"
    } else {
        cleaned
    };
    if base.to_ascii_lowercase().ends_with(".wav") {
        base.to_string()
    } else {
        format!("{base}.wav")
    }
}

/// Render the whole project offline and write it to an explicit path chosen
/// by the user (the save picker already handles overwrite confirmation).
pub fn write_project_to(
    project: &Project,
    takes: &HashMap<u64, Arc<Vec<f32>>>,
    path: &Path,
) -> Result<(), String> {
    if project.end_frame() == 0 {
        return Err("nothing to export — record or import something first".to_string());
    }
    let (l, r) = render_mix(project, takes, project.master_gain);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create folder: {e}"))?;
        }
    }
    write_wav(path, &l, &r, SR).map_err(|e| format!("write wav: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Clip, ClipKind as CK, DoubleSettings, InstrumentKind, ModMode, ModSettings, Note,
        ReverbMode, TrackKind,
    };
    use std::sync::Arc;

    #[test]
    fn wav_export_names_are_safe_and_end_in_wav() {
        assert_eq!(normalized_wav_name("my take"), "my take.wav");
        assert_eq!(normalized_wav_name("  song.WAV  "), "song.WAV");
        assert_eq!(normalized_wav_name(""), "reckoner-daw.wav");
        assert_eq!(normalized_wav_name(".."), "reckoner-daw.wav");
        assert_eq!(normalized_wav_name("../evil"), ".._evil.wav");
    }

    #[test]
    fn wav_roundtrip_header_and_samples() {
        let dir = std::env::temp_dir().join(format!("daw-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.wav");
        let l = vec![0.0, 0.5, -0.5, 1.0];
        let r = vec![0.25, -0.25, 0.0, -1.0];
        write_wav(&path, &l, &r, SR).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2);
        assert_eq!(u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]), SR);
        assert_eq!(bytes.len(), 44 + 4 * 4);
        let first = i16::from_le_bytes([bytes[44], bytes[45]]);
        assert_eq!(first, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_writes_wav_to_explicit_path_creating_parent_dirs() {
        let mut p = Project::default();
        let t = &mut p.tracks[0];
        t.vinyl.bypass = false;
        t.vinyl.amount = 0.5;
        p.clips.push(Clip {
            id: 80,
            track: p.tracks[0].id,
            start: 0,
            dur: 4800,
            kind: CK::Audio { take: 1, src_start: 0, reversed: false },
        });
        let mut takes = HashMap::new();
        takes.insert(1u64, Arc::new(vec![0.2f32; 4800]));
        let dir = std::env::temp_dir().join(format!("daw-export-test-{}", std::process::id()));
        let path = dir.join("nested/out.wav");
        let _ = std::fs::remove_dir_all(&dir);
        write_project_to(&p, &takes, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert!(bytes.len() > 44, "no audio data written");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(write_project_to(&Project::default(), &takes, &path).is_err());
    }

    #[test]
    fn vinyl_crackle_is_rendered_into_the_mix() {
        let mut p = Project::default();
        let take: Arc<Vec<f32>> = Arc::new(vec![0.0f32; SR as usize]); // one second of silence
        let t = &mut p.tracks[0];
        t.gain = 1.0;
        t.vinyl.bypass = false;
        t.vinyl.amount = 0.8;
        t.vinyl.hiss = 0.5;
        p.clips.push(Clip {
            id: 70,
            track: p.tracks[0].id,
            start: 0,
            dur: SR as u64,
            kind: CK::Audio { take: 1, src_start: 0, reversed: false },
        });
        let mut takes = HashMap::new();
        takes.insert(1u64, take);
        let (l, _) = render_mix(&p, &takes, 1.0);
        let peak = l.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        assert!(peak > 0.01 && peak < 1.5, "vinyl mix peak {peak}");
        assert!(l.iter().all(|x| x.is_finite()));
        p.tracks[0].vinyl.bypass = true;
        let (dry, _) = render_mix(&p, &takes, 1.0);
        assert!(dry.iter().all(|x| x.abs() < 1e-6), "bypassed vinyl must stay silent");
    }

    #[test]
    fn mix_includes_reverse_mute_and_reverb_tail() {
        let mut p = Project::default();
        let t = &mut p.tracks[0];
        t.gain = 1.0;
        t.reverb.bypass = false;
        t.reverb.decay = 0.2;
        t.reverb.mix = 0.4;
        let take: Arc<Vec<f32>> = Arc::new(vec![1.0, 0.5, 0.25, 0.0]);
        p.clips.push(Clip {
            id: 50,
            track: p.tracks[0].id,
            start: 0,
            dur: 4,
            kind: CK::Audio {
                take: 1,
                src_start: 0,
                reversed: true,
            },
        });
        let mut takes = HashMap::new();
        takes.insert(1u64, take);
        let (l, _) = render_mix(&p, &takes, 1.0);
        // Reversed audible order starts with 0.0, 0.25, 0.5, 1.0 (plus wet tail).
        assert!(l.len() > 4, "expected reverb tail");
        assert!((l[1] - 0.25 * 0.6).abs() < 0.02, "expected reversed sample + dry/mix, got {}", l[1]);
        // Muted track contributes nothing.
        let mut p2 = p.clone();
        p2.tracks[0].muted = true;
        let (quiet, _) = render_mix(&p2, &takes, 1.0);
        assert!(quiet.iter().all(|x| x.abs() < 1e-6));
        // Instrument track renders through its FX and exports sound.
        let mut p3 = Project::default();
        let inst = p3.tracks[1].id;
        p3.tracks[1].kind = TrackKind::Instrument(InstrumentKind::Synth);
        p3.clips.push(Clip {
            id: 60,
            track: inst,
            start: 0,
            dur: 4800,
            kind: CK::Instrument {
                notes: vec![Note { pitch: 60, start: 0, len: 4000 }],
            },
        });
        let (l, _) = render_mix(&p3, &takes, 0.8);
        assert!(l.iter().any(|x| x.abs() > 0.01));
    }

    #[test]
    fn transpose_shifts_instrument_notes_and_audio_pitch() {
        let takes = HashMap::new();
        let make_inst = |pitch: u8, transpose: i32| {
            let mut p = Project::default();
            p.tracks[0].muted = true;
            let t = &mut p.tracks[1];
            t.kind = TrackKind::Instrument(InstrumentKind::Synth);
            t.transpose = transpose;
            t.gain = 1.0;
            p.clips.push(Clip {
                id: 1,
                track: t.id,
                start: 0,
                dur: 24000,
                kind: CK::Instrument {
                    notes: vec![Note {
                        pitch,
                        start: 0,
                        len: 20000,
                    }],
                },
            });
            p
        };
        // Shifting C4 up 2 semitones sounds identical to writing D4 directly.
        let up = make_inst(60, 2);
        let direct = make_inst(62, 0);
        let (al, ar) = render_mix(&up, &takes, 1.0);
        let (bl, br) = render_mix(&direct, &takes, 1.0);
        assert_eq!(al.len(), bl.len());
        assert!(al.iter().chain(&ar).all(|x| x.is_finite()));
        assert!(al.iter().zip(&bl).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(ar.iter().zip(&br).all(|(a, b)| (a - b).abs() < 1e-6));
        assert!(al.iter().any(|x| x.abs() > 0.01));

        // Audio tracks are pitch-shifted in place and get a short shifter tail.
        let mut pa = Project::default();
        pa.tracks[0].gain = 1.0;
        let take: Arc<Vec<f32>> = Arc::new(
            (0..24000)
                .map(|i| (i as f32 * 0.0576).sin() * 0.3)
                .collect(),
        );
        let mut takes2 = HashMap::new();
        takes2.insert(1u64, take);
        pa.clips.push(Clip {
            id: 2,
            track: pa.tracks[0].id,
            start: 0,
            dur: 24000,
            kind: CK::Audio {
                take: 1,
                src_start: 0,
                reversed: false,
            },
        });
        let (dry, _) = render_mix(&pa, &takes2, 1.0);
        pa.tracks[0].transpose = 2;
        let (shifted, _) = render_mix(&pa, &takes2, 1.0);
        assert!(shifted.iter().all(|x| x.is_finite()));
        assert!(shifted.len() > dry.len(), "audio transpose tail missing");
        let n = dry.len().min(shifted.len());
        assert!(
            (0..n).any(|i| (shifted[i] - dry[i]).abs() > 0.01),
            "audio transpose had no effect"
        );
    }

    #[test]
    fn mix_renders_fuzz_modulation_reverb_modes_and_double_tracking() {
        let mut p = Project::default();
        let t = &mut p.tracks[0];
        t.gain = 1.0;
        let take: Arc<Vec<f32>> = Arc::new(
            (0..9600)
                .map(|i| (i as f32 * 0.08).sin() * 0.25)
                .collect(),
        );
        p.clips.push(Clip {
            id: 90,
            track: p.tracks[0].id,
            start: 0,
            dur: 9600,
            kind: CK::Audio {
                take: 1,
                src_start: 0,
                reversed: false,
            },
        });
        let mut takes = HashMap::new();
        takes.insert(1u64, take);
        let (dry, _) = render_mix(&p, &takes, 1.0);
        let differs = |a: &[f32], b: &[f32]| {
            let n = a.len().min(b.len());
            (0..n).any(|i| (a[i] - b[i]).abs() > 0.01)
        };

        p.tracks[0].distortion.bypass = false;
        p.tracks[0].distortion.drive = 0.85;
        p.tracks[0].distortion.fuzz = 1.0;
        let (fuzz, _) = render_mix(&p, &takes, 1.0);
        assert!(fuzz.iter().all(|x| x.is_finite()));
        assert!(differs(&fuzz, &dry), "fuzz had no audible effect");
        p.tracks[0].distortion.bypass = true;

        p.tracks[0].modulation = ModSettings {
            bypass: false,
            mode: ModMode::Tremolo,
            rate: 0.5,
            depth: 0.9,
            mix: 1.0,
        };
        let (modded, _) = render_mix(&p, &takes, 1.0);
        assert!(modded.iter().all(|x| x.is_finite()));
        assert!(differs(&modded, &dry), "modulation had no audible effect");
        p.tracks[0].modulation.bypass = true;

        p.tracks[0].double = DoubleSettings {
            delay_ms: 14.0,
            detune_cents: 8.0,
        };
        let (doubled, _) = render_mix(&p, &takes, 1.0);
        assert!(doubled.iter().all(|x| x.is_finite()));
        assert!(differs(&doubled, &dry), "double tracking had no effect");
        assert!(doubled.len() > dry.len() + 600, "double delay tail truncated");
        p.tracks[0].double = DoubleSettings::default();

        for mode in [ReverbMode::Reverse, ReverbMode::Shimmer, ReverbMode::Gated] {
            let track = &mut p.tracks[0];
            track.reverb.bypass = false;
            track.reverb.decay = 0.4;
            track.reverb.damping = 0.4;
            track.reverb.mix = 0.6;
            track.reverb.mode = mode;
            let (wet, _) = render_mix(&p, &takes, 1.0);
            assert!(wet.iter().all(|x| x.is_finite()), "{mode:?} NaN");
            assert!(wet.len() > dry.len(), "{mode:?} missing tail");
            assert!(differs(&wet, &dry), "{mode:?} had no effect");
            let tail_peak = wet[dry.len()..].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(tail_peak > 1e-5, "{mode:?} tail silent");
        }
    }
}
