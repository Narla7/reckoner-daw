# Decisions

Append-only. One entry per product/user decision, deviation, conflict, or
constraint. Record new decisions here before/while implementing; don't silently
reverse old ones.

## D1 — Shoegaze-only DAW; no third-party plugin hosting

Date: 2026-12-31
Status: decided

The user dropped the VST/VST2/VST3/CLAP/LV2 hosting plan ("shoegaze music and
shoegaze music only"). All sound-making/effects stay native Rust DSP inside the
app. Do not add plugin scanners, dynamic library loading, Wine/yabridge bridges,
or an external plugin format. README's "Limits" already says no VST/plugin
hosting.

## D2 — No shoegaze presets

Date: 2026-12-31
Status: decided

The user explicitly declined "shoegaze presets" ("dont do any of the 'shoegaze
presets' shit"). Build individual controls (fuzz/wall, modulation, reverb modes,
double-tracking, transpose), not curated chain presets or macro buttons. The
existing `reset` buttons on each card are defaults + enable, not presets.

## D3 — Synthesized instruments only; custom DSP

Date: 2026-12-31
Status: decided

No samples or sample libraries. Built-in instruments are six pure-Rust synth
voices (keys, violin, harmonium, synth, pads, glitch); all effects are custom DSP
in `src/dsp.rs`. Keep this when adding instruments/effects.

## D4 — WAV import scale autodetect: major/minor only

Date: 2026-12-31
Status: decided, verified

- Triggered from the import browser's `detect scale: on/off` toggle (on by
  default, remembered for the app run).
- Only **WAV** files are analysed; MP3/FLAC/OGG/etc. skip detection.
- Only **major** and **minor** candidates are considered. Never report
  "pentatonic" even for pentatonic-only input.
- Labels use the project's flat root spelling, e.g. `C major`, `Gb minor`
  (`ROOT_NAMES`).
- Result is shown in a notice modal after import; it does **not** change the
  project's selected smart-key scale.
- Algorithm: 8192-point FFT frames spread across the file, chroma from
  65–2100 Hz weighted by `1/sqrt(freq)`, Krumhansl-Kessler major/minor profiles
  with a small low-band (≤350 Hz) root prior. Silence/short clips return no key.
- Verified by `import::tests::detects_c_major_and_gb_minor_never_pentatonic`,
  `wav_import_pipeline_reports_major_and_minor_keys`, and an Xvfb import of two
  WAVs showing `C major` + `Gb minor`.

## D5 — Built-in import/export browsers and drag-drop; no xdg desktop portal

Date: 2026-12-31
Status: decided, verified

GPUI's `prompt_for_paths`/`prompt_for_new_path` go through xdg-desktop-portal
FileChooser. On the user's Hyprland host the portal's FileChooser backend is set
to `ski`, which is broken/missing, and neither `kdialog` nor `zenity` is
installed — the import button appeared dead. Therefore:

- Import opens an in-app GPUI browser (`import_open`), with `home`, `music`,
  `downloads`, `/` shortcuts, `up`/Backspace navigation, audio-extension filter,
  multi-select, detect-scale toggle, Enter imports, Esc cancels.
- Export opens an in-app GPUI save browser (`export_open`): folder navigation,
  existing `.wav` listing (click to reuse name), editable filename defaulting to
  `reckoner-daw.wav`, first printable key replaces the default, `.wav`
  auto-appended and separators neutralised by `export::normalized_wav_name`,
  two-step overwrite confirmation, synchronous `write_project_to` on confirm.
- Do not reintroduce `prompt_for_paths`/`prompt_for_new_path` or external
  pickers. Export still shows the existing `export complete`/`export failed`
  notice with full path.
- Dragging audio files/folders from Dolphin onto the main window imports them via
  GPUI `ExternalPaths` + `import::collect_audio_paths` (directories contribute
  their direct audio children only; unsupported drops show a status message).
- Both in-app browsers and a simulated X11 XDND drop were verified under isolated
  Xvfb; Wayland-native DnD is GPUI's own path and remains unverified here.

## D6 — Track transpose semantics

Date: 2026-12-31
Status: decided, verified

- Per-track `transpose: i32`, range −12…+12 semitones, `#[serde(default)]`,
  clamped in UI + `normalize_project`; copied by duplicate/double-track.
- Inspector `transpose` section: `-12 -1 0 +1 +12`, readout like
  `+2 semitones · C→D`; C major → D major is +2; scale type is preserved (this
  is chromatic transposition, not major↔minor conversion).
- **Instrument tracks:** clip notes shifted in `PlaybackPlan`, `render_mix` and
  Preview NoteOn/NoteOff; MIDI data and recorded notes stay raw/reversible.
- **Audio tracks:** new granular stereo `TrackPitch` (grain 4096, overlap 512,
  hop 3584) shifts pitch while preserving clip timing. Latency: ~5 ms average
  at +2 semitones, up to ~43 ms average / ~85 ms peak at ±12; no PDC. Export adds
  0.09 s tail for shifted audio.
- Transpose buttons are disabled while playing/recording (stop first) and
  `release_all_notes()` runs before changes to avoid stuck notes.
- Verified by DSP frequency tests, export instrument-equivalence/audio-shift
  test, live-engine preview/audio tests, and Xvfb UI clicks (+2 C→D).

## D7 — UI presentation choices from the user

Date: 2026-12-31
Status: decided, verified

- No shortcut hint lines above the on-screen keyboard (user: "remove this it
  sucks. waste of space"). The keyboard strip is controls row + keys only;
  idle status is `keyboard + mouse ready`; shortcuts live in README.
- Smart keys: 22 white keys (`a s d f g h j k l ; ' \` then `z x c v b n m , . /`),
  scale continues across both rows, keys divide available keyboard width;
  smart-mode octave capped at C4. Piano: 3 octaves + closing C (22 white keys +
  proportional black keys), full width.
- Themes: gruvbox, mono, catppuccin, everforest, nord; buttons in top bar,
  persisted per project, global `Palette`/`ACTIVE_THEME` applies everywhere.
- MIDI editor: toolbar button labeled `midi editor`, enabled whenever stopped;
  falls back to selected/active/first instrument clip; `Ctrl+M` or double-click
  instrument clip; shows "no instrument clip yet" notice if none.
- Double-track action: one click creates `<name> L` (pan −1) and `<name> R`
  (pan +1, 14 ms delay, +8 cent detune) with a clear control.

## D8 — Verification and live-state safety

Date: 2026-12-31
Status: decided

- Never touch the user's live autosave (`~/.local/share/reckoner-daw/project.json`
  and `takes/`) or their running `reckoner-daw` process. Test only with temp
  `HOME`/`XDG_DATA_HOME`, isolated Xvfb `:99`, and kill only processes whose
  environ has `DISPLAY=:99`.
- UI checks use X11/Xvfb (`env -u WAYLAND_DISPLAY DISPLAY=:99`), XTest events,
  ImageMagick `import -window root` screenshots, and JSON inspection of the
  temp project. Native Wayland-only paths are marked unverified unless tested.
- Evidence rule: append commands/results to `docs/PROGRESS.md`; `UNVERIFIED` is a
  valid status, an unproven claim is not.

## D9 — Agent infrastructure local-only brain, committed state docs

Date: 2026-12-31
Status: decided

Inspired by `~/rice`: `.agents/` (skills, subagent, commands) and `.opencode/`
(links + permissions) plus `scripts/agents-link.sh` are local-only/gitignored;
`AGENTS.md`, `docs/AGENT-INFRA.md`, `docs/ARCHITECTURE.md`, `docs/PROGRESS.md`,
`docs/DECISIONS.md`, and `scripts/agents-check.sh` are committed. New sessions
recover from injected `AGENTS.md` + committed docs even without the local brain.
