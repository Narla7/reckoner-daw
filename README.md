# Reckoner DAW

Native Rust + GPUI demo DAW for Reckoner. Mouse + keyboard friendly.

## Run

```sh
cd ~/Projects/daw
./reckoner-daw.sh              # builds release on first run, then launches
./install-daw.sh               # build + add "Reckoner DAW" to the app launcher
```

First build is large (GPUI/wgpu); subsequent builds take seconds. Needs Rust stable,
Wayland or X11, Vulkan loader, PipeWire/ALSA headers (`cpal` with native PipeWire
backend, falls back to ALSA).

## What works

- **Tracks:** audio and instrument tracks (start with one of each); add/remove,
  arm (one armed track at a time), mute, gain, master gain. Click a header or clip
  to make it active. The inspector has `rename` (modal editor: type, Enter/`save`,
  Esc/`cancel`; shortcuts pause while it is open) and `duplicate` (copies settings,
  effects, pan and all clips onto a new track directly below, sharing audio takes,
  with fresh ids). Every track has a horizontal **pan** control beside gain: drag
  left for L, right for R, centre = both channels; constant-power panning is
  applied to live preview and export.
- **Import:** the `import audio` toolbar button (or `Ctrl+I`) opens the desktop file
  picker. Chosen files (wav, mp3, flac, ogg/vorbis, and the other codecs supported by
  Symphonia) are decoded, downmixed to mono, resampled to 48 kHz, and each becomes a
  new audio track with its clip placed at 0. Names come from the file stem. Multiple
  files can be selected.
- **Transport:** record, play/pause, stop. Click the ruler to place the playhead.
- **Timeline:** select clips; drag to move in time or between same-kind tracks;
  drag clip edges to shorten; split at playhead; cut / copy / paste at playhead;
  delete; reverse (audio clips only); undo / redo. Paste overwrites whatever sits
  under the pasted span on the active track (splitting overlapped clips around it),
  so pasting never has to be refused for a collision. Mouse wheel (or touchpad
  horizontal scroll) scrolls the timeline left/right; zoom buttons remain in the
  toolbar. Clicking empty timeline space or the ruler moves the playhead there;
  hovering the white playhead line switches the cursor to left/right resize arrows,
  and it can be dragged horizontally. Seeking (click, drag, arrows, Home/End,
  Ctrl+-/Ctrl++) works while stopped, paused **and while playing** — playback
  restarts from the new frame; stop recording before seeking. Structural clip edits
  are disabled while playing or recording; sliders and mute/gain still apply live.
  The timeline auto-follows the playhead in **both directions**: forward it pins at
  75% of the visible width, backward (seeking, arrows, Ctrl+-, dragging) it pins at
  15%; scrolling ahead with the wheel still works, scrolling behind snaps back.
- **MIDI editor:** click **`midi editor`** in the toolbar (or press `Ctrl+M`), or
  double-click an instrument clip on the timeline, to open a piano-roll modal. It
  uses the selected instrument clip; if none is selected it picks the active
  instrument track’s clip at the playhead (or its first clip), then any instrument
  clip in the project. With no instrument clips it shows a “no instrument clip yet”
  notice explaining how to record one. Click empty grid to add a 0.25 s note at that
  time/pitch; drag a note body to move it in time and pitch; drag its right edge to
  resize its length; `Delete`/`Backspace` removes the selected note; `Esc` or
  `close` closes. Edits autosave and are undoable from the main view. MIDI shortcuts
  pause while the editor is open.
- **Recording:** arm an audio track and Record captures the default input (48 kHz
  mono) from the playhead; arm an instrument track and Record captures mouse-piano
  notes. Existing tracks keep playing for overdubs. Recording overwrites the span
  it covers by splitting existing clips around the new take. Input monitoring (`mon`
  on an audio row) is off by default — use headphones.
- **Instruments:** six pure-Rust synth voices — keys, violin, harmonium, synth, pads,
  glitch. 2–3 sliders each.
- **Keyboard modes:** `piano` is a three-octave black/white piano (22 white keys
  plus black keys, C to C) that fills the full keyboard width.
  `smart keys` shows 22 white keys filling the full keyboard width, covering the
  selected project scale across two physical rows:
  `a s d f g h j k l ; ' \` then `z x c v b n m , . /`. The `zxcv` row continues the
  scale seamlessly (e.g. C major after `… G` continues `A B C D E F G A B C`; G major
  after `… D` continues `E F# G A B C D E F# G`). Smart keys are polyphonic and
  mouse-playable too; octave is capped at C4 so all 22 notes stay in MIDI range.
- **Scales:** choose key (C, Db, D, Eb, E, F, Gb, G, Ab, A, Bb, B) and scale type:
  `major`, `minor` (natural minor) or `pentatonic` (major pentatonic: 1 2 3 5 6).
  Example: G major smart keys start G A B C D E F#; C minor starts C D Eb F G Ab Bb.
  Scale notes are spelled correctly, and the mode/key/scale persist with the project.
- **Effects:** fixed per-track chain
  `instrument/input/imported clip → graphic eq → distortion → vinyl → reverb → pan → gain`.
  All four are custom DSP with bypass, drawn as compact plugin cards in the inspector
  (the inspector scrolls with the mouse wheel when the cards don’t all fit):
  - **graphic eq**: seven vertical band sliders at 100, 200, 400, 800, 1.6k, 3.2k,
    6.4k Hz (±15 dB peaking filters) plus a white `Level` knob (overall trim,
    ±12 dB). Drag any band up/down or the Level knob up/down; the reset button
    flattens every band and level and turns the EQ on.
  - **distortion**: jagged sine display with a `Drive` pill; drag the
    display up/down to increase/decrease drive. Bottom fields `Tone` (Hz), `Volume`
    and `Mix` adjust by dragging up/down too. The pill switch bypasses the effect.
  - **reverb**: concentric ripple display with an `Amount` pill; drag up to
    increase reverb (mix) and down to decrease it (0–100%). Bottom fields `Decay`
    (seconds) and `Damping` (%) also drag vertically. The pill switch bypasses it.
  - **vinyl**: a generated vinyl-surface layer (filtered hiss plus random dust
    clicks and pops) added to the track. Drag the record display / `Crackle` pill up
    for more pops and weight, down for less; bottom `Hiss` and `Tone` fields also drag
    vertically. Useful on imported audio tracks or any instrument; bypassed by default.
  - **Auto-enable + reset:** dragging any control on a bypassed card switches that
    effect on immediately, so a drag always changes the sound and lights up the
    visual. Every card has a `reset` button that restores its default Drive/Tone/…
    values and turns the effect on. The waveform/ripple visuals follow every control
    (distortion: drive/tone/mix/volume; reverb: amount/decay/damping).
  - Glitch/crush lives inside the glitch voice, not a track effect.
- **Reverse:** non-destructive toggle on the audible slice of an audio clip; split
  and trim account for reversed playback order; playback and export both honour it.
- **Export:** `export wav` (or `Ctrl+E`) opens the desktop **Save** dialog defaulting
  to `~/Music/reckoner-daw.wav`. The stored file is an offline mixdown to 16-bit
  stereo 48 kHz WAV including pan, gains, mutes, reverse, instruments, effects and
  reverb tail. When writing finishes, a modal says **export complete** with the full
  saved path (or **export failed** with the reason). If the Save dialog itself is
  unavailable, it falls back to writing a timestamped WAV in `~/Music/` and shows
  that path. Exporting no longer requires stopping the transport; an empty project
  gets a clear `nothing to export` notice.
- **Themes:** pick **gruvbox** (default), **mono** (gruvbox monochrome),
  **catppuccin** (mocha), **everforest** (dark) or **nord** from the buttons in the
  top bar. The palette recolors the whole interface, timeline, keyboard, plugin
  cards and modals; the choice persists with the project and restores on launch.
- **Autosave:** one project under `${XDG_DATA_HOME:-~/.local/share}/reckoner-daw/`;
  restored on next launch.

## Keyboard shortcuts

| Keys | Action |
|---|---|
| `a s d f g h j k l ; ' \` then `z x c v b n m , . /` | Play the 22 scale notes in **smart keys** mode (plain keys only; polyphonic) |
| `S` | Split selected clip at the playhead (piano mode) |
| `Shift+S` | Split in either mode — this is the split shortcut while smart keys are active, since plain `S` is the second scale note |
| `Delete` / `Backspace` | Delete selected clip |
| `←` / `→` | Seek timeline back / forward 1 second (`Shift` = 4 seconds); works while playing too |
| `Ctrl+-` | Jump the playhead to the very beginning of the timeline |
| `Ctrl++` (also `Ctrl+=`) | Jump the playhead to the end of the last clip |
| `↑` / `↓` | Select previous / next track |
| `Home` / `End` | Seek to start / end of arrangement |
| `Space` | Play / pause |
| `R` | Record / stop recording |
| `M` | Mute / unmute active track |
| `=` / `-` | Zoom timeline in / out |
| `Ctrl+N` | New instrument track (keys) |
| `Ctrl+Shift+N` | New audio track |
| `Ctrl+M` | Open the MIDI editor (selected / active / first instrument clip) |
| `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | Copy / cut / paste clip at playhead on active track |
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` / `Ctrl+Y` | Redo |
| `Ctrl+S` | Save project now |
| `Ctrl+E` | Export WAV |
| `Ctrl+I` | Import audio file(s) as new track(s) |

Shortcut key-repeat is
ignored; press again rather than holding. Arrow seeking is disabled while playing.

## Limits (v1 demo)

- Editing handles only shorten clips (no un-trim); single-clip selection/clipboard.
- Browser-free, but no VST/plugin hosting, automation, tempo/grid/metronome, loops,
  multi-track input, hardware MIDI, device picker, or latency calibration.
- Input latency is not compensated; recorded audio can sit slightly late. Violin is a
  synthesized bowed-string approximation, not a sampled instrument.
- Reckoner OS packaging (Chromium/Python not needed anymore; Rust toolchain + build
  deps would be) is not wired into `install.sh` yet.

## Design notes

- `src/model.rs` — tracks, clips, notes, edit rules (unit-tested; reversed split/trim).
- `src/dsp.rs` — custom distortion, comb/all-pass reverb, six instruments.
- `src/audio.rs` — cpal output/input, playback plans, live preview, recording engine.
- `src/export.rs` — offline mixdown + WAV writer.
- `src/storage.rs` — atomic JSON/raw-f32 autosave.
- `src/ui.rs` — GPUI view, custom-painted timeline/sliders, theme palettes and
  Reckoner Gruvbox default styling.
- The default palette and chrome mirror `quickshell/Gruvbox.qml` and
  `SidePanelWindow.qml`; the other four themes reuse the same palette slots.

## Verify

```sh
cd ~/Projects/daw && cargo test --release    # 23 headless tests: edits, smart-key scales/spelling, theme persistence, auto-scroll follow, graphic EQ DSP, vinyl crackle DSP, audio import decoding/resampling, track duplicate/pan, explicit-path WAV export, engine, storage
```
