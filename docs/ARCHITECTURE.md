# Reckoner DAW architecture

Deep reference for agents. Source of truth is always the code; this file exists
so a new session doesn't have to re-derive the wiring. Update it when structure
or invariants change.

## Stack & build

Single Rust binary crate `reckoner-daw` (`Cargo.toml`, edition 2024). No build
script, no generated assets, no JS frontend.

- `gpui = "=0.3.0"` + `gpui_platform` (wayland + x11) — UI, windowing, input.
- `cpal = "0.18.2"` (pipewire feature, ALSA fallback) — 48 kHz f32 stereo output,
  optional mono input.
- `crossbeam-queue` (`ArrayQueue`) — lock-free UI→engine command/audio queues.
- `serde` + `serde_json` — project/plugin-state-free JSON autosave.
- `symphonia` (all features) — WAV/MP3/FLAC/OGG/etc. decode for import.
- `Cargo.lock` is committed. Release profile opt-level 3; dev opt-level 1.

`src/main.rs` opens a 1320×840 GPUI window titled `Reckoner DAW`, app id
`reckoner-daw`, and builds `DawApp::new`.

## Module map

| File | Responsibility |
|---|---|
| `src/model.rs` | `Project`, `Track`, `Clip`, `Note`, settings structs, `InstrumentKind`, `ScaleKind`, `KeyboardMode`, `ThemeKind`, `ReverbMode`, `ModMode`, `DoubleSettings`, `transpose_pitch`, smart-key helpers, edit rules (split/trim/overwrite/duplicate/delete), unit tests |
| `src/dsp.rs` | `GraphicEq`, `Distortion` (drive + fuzz/wall), `PitchShift`, `Reverb` (hall/reverse/shimmer/gated), `Modulation` (chorus/vibrato/tremolo/tape), `DoubleTrack`, `TrackPitch`, `VinylCrackle`, `Instrument` (keys, violin, harmonium, synth, pads, glitch), `pan_gains`, DSP tests |
| `src/audio.rs` | `AudioHandle` (cpal streams), `PlaybackPlan`/`TrackPlan`, `LiveTrackSpec`, `RtTransport`/`RtTrack`, `Preview`, `Engine` callback, recording state, `EngineCommand`, `UiEvent`, engine tests |
| `src/export.rs` | `render_mix` offline mixdown, `write_project_to`, 16-bit 48 kHz stereo WAV writer, `export_dir`, `suggested_filename`, `normalized_wav_name`, export tests |
| `src/import.rs` | `load_audio_file` (Symphonia decode → mono → linear resample 48 kHz), `AUDIO_EXTENSIONS`, `is_audio_path`, `collect_audio_paths`, `detect_scale`, `DetectedScale`, import/drop/scale tests |
| `src/storage.rs` | `save_project`/`load_project`, `save_take`/`load_takes`, atomic tmp+rename writes under data dir/takes; storage roundtrip test |
| `src/ui.rs` | `DawApp` state, full GPUI `Render`, all input/key/mouse handling, modals/browsers, timeline painting, inspector cards, keyboard rendering, themes/palette, small UI tests |

Data dir: `${XDG_DATA_HOME:-~/.local/share}/reckoner-daw/` with `project.json`
and `takes/<id>.f32` (raw little-endian f32 mono at 48 kHz). The user's live
project lives there — never write test data there.

## Audio engine & threading

`AudioHandle::start`:
- Opens default output device (48 kHz f32, preferred 2 channels) and default
  input device (mono). Output callback calls `Engine::render(data, channels)`.
- `EngineCommand` queue: `Play { from, plan: Arc<PlaybackPlan> }`, `Pause`,
  `Stop`, `StartRecord { from, plan, track, kind }`, `UpdateTrack(LiveTrackSpec)`,
  `SetMasterGain`, `NoteOn`, `NoteOff`. Queue is drained at the top of each
  render callback.
- `Shared` has atomics `pos` and `state` (`ST_STOPPED/PLAYING/PAUSED/RECORDING`)
  plus a `Mutex<Option<String>>` error. UI polls every 33 ms (`poll_audio`).
- Recording: audio input samples are popped into `RecState::samples`; instrument
  notes are captured from Preview note events (raw pitch, relative start/length)
  and delivered as `UiEvent::Recording`. `finish_recording` runs on stop/record
  toggle.

**Known non-realtime-safe detail:** `Engine::render` allocates `Vec`s per block
and pluginhosting is absent; do not add blocking I/O, locks held across plugin
calls, or heavy work in the callback. `PlaybackPlan`/`RtTransport::new` also
allocate on the audio thread when Play starts (existing design).

`PlaybackPlan::from_project(project, takes)` snapshots:
- audio clips → `AudioItem { start, dur, src_start, reversed, take: Arc<Vec<f32>> }`
- instrument clips → `NoteItem { start, end, pitch }` where pitch is already
  shifted by track `transpose` (`transpose_pitch`, clamped 0..127)
- per-track `gain`, `pan`, `muted`, effect settings, `double`, `modulation`,
  `transpose`, instrument kind/params.
`LiveTrackSpec` is the live-update projection built by `DawApp::spec_for(track,
preview)`; `UpdateTrack` applies effect settings and instrument params to
transport tracks and Preview.

### Signal chain (single source of truth order)

```text
source (audio clips + built-in instrument / monitored input)
  → TrackPitch (audio tracks only, steep? no: ±12 st granular transpose; skipped for instrument tracks)
  → DoubleTrack (14 ms + 8 cent on doubled copy; no-op unless configured)
  → GraphicEq
  → Distortion (drive/tone/mix/level/fuzz)
  → Modulation (chorus/vibrato/tremolo/tape)
  → Reverb (hall/reverse/shimmer/gated)
  → VinylCrackle
  → gain → constant-power pan → master gain → output
```

This order is mirrored in:
1. `audio.rs`: `RtTransport::new` + `Engine::render` (transport block),
2. `audio.rs`: `Preview::new/update` + preview block in `Engine::render`,
3. `audio.rs`: `UpdateTrack` live settings update,
4. `export.rs`: `render_mix` per-track chain,
5. `audio.rs`/`ui.rs`: `TrackPlan`/`LiveTrackSpec` field lists and test `spec_for`.

Instrument transposition is NOT a DSP stage: notes are shifted in
`PlaybackPlan::from_project`, `export::render_mix`, and Preview `NoteOn/NoteOff`
(recording keeps raw pitch). Audio transposition uses `TrackPitch`.

### Preview vs transport

- `RtTransport` is built on Play/StartRecord from the plan. Notes crossing `from`
  start note_on for notes already sounding; same-block note on+off is deferred
  to `pending_off`.
- `Preview` is built/updated when the active track changes or a control moves;
  it plays the active built-in instrument and/or monitored input while stopped
  and during recording, processed through the active track's chain.
- UI disables structural edits (clip edits, transpose, add/remove/switch, undo/)
  while `is_running()`; gain/pan/slider/effect/mode changes call `push_spec` and
  apply live via `UpdateTrack`.

## DSP details (`src/dsp.rs`)

All fixed 48 kHz (`model::SR`). Effects are bypass-gated and bit-exact on bypass.

- **GraphicEq:** 7 peaking biquads at 100/200/400/800/1600/3200/6400 Hz ±15 dB,
  Q 1.4, plus output trim ±12 dB.
- **Distortion:** tanh soft clip with drive pre/post gains, tone one-pole LP
  (250 Hz–16 kHz), mix, level; `fuzz` 0..1 blends an asymmetric zero-DC
  hard-clipped fuzz/wall shaper. `fuzz == 0` preserves the original curve.
- **PitchShift:** two-tap delay-line shifter (`grain`, `base_delay`, ratio,
  phase offset, 8192-sample buffer) used by `DoubleTrack` (+8 cents, 14 ms) and
  Reverb shimmer (octave up).
- **Reverb:** shared stereo comb/all-pass network (8 combs/side, 4 all-passes,
  damping). Modes:
  - `Hall`: original wet tail, `tail_seconds = 0.3 + decay*4.0`.
  - `Reverse`: fixed 0.16 s dry delay + wet swell envelope (lookahead bloom);
    `tail_seconds = 0.25 + decay*4.2`.
  - `Shimmer`: adds an octave-up pitch-shifted wet layer; tail `0.5 + decay*4.5`.
  - `Gated`: peak-triggered gate (0.12 + decay*0.9 s, 15 ms fade); tail
    `0.2 + decay*0.9`.
  Mode changes reset mode state (comb/allpass/env/pitch shifters).
- **Modulation:** `Chorus` (14 ms base, ±9 ms depth, 90° stereo LFO),
  `Vibrato` (6 ms base, ±5 ms), `Tremolo` (amplitude LFO 1−depth·lfo),
  `Tape` (7 ms base + 6.3 Hz flutter, 7 kHz wet LP). Rate mapping per mode in
  `ModMode::rate_hz` (chorus .08–4 Hz, vibrato .2–8, tremolo .3–9, tape .05–1.5).
- **DoubleTrack:** stereo `PitchShift` at 14 ms delay + detune ratio; `active()`
  false when both delay/detune are 0.
- **TrackPitch:** granular stereo shifter for whole-track audio transpose:
  grain 4096, overlap 512, hop 3584, buffer 8192; delay chosen as `4 +
  (ratio-1).max(0)*4096` so upward shifts keep the read tap behind the write
  head. `set_semitones` clamps ±12 and resets state; ratio `2^(s/12)`. Latency:
  ~5 ms avg at +2 st, up to ~43 ms avg / ~85 ms peak at ±12; export adds 0.09 s
  tail.
- **VinylCrackle:** filtered hiss + Poisson dust pops/clicks, seeded RNG, tone LP
  400 Hz–12.8 kHz; bypass exact; tests compare energy for amount.
- **Instruments:** 6 monophonic/polyphonic voice synths sharing a state-variable
  filter; `Instrument::note_on/note_off/all_notes_off/render`. No samples.

## Import & scale detection (`src/import.rs`)

`load_audio_file(path)` uses Symphonia probe/decoder, downmixes channels to mono,
linearly resamples to 48 kHz, returns `Vec<f32>`. `collect_audio_paths` resolves
dropped/selected paths: files must have an extension in `AUDIO_EXTENSIONS`
(wav, wave, mp3, flac, ogg, oga, opus, m4a, aac, wma, aiff, aif); directories
contribute sorted direct audio children only; duplicates removed.

`detect_scale(samples, rate) -> Option<DetectedScale { root, minor }>`:
- Rejects <1024 samples or silent frames; 8192-point Hann FFT over up to 128
  evenly-spaced frames, radix-2 custom `fft`.
- Chroma from 65–2100 Hz bins weighted `1/sqrt(freq)`; bass chroma ≤350 Hz.
- Pearson correlation against Krumhansl-Kessler major/minor profiles, rotated
  for each of 12 roots, plus `0.12 * bass[root]/bass_sum` prior.
- Returns `None` if no frame had energy; only major/minor candidates exist.
- `DetectedScale::label()` uses `ROOT_NAMES` (`C`, `Db`, …, `Gb`, …, `B`) and
  `"major"`/`"minor"`.

UI flow: `open_import_options` → built-in browser (`import_open`, `import_dir`,
`import_entries`, `import_selected`, `import_detect`) → `confirm_import` /
`handle_file_drop` → `import_paths` → `import_file(path, detect)` loops, saves a
take + new Audio track at frame 0, collects detection lines, then shows a
`detected scale` notice with lines like `file.wav → C major`. Import does not
modify `project.scale_root`/`project.scale`.

## Export (`src/export.rs`)

`render_mix(project, takes, master_gain) -> (Vec<f32>, Vec<f32>)`:
- `end = project.end_frame()`; `tail_secs = max over unmuted tracks of
  double.tail_seconds + reverb.tail_seconds + pitch_tail` where `pitch_tail` is
  0.09 s for Audio tracks with non-zero transpose; total = end + tail.
- Per track: build source buffer (audio clips honor `reversed`/`src_start`;
  instrument notes shifted via `transpose_pitch`, rendered in 128-sample blocks
  with pending note-offs), then audio `TrackPitch` (if Audio), then chain in the
  engine order (`double → eq → distortion → modulation → reverb → vinyl`), then
  gain/pan into mix; apply master gain; return.
- `write_project_to` creates parent dirs and writes WAV; empty project error
  `nothing to export — record or import something first`.
- `write_wav` 16-bit PCM stereo 48 kHz; `to_i16` clamps/rounds.
- `export_dir()` = `~/Music` if exists else home; `suggested_filename()` =
  `reckoner-daw.wav`; `normalized_wav_name` trims, neutralises `/`, `\`, NUL,
  defaults empty/`.`/`..` to `reckoner-daw`, appends `.wav` if missing.

UI export flow: `open_export_options` (empty-project notice) → built-in save
browser (`export_open`, `export_dir`, `export_entries` dirs + existing `.wav`,
`export_name`, `export_overwrite`, `export_replace`) → `export_confirm` does
two-step overwrite (`export_overwrite` false → warning, button becomes
`overwrite`; true → write), closes modal, shows `export complete` notice with
full path. Export renders synchronously on the UI thread; export still works
while playing.

## UI architecture (`src/ui.rs`)

Single `DawApp` state struct holds project, takes/peaks, selection/playhead/zoom
view, keyboard/piano state, undo/redo (`Vec<Project>` snapshots via
`snapshot()`; most structural edits push; continuous sliders don't), dialogs and
browser state, audio handle, monitor flag.

`Render for DawApp` builds, top-to-bottom:
1. `top` row: title, record/play/stop, time/state, theme buttons (`ThemeKind::ALL`),
   master slider, `export wav` button.
2. `edit_row` toolbar: split, cut, copy, paste, reverse, delete, `midi editor`,
   undo, redo, zoom −/+, +audio, +instrument, `import`.
3. `workspace`: left track rail, center timeline (ruler + clips + playhead), right
   scrollable inspector (`INSPECT_W = 314`).
4. `keyboard` strip (`KEYBOARD_H = 140`): keyboard controls row + keys
   (piano: 3 octaves + closing C, 22 white keys; smart keys: 22 white keys from
   `SMART_KEYS`, full available width). No hint lines above keys.
5. `status` bottom bar (status left, track/clip/zoom/view counters right).
6. One `modal_overlay`, precedence:
   `rename_overlay.or(notice_overlay).or(import_overlay).or(export_overlay).or(midi_overlay)`.

### Themes

`Palette` + `PALETTES: [Palette; 5]` indexed by `ThemeKind::index()` (gruvbox,
gruvbox mono, catppuccin, everforest, nord). `ACTIVE_THEME: AtomicUsize` set from
`project.theme` on load/undo/redo and `set_theme_kind`; accessors `BG()`, `ROW()`,
`HOVER()`, `BORDER()`, `FG()`, `MUTED()`, `ACCENT()`, `RED()`, `PLUGIN_BG()`,
`PLUGIN_DIM()`. `PLUGIN_BG`/`PLUGIN_DIM` are card backgrounds/dividers. New UI
must use these accessors, not literal hex colors.

### Input / key precedence (`DawApp::on_key_down`)

Order is critical; every open modal returns early:
1. `rename` modal owns text input (Enter save, Esc cancel, Backspace, Space,
   printable chars up to 28).
2. `notice` modal: any of Enter/Esc/Space closes.
3. `export_open` browser: Esc cancels; Enter confirms (2nd Enter overwrites);
   Backspace clears default once (`export_replace`) then edits; Space/printable
   appends (up to 80 chars; `/`, `\` rejected, control chars ignored); first key
   clears the selected default filename. Ctrl/Alt/Platform ignored.
4. `import_open` browser: Esc cancels, Enter imports selection, Backspace goes up
   a folder; Ctrl/Alt/Platform ignored.
5. `midi` editor: Esc closes; Delete/Backspace deletes selected note; all other
   shortcuts paused.
6. `Ctrl` shortcuts (when not held): N new keys track, Ctrl+Shift+N audio track,
   C/V/X copy/paste/cut, Z undo, Ctrl+Shift+Z/Y redo, S save, E export,
   I import, M open MIDI editor, `-`/Ctrl+- seek 0, `+`/`=`/Ctrl++ seek end.
7. Smart keys mode: plain `SMART_KEYS`/shifted variants play scale notes
   (Shift+S splits; plain `S` plays); `on_key_up` releases via `SMART_KEYS` index.
8. Normal shortcuts: S split (piano mode; shifted too), Delete/Backspace delete
   clip, Left/Right seek, Up/Down track, Home/End start/end, Space play, R record,
   M mute, `=`/`-` zoom; other key handling as coded. Key repeat suppressed.

`on_key_up` uses `SMART_KEYS_SHIFTED` mapping so shifted punctuation releases the
right key in smart mode.

### Inspector (`INSPECT_W = 314`)

Active track rows: header (`rename`, `duplicate`, `double`), title/kind,
double-tracked indicator + `clear`, transpose readout + `-12/-1/0/+1/+12`,
instrument selector + 3 params (or audio hint), gain + pan sliders, then effect
cards in order:
- `graphic eq`: header toggle/reset/status, 7 vertical band drag targets, level
  knob.
- `distortion`: header toggle/reset/status, `Drive` visual drag (`SliderTarget::
  Dist(tid, 0)`), fields Tone/Volume/Mix, below them `Fuzz / wall` field
  (`Dist(tid, 4)`).
- `modulation`: header + mode buttons `chorus/vibrato/tremolo/wobble`, `Depth`
  visual drag (`Mod(tid,1)`), fields Rate (`0`), Depth (`1`), Mix (`2`).
- `reverb`: header + mode buttons `hall/reverse/shimmer/gated`, `Amount` visual
  drag (`Rev(tid,2)`), fields Decay (`0`), Damping (`1`).
- `vinyl`: header, `Crackle` visual drag (`Vinyl(tid,0)`), fields Hiss (`1`),
  Tone (`2`).

`SliderTarget` is the single dispatch enum for `set_slider` / `slider_value` /
`begin_vdrag` / `drag_vertical`. Dragging any card control auto-enables that
effect; clicking reverb/mod mode buttons also enables it. IDs for GPUI elements
are namespaced by tuples; effect toggles use `tid*16 + slot` (eq 4, dist 0,
mod 2, rev 1, vinyl 3) and drag fields use `tid*16 + offset` (dist 0–3, rev 4–5,
vinyl 6–7, mod 9–11) to avoid cross-track collisions.

### Built-in import/export browser pattern

Both are overlays built in `Render` from state + cached directory entries
(`ImportEntry { path, name, is_dir }`). Directory contents are read only on
open/navigation (`import_refresh_dir` / `export_refresh_dir`), not per frame.
Rows use `on_click` with `cx.listener`; `Confirm`/`Cancel`/typing handled by
`on_key_down`. Import filters audio extensions; export shows dirs + `.wav` and
clicking a `.wav` sets `export_name`. Both close on cancel; success/error notices
replace the modal. Do not add a portal picker or async file dialog.

### Drag & drop

Root `div#daw-root` has `.on_drop::<ExternalPaths>(cx.listener(...))` →
`handle_file_drop` checks `can_edit()`, resolves `collect_audio_paths`, closes
import browser if open, calls `import_paths`. Drop while playing shows status
"stop the transport before importing"; unsupported drops show a status message.

### Timeline & keyboard geometry

Timeline constants: `HANDLE_W=7`, `MIN_CLIP_FRAMES = SR/20` (50 ms), `PEAK_BUCKET
=512`, `RULER_H` etc. View is stored in seconds (`view_start`) + pixels/sec
`zoom`; `frame_to_x`/`x_to_frame` convert; auto-follow pins playhead at 75% of
viewport forward and 15% backward (`follow_playhead_view`, unit-tested). Clip
drag/trim snapshots once on first movement (`undo_pushed`); paste overwrites
overlapped clips by splitting around the pasted span. Keyboard key widths are
computed from `vp_w` (keys divide full available width; min 440 px math).
Smart-key MIDI notes use `smart_key_pitches(octave, root, scale, 22)` and
`smart_key_labels(..., 22)`; `piano_octave` clamps 24..84 in piano, 24..60 smart.

### Theme rendering helpers

`paint_quad_solid`, `paint_circle`, `paint_distortion_visual`,
`paint_modulation_visual`, `paint_reverb_visual`, `paint_vinyl_visual`,
`paint_midi_roll`, `paint_chevrons` all use palette accessors and are drawn in
GPUI `canvas` elements. Keep visual functions pure over settings (plus `on`).

## Tests & verification map

All tests are headless unit tests (`#[cfg(test)]` inside modules); total 38 at
last verified state:

- `model::tests`: split/trim reversed audio, split notes, recording overwrite,
  smart keys/spelling, theme JSON roundtrip, older-project serde defaults, track
  duplicate (settings + transpose).
- `dsp::tests`: distortion bypass/coverage, fuzz/no-DC, EQ boost/cut/level,
  pitch-shift octave/double delay, track-pitch up/down frequency, reverb
  bypass/tail + reverse/gated/shimmer modes, modulation modes + tremolo pulse,
  vinyl bypass/amount/hiss, every instrument finite/release.
- `audio::tests`: engine recording notes/audio, playback scheduling/reverse,
  pan hard L/R, live engine audio transpose frequency, preview note transpose
  equivalence, instrument clips through FX chain, playback plan transpose.
- `export::tests`: WAV header roundtrip, explicit path/parent dirs, safe export
  names, vinyl in mix, reverse/mute/reverb tail, transpose instrument equivalence
  + audio shift, all new FX/reverb modes/double tail.
- `import::tests`: WAV downmix/resample + failure, C major/Gb minor/A minor
  detection + pentatonic-input fallback + silence, WAV pipeline detection, dropped
  path filtering/dedup/directory scan.
- `storage::tests`: project + take roundtrip.
- `ui::follow_tests`: auto-scroll follow math.

No CI config in repo. Verification is local: `cargo test --release`,
`cargo build --release`, plus isolated Xvfb UI checks for UI changes (details in
`daw-verify` skill and `docs/PROGRESS.md`).

## Change-impact checklist / traps

- **Adding/changing a track effect or field:** `model.rs` settings + `Track` +
  defaults + `add_track` + clamp/normalize + old-JSON test; `dsp.rs` processor +
  tests; `audio.rs` `TrackPlan`/`LiveTrackSpec`/`from_project`/`RtTransport`/
  `Preview`/`new`/`update`/`UpdateTrack`/both render chains/test `spec_for`;
  `export.rs` chain + tail + test; `ui.rs` `spec_for`, inspector card,
  `SliderTarget` variants + `set_slider`/`slider_value`/`drag_vertical` auto-enable
  + toggle/reset/mode methods + visual; README + `docs/DECISIONS.md` if product
  semantics change.
- **Changing audio chain order:** update engine transport, Preview, `UpdateTrack`
  (if settings apply), export, README and `docs/ARCHITECTURE.md`; add an export
  equivalence/ordering test where possible.
- **Adding a persisted field:** `#[serde(default)]`, `Default`, initialize in
  `add_track` if Track field, clamp in `normalize_project` if bounded; add a
  loading test for old JSON; undo/duplicate copy by Clone automatically.
- **Changing track transpose:** instrument notes are shifted in three places
  (`PlaybackPlan::from_project`, `export::render_mix`, Preview NoteOn/NoteOff) and
  `TrackPitch` only applies to Audio kind; export tail 0.09 s; preview/recording
  raw-pitch rule; tests compare shifted vs direct pitch.
- **Changing UI modals/keys:** preserve modal precedence in `on_key_down`;
  overlay order in `Render`; keyboard up/down handling; test key flow in Xvfb.
- **UI scale/layout:** default window 1320×840 and user tiles to ~941 px wide;
  toolbar/inspector must fit 941 px (see existing compact paddings); inspector
  scrolls vertically when cards exceed height.
- **Never** reintroduce portal file dialogs, shortcut hint lines above keyboard,
  smart-key count changes without checking `SMART_KEYS`/`SMART_KEYS_SHIFTED` and
  tests, or hardcoded old palette constants. User data/live process safety is
  non-negotiable.
