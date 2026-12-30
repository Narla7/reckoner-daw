use crate::model::SR;
use std::fs::File;
use std::path::Path;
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
}
