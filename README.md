# Reckoner DAW

Reckoner is a demo DAW built in Rust with GPUI. Mouse + keyboard friendly.

## Screenshots

Main window (gruvbox default) — timeline, inspector, on-screen piano:

![main window](docs/screenshots/main.png)

The five built-in themes, top to bottom: gruvbox, mono, catppuccin, everforest, nord:

![themes](docs/screenshots/themes.png)

MIDI editor piano roll (`midi editor` toolbar button / `Ctrl+M`):

![midi editor](docs/screenshots/midieditor.png)

Built-in import browser (`import` / `Ctrl+I`; no xdg-desktop-portal needed):

![import browser](docs/screenshots/import.png)

Built-in WAV export save browser (`export wav` / `Ctrl+E`):

![export browser](docs/screenshots/export.png)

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
- **Double-tracking:** the inspector’s `double` button clones the active track and
  its clips into a stereo pair: original renamed `<name> L` hard-left (pan −100),
  copy `<name> R` hard-right (pan +100) with a 14 ms delay and +8 cent detune
  applied before its effect chain. Tracks show a `double-tracked · 14 ms · +8 ct`
  line with a `clear` button to remove the delay/detune. Playback, preview and WAV
  export all include the double-tracking delay and detune.
- **Track transpose:** every track has a `transpose` control in the inspector with
  `-12`, `-1`, `0`, `+1`, `+12` semitone buttons (range −12…+12) and a readout such
  as `+2 semitones · C→D`. It moves the whole track from one key to another —
  e.g. C major to D major is `+2`. On **instrument** tracks every clip note and
  live keyboard preview shifts non-destructively (MIDI notes stay as written, so
  changing transpose back restores them; recorded notes keep their raw pitch and
  play back shifted). On **audio** tracks a stereo granular pitch shifter shifts
  the audio while preserving clip timing. Transpose affects live playback,
  keyboard/input preview and WAV export, persists with the project, is undoable,
  and is kept by duplicate / double-track. Transpose buttons are disabled while
  playing or recording (stop first).
- **Import:** the `import` toolbar button (or `Ctrl+I`) opens a built-in audio
  file browser — it does not depend on xdg-desktop-portal or an external file
  dialog, so it works under Hyprland/KDE/Dolphin setups where the portal picker
  fails. It starts in `~/Music` (or home) and has `home`, `music`, `downloads`, `/`
  shortcuts, an `up` button (or `Backspace`) and clickable folders. Supported audio
  files (WAV/WAVE, MP3, FLAC, OGG/OGA, OPUS, M4A, AAC, WMA, AIFF/AIF) are listed;
  click files to toggle `[x]`, then `import N` or `Enter`. `Esc`/`cancel` closes.
  Chosen files are decoded, downmixed to mono, resampled to 48 kHz, and each
  becomes a new audio track with its clip at 0. Names come from the file stem.
  - **Drag and drop:** drag audio files (or a folder containing audio files) from
    Dolphin onto the DAW window. Supported audio is collected and imported exactly
    like the browser; other files are ignored with a status message. Stop the
    transport before dropping.
  - **Detect scale on import:** the browser has a `detect scale: on/off` toggle
    (remembered while the app is open, on by default). When enabled, every **WAV**
    file is analysed and a modal reports its key after import, e.g. `C major` or
    `Gb minor` (root names use flats like the project key controls). Detection only
    considers **major** and **minor** keys and never tries to detect pentatonic
    scales. Non-WAV imports skip detection; silence shows “no clear major/minor key”.
    Importing does not change the project’s selected smart-key scale.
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
  `instrument/input/imported clip → double-tracking → graphic eq → distortion → modulation → reverb → vinyl → pan → gain`.
  All five are custom DSP with bypass, drawn as compact plugin cards in the inspector
  (the inspector scrolls with the mouse wheel when the cards don’t all fit):
  - **graphic eq**: seven vertical band sliders at 100, 200, 400, 800, 1.6k, 3.2k,
    6.4k Hz (±15 dB peaking filters) plus a white `Level` knob (overall trim,
    ±12 dB). Drag any band up/down or the Level knob up/down; the reset button
    flattens every band and level and turns the EQ on.
  - **distortion**: jagged sine display with a `Drive` pill; drag the
    display up/down to increase/decrease drive. Bottom fields `Tone` (Hz), `Volume`
    and `Mix` adjust by dragging up/down too. A `Fuzz / wall` field adds
    asymmetric hard-clipped fuzz and sustain on top of the drive (0–100%); drag
    vertically to change it. The pill switch bypasses the effect.
  - **modulation**: mode buttons `chorus`, `vibrato`, `tremolo` and `wobble`
    (tape wow/flutter, with a gentle 7 kHz roll-off). The wave display is the
    `Depth` control — drag up/down; bottom fields `Rate` (Hz), `Depth` (%) and
    `Mix` (%) also drag vertically. `reset` restores chorus defaults and turns it on.
  - **reverb**: mode buttons `hall`, `reverse`, `shimmer`, `gated` above the
    concentric ripple display, which is the `Amount` (mix) control — drag up/down.
    Bottom fields `Decay` (seconds) and `Damping` (%) also drag vertically.
    - `hall`: the original smooth comb/all-pass reverb.
    - `reverse`: reverse-swell reverb — the dry signal is delayed by a 160 ms swell
      window while the wet bloom ramps up into the note (shoegaze reverse wash).
    - `shimmer`: adds an octave-up pitch-shifted layer to the wet reverb tail.
    - `gated`: classic gated reverb; a transient opens the gate and it closes after
      a decay-dependent window (0.12–1.02 s) with a short fade.
    Clicking a mode button switches mode and turns reverb on; `reset` returns to hall.
  - **vinyl**: a generated vinyl-surface layer (filtered hiss plus random dust
    clicks and pops) added to the track. Drag the record display / `Crackle` pill up
    for more pops and weight, down for less; bottom `Hiss` and `Tone` fields also drag
    vertically. Useful on imported audio tracks or any instrument; bypassed by default.
  - **Auto-enable + reset:** dragging any control on a bypassed card (or clicking a
    reverb/modulation mode) switches that effect on immediately, so a change is
    always audible and lights up the visual. Every card has a `reset` button that
    restores its default values and turns the effect on. The waveform/ripple visuals
    follow every control (distortion: drive/tone/mix/volume/fuzz; modulation:
    mode/rate/depth/mix; reverb: amount/decay/damping).
  - Glitch/crush lives inside the glitch voice, not a track effect.
- **Reverse:** non-destructive toggle on the audible slice of an audio clip; split
  and trim account for reversed playback order; playback and export both honour it.
- **Export:** `export wav` (or `Ctrl+E`) opens a built-in **save browser** — no
  desktop portal or external dialog needed. It starts in `~/Music` with `home`,
  `music`, `downloads`, `/` shortcuts, clickable folders, and lists existing `.wav`
  files (click one to use its name). The filename field defaults to
  `reckoner-daw.wav`; typing replaces the default name (`.wav` is appended if you
  omit it), `Backspace` edits the name, `Enter`/`save wav` writes the file, and
  `Esc`/`cancel` closes. Saving over an existing file needs a second confirmation
  (`save wav` → `overwrite`). The stored file is an offline mixdown to 16-bit
  stereo 48 kHz WAV including pan, gains, mutes, reverse, instruments, transpose,
  effects and reverb/transpose tails. When writing finishes, a modal says **export
  complete** with the full saved path (or **export failed** with the reason).
  Exporting does not require stopping the transport; an empty project gets a clear
  `nothing to export` notice.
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
| `Ctrl+I` | Open the import file browser |
| `Enter` / `Esc` / `Backspace` | In the import browser: import selection / cancel / go up a folder. In the export browser: save (or overwrite confirmation) / cancel / edit filename (use the `up` button to change folder) |

Shortcut key-repeat is
ignored; press again rather than holding. Arrow seeking is disabled while playing.

## Limits (v1 demo)

- Editing handles only shorten clips (no un-trim); single-clip selection/clipboard.
- Browser-free, but no VST/plugin hosting, automation, tempo/grid/metronome, loops,
  multi-track input, hardware MIDI, device picker, or latency calibration.
- Input latency is not compensated; recorded audio can sit slightly late. Violin is a
  synthesized bowed-string approximation, not a sampled instrument.
- Reverse reverb delays the dry signal by 160 ms to make the swell land on the note;
  WAV scale detection is a best-effort major/minor estimate (never pentatonic) and is
  intentionally not applied to MP3/FLAC/OGG imports.
- Audio-track transpose uses a granular stereo pitch shifter (timing preserved, not
  a phase vocoder): small-to-moderate key shifts are tight, octave shifts smear more,
  and shifter latency is not compensated (roughly 5 ms average at +2 semitones, up
  to ~43 ms average / ~85 ms peak at ±12). Instrument transpose is sample-exact.
- Reckoner OS packaging (Chromium/Python not needed anymore; Rust toolchain + build
  deps would be) is not wired into `install.sh` yet.

## Design notes

- `src/model.rs` — tracks, clips, notes, edit rules (unit-tested; reversed split/trim).
- `src/dsp.rs` — custom fuzz/distortion, modulation, hall/reverse/shimmer/gated
  reverb, double-track pitch/delay, vinyl, EQ, six instruments.
- `src/audio.rs` — cpal output/input, playback plans, live preview, recording engine.
- `src/export.rs` — offline mixdown + WAV writer.
- `src/storage.rs` — atomic JSON/raw-f32 autosave.
- `src/ui.rs` — GPUI view, custom-painted timeline/sliders, theme palettes and
  Reckoner Gruvbox default styling.
- The default palette and chrome mirror `quickshell/Gruvbox.qml` and
  `SidePanelWindow.qml`; the other four themes reuse the same palette slots.

## Verify

```sh
cd ~/Projects/daw && cargo test --release    # 38 headless tests: edits, smart-key scales/spelling, theme persistence, auto-scroll follow, EQ/fuzz/modulation/reverb-mode/double-track/track-pitch DSP, WAV major/minor scale detection, dropped-file filtering, safe export names, audio import decoding/resampling, track duplicate/pan/transpose, explicit-path WAV export with new FX, engine/preview transpose, storage
```

## Agent docs

- `AGENTS.md` — contract, invariants, skill routing and quickstart for new agent
  sessions.
- `docs/ARCHITECTURE.md` — deep module/audio/UI/import/export map.
- `docs/PROGRESS.md` — verified feature ledger and latest session handoff.
- `docs/DECISIONS.md` — append-only product/user decisions.
- `docs/AGENT-INFRA.md` — local `.agents`/`.opencode` brain layout, recovery and
  meta-test (`bash scripts/agents-check.sh`; local skills/links are gitignored).
