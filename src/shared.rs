//! State shared between the UI / MIDI threads and the real-time audio thread.
//! Everything here is lock-free: atomics and a bounded MPMC queue that never allocates after creation.

use crate::params::{ParamStore, PARAMS, PARAM_COUNT};
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    NoteOn(u8, u8),
    NoteOff(u8),
    AllOff,
    SoundChange,   // instrument changed while the chord/arp stage is running: re-trigger, keep keys + timing
    Sustain(bool),
    Loop(u8),      // looper command (see looper::Cmd)
    Drum(u8, u8),  // audition a drum voice (track, velocity)
}

pub const SCOPE_LEN: usize = 1024;

pub struct Shared {
    pub params: ParamStore,
    pub layer: ParamStore,    // v18: the second synth layer's patch (only its sound parameters are used)
    pub events: ArrayQueue<Event>,
    pub bend: AtomicU32,      // f32 -1..1
    pub modwheel: AtomicU32,  // f32 0..1
    pub peak_l: AtomicU32,
    pub peak_r: AtomicU32,
    pub voices: AtomicU32,
    pub scope: Vec<AtomicU32>,
    pub scope_pos: AtomicUsize,
    pub sample_rate: AtomicU32,
    pub chord_root: AtomicU32, // MIDI note of the sounding chord root, or u32::MAX when none
    pub chord_mask: AtomicU32, // bit d set = chord contains root+d semitones
    pub loop_state: AtomicU32, // looper::LState as u32
    pub loop_pos: AtomicU32,   // f32 0..1 position/progress
    pub drum_step: AtomicU32,  // current drum step 0..15, or u32::MAX when stopped
    pub dropped: AtomicU32,    // AUDIT: events lost to a full queue since the engine last looked (a lost NoteOff = stuck note)
    pub audio_err: AtomicU32,  // AUDIT: set by the audio stream error callback (device unplugged / stream died)
    // ---- v13 MIDI control
    pub cc_map: Vec<AtomicU32>, // 128 entries: parameter index driven by that CC, or u32::MAX
    pub learn: AtomicU32,       // parameter waiting for the next CC (MIDI learn), or u32::MAX
    pub midi_chan: AtomicU32,   // 0 = omni, 1..16 = only that channel
    pub midi_pc: AtomicU32,     // program change waiting for the UI (preset index), or u32::MAX
    pub ui_dirty: AtomicU32,    // MIDI moved parameters: the UI must redraw its widgets
    pub map_dirty: AtomicU32,   // the CC map changed: the UI saves it
    // ---- v17 WAV recorder: audio thread pushes interleaved L/R, the writer thread drains
    pub rec_q: ArrayQueue<f32>,
    pub rec_on: std::sync::atomic::AtomicBool,
    pub rec_drop: AtomicU32,    // samples lost to a full queue during the take
    // ---- v22 user wavetables: UI -> audio hand-over (Arc swap), old tables come back so the audio thread never frees memory
    pub wt_in: ArrayQueue<(usize, std::sync::Arc<crate::wavetable::UserTable>)>,
    pub wt_out: ArrayQueue<std::sync::Arc<crate::wavetable::UserTable>>,
    pub user_tabs: std::sync::Mutex<Vec<Option<std::sync::Arc<crate::wavetable::UserTable>>>>, // UI-side view (previews, names)
}

/// CCs that keep their fixed meaning (bank select, mod wheel, sustain, channel-mode messages).
pub fn cc_reserved(cc: u8) -> bool { matches!(cc, 0 | 1 | 32 | 64) || cc >= 120 }

impl Shared {
    pub fn new() -> Arc<Shared> {
        Arc::new(Shared {
            params: ParamStore::new(),
            layer: ParamStore::new(),
            events: ArrayQueue::new(1024),
            bend: AtomicU32::new(0f32.to_bits()),
            modwheel: AtomicU32::new(0f32.to_bits()),
            peak_l: AtomicU32::new(0),
            peak_r: AtomicU32::new(0),
            voices: AtomicU32::new(0),
            scope: (0..SCOPE_LEN).map(|_| AtomicU32::new(0)).collect(),
            scope_pos: AtomicUsize::new(0),
            sample_rate: AtomicU32::new(48000),
            chord_root: AtomicU32::new(u32::MAX),
            chord_mask: AtomicU32::new(0),
            loop_state: AtomicU32::new(0),
            loop_pos: AtomicU32::new(0),
            drum_step: AtomicU32::new(u32::MAX),
            dropped: AtomicU32::new(0),
            audio_err: AtomicU32::new(0),
            cc_map: (0..128).map(|_| AtomicU32::new(u32::MAX)).collect(),
            learn: AtomicU32::new(u32::MAX),
            midi_chan: AtomicU32::new(0),
            midi_pc: AtomicU32::new(u32::MAX),
            ui_dirty: AtomicU32::new(0),
            map_dirty: AtomicU32::new(0),
            rec_q: ArrayQueue::new(1 << 19),
            rec_on: std::sync::atomic::AtomicBool::new(false),
            rec_drop: AtomicU32::new(0),
            wt_in: ArrayQueue::new(64),
            wt_out: ArrayQueue::new(64),
            user_tabs: std::sync::Mutex::new(vec![None; crate::wavetable::N_USER]),
        })
    }
    /// v22: installs a user wavetable into slot `slot` (0-based). Returns false if the hand-over queue is full.
    pub fn install_table(&self, slot: usize, t: std::sync::Arc<crate::wavetable::UserTable>) -> bool {
        if slot >= crate::wavetable::N_USER { return false; }
        if self.wt_in.push((slot, t.clone())).is_err() { return false; }
        if let Ok(mut g) = self.user_tabs.lock() { g[slot] = Some(t); }
        // free whatever the audio thread has retired (UI-side drop)
        while self.wt_out.pop().is_some() {}
        true
    }
    pub fn user_table(&self, slot: usize) -> Option<std::sync::Arc<crate::wavetable::UserTable>> {
        self.user_tabs.lock().ok().and_then(|g| g.get(slot).cloned().flatten())
    }
    /// Never blocks. AUDIT: if the queue is full (flood) the loss is now *recorded*, so the engine can release
    /// everything instead of leaving a note hanging because its NoteOff was silently dropped.
    pub fn push(&self, e: Event) { if self.events.push(e).is_err() { self.dropped.fetch_add(1, Ordering::Relaxed); } }
    /// v13: a MIDI control change. If a parameter is waiting in learn mode the CC gets bound to it; mapped CCs move
    /// their parameter (0..127 -> the parameter's own range / curve). Lock-free, allocation-free.
    pub fn cc(&self, cc: u8, val: u8) {
        let cc = (cc & 0x7F) as usize;
        if cc_reserved(cc as u8) { return; }
        let l = self.learn.load(Ordering::Relaxed);
        if (l as usize) < PARAM_COUNT {
            for e in &self.cc_map { if e.load(Ordering::Relaxed) == l { e.store(u32::MAX, Ordering::Relaxed); } } // one CC per parameter
            self.cc_map[cc].store(l, Ordering::Relaxed);
            self.learn.store(u32::MAX, Ordering::Relaxed);
            self.map_dirty.store(1, Ordering::Relaxed);
        }
        let t = self.cc_map[cc].load(Ordering::Relaxed) as usize;
        if t < PARAM_COUNT {
            self.params.set(t, PARAMS[t].from_norm((val & 0x7F) as f32 / 127.0));
            self.ui_dirty.store(1, Ordering::Relaxed);
        }
    }
    /// Remove every CC bound to parameter `p`.
    pub fn unmap_param(&self, p: usize) {
        for e in &self.cc_map { if e.load(Ordering::Relaxed) == p as u32 { e.store(u32::MAX, Ordering::Relaxed); self.map_dirty.store(1, Ordering::Relaxed); } }
    }
    /// The CC number bound to parameter `p`, if any.
    pub fn cc_of(&self, p: usize) -> Option<usize> { self.cc_map.iter().position(|e| e.load(Ordering::Relaxed) == p as u32) }
    pub fn note_on(&self, n: u8, v: u8) { if n < 128 { self.push(Event::NoteOn(n, v.clamp(1, 127))); } }
    pub fn note_off(&self, n: u8) { if n < 128 { self.push(Event::NoteOff(n)); } }
    pub fn set_bend(&self, v: f32) { self.bend.store(v.clamp(-1.0, 1.0).to_bits(), Ordering::Relaxed); }
    pub fn set_mod(&self, v: f32) { self.modwheel.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed); }
    pub fn get_bend(&self) -> f32 { f32::from_bits(self.bend.load(Ordering::Relaxed)) }
    pub fn get_mod(&self) -> f32 { f32::from_bits(self.modwheel.load(Ordering::Relaxed)) }
    pub fn get_peaks(&self) -> (f32, f32) {
        (f32::from_bits(self.peak_l.load(Ordering::Relaxed)), f32::from_bits(self.peak_r.load(Ordering::Relaxed)))
    }
}
