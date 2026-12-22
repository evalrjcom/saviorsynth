# saviorsynth_v28 - audit report

## 1. Audit summary
| Severity | Area | Problem in v27 | Fix (search the source for `v28`) |
|---|---|---|---|
| High | engine.rs | Poly -> Mono/Legato with keys held left voices ringing | release and re-trigger on mode change |
| High | engine.rs | Imported wavetables lost after audio-device reconnect | new engine adopts the slots |
| High | looper.rs | Clear pressed twice left the old overdub in the next take | clear counters only grow |
| Medium | engine.rs | Repeated NoteOn across a Split toggle left a stuck note | release on note or zone change |
| Medium | engine.rs | Recorder could swap L/R after a queue overflow | whole frames only |
| Medium | ui.rs | Stuck notes after MIDI port/channel change or a dialog | all-notes-off / release held keys |
| Medium | ui.rs | `|`, `_`, `\` in names shifted menu entries (wrong preset) | escaping |
| Low | engine.rs | Layer B release tail cut by the next note | voice allocation |
| Low | ui.rs | Search filter hid a loaded file; Next skipped first match; stale status text; leaked dialog windows; alert shown while state borrowed; escaped paths in the import list | fixed |
| Low | wavimport.rs | Remembered path pointing at a FIFO/device could freeze start-up | regular files only |
| Low | main.rs, offline.rs | Unknown options ignored; false SLOW results in selftest | reject; re-time |

## Verification
- 99 tests pass (1 ignored). Six of the new tests were run against the old behaviour and failed there.
- Selftest: 372 presets, 0 problems. Clippy: no errors; style warnings remain.
- Not covered by a test: recorder is tested at function level; dialog key release, MIDI port change, quit confirmation.
- Not tested: real audio or MIDI hardware; the Windows executable was built but not run.
- Read less closely: parts of ui.rs (drum/layer page layout), preset banks, params generator, test harnesses.

## Known and not fixed
- Delay and reverb keep their old tail when switched off and on again.
- Folder import and start-up table loading run on the UI thread.
- Filter drive still aliases at very high cutoff.
- Mono mode with Split shares one voice between both zones.

## 2. Efficiency / effectiveness suggestions (in order)
1. Load wavetables on a worker thread (removes UI freezes).
2. SIMD the unison oscillator loop (largest CPU cost).
3. Skip filter and texture setup for idle voices; cache per-block coefficients when unchanged.
4. Add CI: test, clippy, selftest, both builds.
5. Split ui.rs (2,000+ lines) into pages and widgets.

## 3. Feature ideas
- Drawable multi-segment envelopes/LFOs with drag-and-drop modulation.
- Favourites, tags and ratings in a proper preset browser.
- Reorderable FX rack with EQ and compressor.
- MPE, microtuning, MIDI clock sync.
- MIDI file export of the chord/arp performance (to feed nu-digi-orch).
- CLAP / VST3 plugin build.

## Next UI steps
Resizable and high-DPI window, larger small text, dimmed panels when a module is off, colour themes.
