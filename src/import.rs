use crate::model::{ROOT_NAMES, SR};
use std::f32::consts::TAU;
use std::fs::File;
use std::path::{Path, PathBuf};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Decode an audio file (wav, mp3, flac, ogg/vorbis, and the rest of
/// Symphonia's codecs), downmix to mono and resample to the project's 48 kHz.
pub fn load_audio_file(path: &Path) -> Result<Vec<f32>, String> {
    let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format_opts = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let meta_opts = MetadataOptions::default();
    let mut format = symphonia::default::get_probe()
        .format(&hint, mss, &format_opts, &meta_opts)
        .map_err(|e| format!("unsupported or corrupt audio file: {e}"))?
        .format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| "no audio track in file".to_string())?;
    let track_id = track.id;
    let mut rate = track.codec_params.sample_rate.unwrap_or(SR);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("unsupported codec: {e}"))?;

    let mut mono: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("read error: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(format!("decode error: {e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let mut sbuf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sbuf.copy_interleaved_ref(decoded);
        for frame in sbuf.samples().chunks(channels) {
            let sum: f32 = frame.iter().sum();
            mono.push(sum / channels as f32);
        }
    }
    if mono.is_empty() {
        return Err("no audio samples decoded".to_string());
    }
    if rate != SR {
        mono = resample_linear(&mono, rate, SR);
    }
    Ok(mono)
}

fn resample_linear(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    if input.is_empty() || from == to || from == 0 {
        return input.to_vec();
    }
    let out_len = ((input.len() as f64) * to as f64 / from as f64).round().max(1.0) as usize;
    let step = from as f64 / to as f64;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 * step;
        let idx = src.floor() as usize;
        let frac = (src - idx as f64) as f32;
        let a = input.get(idx).copied().unwrap_or(0.0);
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}

/// File extensions the importer accepts (Symphonia handles the decoding).
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "wave", "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "wma", "aiff", "aif",
];

pub fn is_audio_path(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
}

/// Resolve paths dropped from a file manager (or selected in the browser) into
/// audio files. Directories contribute their direct audio children.
pub fn collect_audio_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        if path.is_dir() {
            if let Ok(rd) = std::fs::read_dir(path) {
                let mut files: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| is_audio_path(p))
                    .collect();
                files.sort();
                for f in files {
                    if !out.contains(&f) {
                        out.push(f);
                    }
                }
            }
        } else if is_audio_path(path) && !out.contains(path) {
            out.push(path.clone());
        }
    }
    out
}

pub fn display_name(path: &Path) -> String {
    let full = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("imported audio");
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported");
    let mut name: String = stem.chars().take(22).collect();
    if stem.chars().count() > 22 {
        name.push('…');
    }
    let _ = full;
    name
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DetectedScale {
    pub root: u8,
    pub minor: bool,
}

impl DetectedScale {
    pub fn label(&self) -> String {
        format!(
            "{} {}",
            ROOT_NAMES[(self.root % 12) as usize],
            if self.minor { "minor" } else { "major" }
        )
    }
}

const MAJOR_PROFILE: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const MINOR_PROFILE: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = -TAU / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len >> 1;
        let mut i = 0usize;
        while i < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let nw_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = nw_re;
            }
            i += len;
        }
        len <<= 1;
    }
}

fn profile_corr(chroma: &[f64; 12], profile: &[f64; 12], root: usize) -> f64 {
    let mut rotated = [0.0f64; 12];
    for pc in 0..12 {
        rotated[pc] = profile[(pc + 12 - root) % 12];
    }
    let ma = chroma.iter().sum::<f64>() / 12.0;
    let mb = rotated.iter().sum::<f64>() / 12.0;
    let (mut num, mut da, mut db) = (0.0, 0.0, 0.0);
    for i in 0..12 {
        let x = chroma[i] - ma;
        let y = rotated[i] - mb;
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 1e-18 || db <= 1e-18 {
        0.0
    } else {
        num / (da * db).sqrt()
    }
}

/// Estimate whether the audio is in a major or minor key (never pentatonic).
/// Uses a chroma profile from spectral peaks and Krumhansl-Kessler key
/// profiles; returns `None` for silence / unusably short clips.
pub fn detect_scale(samples: &[f32], sample_rate: u32) -> Option<DetectedScale> {
    if sample_rate == 0 || samples.len() < 1024 {
        return None;
    }
    const N: usize = 8192;
    let sr = sample_rate as f32;
    let mut starts = Vec::new();
    if samples.len() <= N {
        starts.push(0usize);
    } else {
        let span = samples.len() - N;
        let count = 128usize.min(((samples.len() - N) / (N / 2)).max(1) + 1);
        if count <= 1 {
            starts.push(span / 2);
        } else {
            for k in 0..count {
                starts.push(k * span / (count - 1));
            }
        }
    }
    let window: Vec<f32> = (0..N)
        .map(|i| 0.5 - 0.5 * (TAU * i as f32 / N as f32).cos())
        .collect();
    let fmin = 65.0f32;
    let fmax = 2100.0f32;
    let kmin = ((fmin * N as f32 / sr).ceil() as usize).max(1);
    let kmax = ((fmax * N as f32 / sr).floor() as usize).min(N / 2 - 1);
    let mut chroma = [0.0f64; 12];
    let mut bass_chroma = [0.0f64; 12];
    let bass_kmax = ((350.0f32 * N as f32 / sr).floor() as usize).min(N / 2 - 1);
    let mut re = vec![0.0f32; N];
    let mut im = vec![0.0f32; N];
    let mut used = 0usize;
    for &start in &starts {
        re.fill(0.0);
        im.fill(0.0);
        let mut energy = 0.0f32;
        for i in 0..N {
            let s = samples.get(start + i).copied().unwrap_or(0.0);
            energy += s * s;
            re[i] = s * window[i];
        }
        if (energy / N as f32).sqrt() < 1e-4 {
            continue;
        }
        fft(&mut re, &mut im);
        for k in kmin..=kmax {
            let mag2 = re[k] * re[k] + im[k] * im[k];
            if mag2 <= 1e-12 {
                continue;
            }
            let freq = k as f32 * sr / N as f32;
            let midi = 69.0 + 12.0 * (freq / 440.0).log2();
            let pc = ((midi.round() as i32 % 12) + 12) % 12;
            // Lower-to-mid frequencies carry the harmonic root weight; keep
            // high harmonics present without letting them dominate.
            let weight = 1.0 / (freq.sqrt().max(1.0));
            let mag = mag2.sqrt();
            chroma[pc as usize] += (mag * weight) as f64;
            if k >= kmin && k <= bass_kmax {
                bass_chroma[pc as usize] += mag as f64;
            }
        }
        used += 1;
    }
    if used == 0 {
        return None;
    }
    let bass_sum: f64 = bass_chroma.iter().sum();
    let mut best = (f64::NEG_INFINITY, 0u8, false);
    for root in 0..12 {
        // Small bass-root prior: the lowest notes usually anchor the tonic.
        let bass_bonus = if bass_sum > 1e-12 {
            0.12 * (bass_chroma[root] / bass_sum)
        } else {
            0.0
        };
        let maj = profile_corr(&chroma, &MAJOR_PROFILE, root) + bass_bonus;
        if maj > best.0 {
            best = (maj, root as u8, false);
        }
        let min = profile_corr(&chroma, &MINOR_PROFILE, root) + bass_bonus;
        if min > best.0 {
            best = (min, root as u8, true);
        }
    }
    if !best.0.is_finite() {
        None
    } else {
        Some(DetectedScale {
            root: best.1,
            minor: best.2,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_wav(path: &Path, rate: u32, channels: u16, frames: &[Vec<i16>]) {
        let data_len = (frames.len() * channels as usize * 2) as u32;
        let mut f = File::create(path).unwrap();
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + data_len).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&channels.to_le_bytes()).unwrap();
        f.write_all(&rate.to_le_bytes()).unwrap();
        f.write_all(&(rate * channels as u32 * 2).to_le_bytes()).unwrap();
        f.write_all(&(channels * 2).to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        for frame in frames {
            for s in frame {
                f.write_all(&s.to_le_bytes()).unwrap();
            }
        }
    }

    #[test]
    fn imports_wav_downmixes_and_resamples_to_project_rate() {
        let dir = std::env::temp_dir().join(format!("daw-import-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 44.1k stereo: left +0.5, right -0.25 -> mono +0.125; 0.25 s long.
        let frames: Vec<Vec<i16>> = (0..11025)
            .map(|_| vec![(0.5f32 * 32767.0) as i16, (-0.25f32 * 32767.0) as i16])
            .collect();
        let path = dir.join("clip.wav");
        write_wav(&path, 44100, 2, &frames);
        let out = load_audio_file(&path).unwrap();
        assert!((out.len() as i64 - 12000).abs() <= 2, "len {}", out.len());
        assert!(out.iter().all(|x| x.is_finite()));
        assert!((out[100] - 0.125).abs() < 0.01, "sample {}", out[100]);
        assert_eq!(display_name(&path), "clip");

        // 48k mono short file keeps its sample count.
        let mono_frames: Vec<Vec<i16>> = (0..100).map(|i| vec![(i as f32 * 200.0) as i16]).collect();
        let mono_path = dir.join("mono.wav");
        write_wav(&mono_path, 48000, 1, &mono_frames);
        let m = load_audio_file(&mono_path).unwrap();
        assert_eq!(m.len(), 100);
        assert!((m[50] - (50.0 * 200.0 / 32768.0)).abs() < 0.002);

        // nonsense file fails cleanly.
        let bad = dir.join("bad.mp3");
        std::fs::write(&bad, b"not audio").unwrap();
        assert!(load_audio_file(&bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn synth_chords(chords: &[&[f32]], hold_secs: f32, sr: u32) -> Vec<f32> {
        let per = (hold_secs * sr as f32) as usize;
        let mut out = Vec::with_capacity(per * chords.len());
        for chord in chords {
            for i in 0..per {
                let t = i as f32 / sr as f32;
                let attack = (i as f32 / (0.02 * sr as f32)).min(1.0);
                let release = ((per - i) as f32 / (0.05 * sr as f32)).min(1.0);
                let mut s = 0.0f32;
                for &f in *chord {
                    s += (TAU * f * t).sin();
                    s += 0.5 * (TAU * 2.0 * f * t).sin();
                    s += 0.25 * (TAU * 3.0 * f * t).sin();
                }
                out.push(s / (chord.len() as f32 * 2.0) * attack * release);
            }
        }
        out
    }

    #[test]
    fn detects_c_major_and_gb_minor_never_pentatonic() {
        // C major progression: C - F - G.
        let c_major = synth_chords(
            &[
                &[261.63, 329.63, 392.00],
                &[349.23, 440.00, 523.25],
                &[392.00, 493.88, 587.33],
            ],
            0.6,
            48000,
        );
        let key = detect_scale(&c_major, 48000).expect("C major key");
        assert_eq!(key.label(), "C major");
        assert!(!key.label().contains("pentatonic"));

        // F#/Gb minor progression: F#m - A - D (Gb minor spelled with flats).
        let gb_minor = synth_chords(
            &[
                &[369.99, 440.00, 554.37],
                &[440.00, 554.37, 659.25],
                &[293.66, 369.99, 440.00],
            ],
            0.6,
            48000,
        );
        let key = detect_scale(&gb_minor, 48000).expect("Gb minor key");
        assert_eq!(key.label(), "Gb minor");
        assert_eq!(key.root, 6);
        assert!(key.minor);

        // A minor progression should not be mistaken for its relative major.
        let a_minor = synth_chords(
            &[
                &[220.00, 261.63, 329.63],
                &[349.23, 440.00, 523.25],
                &[392.00, 493.88, 587.33],
            ],
            0.6,
            48000,
        );
        let key = detect_scale(&a_minor, 48000).expect("A minor key");
        assert_eq!(key.label(), "A minor");

        // Pentatonic-sounding material still reports a major/minor key, never pentatonic.
        let c_pent = synth_chords(&[&[261.63, 293.66, 329.63, 392.00, 440.00]], 1.0, 48000);
        let label = detect_scale(&c_pent, 48000).unwrap().label();
        assert!(label == "C major" || label == "A minor", "pentatonic input → {label}");
        assert!(!label.contains("pentatonic"));

        // Silence has no detectable key.
        assert!(detect_scale(&vec![0.0f32; 48000], 48000).is_none());
    }

    #[test]
    fn wav_import_pipeline_reports_major_and_minor_keys() {
        let dir = std::env::temp_dir().join(format!("daw-key-wav-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut check = |name: &str, freqs: &[f32], expect: &str| {
            let samples = synth_chords(&[freqs], 1.0, 48000);
            let frames: Vec<Vec<i16>> = samples
                .iter()
                .map(|s| vec![(s.clamp(-1.0, 1.0) * 30000.0) as i16])
                .collect();
            let path = dir.join(format!("{name}.wav"));
            write_wav(&path, 48000, 1, &frames);
            let decoded = load_audio_file(&path).unwrap();
            let key = detect_scale(&decoded, SR).unwrap();
            assert_eq!(key.label(), expect);
        };
        // C major chord and Gb minor chord written as actual WAV files and decoded.
        check("c-major", &[261.63, 329.63, 392.00], "C major");
        check("gb-minor", &[369.99, 440.00, 554.37], "Gb minor");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropped_items_resolve_audio_files_and_skip_other_files() {
        let dir = std::env::temp_dir().join(format!("daw-drop-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let wav = dir.join("a.wav");
        let mp3 = dir.join("folder/b.MP3");
        let txt = dir.join("folder/notes.txt");
        std::fs::write(&wav, b"x").unwrap();
        std::fs::write(&mp3, b"x").unwrap();
        std::fs::write(&txt, b"x").unwrap();
        let found = collect_audio_paths(&[
            wav.clone(),
            txt.clone(),
            dir.join("folder"),
            dir.join("missing.wav"),
        ]);
        assert_eq!(found, vec![wav, mp3]);
        assert!(collect_audio_paths(&[txt]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
