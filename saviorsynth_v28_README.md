# saviorsynth_v28 — wavetable synthesizer (Rust + FLTK)

A standalone wavetable synth with one-key chords, progressions and an arpeggiator for **Windows (x64)** and **Linux (x86_64)**.
Single self-contained executable, no runtime dependencies besides the system audio/GUI libraries
(WASAPI/Win32 on Windows, ALSA/X11 on Linux). Not a VST/AU plugin — it opens its own window and audio device.

> Independent project. The 372 factory presets are
> original patches that recreate the *sound archetypes* popular wavetable synths are known for (supersaw,
> reese, wobble, 303 acid, pluck, e-piano, riser, …).

## Quick start

| Platform | Run |
|---|---|
| Windows 10/11 x64 | double-click `saviorsynth_v28_windows_x64.exe` |
| Linux   | `chmod +x saviorsynth_v28_linux_x86_64 && ./saviorsynth_v28_linux_x86_64` (needs the usual desktop libraries: X11, Xinerama/Xcursor/Xfixes, pango, cairo, ALSA — present on any desktop distro; binary needs glibc 2.38+ = Ubuntu 24.04, Debian 13, Fedora 39 or newer; on an older distro just run `./build_all.sh`) |

Play with the on-screen keyboard (mouse; drag to glissando; click height = velocity), the computer keyboard,
or a MIDI keyboard (first MIDI port is auto-connected; choose another in the top-right menu).

**Computer keyboard:** `A W S E D F T G Y H U J K O L P ;` = one octave + a bit (white keys on the home row,
black keys above). `Z` / `X` = octave down / up (shown in the window title).
Double-click any knob to reset it · drag = change · **Shift+drag** = fine · mouse wheel = step · Panic button = all notes off.

## Sound engine

* **2 wavetable oscillators (A, B)** — 16 wavetables × 32 frames, band-limited (10 mip levels per frame, so no aliasing
  on high notes), per-osc: WT position, **warp** (Sync, Bend+, Bend−, PWM, Mirror, Quantize, FM / AM / Ring from the other osc),
  octave, semitone, fine, **unison 1–7** with detune / blend / stereo spread, start phase + randomisation, level, pan.
* **Sub oscillator** (sine/tri/square/saw, PolyBLEP) and **noise** (white/pink/brown).
* **Filter**: TPT state-variable, LP12 / LP24 / HP12 / HP24 / BP / Notch, resonance, drive, key-tracking, mix,
  dedicated Env-2 amount, per-source routing (A / B / Sub / Noise).
* **3 envelopes** (A-H-D-S-R; Env 1 = amp) and **4 LFOs** (7 shapes incl. smooth-random and S&H, free or tempo-synced
  1/1 … 1/16 incl. triplets and dotted, retrigger or free-run, fade-in).
* **Mod matrix, 8 slots**: sources Env 2/3, LFO 1–4, Velocity, Key, Mod wheel, Random → destinations A/B position, A/B warp,
  A/B pitch, A/B/Sub/Noise level, cutoff, resonance, drive, unison detune, pan, amp level (bipolar amounts).
* **Voice modes**: Poly (1–16 voices, quietest/oldest stealing), Mono, Legato, with portamento; pitch-bend range, sustain pedal.
* **FX chain**: distortion (soft, hard, fold, tube, bitcrush, decimate) → stereo chorus → ping-pong delay (free or synced)
  → reverb → DC blocker → soft limiter.

## Presets (372)

Init (3) · Bass (10: Reese, Wobble, Sub, Acid 303, FM Growl, Pluck, Rubber, Dubstep Growl, 808 Sub Boom, Wide Detuned) ·
Lead (10: Supersaw, Sync, Screamer, Square, Hoover, Portamento, Trance, EDM Brass, Chiptune, Vocal) ·
Pad (9) · Pluck (8) · Keys (8: E-Piano, Drawbar Organ, Clav, Tubular Bell, Vibraphone, …) · Stab (5) · Brass (2) ·
Gate (2) · FX (7: Noise Riser, Downlifter, Laser Zap, Alien Whale, Wind, Impact Boom, Sci-Fi Sweep) ·
Wavetables (16, one showcase patch per wavetable).

**Vintage banks (60)** — approximations of the *character* of classic hardware (no samples, no vendor presets):
- **70s Synths (29)** — Minimoog lead/bass/brass, ARP Odyssey sync + ring-mod, ARP 2600 drone, ARP String Ensemble, Moog modular sweep, Prophet-5 brass/pad, Oberheim SEM pad, CS-80 brass/pad, Polymoog Vox Humana, Mellotron strings/flute/choir, Korg MS-20 screamer/bass, Jupiter-4 strings, EMS VCS3 blips, Clavinet, Rhodes, Wurlitzer, Hammond B3, Pro-One, Taurus pedal, SH-5 …
- **80s Synths (31)** — DX7 e-piano/slap bass/marimba/bell/brass, Juno-60/106 pads and strings, Jupiter-8 brass/strings/sweep/arp pluck, OB-Xa stab, OB-8 brass pad, Prophet-600 pluck, Prophet VS vector pad, PPG glass pad + digital bell, Fairlight orchestra stab + ArcoPad, Synclavier pluck, D-50 pads, Korg M1 organ, Casio CZ bass/bell, SH-101, TB-303, Memorymoog, Emulator II strings …

**Flagship banks (66, v20)** — original patches aiming at the character of modern high-end instruments (no samples, no vendor presets):
- **Flagship HW (34)** — Prophet-6 / Rev2 / Prophet-10 / Take 5, OB-6 / OB-X8, Moog One / Sub 37 / Matriarch / Voyager, Access Virus (hoover, supersaw, ice pad), Waldorf Blofeld / Quantum / Q / Kyra, Nord Lead, Novation Peak, Korg Kronos / Wavestate / Prologue, Roland Jupiter-Xm / System-8 / Fantom, Yamaha Montage, Elektron Digitone, Pro 2, Buchla Easel, Eurorack drone.
- **Premium VI (32)** — Omnisphere-, Massive-, Massive X-, Razor-, Monark-, Absynth-, Reaktor-, Zebra-, Hive-, Repro-, Pigments-, Vital-, Phase Plant-, Spire-, Nexus-, Trilian-, Jup-8 V-, CS-80 V-, Falcon-, Arcade- and cinematic-braam-style textures, basses, leads, pads and plucks.

**Hit Sounds (20)** — original patches approximating the signature *synth timbre* of famous chart-topping records
(e.g. "Jump-style Brass", "Billie Jean-style Bass", "Sweet Dreams-style Pulse Bass", "Take On Me-style Synth Lead",
"I Feel Love-style Sequence", "Blinding Lights-style Synth" …). Only the sound character is imitated: no melodies, lyrics,
samples or recordings are included, and the project is not affiliated with the artists.

**Playable banks (53)** — **Chords (17)**, **Progressions (14)** and **Arps (22)**, ready to play with one finger (see below).

**Style banks (72)** — original patches recreating the sound archetypes the most popular soft synths are known for.
They are *not* copies of those products' factory presets (which are proprietary); each is built from scratch on this engine.
- **Syl Style (25)** — Sylenth1-type subtractive saw/pulse stacks: trance gate lead, big-room saw, euphoric pluck arp, hoover, rave stab, house chord stab, uplifter/downlifter, acid, psy bass, 80s poly brass, …
- **Diva Style (24)** — warm analog-modelled voices: ladder-Moog bass, Taurus pedal, Minimoog lead, Jupiter brass/strings, Juno chorus pad + sub bass, Prophet sweep, Oberheim stack, ARP screamer, CS-style brass, PWM strings, clav, Rhodes, Vangelis swell, …
- **Serum Style (23)** — wavetable-first modern sound design: neuro growl, talking bass (formants), riddim, future-bass chord, vocal chop, trap bell, glitch lead, screech, evolving spectral pad, cinematic drone, lo-fi keys, wavetable pluck, FM glass arp, ring-mod robot, 808 glide, riser/noise FX, …
`Save` / `Load` write plain-text `.scpreset` files (loaded files appear under the *User* category). `Random` makes a musical random patch.

## Chords, progressions and the arpeggiator

The bottom panels sit between your keys and the voices. Play **one key** and the synth plays the rest.

**CHORDS & PROGRESSIONS** (`Mode`)
| Mode | What one key does |
|---|---|
| Off | normal playback |
| One-Key | the key is the chord **root**; `Quality` = Major / Minor / Dim / Aug |
| Degree | the key is the **tonic**; the chord is scale degree **I, II, III, IV, V, VI or VII** of the chosen `Scale` (diatonic quality) |
| Progression | the key is the tonic; the chord **steps through a progression** (I-IV-V-I, I-V-VI-IV, II-V-I, I-VI-IV-V, VI-IV-I-V, **I-II-IV-I**, I-IV-II-V, I-III-IV-V, I-II-IV-V, I-VII-VI-V, or **Custom** steps 1-4) every `Step Length` (2 bars / 1 bar / 1/2 bar / 1 beat, tempo from `BPM`) |

`Scale`: Major, Minor, Dorian, Mixolydian, Harmonic Minor. `Variation`: Triad, Sus2, Sus4, 6th, 7th (diatonic), Dom 7, 9th, Add9, Power (5th), Octave.
**Audio device recovery (v14):** if the output device disappears (USB interface unplugged, sleep/wake, device switched in the OS) the status line under the preset bar turns red (*AUDIO DEVICE LOST - reconnecting...*) and the synth keeps trying to re-open the default output with a growing pause (0.5 s, 1, 2, 4, 8 up to 15 s) until it succeeds; there is nothing to restart. The same retry runs if no device was available at start-up. After a reconnect the engine starts fresh: sounding notes are released and a recorded loop is cleared (the parameters, presets and your MIDI mappings are untouched).

**MIDI control (v13):**
- **MIDI learn:** right-click any knob, slider or on/off button (it gets an orange frame), then move a knob or fader on your controller; the two are bound and the control shows a small `CCn` tag. Right-click again to cancel, `Ctrl`+right-click to remove the mapping. One controller number per parameter; the controller moves the parameter over its full range (and on/off buttons switch at the halfway point).
- Controllers 0, 1 (mod wheel), 32, 64 (sustain) and 120-127 keep their fixed meaning and cannot be learned. Mappings are saved in `midi_map.txt` in your config folder (`~/.config/saviorsynth` on Linux, `%APPDATA%\saviorsynth` on Windows) by parameter name, so they survive updates.
- **Channel filter:** the `Chan` menu next to the MIDI input selects *All* or a single channel 1-16 (notes, controllers, pitch bend and program change).
- **Program change:** a program change message loads the preset with that number (0-based position in the full preset list).

**Key / Key Lock / Transpose** (Chords panel, right of the tempo row; new in v10): every note you play (keys or MIDI) is mapped *before* the chord, progression and arpeggiator see it.
- `Transpose` -24..+24 semitones (`-`/`+` buttons, Shift-click = one octave, mouse wheel, double-click resets). Notes that would leave the MIDI range are ignored.
- `Key` (C..B) + `Key Lock` (Off / Major / Minor): notes outside the scale are snapped down to the nearest scale tone, then transposed. Chords and arps built from the mapped note follow automatically.
- These are *session* settings: they stay in place while you browse presets (also Beats / User). A note released after you changed Transpose still releases the note it started.

`Latch` (Chords panel): hold the chord / progression after you let go of the key; the next key press replaces it, switching Latch off releases it. The Arpeggiator's own `Latch` does the same for the arp; either one latches the stage.
**Changing instrument while playing:** when a progression, chord or arpeggiator is running, choosing a normal instrument preset only swaps the sound: the stage settings (mode, progression, arp, latch), the held/latched keys, the progression position and the arp clock all continue, and the chord simply re-triggers with the new sound. Presets from the *Chords*, *Progressions*, *Arps*, *Beats* and *User* categories bring their own stage setup and replace the running one (held keys still continue).
`Inversion`: Root / 1st / 2nd / 3rd. `Open` = drop-2 voicing. `Bass` = add the chord root an octave below.
The detected chord name (e.g. *Fmaj7*) is shown in the panel while a chord plays. In One-Key mode, several held keys each play their own chord.

**ARPEGGIATOR** — works on held keys *or* on the generated chords/progression.
- `Pattern`: Up, Down, Up-Down, Down-Up, Up+Down, Played (key order), Random, Converge, Diverge, Thumb Up, Pinky Up, Stairs, Alberti, Chord Pulse.
- `Rate`: 1/4, 1/8, 1/16, 1/32, triplets 1/8T, 1/16T, dotted 1/8., 1/16.   `Octaves`: 1-4.   `Gate`, `Swing`, `Accent`, `Latch`.
- `Inversion Cycle` (**inverted chord shapes**): Fixed, Cycle Up, Cycle Down or Ping-Pong — each completed pattern cycle moves the chord to its next inversion.
- The stage runs on the audio thread with fixed-size buffers (no allocation); toggling it mid-note never leaves stuck notes.

**TEMPO** — one global `BPM` (40-240) drives the arpeggiator, progressions, drum machine and looper. Set it with the BPM
slider (in the Chords and Arpeggiator panels and on the Drums page) or with **Tap** (average of your last 6 taps).
**Preset morphing (v15):** blend one sound into another with a slider (top bar, right of Undo / Redo).
1. Load or build the first sound and press **A**. Load or build the second sound and press **B**.
2. Drag the **MORPH** slider: 0 % is exactly A, 100 % exactly B, anything between is a new sound. The knobs move along while you drag.
- Continuous settings (cutoff, times, levels, detune, ...) blend smoothly — cutoff and other frequency/time settings along their natural log curve. Switch-type settings (wavetable choice, warp mode, filter type, LFO shape, on/off buttons, ...) cannot be half-way, so they flip from A to B at 50 %.
- Only the *sound* morphs. Tempo, drum machine, looper, humanize, Transpose / Key and the chord / progression / arpeggiator stage stay exactly as they are, so you can morph while a progression plays.
- Pressing A or B stores whatever is on the panel right now, so you can also morph from a tweaked sound; every morph move is a single, undoable step (Ctrl+Z).
- Tip: with `Random`, press A, hit Random, press B, then morph between the two for evolving patches.

**Undo / Redo (v11):** every parameter change can be undone — `Undo` / `Redo` buttons under the preset bar, or `Ctrl+Z` and `Ctrl+Y` (`Ctrl+Shift+Z`).
- A knob drag is one step; a whole preset load (or Random / Init) is one step as well. About 200 steps are kept; a new edit clears the redo branch.
- A change is committed once the value has rested for about a third of a second, and pressing Undo straight after an edit reverts that edit.
- Notes, the loop recording and the drum *playback state* are not part of the history; the drum pattern steps and every knob are. A frozen tempo (loop exists) stays frozen when you undo.

**Tempo lock (v10):** while a loop exists (recording, playing, dubbing or stopped) the tempo is frozen, because the recorded audio has a fixed length; the BPM readouts turn orange. Press `CLEAR` to change tempo again. A preset load cannot change a frozen tempo either.

**HUMANIZE** (Arpeggiator panel, all default to 0 = off) — makes the machine-perfect stage feel played:
`Time` = notes land slightly late / strummed (up to ~35 ms for arp and chords, ~25 ms for drums),
`Velocity` = random velocity variation (up to about ±30%), `Gate` = random note-length variation.
It applies to arp notes, chord strums (one key -> chord notes arrive spread out) and drum hits. Delayed notes are cancelled
cleanly on key release, so humanizing never causes hanging notes.

### Layers: two synths with a crossfade (v18)
The **LAYER** page adds a second complete synth. **Layer A** is the main patch you edit on the SYNTH page; **Layer B** has its
own patch (pick any preset, or *Copy main -> B*, or *Init B*) with its own oscillators, filter, envelopes, LFOs and mod matrix.
Switch **LAYER B** on and both play every note together; the **crossfade** slider mixes them with equal power (0 % = A only,
100 % = B only, 50 % = both at -3 dB). **Velocity crossfade** makes the slider a crossover velocity instead: soft playing is
layer A, hard playing is layer B. The crossfade can be MIDI-learned (right-click) to morph the two sounds live.
Layer B mirrors layer A's notes (same keys, sustain pedal, chords, arps, latch, split), so polyphony is unchanged but CPU use is
roughly doubled. Effects, drums, looper and all global settings come from the main patch and apply to the blend. The layer's
settings (on / crossfade / velocity mode) are kept across ordinary preset changes. **Save** with Layer B switched on stores layer B's
whole patch inside the preset file (a `[layer]` section), so the stack recalls as one sound from **Load** or the browser, with
its switches restored; presets without a `[layer]` section leave the layer alone. Layer B returns to Init after a restart unless
you load such a preset. With layering off, nothing extra is rendered.

### Recording to WAV (v17)
**REC WAV** (Output panel) records the final master output — including drums, looper and effects — to a 16-bit stereo WAV
named `saviorsynth_rec_<time>.wav` in your Music folder (home folder if there is none). The button shows elapsed time; click
again to stop. Files are never overwritten, the header is always finalized (even if you close the window mid-take), a take
stops cleanly at about 1.5 GB or on a disk error, and if the disk is too slow to keep up you are told how many samples were
dropped. Recording stops if the audio device's sample rate changes mid-take.

### Split keyboard (v16)
Turn on **Split** (Chords panel, right of the step-length controls). Keys **below** the split point drive the chord /
progression / arpeggiator stage — switch **Latch** on and the chord keeps playing after you let go — while keys **at and
above** it play an ordinary lead on top, straight to the voices (never latched, never arpeggiated). The split point is
set with the `-` / `+` box (shown as a note name, default C4) and the lead can be moved by whole octaves with the second
box. The on-screen keyboard tints the lead zone blue and marks the split with an orange line. Split settings belong to the
player, so they survive preset changes. A lead note and a chord note of the same pitch never release each other.

### Drum Sync (v16)
**Drum Sync** (Arpeggiator panel, on by default) makes the arpeggiator, chords and progressions follow the drum machine's
beat clock instead of keeping their own, so a latched progression can no longer drift against the beat. While the drums run,
a new arp / progression starts on the next grid line (the arp's step grid; a progression's chord length, at most one bar),
and starting or stopping the drums re-anchors the stage on the grid. With the drums stopped everything free-runs as before.

## Drum machine and looper (page **DRUMS + LOOP**)

Switch pages with the `SYNTH` / `DRUMS + LOOP` buttons at the top; the chord/arp panels and keyboard stay visible on both pages.

**Drum machine** — 8 synthesized voices (Kick, Snare, Clap, Closed Hat, Open Hat, Tom, Rim, Perc; Perc = cowbell on 707/808, ride bell on 909), no samples.
- **Kit** (Drum Sounds panel), 9 kits, all synthesized from scratch (no samples), modelled on the *character* of the originals:
  **707** (short, bright, grainy 8-bit digital) · **808** (long boomy kick, tonal snare, metallic square-wave hats, cowbell) · **909** (punchy driven kick with click, snappy snare, crisp hats, ride-bell perc) · **606** (small thin analog box, short crisp hats) · **CR-78** (soft early rhythm box, ticky hats, claves/guiro-style perc) · **Linn** (12-bit digital: big snare/claps, tuned toms) · **DMX** (12-bit hip-hop kit, bright snare, shaker perc) · **Acoustic** (beater kick, rattly snare, noisy hats, side-stick, tambourine, tiny per-hit variation) · **Trap** (sub-heavy distorted kick, tight snare, layered clap, ultra-crisp hats).
  The kit is chosen per hit, so switching while running never cuts a sound off. `Room` adds a small stereo room ambience to the drum bus. Tune, Decay, levels and patterns apply to every kit.
  Realism: hats and cowbell use band-limited (PolyBLEP) square oscillators with circuit-style frequency ratios through band-pass + high-pass filters; snare and clap use shaped, band-limited noise with a fast crack and a slower tail; kicks/toms have pitch sweeps, a short attack ramp and a filtered click; hits respond to velocity in timbre as well as level (harder = more click, snap and brightness); the drum bus has gentle saturation for glue.
- 16-step grid (one bar): click a step to toggle it, drag to paint. Clicking also auditions the sound. The playhead follows the transport.
- `RUN` starts/stops (runs in sync with the audio clock at `BPM`). `Swing` delays every second 16th. `Level` = drum bus.
- Per track: `M` mute, level slider; **Drum Sounds** panel: `Tune` and `Decay`. The closed hat chokes the open hat.
- `Load pattern`: House, Techno, Hip-Hop Boom Bap, Trap, Rock, Disco, Funk, Breakbeat, Drum & Bass, Reggaeton, Electro, 80s Pop, Lo-Fi, Afrobeat, Half-Time, Minimal Clicks (or clear all steps).

**Looper** — records the **live mix** (synth + drums, before the loop itself) so you can build up layers.
| Button | Action |
|---|---|
| REC / DUB | Empty: start recording now. Recording: close the loop and start playing. Playing: overdub. Overdubbing: back to play |
| PLAY / STOP | start / stop playback |
| UNDO DUB | removes all overdubs, keeps the first take (one level) |
| CLEAR | empties the loop |
`Length`: **Free** (press REC again to set the length) or 1 / 2 / 4 / 8 bars (length computed from `BPM`; recording closes by itself).
**Bar-quantized recording (v12):** while the drum machine is `RUN`ning, `REC` does not start at once: the looper shows **ARMED** and starts exactly on the next drum bar line, so the loop is always bar-aligned with the beat. Pressing `REC` again while armed cancels. In **Free** length the take keeps recording after your second press and closes on the next bar line (shown as *closes at the next bar*), so even free loops are a whole number of bars. With the drums stopped the looper behaves as before (starts immediately), and stopping the drums while armed starts the take immediately — it never waits for a bar that cannot come.
Maximum loop 32 s; buffers are allocated once at start (about 24 MB at 48 kHz), nothing is allocated on the audio thread.
Loop seams are cross-faded (128 samples). `Loop Level` sets playback volume.

**Beats presets (12)** — one-click demos (each picks a fitting kit): a sound + one-key progression or arpeggiator + a running drum pattern. Loading a *Beats*
or *User* preset replaces the session (tempo, drum pattern); other categories keep your BPM, drum, looper and humanize settings.

## Command line

```
saviorsynth_v28 --list                         list presets
saviorsynth_v28 --render "supersaw" out.wav    render one preset to a 16-bit WAV (--note 48 --seconds 4)
saviorsynth_v28 --render all outdir/           render every preset
saviorsynth_v28 --selftest                     headless regression test: NaN / silence / clipping / CPU for all presets
```

## Building

`./build_all.sh` builds both binaries into `dist/` (prerequisites are listed at the top of the script).
Cross-compiling for Windows uses mingw-w64 (POSIX threads); FLTK is compiled from source for that target and linked statically.

## Source layout

| file | role |
|---|---|
| `src/params.rs` | **generated** (`tools/gen_params.py`) parameter table, enum labels, lock-free atomic store |
| `src/wavetable.rs` | in-house FFT, 16 wavetable generators, mip-mapped band-limited bank |
| `src/engine.rs` | voices, oscillators/unison/warp, filter, envelopes, LFOs, mod matrix, voice allocation, render loop |
| `src/fx.rs` | distortion, chorus, delay, reverb, DC blocker |
| `src/presets.rs`, `src/presets/banks*.rs` | preset DSL + 372 factory presets + defensive file parser |
| `src/audio.rs`, `src/midi.rs` | cpal output stream, midir input (optional feature `midi`) |
| `src/ui.rs` | FLTK interface (custom knobs/sliders/views/keyboard) |
| `src/perform.rs` | one-key chords, scale degrees, progressions, arpeggiator patterns + inversion cycling (real-time safe, unit-tested) |
| `src/drums.rs` | drum synthesis (8 voices x 3 kits), 16-step sequencer, 16 patterns, swing/humanize (real-time safe, unit-tested) |
| `src/looper.rs` | audio looper: record / play / overdub / undo / clear, bar-synced length, seam fades |
| `src/offline.rs` | WAV export + self-test |

Real-time rules: the audio callback never locks, allocates or does I/O; the UI and MIDI threads talk to it only through
atomics and a bounded lock-free queue.

## Versioning

The file/version tag lives in `Cargo.toml` (`name = "saviorsynth_vN"`); the window title, `--help` and preset headers are
derived from it. `tools/bump_version.sh N` rewrites every reference (including this README's name) and renames companion files.


## Sound quality (v21)
- **Oversampled distortion:** Soft / Hard / Fold / Tube run 4x oversampled through half-band filters (dry path delay-matched), cutting aliasing by ~15-22 dB. Bitcrush / Decimate stay un-oversampled on purpose (the aliasing is the effect).
- **Oversampled warp:** any oscillator warp mode other than Off renders at 2x and is decimated (about 7-12 dB cleaner).
- **New filters:** `Ladder 24` and `Ladder 12` - zero-delay-feedback ladder with saturating feedback; resonance self-oscillates near maximum.
- **Measure it:** `saviorsynth --alias-report` prints a bin-aligned FFT alias-to-signal ratio (dB, lower = cleaner) for saw, each warp mode, each distortion and filter drive at C6 and C7.


## Importing your own wavetables (v22)
saviorsynth ships **no** audio files. Instead, each oscillator has an **Imp…** button next to its wavetable menu:
- **Pick folder…** scans the folder and all sub-folders (so you can point it at a whole library such as the CC0 *Adventure Kid Waveforms* set). Every folder with two or more `.wav` files is listed as a `[morph]` item (up to 32 files, evenly spaced, cross-faded into one morphing table); every individual file is listed too.
- **Pick .wav file…** loads one file. A file whose length is a multiple of 2048 samples is a multi-frame wavetable (Serum / Vital style; a `clm ` chunk with another frame size is honoured). Anything else is treated as a single cycle of any length and resampled to 2048.
- Choose a **User 1-16** slot, press **Load** (or double-click). The oscillator switches to that slot immediately; the table is also selectable from the wavetable menu. An empty User slot plays *Basic Shapes*.
- Slots are remembered between sessions (`user_tables.txt` in the config folder, paths only - the audio is re-read at start-up; missing files are skipped).
- Formats: PCM 8/16/24/32-bit and float 32/64, any channel count (mixed to mono). Tables are DC-free, peak-normalised and band-limited with the same mip chain as the factory tables, so imported waves do not alias.
- Safety: files over 64 MB are refused, chunk sizes are bounds-checked, symlinks are not followed, scans are limited in depth and count, and NaN/Inf samples become silence. Presets that use a User slot store only the slot number, so they sound right only if that slot holds the same table.


## Oscillator Lab (v23 + v24)
Every oscillator has a **Lab** button (next to its wavetable menu) that opens a window with:
- **Morph mode** (`Crossfade`, `Smooth`, `Stepped`): how the *WT Position* blends neighbouring frames. Smooth eases the blend; Stepped jumps frame to frame like a classic wavetable synth. Both oscillators have their own mode.
- **Phase-mod (FM) matrix:** `FM In` makes the other oscillator phase-modulate this one (A<-B on oscillator A, B<-A on oscillator B); `Feedback` lets an oscillator modulate itself. The modulator is the other oscillator's output *before* its level knob, so you can set its Level to 0 and use it only as a modulator. Existing warp modes (FM/AM/Ring from other) are unchanged. FM and feedback run 2x oversampled.
- **Additive / spectral editor:** 64 harmonic bars for two spectra (A and B). Drag to paint, right-drag to erase. Buttons: Saw, Square, Tri, Odd, Even, Random, Clear, and **Grab**, which analyses the current frame of the oscillator's table (factory or imported) into the spectrum being edited, keeping its phases. **Build table** renders a 32-frame table: with *Morph A>B* on, amplitudes and phases are interpolated per harmonic from A to B (a true spectral morph); off keeps A throughout. The result goes into the chosen **User** slot, is selected on the oscillator, and is remembered between sessions like imported tables.
- **Import…** opens the wavetable importer (see v22).


## Texture oscillator (v25)
A third, noise-based sound source: press **Tex** in the SUB/NOISE panel. Types: **Pitched Noise** (noise resonating at the played note; Color = resonance), **Dust** (random clicks; Density = rate, Color = darker), **Tuned Crackle** (dust ringing at the note) and **Stepped Random** (pitch-locked random steps; Density = step rate, Color = smoothing). It is mixed into the Noise route, so the Filter panel's *Noise* switch decides whether it is filtered. It costs far less CPU than a third wavetable oscillator (no unison, no table lookups). Nine showcase presets in the new **Lab** bank (FM matrix, feedback, stepped / smooth morph, textures) bring the factory total to 372.


## Split keyboard instruments (v26)
On the **LAYER** page, the new *SPLIT KEYBOARD* panel lets each side of the split play a different instrument: **Lower zone plays** and **Upper zone plays** each choose **Main (A)** (the patch on the SYNTH page), **Layer B** (the patch loaded on the LAYER page - the LAYER switch does not have to be on) or **Blend** (follows the crossfade; plain Main when LAYER B is off, which is the previous behaviour and the default). Example: a pad patch in the lower zone with chords/progressions, a lead patch in the upper zone. The split point and lead octave stay on the SYNTH page; the SPLIT switch is available on both pages. Notes that play Layer B only do not render the main patch at all, so they cost one voice, not two. Both zones share the main patch's effects. These settings are session settings and are not stored in presets.


## Interface and usability pass (v27)
- **Status bar** (new, bottom of the window): hover any knob, slider, switch or menu to see its full name, its exact value and the gestures that work on it. With nothing under the pointer it lists the main shortcuts.
- **Type an exact value**: middle-click a knob or slider and enter a position in percent (whole numbers for stepped controls such as semitones). Double-click still resets, Shift+drag is fine, right-click is MIDI learn.
- **Find presets**: press `/` (or Ctrl+F), type part of a name or category (for example `pad`, `bass`, `lab`); the preset list narrows to the matches and the first one loads. Empty text clears the filter. PgUp / PgDn step through the (filtered) list.
- **Shortcuts**: F1 help window, F2 / F3 / F4 switch Synth / Drums / Layer pages, Esc = panic (all notes off).
- **Visual feedback**: switches and knob rings now light up under the pointer.


## Audit release (v28)
**Fixed**
- Switching Poly / Mono / Legato with keys held no longer leaves notes ringing.
- A repeated key press across a Split toggle no longer leaves a note hanging.
- Changing MIDI port or channel, or opening a dialog while holding a computer key, now releases the held notes.
- Looper: pressing Clear twice quickly no longer leaves the old overdub in the next take.
- Recorder: a full queue drops whole stereo frames, so channels can no longer swap.
- Imported wavetables survive an audio-device reconnect.
- Layer B release tails are no longer cut off by the next note while free voices remain.
- Preset / port names containing `|`, `_` or a backslash no longer shift menu entries; the wavetable list shows paths unescaped.
- Loading a preset file while a search filter is active shows it; Next no longer skips the first match.
- Help and Import windows are freed on close; unknown command-line options are rejected.

**Interface**
- The status bar shows the preset name, its position and an "edited" marker.
- Closing with unsaved sound changes asks first. Saving shows a confirmation.
- Tooltips on the toolbar; help window centred on screen; computer-keyboard octave shown in the status bar.
