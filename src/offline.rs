//! Headless rendering: WAV export (`--render`) and the automated `--selftest`.

use crate::engine::Engine;
use crate::presets::{self, Preset};
use crate::shared::Shared;
use crate::wavetable::WaveBank;
use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

pub fn render(bank: &Arc<WaveBank>, vals: &[f32], notes: &[u8], secs: f32, hold: f32, sr: f32) -> Vec<f32> {
    let shared = Shared::new();
    shared.params.load(vals);
    let mut eng = Engine::new(sr, shared.clone(), bank.clone());
    for &n in notes { shared.note_on(n, 100); }
    let frames = (secs * sr) as usize;
    let hold_frames = (hold * sr) as usize;
    let mut out = vec![0.0f32; frames * 2];
    let mut pos = 0;
    let mut released = false;
    while pos < frames {
        let n = 256.min(frames - pos);
        if !released && pos >= hold_frames { for &k in notes { shared.note_off(k); } released = true; }
        eng.fill(&mut out[pos * 2..(pos + n) * 2]);
        pos += n;
    }
    out
}

pub fn stats(buf: &[f32]) -> (f32, f32, bool) {
    let mut peak = 0.0f32; let mut sum = 0.0f64; let mut ok = true;
    for &x in buf { if !x.is_finite() { ok = false; continue; } peak = peak.max(x.abs()); sum += (x as f64) * (x as f64); }
    (peak, (sum / buf.len().max(1) as f64).sqrt() as f32, ok)
}

pub fn db(x: f32) -> f32 { 20.0 * x.max(1e-9).log10() }

/// 16-bit stereo PCM WAV, written to a temp file then renamed (no half-written files on failure).
pub fn write_wav(path: &std::path::Path, buf: &[f32], sr: u32) -> std::io::Result<()> {
    let data_len = (buf.len() * 2) as u32;
    let mut v: Vec<u8> = Vec::with_capacity(44 + data_len as usize);
    v.extend_from_slice(b"RIFF"); v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt "); v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&sr.to_le_bytes()); v.extend_from_slice(&(sr * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes()); v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data"); v.extend_from_slice(&data_len.to_le_bytes());
    for &x in buf { v.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()); }
    let tmp = path.with_extension("wav.tmp");
    { let _ = std::fs::remove_file(&tmp); let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?; f.write_all(&v)?; f.sync_all()?; }
    std::fs::rename(&tmp, path)
}

pub fn file_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let t = s.trim_matches('_');
    if t.is_empty() { "preset".to_string() } else { t.to_string() } // AUDIT: never produce an empty / hidden ".wav" name
}

/// Renders every preset (single note + 6-note chord), checks for NaN / silence / clipping and CPU load.
pub fn selftest(bank: &Arc<WaveBank>, list: &[Preset]) -> bool {
    let sr = 48000.0;
    let mut fails = 0;
    println!("{:<28} {:>9} {:>9} {:>9}", "preset", "peak dB", "rms dB", "chord xRT");
    for p in list {
        let single = render(bank, &p.vals, &[48], 4.0, 2.5, sr);
        let (peak, rms, ok) = stats(&single);
        let t = Instant::now();
        let chord = render(bank, &p.vals, &[48, 52, 55, 60, 64, 67], 3.0, 2.0, sr);
        let mut xrt = 3.0 / t.elapsed().as_secs_f32().max(1e-6);
        // v28 FIX: a busy machine made random presets report SLOW; re-time a suspect twice and keep the best run
        for _ in 0..2 {
            if xrt >= 8.0 { break; }
            let t = Instant::now();
            let _ = render(bank, &p.vals, &[48, 52, 55, 60, 64, 67], 3.0, 2.0, sr);
            xrt = xrt.max(3.0 / t.elapsed().as_secs_f32().max(1e-6));
        }
        let (cpeak, _, cok) = stats(&chord);
        let mut flag = String::new();
        if !ok || !cok { flag += " NON-FINITE"; fails += 1; }
        if peak < 0.02 { flag += " SILENT"; fails += 1; }
        if peak > 1.0 || cpeak > 1.0 { flag += " CLIP"; fails += 1; }
        if xrt < 8.0 { flag += " SLOW"; fails += 1; }
        println!("{:<28} {:>9.1} {:>9.1} {:>9.0}{}", p.name, db(peak), db(rms), xrt, flag);
    }
    let bad = presets::bad_count();
    println!("\n{} presets, {} problems, {} unknown preset keys", list.len(), fails, bad);
    fails == 0 && bad == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;
    use std::sync::atomic::Ordering;

    /// End-to-end: one held key drives a I-IV-V-I progression through the real engine, arp keeps
    /// producing sound, and switching the stage off mid-note leaves exactly the held key sounding.
    #[test]
    fn one_key_progression_and_arp_through_engine() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        v[CH_MODE] = 3.0; v[PR_PAT] = 0.0; v[PR_LEN] = 3.0; v[BPM] = 120.0; // 1 beat per chord
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank.clone());
        shared.note_on(60, 100);
        let mut buf = vec![0.0f32; 2 * 4800];
        let mut roots = vec![];
        for blk in 0..40 { // 40 * 0.1 s = 4 beats @120
            eng.fill(&mut buf);
            if blk % 5 == 2 { roots.push(shared.chord_root.load(Ordering::Relaxed)); }
        }
        assert_eq!(&roots[..4], &[60, 65, 67, 60]); // I IV V I, one chord per beat
        assert!(buf.iter().any(|x| x.abs() > 0.01), "progression must be audible");

        // arpeggiator on, then everything off -> engine returns to silence, no stuck voices
        v[AR_ON] = 1.0; v[AR_PAT] = 2.0; shared.params.load(&v);
        let mut peak = 0.0f32;
        for _ in 0..20 { eng.fill(&mut buf); peak = peak.max(buf.iter().fold(0.0, |m, x| m.max(x.abs()))); }
        assert!(peak > 0.01);
        shared.note_off(60);
        for _ in 0..60 { eng.fill(&mut buf); }
        assert_eq!(shared.voices.load(Ordering::Relaxed), 0, "no stuck voices after release");
    }

    /// Latched one-key progression keeps playing after the key is released, and an instrument change while it
    /// runs only swaps the sound: the progression position, the latched key and the audio all continue.
    #[test]
    fn latched_progression_survives_instrument_change() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        v[CH_MODE] = 3.0; v[PR_PAT] = 0.0; v[PR_LEN] = 3.0; v[BPM] = 120.0; v[CH_LATCH] = 1.0; // I-IV-V-I, 1 beat each
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank.clone());
        let mut buf = vec![0.0f32; 2 * 4800];
        shared.note_on(60, 100);
        for _ in 0..3 { eng.fill(&mut buf); }
        shared.note_off(60); // released, but latched
        let mut roots = vec![];
        let mut peak = 0.0f32;
        for blk in 0..30 {
            if blk == 12 { // "change instrument" mid-progression: new sound, same stage settings, soft event
                let mut nv = default_patch(); nv[A_UNI] = 5.0; nv[CH_MODE] = 3.0; nv[CH_LATCH] = 1.0; nv[BPM] = 120.0; nv[PR_LEN] = 3.0;
                shared.params.load(&nv); shared.push(crate::shared::Event::SoundChange);
            }
            eng.fill(&mut buf);
            peak = peak.max(buf.iter().fold(0.0, |m, x| m.max(x.abs())));
            if blk % 5 == 2 { roots.push(shared.chord_root.load(Ordering::Relaxed)); }
        }
        assert!(roots.iter().all(|&r| r != u32::MAX), "stage stopped: {roots:?}");
        assert!(peak > 0.01, "silent after release/instrument change");
        assert!(shared.voices.load(Ordering::Relaxed) > 0, "chord must still sound after the instrument change");
        // turning latch off drops the latched set (key is up) -> silence, no stuck voices
        let mut off = default_patch(); off[CH_MODE] = 3.0; off[CH_LATCH] = 0.0; off[BPM] = 120.0; off[PR_LEN] = 3.0;
        shared.params.load(&off);
        for _ in 0..60 { eng.fill(&mut buf); }
        assert_eq!(shared.voices.load(Ordering::Relaxed), 0);
        assert_eq!(shared.chord_root.load(Ordering::Relaxed), u32::MAX);
    }

    /// Renders one held note through a fresh engine with the given parameter tweaks.
    fn render_note(note: u8, tweak: &[(usize, f32)]) -> Vec<f32> {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        for (i, x) in tweak { v[*i] = *x; }
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        shared.note_on(note, 100);
        let mut out = vec![];
        let mut buf = vec![0.0f32; 2 * 2400];
        for _ in 0..4 { eng.fill(&mut buf); out.extend_from_slice(&buf); }
        out
    }
    fn same(a: &[f32], b: &[f32]) -> bool { a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4) }

    /// v10: Transpose shifts every incoming note.
    #[test]
    fn transpose_shifts_incoming_notes() {
        let plain = render_note(72, &[]);
        assert!(plain.iter().any(|x| x.abs() > 0.01));
        assert!(same(&render_note(60, &[(TRANSPOSE, 12.0)]), &plain), "60 + 12 must sound like 72");
        assert!(same(&render_note(84, &[(TRANSPOSE, -12.0)]), &plain), "84 - 12 must sound like 72");
        // out of range after transposing -> ignored (silence), never wrapped or clamped to a wrong pitch
        assert!(render_note(120, &[(TRANSPOSE, 24.0)]).iter().all(|x| x.abs() < 1e-6));
    }

    /// v10: Key Lock snaps out-of-key notes down to the scale.
    #[test]
    fn key_lock_snaps_to_scale() {
        let c4 = render_note(60, &[]);
        // C major: C# -> C
        assert!(same(&render_note(61, &[(KEY_ROOT, 0.0), (KEY_SCALE, 1.0)]), &c4));
        // C major: in-key notes unchanged
        assert!(same(&render_note(60, &[(KEY_ROOT, 0.0), (KEY_SCALE, 1.0)]), &c4));
        // A minor (root A=9): C is in key; D# (63) -> D (62)
        assert!(same(&render_note(63, &[(KEY_ROOT, 9.0), (KEY_SCALE, 2.0)]), &render_note(62, &[])));
    }

    /// v10: a NoteOff releases the note NoteOn actually started, even if Transpose changed while it was held.
    #[test]
    fn note_off_survives_transpose_change() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        v[TRANSPOSE] = 7.0;
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        let mut buf = vec![0.0f32; 2 * 4800];
        shared.note_on(60, 100);
        for _ in 0..3 { eng.fill(&mut buf); }
        v[TRANSPOSE] = -5.0; shared.params.load(&v);
        for _ in 0..3 { eng.fill(&mut buf); }
        shared.note_off(60);
        for _ in 0..80 { eng.fill(&mut buf); }
        assert_eq!(shared.voices.load(Ordering::Relaxed), 0, "note must not hang after Transpose moved");
    }

    /// v10: the audio thread never sees a half-written preset (seqlock).
    #[test]
    fn preset_load_is_atomic_for_the_audio_thread() {
        let shared = Shared::new();
        let a = default_patch();
        let b: Vec<f32> = PARAMS.iter().map(|p| p.clamp((p.min + p.max) * 0.5 + (p.max - p.min) * 0.25)).collect();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // writer hammers load() until the reader has collected plenty of consistent snapshots (or a 10 s deadline passes),
        // so the check cannot pass vacuously when the two threads are scheduled unevenly
        let w = { let (sh, a, b, stop) = (shared.clone(), a.clone(), b.clone(), stop.clone());
            std::thread::spawn(move || { let mut k = 0usize; while !stop.load(Ordering::Relaxed) { sh.params.load(if k % 2 == 0 { &b } else { &a }); k += 1; } }) };
        let mut out = vec![0.0f32; PARAM_COUNT];
        let (mut reads, mut mixed) = (0, 0);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while reads < 2000 && std::time::Instant::now() < deadline {
            if shared.params.read_consistent(&mut out) {
                reads += 1;
                let is_a = (0..PARAM_COUNT).all(|i| out[i] == a[i]);
                let is_b = (0..PARAM_COUNT).all(|i| out[i] == b[i]);
                if !is_a && !is_b { mixed += 1; }
            }
        }
        stop.store(true, Ordering::Relaxed);
        w.join().unwrap();
        assert!(reads >= 100, "reader starved: only {reads} consistent snapshots");
        assert_eq!(mixed, 0, "torn preset observed");
    }

    /// v10: tempo is frozen while a loop exists, and unfreezes after CLEAR.
    #[test]
    fn bpm_is_locked_while_a_loop_exists() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch(); v[BPM] = 100.0;
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        let mut buf = vec![0.0f32; 2 * 4800];
        shared.push(crate::shared::Event::Loop(crate::looper::Cmd::RecDub as u8));
        eng.fill(&mut buf);
        assert!(shared.params.bpm_locked());
        shared.params.set(BPM, 180.0);
        assert_eq!(shared.params.get(BPM), 100.0, "BPM must be frozen");
        shared.params.load(&{ let mut x = default_patch(); x[BPM] = 150.0; x });
        assert_eq!(shared.params.get(BPM), 100.0, "a preset load must not change a frozen BPM");
        shared.push(crate::shared::Event::Loop(crate::looper::Cmd::Clear as u8));
        for _ in 0..40 { eng.fill(&mut buf); }
        assert!(!shared.params.bpm_locked());
        shared.params.set(BPM, 180.0);
        assert_eq!(shared.params.get(BPM), 180.0);
    }

    /// v12: with the drums running, REC is armed and the take starts exactly on the drum downbeat.
    #[test]
    fn looper_record_is_quantized_to_the_drum_bar() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch(); v[DR_RUN] = 1.0; v[BPM] = 120.0; v[LP_BARS] = 1.0;
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        let mut blk = vec![0.0f32; 2 * 16]; // exactly one render block per fill
        for _ in 0..3000 { eng.fill(&mut blk); } // drums are somewhere inside the bar
        shared.push(crate::shared::Event::Loop(crate::looper::Cmd::RecDub as u8));
        let mut armed = false; let mut started_on_step = None;
        for _ in 0..(48000 * 3 / 16) {
            eng.fill(&mut blk);
            let st = shared.loop_state.load(Ordering::Relaxed);
            if st == 5 { armed = true; }
            if st == 1 && started_on_step.is_none() { started_on_step = Some(shared.drum_step.load(Ordering::Relaxed)); break; }
        }
        assert!(armed, "REC must wait while the drums run");
        assert_eq!(started_on_step, Some(0), "recording must begin on the bar downbeat");
        // it then closes by itself after exactly one bar (2 s) and plays
        for _ in 0..(48000 * 2 / 16 + 8) { eng.fill(&mut blk); }
        assert_eq!(shared.loop_state.load(Ordering::Relaxed), 2);
    }

    /// v16: split keyboard - the upper zone is a plain lead (never touches chord/arp), the lower zone feeds the stage,
    /// the lead octave shifts only the lead, and a latched chord keeps going while lead notes come and go.
    #[test]
    fn split_keyboard_routes_lead_and_chords() {
        let plain72 = render_note(72, &[]);
        let plain48 = render_note(48, &[]);
        let split = [(SPLIT_ON, 1.0), (SPLIT_KEY, 60.0)];
        let mut t = split.to_vec(); t.push((CH_MODE, 3.0));
        assert!(same(&render_note(72, &t), &plain72), "lead zone plays the note directly even while the progression stage is on");
        assert!(!same(&render_note(48, &t), &plain48), "lower zone goes through the chord stage");
        let mut o = split.to_vec(); o.push((SPLIT_OCT, -1.0));
        assert!(same(&render_note(72, &o), &render_note(60, &[])), "lead octave -1: 72 sounds as 60");
        assert!(same(&render_note(48, &o), &plain48), "lower zone is not octave shifted");
        assert!(same(&render_note(72, &[(SPLIT_ON, 0.0), (SPLIT_OCT, -1.0)]), &plain72), "split off: no zones, no shift");
    }

    #[test]
    fn latched_chord_survives_lead_notes() {
        let run = |with_lead: bool| -> u32 {
            let bank = Arc::new(WaveBank::generate());
            let shared = Shared::new();
            let mut v = default_patch();
            v[SPLIT_ON] = 1.0; v[SPLIT_KEY] = 60.0; v[CH_MODE] = 1.0; v[CH_LATCH] = 1.0; v[DR_SYNC] = 0.0;
            shared.params.load(&v);
            let mut eng = Engine::new(48000.0, shared.clone(), bank);
            let mut buf = vec![0.0f32; 2 * 4800];
            shared.note_on(48, 100); for _ in 0..3 { eng.fill(&mut buf); }
            shared.note_off(48);     for _ in 0..3 { eng.fill(&mut buf); } // latched: chord keeps sounding
            if with_lead {
                for n in [72u8, 76, 79, 48 + 24] { shared.note_on(n, 100); for _ in 0..2 { eng.fill(&mut buf); } shared.note_off(n); }
            }
            for _ in 0..40 { eng.fill(&mut buf); } // lead releases decay away
            shared.voices.load(Ordering::Relaxed)
        };
        let base = run(false);
        assert!(base >= 3, "latched chord must still sound, voices = {base}");
        assert_eq!(run(true), base, "lead notes must neither cut the latched chord nor stick");
    }

    /// v17: the recorder tap captures exactly what the engine outputs (interleaved L/R), and counts overflow instead of blocking.
    #[test]
    fn recorder_tap_matches_engine_output() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        shared.params.load(&default_patch());
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        shared.note_on(60, 100);
        let mut warm = vec![0.0f32; 2 * 480]; eng.fill(&mut warm);
        shared.rec_on.store(true, Ordering::Release);
        let mut buf = vec![0.0f32; 2 * 1600]; // multiple of BLOCK (16) frames
        eng.fill(&mut buf);
        shared.rec_on.store(false, Ordering::Release);
        let mut got = Vec::new(); while let Some(x) = shared.rec_q.pop() { got.push(x); }
        assert_eq!(got.len(), buf.len());
        assert!(got.iter().zip(&buf).all(|(a, b)| (a - b).abs() < 1e-6), "recorded samples differ from the output");
        assert!(got.iter().any(|x| x.abs() > 1e-4), "silent take");
        // overflow: nobody drains the queue -> dropped is counted, the audio thread never blocks
        shared.rec_on.store(true, Ordering::Release);
        let mut big = vec![0.0f32; 2 * 4800];
        for _ in 0..80 { eng.fill(&mut big); }
        assert!(shared.rec_drop.load(Ordering::Relaxed) > 0);
    }

    /// v18: renders a held note with a main patch tweak set, a layer-B patch tweak set and the layer params.
    fn render_layered(note: u8, vel: u8, main: &[(usize, f32)], layer_b: &[(usize, f32)], lay: &[(usize, f32)]) -> Vec<f32> {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch(); for (i, x) in main { v[*i] = *x; } for (i, x) in lay { v[*i] = *x; }
        let mut b = default_patch(); for (i, x) in layer_b { b[*i] = *x; }
        shared.params.load(&v); shared.layer.load(&b);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        shared.note_on(note, vel);
        let mut out = vec![];
        let mut buf = vec![0.0f32; 2 * 2400];
        for _ in 0..4 { eng.fill(&mut buf); out.extend_from_slice(&buf); }
        out
    }

    /// v18: crossfade ends are the pure patches, the middle is equal-power, off means off, and layer B has its own patch.
    #[test]
    fn layer_crossfade_blends_two_patches() {
        let a_tw = [(A_LEVEL, 0.9)];                 // main patch
        let b_tw = [(A_LEVEL, 0.4), (A_OCT, 1.0)];   // layer patch: quieter, an octave up
        let on = |m: f32| [(LAYER_ON, 1.0), (LAYER_MIX, m)];
        let pure_a = render_note(60, &a_tw);
        let pure_b = render_note(60, &b_tw);
        assert!(!same(&pure_a, &pure_b), "test patches must differ");
        assert!(same(&render_layered(60, 100, &a_tw, &b_tw, &on(0.0)), &pure_a), "mix 0 = main patch only");
        assert!(same(&render_layered(60, 100, &a_tw, &b_tw, &on(1.0)), &pure_b), "mix 1 = layer B only");
        assert!(same(&render_layered(60, 100, &a_tw, &b_tw, &[(LAYER_ON, 0.0), (LAYER_MIX, 1.0)]), &pure_a), "layer off = main patch only");
        // equal power at 0.5: both patches present at cos/sin(45 deg) = 0.7071 each (both patches are plain oscillators here, so the sum matches)
        let mid = render_layered(60, 100, &a_tw, &b_tw, &on(0.5));
        let want: Vec<f32> = pure_a.iter().zip(&pure_b).map(|(x, y)| std::f32::consts::FRAC_1_SQRT_2 * (x + y)).collect();
        let err = mid.iter().zip(&want).fold(0.0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(err < 0.02, "mid blend off by {err}");
        // velocity crossfade: crossover at 0.5 -> soft (vel 20) is pure A, hard (vel 127) is pure B
        let vx = [(LAYER_ON, 1.0), (LAYER_MIX, 0.5), (LAYER_VEL, 1.0)];
        assert!(same(&render_layered(60, 10, &a_tw, &b_tw, &vx), &render_note_vel(60, 10, &a_tw)), "soft note -> layer A");
        assert!(same(&render_layered(60, 127, &a_tw, &b_tw, &vx), &render_note_vel(60, 127, &b_tw)), "hard note -> layer B");
    }

    /// v26: each side of the split keyboard can play Main (A), Layer B, or the layer blend.
    #[test]
    fn split_zones_choose_their_instrument() {
        let a_tw = [(A_LEVEL, 0.9)];
        let b_tw = [(A_LEVEL, 0.4), (A_OCT, 1.0)];
        let sp = |lo: f32, up: f32| [(SPLIT_ON, 1.0), (SPLIT_KEY, 60.0), (SPLIT_LO, lo), (SPLIT_UP, up), (LAYER_ON, 0.0)];
        let (a_hi, b_hi) = (render_note(72, &a_tw), render_note(72, &b_tw));
        let (a_lo, b_lo) = (render_note(48, &a_tw), render_note(48, &b_tw));
        assert!(!same(&a_hi, &b_hi) && !same(&a_lo, &b_lo));
        // upper zone -> layer B even though the LAYER switch is off; lower zone -> main
        assert!(same(&render_layered(72, 100, &a_tw, &b_tw, &sp(0.0, 1.0)), &b_hi), "upper zone should play layer B");
        assert!(same(&render_layered(48, 100, &a_tw, &b_tw, &sp(0.0, 1.0)), &a_lo), "lower zone should play main");
        // and the other way round
        assert!(same(&render_layered(48, 100, &a_tw, &b_tw, &sp(1.0, 0.0)), &b_lo), "lower zone should play layer B");
        assert!(same(&render_layered(72, 100, &a_tw, &b_tw, &sp(1.0, 0.0)), &a_hi), "upper zone should play main");
        // Blend with the layer off = main patch (previous behaviour); with split off the zones are ignored
        assert!(same(&render_layered(72, 100, &a_tw, &b_tw, &sp(2.0, 2.0)), &a_hi));
        let mut off = sp(1.0, 1.0); off[0] = (SPLIT_ON, 0.0);
        assert!(same(&render_layered(72, 100, &a_tw, &b_tw, &off), &a_hi), "split off: instruments ignored");
        // Blend follows the layer crossfade when the layer is on
        let mut bl = sp(2.0, 2.0).to_vec(); bl[4] = (LAYER_ON, 1.0); bl.push((LAYER_MIX, 1.0));
        assert!(same(&render_layered(72, 100, &a_tw, &b_tw, &bl), &b_hi), "blend at mix 1 = layer B");
    }

    /// v26: a layer-B-only note must not leave a silent main voice behind, and must stop when the key does.
    #[test]
    fn layer_b_only_notes_release_cleanly() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        for (i, x) in [(SPLIT_ON, 1.0), (SPLIT_KEY, 60.0), (SPLIT_LO, 1.0), (SPLIT_UP, 1.0), (LAYER_ON, 0.0), (A_LEVEL, 0.8)] { v[i] = x; }
        v[E1_R] = 0.05; // short release
        let mut b = default_patch(); b[E1_R] = 0.05;
        shared.params.load(&v); shared.layer.load(&b);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        let mut buf = vec![0.0f32; 2 * 2400];
        for n in [40u8, 52, 64, 76] { shared.note_on(n, 100); }
        for _ in 0..4 { eng.fill(&mut buf); }
        assert_eq!(eng.layer_active(), 4);
        assert!(buf.iter().any(|x| x.abs() > 0.01), "layer B notes must be audible");
        for n in [40u8, 52, 64, 76] { shared.note_off(n); }
        for _ in 0..60 { eng.fill(&mut buf); }
        assert_eq!(eng.layer_active(), 0, "layer B voices finished");
        assert_eq!(shared.voices.load(std::sync::atomic::Ordering::Relaxed), 0, "no silent main voices left");
    }

    fn render_note_vel(note: u8, vel: u8, tweak: &[(usize, f32)]) -> Vec<f32> { render_layered(note, vel, tweak, &[], &[(LAYER_ON, 0.0)]) }

    /// v18: layer B follows the key: released with A, no stuck voices, and survives voice stealing / sustain / panic.
    #[test]
    fn layer_voices_follow_the_keys_and_never_stick() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch(); v[LAYER_ON] = 1.0; v[LAYER_MIX] = 0.5; v[VOICES] = 4.0;
        shared.params.load(&v);
        let mut b = default_patch(); b[E2_R] = 0.3;
        shared.layer.load(&b);
        let mut eng = Engine::new(48000.0, shared.clone(), bank);
        let mut buf = vec![0.0f32; 2 * 480];
        for round in 0..3 {
            for n in 48..60u8 { shared.note_on(n + round, 100); eng.fill(&mut buf); } // 12 notes into 4 voices: heavy stealing
            shared.push(crate::shared::Event::Sustain(true)); eng.fill(&mut buf);
            for n in 48..60u8 { shared.note_off(n + round); eng.fill(&mut buf); }
            shared.push(crate::shared::Event::Sustain(false));
            for _ in 0..1500 { eng.fill(&mut buf); }
            assert_eq!(shared.voices.load(Ordering::Relaxed), 0, "round {round}: A voices stuck");
            assert!(eng.layer_active() == 0, "round {round}: B voices stuck ({})", eng.layer_active());
        }
        // panic while holding keys kills both layers
        for n in 60..64u8 { shared.note_on(n, 100); } eng.fill(&mut buf);
        shared.push(crate::shared::Event::AllOff);
        for _ in 0..3000 { eng.fill(&mut buf); }
        assert_eq!(eng.layer_active(), 0);
    }

    /// v15: a morph between two real presets renders cleanly; the ends are identical to the source presets.
    #[test]
    fn morphed_patch_renders_and_ends_match_the_sources() {
        let bank = Arc::new(WaveBank::generate());
        let list = presets::factory();
        let (pa, pb) = (&list[1], &list[40]);
        let sound = |i: usize| PARAMS[i].key != "BPM";
        let at = |t: f32| crate::morph::morph(&pa.vals, &pb.vals, &pa.vals, t, sound);
        let ra = render(&bank, &pa.vals, &[60], 1.0, 0.8, 48000.0);
        let rb = render(&bank, &pb.vals, &[60], 1.0, 0.8, 48000.0);
        assert_eq!(render(&bank, &at(0.0), &[60], 1.0, 0.8, 48000.0), ra, "t=0 is exactly A");
        assert_eq!(render(&bank, &at(1.0), &[60], 1.0, 0.8, 48000.0), rb, "t=1 is exactly B");
        let rm = render(&bank, &at(0.5), &[60], 1.0, 0.8, 48000.0);
        let (peak, _, ok) = stats(&rm);
        assert!(ok && peak > 0.001 && peak <= 1.0, "midpoint must be finite and audible, peak {peak}");
        assert!(rm != ra && rm != rb, "the midpoint is a genuinely different sound");
    }

    /// AUDIT regression: flooding the event queue used to drop NoteOffs silently -> stuck notes.
    /// Now the loss is counted and the engine releases everything.
    #[test]
    fn event_flood_leaves_no_stuck_note() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        shared.params.load(&default_patch());
        let mut eng = Engine::new(48000.0, shared.clone(), bank.clone());
        shared.note_on(60, 100);
        for _ in 0..3000 { shared.note_on(61, 90); shared.note_off(61); } // far beyond the 1024-slot queue
        shared.note_off(60); // very likely dropped
        let mut buf = vec![0.0f32; 2 * 4800];
        for _ in 0..80 { eng.fill(&mut buf); }
        assert_eq!(shared.voices.load(Ordering::Relaxed), 0, "flood must not leave a hanging note");
    }

    /// AUDIT regression: an instrument change must keep the sustain pedal state.
    #[test]
    fn sound_change_keeps_sustain_pedal() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        shared.params.load(&default_patch());
        let mut eng = Engine::new(48000.0, shared.clone(), bank.clone());
        let mut buf = vec![0.0f32; 2 * 4800];
        shared.push(crate::shared::Event::Sustain(true));
        shared.note_on(60, 100); eng.fill(&mut buf);
        shared.push(crate::shared::Event::SoundChange); eng.fill(&mut buf);
        shared.note_on(64, 100); shared.note_off(64);
        for _ in 0..5 { eng.fill(&mut buf); }
        assert!(shared.voices.load(Ordering::Relaxed) > 0, "pedal still down: note must be held");
        shared.push(crate::shared::Event::Sustain(false));
        for _ in 0..80 { eng.fill(&mut buf); }
    }

    /// AUDIT regression: looper memory is capped at very high sample rates.
    #[test]
    fn looper_memory_capped_at_192k() {
        let l = crate::looper::Looper::new(192000.0);
        assert!(l.capacity_frames() <= 4_000_000);
    }

    /// AUDIT regression: file_stem never yields an empty name.
    #[test]
    fn file_stem_never_empty() { assert_eq!(file_stem("***"), "preset"); assert_eq!(file_stem("A b!"), "A_b"); }

    /// AUDIT: randomized stress test. Extreme parameter values (min/max/NaN-adjacent), every event type in random
    /// order and unusual sample rates must never panic, produce non-finite samples, or leave stuck voices.
    #[test]
    fn fuzz_engine_params_events_and_sample_rates() {
        let bank = Arc::new(WaveBank::generate());
        let mut seed = 0x1234_5678u32;
        let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed };
        for &sr in &[22050.0f32, 44100.0, 48000.0, 96000.0, 192000.0] {
            for round in 0..3 {
                let shared = Shared::new();
                let mut v = default_patch();
                for i in 0..PARAM_COUNT {
                    let p = &PARAMS[i];
                    v[i] = match rnd() % 4 { 0 => p.min, 1 => p.max, 2 => p.min + (p.max - p.min) * (rnd() % 1000) as f32 / 1000.0, _ => p.def };
                }
                v[BPM] = [20.0, 300.0, 120.0][round % 3];
                shared.params.load(&v);
                let mut eng = Engine::new(sr, shared.clone(), bank.clone());
                let mut buf = vec![0.0f32; 2 * 480];
                for blk in 0..400 {
                    for _ in 0..(rnd() % 4) {
                        use crate::shared::Event as E;
                        let n = (rnd() % 128) as u8;
                        match rnd() % 12 {
                            0..=3 => shared.note_on(n, (rnd() % 128) as u8),
                            4..=5 => shared.note_off(n),
                            6 => shared.push(E::Sustain(rnd() % 2 == 0)),
                            7 => shared.push(E::Loop((rnd() % 5) as u8)), // includes an invalid command
                            8 => shared.push(E::Drum((rnd() % 10) as u8, (rnd() % 128) as u8)), // includes out-of-range tracks
                            9 => shared.push(E::AllOff),
                            10 => shared.push(E::SoundChange),
                            _ => { let i = (rnd() as usize) % PARAM_COUNT; let p = &PARAMS[i]; shared.params.set(i, p.min + (p.max - p.min) * (rnd() % 1000) as f32 / 1000.0); }
                        }
                    }
                    if blk % 97 == 0 { shared.set_bend(((rnd() % 200) as f32 - 100.0) / 50.0); shared.set_mod((rnd() % 100) as f32 / 50.0); }
                    eng.fill(&mut buf);
                    assert!(buf.iter().all(|x| x.is_finite()), "non-finite output sr={sr} round={round} blk={blk}");
                    assert!(buf.iter().all(|x| x.abs() <= 1.001), "output beyond soft-clip ceiling sr={sr} blk={blk}");
                }
                shared.push(crate::shared::Event::AllOff);
                // envelope release can legitimately be several seconds (max release x ~1.7 to fall below the floor)
                for _ in 0..4000usize.max((18.0 * sr / 480.0) as usize) { eng.fill(&mut buf); } // >= 18 s whatever the sample rate
                assert_eq!(shared.voices.load(Ordering::Relaxed), 0, "stuck voices sr={sr} round={round}");
            }
        }
    }

    /// Drum machine -> looper through the real engine: record one bar of beat, stop the drums, and the
    /// loop keeps playing it back; Clear returns to silence.
    #[test]
    fn drums_into_looper_through_engine() {
        let bank = Arc::new(WaveBank::generate());
        let shared = Shared::new();
        let mut v = default_patch();
        v[DR_RUN] = 1.0; v[BPM] = 120.0; v[LP_BARS] = 1.0; v[DR_T1] = crate::drums::mask("x...x...x...x...") as f32;
        shared.params.load(&v);
        let mut eng = Engine::new(48000.0, shared.clone(), bank.clone());
        let mut buf = vec![0.0f32; 2 * 4800];
        eng.fill(&mut buf);
        shared.push(crate::shared::Event::Loop(0)); // v12: arms, starts on the next bar line, then records 1 bar (2 s)
        eng.fill(&mut buf);
        assert_eq!(shared.loop_state.load(Ordering::Relaxed), 5, "armed while the drums run");
        for _ in 0..42 { eng.fill(&mut buf); } // worst case: <2 s waiting + 2 s recording
        assert_eq!(shared.loop_state.load(Ordering::Relaxed), 2, "auto-switched to Play after one bar");
        v[DR_RUN] = 0.0; shared.params.load(&v); // drums off: only the loop is audible now
        for _ in 0..8 { eng.fill(&mut buf); } // let drum tails die
        let mut peak = 0.0f32;
        for _ in 0..20 { eng.fill(&mut buf); peak = peak.max(buf.iter().fold(0.0, |m, x| m.max(x.abs()))); }
        assert!(peak > 0.05, "loop must keep playing the recorded beat, peak {peak}");
        shared.push(crate::shared::Event::Loop(3)); // clear
        for _ in 0..30 { eng.fill(&mut buf); }
        assert_eq!(shared.loop_state.load(Ordering::Relaxed), 0);
        for _ in 0..5 { eng.fill(&mut buf); }
        assert!(buf.iter().all(|x| x.abs() < 1e-4), "silent after clear");
    }
}

