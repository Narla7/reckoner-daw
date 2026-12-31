# Reckoner DAW

Native Rust + GPUI DAW in `~/Projects/daw` (GitHub `Narla7/reckoner-daw`).
Shoegaze-focused and self-contained: pure-Rust synthesized instruments, custom
DSP, no third-party plugin/VST hosting, no shoegaze presets. Default theme is
Gruvbox; mono, catppuccin, everforest and nord are built in.

## Start here — mandatory

1. Read `docs/PROGRESS.md` (verified state + latest handoff) and
   `docs/DECISIONS.md` (user decisions — do not silently undo them).
2. Load the `daw` skill if `.agents/` exists and say which skill you loaded.
   If `.agents/` is missing, the committed `docs/` are the fallback.
3. Pick a procedure from the routing table before editing.
4. Before claiming done: verify (below), append evidence to `docs/PROGRESS.md`,
   and record decisions/deviations in `docs/DECISIONS.md`. UNVERIFIED is valid;
   an unproven claim is not.
5. Finish the whole change: callers, serde defaults, tests, README, rebuild the
   release binary (`target/release/reckoner-daw`). Previous sessions commit and
   push to `origin/main` after verification unless the user says otherwise.

| Task touches | Load skill |
|---|---|
| start of any task; repo map, routing, state | `daw` |
| `src/ui.rs`, GPUI layout, themes, modals, input | `daw-ui` |
| `src/model.rs`, `dsp.rs`, `audio.rs`, `export.rs`, `import.rs` | `daw-dsp` |
| tests, release build, Xvfb UI checks, git handoff | `daw-verify` |

## Commands

```sh
cd ~/Projects/daw
cargo test --release          # 38 headless tests
cargo build --release         # rebuilds target/release/reckoner-daw
./reckoner-daw.sh             # build-if-needed + launch (user's normal entrypoint)
./install-daw.sh              # build + desktop launcher
bash scripts/agents-check.sh  # local agent infra meta-test (needs .agents/)
```

The user runs the release binary directly. After code changes, rebuild it and
tell them to restart their DAW window to load the new binary.

## Layout

```text
src/main.rs      33 lines  GPUI window bootstrap
src/model.rs    ~1.1k      Track/Clip/Project, settings, edit rules, scales, tests
src/dsp.rs      ~1.6k      EQ, fuzz, modulation, reverbs, pitch/double, vinyl, instruments
src/audio.rs    ~1.2k      cpal callback, PlaybackPlan, live preview, recording
src/export.rs    ~520      offline mixdown, tails, WAV writer, safe export names
src/import.rs    ~520      Symphonia decode/resample, audio paths, scale detection, tests
src/storage.rs   ~100      project.json + raw f32 takes; atomic writes
src/ui.rs       ~6.6k      all GPUI rendering, input, modals, inspector, themes
README.md                  user-facing features, shortcuts, limits, verify command
docs/                      architecture, progress/handoff, decisions, agent infra map
```

Dependency set is deliberately small: `gpui = "=0.3.0"`, `gpui_platform`
wayland+x11, `cpal 0.18.2` PipeWire, `crossbeam-queue`, `serde`/`serde_json`,
`symphonia`. No build step beyond Cargo.

## Invariants — do not break

1. **Never touch the user's live data or live process.** Their autosave is
   `${XDG_DATA_HOME:-~/.local/share}/reckoner-daw/project.json` + `takes/`.
   Tests/UI probes must use temp `HOME` and `XDG_DATA_HOME`, a separate X display
   (Xvfb `:99`), and kill only a process whose environment has `DISPLAY=:99`.
2. **The signal chain has one order everywhere:**
   `audio pitch transpose → double-tracking → eq → distortion → modulation →
   reverb → vinyl → pan → gain → master` (instrument notes carry transpose in
   their pitch instead of the audio pitch stage). It lives in `audio.rs`
   (`RtTransport`, `Preview`, `UpdateTrack`), `export.rs` (`render_mix`) and the
   `TrackPlan` / `LiveTrackSpec` / UI `spec_for` structs. Change all of them.
3. **Every new persisted field gets `#[serde(default)]`, a `Default` and
   `add_track`/normalisation wiring**, so older `project.json` files still load.
4. **Import/export must not use xdg-desktop-portal.** The host portal's
   FileChooser backend is broken/missing (`ski`), and `kdialog`/`zenity` are not
   installed. Both flows use built-in GPUI browsers (`import_open`/`export_open`);
   Dolphin files drop onto the root via `on_drop::<ExternalPaths>`.
5. **Scale autodetect is WAV-only, major/minor only, never pentatonic.** Root
   names use flats (`Gb minor`). It must not overwrite the project's selected
   scale. The `detect scale` toggle lives inside the import browser.
6. **Instruments and effects are native Rust DSP.** No samples, no VST/VST3/CLAP/
   LV2 hosting, no shoegaze preset chains. Don't revive the abandoned plugin plan.
7. **Keyboard UI:** no shortcut hint lines above the on-screen keyboard (the user
   had them removed). Smart keys are 22 white keys across `a…\` + `z…/`; piano
   is 3 octaves + closing C filling available width; MIDI editor is always
   openable while stopped (`midi editor` button, `Ctrl+M`, double-click clip).
8. **Themes go through the `Palette`/`BG()`… helpers.** Never hardcode old
   palette constants or bypass `ACTIVE_THEME`.
9. **Preserve user-visible features and undo/autosave.** Read `README.md` "What
   works" and `docs/DECISIONS.md` before removing or renaming anything.
10. **Release binary is the deliverable.** Run `cargo build --release` after code
    changes; `cargo test --release` alone only builds the test binary.

## Gotchas

- **Modal key precedence** in `ui.rs::on_key_down`: rename → notice → export
  browser → import browser → MIDI editor → `Ctrl+*` shortcuts → normal keys.
  Each open modal returns early; new modals must slot in above shortcuts.
  Import browser: Enter imports, Backspace goes up, Esc cancels. Export browser:
  first printable key replaces the default filename, Backspace edits, Enter saves
  (second Enter confirms overwrite), Esc cancels.
- **GPUI click tests:** coordinates are 1px sensitive; find exact button rows
  from screenshots or inspect pixels. Screenshot via `import -window root` in Xvfb.
- **`audio.rs::Engine::render` still allocates `Vec`s per block.** It is not
  strictly realtime-safe; don't make it worse, and never add blocking I/O there.
  UI structural edits are disabled while playing/recording; live sliders use
  `UpdateTrack`.
- **Instrument transpose vs audio transpose:** instrument notes are shifted in
  `PlaybackPlan::from_project`, `export::render_mix`, and Preview `NoteOn`/
  `NoteOff`; audio tracks use `TrackPitch` (granular, timing preserved, max
  ~85 ms delay at ±12, no PDC). Don't apply both to one track.
- **Audio transpose export tail:** `export.rs` adds 0.09 s tail for transposed
  audio tracks; don't remove it or exports clip the shifter tail.
- **MIDI recording** stores the raw played pitch; track transpose shifts it on
  playback/preview, so it stays reversible. `release_all_notes()` runs before
  transpose changes to avoid stuck notes.
- **Drag/drop** uses GPUI `ExternalPaths`; directories contribute only their
  direct audio children. Unsupported drops leave a status message, not an error.
- **UI verification** under Xvfb must run with `env -u WAYLAND_DISPLAY DISPLAY=:99`
  and `HOME`/`XDG_DATA_HOME` pointing at temp dirs (see `daw-verify` skill).

## State & docs

- `docs/ARCHITECTURE.md` — deep module/audio/UI/import/export map; read before
  editing DSP or UI plumbing.
- `docs/PROGRESS.md` — shipped feature ledger with evidence, latest handoff,
  unverified items and known limits. Append; do not erase history.
- `docs/DECISIONS.md` — append-only user/product decisions and constraints.
- `docs/AGENT-INFRA.md` — how the local `.agents`/`.opencode` brain is wired,
  recovered and meta-tested.
- `README.md` — user-facing truth for features, controls and current limits.

## Verification quickstart

```sh
cd ~/Projects/daw
cargo test --release                 # expect: test result: ok. 38 passed
cargo build --release
bash scripts/agents-check.sh         # expect: failed: 0 (exit 0)
git status --short
```

UI changes also need an isolated Xvfb run; procedure is in the `daw-verify`
skill / `docs/PROGRESS.md` latest handoff. For a feature, update README and add
a row with command + result to `docs/PROGRESS.md`.
