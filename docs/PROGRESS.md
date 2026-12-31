# Reckoner DAW progress ledger

Every claim needs a command and result. `UNVERIFIED` is a valid state; an
unproven claim is not. Append rows/sections; don't erase history. New sessions
start with this file + `docs/DECISIONS.md` + `AGENTS.md`.

## Latest handoff — 2026-12-31

- **Feature baseline:** commit `20901fb` ("Replace broken portal save picker with
  in-app WAV export browser"). Agent infra is the next commit on `main`.
- **Verified state:** `cargo test --release` → `38 passed; 0 failed;
  0 ignored`; `cargo build --release` → exit 0; `bash scripts/agents-check.sh` →
  exit 0; working tree clean after commit.
  - 2026-12-31 (screenshots session): `cargo build --release` re-run → exit 0
    (10 pre-existing warnings), release binary now matches HEAD; screenshots
    captured from it. See the README-screenshots ledger row below.
- **Working app:** single binary `target/release/reckoner-daw`, launched by user
  via `./reckoner-daw.sh`; user must restart the window to load rebuilt binaries.
- **Product direction (do not drift):** shoegaze-only DAW, native Rust DSP,
  synthesized instruments only, **no VST/CLAP/LV2 hosting**, **no shoegaze
  presets**. Full decisions/constraints in `docs/DECISIONS.md`.
- **All shipped features:** audio/instrument tracks + recording, 6 built-in
  synth voices, timeline editing (move/trim/split/cut/copy/paste/overwrite/
  reverse/undo/redo), import (in-app browser + Dolphin drag/drop, WAV major/minor
  scale autodetect), export (in-app save browser, overwrite confirm, WAV), 5
  themes, smart keys (22 white keys, two rows, scales/roots), full-width piano,
  MIDI editor, EQ, fuzz/distortion, modulation (chorus/vibrato/tremolo/tapes),
  reverb modes (hall/reverse/shimmer/gated), vinyl, double-track action, per-track
  transpose, pan/rename/duplicate, autosave.
- **Open threads:** none pending from the user. Possible future work is listed
  under "Known limits"; do not start unrequested features.
- **Host quirk:** import/export deliberately bypass xdg-desktop-portal (host
  FileChooser backend is broken/missing, no kdialog/zenity). Keep built-in
  browsers.
- **Safe test recipe:** temp `HOME` + `XDG_DATA_HOME`, Xvfb `:99`, X11 backend
  (`env -u WAYLAND_DISPLAY`), kill only processes with `DISPLAY=:99` in environ.
  Never touch `~/.local/share/reckoner-daw/` or the user's live DAW process.
  - Host update (2026-12-31): Xvfb is NOT installed on this machine. UI probes
    ran against the real Hyprland desktop instead (Xwayland `:0`, X11 backend,
    `grim` screenshots, XTest clicks). Toolchain: no system rust — cargo lives
    at `/tmp/opencode/rust/usr/bin` and needs
    `LD_LIBRARY_PATH=/tmp/opencode/rust/usr/lib` (ephemeral; reinstall if /tmp
    is wiped). XTest letter keys were unreliable; mouse clicks always landed.

## Verified feature ledger

| Area | Shipped / verified | Evidence / commit | Date |
|---|---|---|---|
| Core | Rust+GPUI app, playback, recording (audio + instrument), timeline move/trim/split/copy/cut/paste-overwrite/reverse/undo/redo, autosave, WAV export | earlier commits through `f433b44`; `cargo test --release`; Xvfb sessions documented in git history | 2026-12-30/31 |
| Tracks | rename, duplicate (clones settings/effects/clips), pan, gain, mute, arm, add/remove, waveform peaks | `model::tests::duplicating_track...`; `audio::tests::engine_pan...` | 2026-12-30/31 |
| Instruments | keys, violin, harmonium, synth, pads, glitch (pure DSP, no samples); 3 params each | `dsp::tests::every_instrument...`; `audio::tests::instrument_clips...` | 2026-12-30/31 |
| Keyboard | smart keys 22 white keys (`a…\`, `z…/`) continuing scale, full width; piano 3 oct + closing C full width; smart-key labels/scales | `model::tests::smart_keys...`; commit `31f1a0d`; Xvfb screenshots | 2026-12-31 |
| Keyboard/UI cleanup | removed shortcut hint lines above keyboard; reclaimed timeline height; status `keyboard + mouse ready` | commit `803b96f`; `daw` decision D7 | 2026-12-31 |
| MIDI editor | `midi editor` button, `Ctrl+M`, double-click instr clip; add/move/resize/delete notes; fallback clip selection; notice when none | commit `e80b4a7`; Xvfb open test | 2026-12-31 |
| Themes | gruvbox, mono, catppuccin, everforest, nord; persisted; palette helpers applied globally; Xvfb visual check | commit `d33530f`; `model::tests::theme_choice...` | 2026-12-31 |
| FX: EQ | 7-band peaking EQ 100–6400 Hz ±15 dB + level ±12 dB, auto-enable, reset, visual | `dsp::tests::graphic_eq...`; Xvfb drag | 2026-12-30/31 |
| FX: distortion | drive/tone/mix/volume + `Fuzz / wall` asymmetric zero-DC hard clip; visuals | commit `e4a2173`; `dsp::tests::fuzz...`, export mix test | 2026-12-31 |
| FX: modulation | chorus, vibrato, tremolo, tape wobble; rate/depth/mix; reset; visual | commit `e4a2173`; `dsp::tests::modulation...`; Xvfb mode buttons | 2026-12-31 |
| FX: reverb | hall, reverse (160 ms swell), shimmer (octave wet), gated; decay/damping/mix; reset; mode buttons; tail lengths | commit `e4a2173`; `dsp::tests::reverb_modes...`; export mix test; Xvfb modes | 2026-12-31 |
| FX: vinyl | filtered hiss + dust clicks/pops; amount/hiss/tone; auto-enable/reset | `dsp::tests::vinyl...`; export vinyl test | 2026-12-30/31 |
| Double-track | one-click `<name> L` / `<name> R`, hard pan −1/+1, 14 ms delay + 8 cent detune on R, clear control; export/preview/engine | commit `e4a2173`; `dsp::tests::pitch_shift...`; export mix test; Xvfb action | 2026-12-31 |
| Transpose | per-track −12…+12 semitones, readout `+2 semitones · C→D`; instrument notes shifted non-destructively (plan/export/preview), raw recording pitch; audio granular `TrackPitch` timing-preserving; export tail 0.09 s; undo/duplicate copy | commit `f1f87a2`; DSP frequency test, export instrument-equivalence + audio shift, engine audio/preview tests, Xvfb +1 twice → +2 | 2026-12-31 |
| Import | built-in browser (Music/home start, quick locations, media filter, multi-select, detect toggle), Dolphin drag/drop via ExternalPaths, decode/downmix/resample; no portal | commit `9c3faf0`; Xvfb end-to-end import + mock XDND drop; `collect_audio_paths` test | 2026-12-31 |
| Scale autodetect | import-browser toggle (default on), WAV only, major/minor only (never pentatonic), flat labels (`Gb minor`), FFT chroma + K-K + bass prior; notice after import; does not alter project scale | `import::tests::detects_c_major_and_gb_minor...`, `wav_import_pipeline...`; Xvfb two WAVs → `C major`, `Gb minor` | 2026-12-31 |
| Export | built-in save browser (Music/home start, quick locations, `.wav` listing, editable filename default `reckoner-daw.wav`, auto `.wav`, safe name normalization, two-step overwrite, synchronous write), success/failure notice; no portal | commit `20901fb`; Xvfb Ctrl+E + toolbar, default + typed + overwrite flows; `wav_export_names...`, export tests | 2026-12-31 |
| Agent infra | `AGENTS.md`, `docs/{ARCHITECTURE,PROGRESS,DECISIONS,AGENT-INFRA}.md` committed; local `.agents` 4 skills + `daw-reviewer` agent + `/verify` `/handoff` commands + `.opencode` links/permissions + link script; meta-test | `bash scripts/agents-check.sh` → `passed: 16 failed: 0`; `bash scripts/agents-link.sh` link + `--copy` fallback; OpenCode discovered project skills (`daw` loaded via skill tool); committed next commit after `20901fb` | 2026-12-31 |
| README screenshots | 5 screenshots captured from the release binary at HEAD and embedded in `README.md` under "Screenshots": main window, 5-theme montage, MIDI editor, import browser, export save browser. Captured live on the user's Hyprland desktop (no Xvfb installed): isolated instance with temp `HOME`/`XDG_DATA_HOME`, X11/Xwayland backend, seeded demo project (4 tracks/4 clips + generated take), XTest mouse clicks, `grim` grabs; never touched the user's live autosave or process | `docs/screenshots/*.png`; visually verified each (4 tracks · 4 clips, `keys · 41 notes`, `detect scale: on`, `.wav` listing filters the `.mp3`, all 5 palettes distinct) | 2026-12-31 |

## Verification commands (repeat before claiming done)

```sh
cd ~/Projects/daw
cargo test --release                # expect: test result: ok. 38 passed
cargo build --release               # expect exit 0
bash scripts/agents-check.sh        # expect exit 0, failed: 0
git status --short                  # expect only intended tracked files
```

For UI changes, follow `daw-verify` and its `references/xvfb-testing.md`
(isolated Xvfb + XTest + screenshots + temp project JSON, never live user
data). For a
feature/fix, update `README.md`, append evidence above, record decisions in
`docs/DECISIONS.md`, commit, push to `origin/main`, and remind the user to
restart the DAW window.

## Unverified / limits / known gaps

- **Wayland-native paths unverified:** UI probes run under X11/Xvfb. Native
  Wayland drag-drop (GPUI's Wayland file-drop path) has not been physically tested.
- **Audio transpose not listened to physically:** verified numerically (DSP
  frequency + engine/export equivalence tests). Granular shifter has artifacts
  and no PDC: ~5 ms avg latency at +2 st, up to ~43 ms avg / ~85 ms peak at ±12.
- **Track transpose preserves scale type:** C major → D major is +2; it does not
  convert major to minor. WAV scale detection is a best-effort major/minor
  estimator and may mislabel ambiguous/atonal/pentatonic-only material (it still
  reports a major/minor key).
- **Export renders synchronously on the UI thread** (long projects can briefly
  freeze the window); audio keeps playing via its callback.
- **Audio callback allocates `Vec`s per block; no plugin sandbox; no VST support**
  by decision — do not add plugin hosting.
- **Live code caveats from README limits:** editing handles only shorten clips;
  single-clip clipboard; no automation/tempo grid/metronome/loops; input latency
  not compensated; no project picker.
- **Subagent/command discovery** was not exercised via `opencode run` in this
  environment; project skills were discovered dynamically (`daw`, `daw-ui`,
  `daw-dsp`, `daw-verify` appeared and `daw` loaded via the skill tool) and the
  meta-test passes. If `.opencode/agents` symlinks aren't followed, run
  `scripts/agents-link.sh --copy`.

## Update protocol

1. Run the real commands; paste command + result in a new row/section here.
2. Add decisions/deviations/conflicts to `docs/DECISIONS.md` (append-only).
3. Update `docs/ARCHITECTURE.md` if modules, signal chain, fields or
   verification wiring changed; update `README.md` for user-facing behavior.
4. Run `/handoff` (local command) or manually update this "Latest handoff"
   section so the next session knows HEAD, tests, unverified items and open
   threads.
