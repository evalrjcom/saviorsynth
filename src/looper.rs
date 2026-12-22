//! Audio looper: records the live output (synth + drums) for a fixed number of bars (tempo-derived) or
//! free length, then loops it with unlimited overdub passes and a one-level overdub undo.
//!
//! Real-time rules: both layers are allocated once in `new`, nothing allocates afterwards, and the
//! (potentially multi-megabyte) clears for Clear / Undo are spread over many render blocks instead of
//! one big memset, so a button press can never cause an audio dropout.

pub const MAX_SECS: usize = 32;
/// AUDIT: hard memory cap (2 layers x stereo x f32 = 64 MB); at 192 kHz the maximum loop shortens to ~20 s instead of ~98 MB.
const MAX_FRAMES: usize = 4_000_000;
const FADE: usize = 128; // frames of click-free fade at the loop seam
const CLEAR_CHUNK: usize = 8192; // frames cleared per block

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LState { Empty = 0, Rec = 1, Play = 2, Dub = 3, Stop = 4, /** v12: REC pressed, waiting for the next drum bar */ Armed = 5 }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd { RecDub = 0, PlayStop = 1, Undo = 2, Clear = 3 }
impl Cmd { pub fn from_u8(x: u8) -> Option<Cmd> { match x { 0 => Some(Cmd::RecDub), 1 => Some(Cmd::PlayStop), 2 => Some(Cmd::Undo), 3 => Some(Cmd::Clear), _ => None } } }

const BARS: [usize; 5] = [0, 1, 2, 4, 8]; // index 0 = free length

pub struct Looper {
    a: Vec<f32>, b: Vec<f32>, // base take / overdub layer (interleaved stereo)
    cap: usize, len: usize, pos: usize, target: usize,
    pub state: LState,
    stop_pending: bool, // v12: free-length take closes at the next drum bar
    clr_a: usize, clr_b: usize, // frames still to clear (counting down)
}

impl Looper {
    #[cfg(test)]
    pub fn capacity_frames(&self) -> usize { self.cap }
    pub fn new(sr: f32) -> Looper {
        let cap = ((sr.max(8000.0) as usize) * MAX_SECS).min(MAX_FRAMES);
        Looper { a: vec![0.0; cap * 2], b: vec![0.0; cap * 2], cap, len: 0, pos: 0, target: 0, state: LState::Empty, stop_pending: false, clr_a: 0, clr_b: 0 }
    }
    /// Value published to the UI (Rec that closes at the next bar is shown as 6).
    pub fn ui_state(&self) -> u32 { if self.state == LState::Rec && self.stop_pending { 6 } else { self.state as u32 } }
    fn start_rec(&mut self) { self.pos = 0; self.len = 0; self.stop_pending = false; self.state = LState::Rec; }
    /// v12: called at the first sample of every render block in which the drum machine starts a new bar
    /// (and every block while the drums are stopped, so nothing can wait forever for a bar that never comes).
    pub fn on_bar(&mut self) {
        match self.state {
            LState::Armed => self.start_rec(),
            LState::Rec if self.stop_pending => self.finish_rec(),
            _ => {}
        }
    }
    fn clearing(&self) -> bool { self.clr_a > 0 || self.clr_b > 0 }
    pub fn progress(&self) -> f32 {
        match self.state {
            LState::Rec => if self.target > 0 { self.pos as f32 / self.target as f32 } else { (self.pos as f32 / self.cap as f32).min(1.0) },
            LState::Play | LState::Dub | LState::Stop => if self.len > 0 { self.pos as f32 / self.len as f32 } else { 0.0 },
            _ => 0.0,
        }
    }
    #[allow(dead_code)]
    pub fn len_frames(&self) -> usize { self.len }
    #[allow(dead_code)]
    pub fn is_clearing(&self) -> bool { self.clearing() }

    fn finish_rec(&mut self) {
        self.stop_pending = false;
        let n = self.pos;
        if n < 256 { self.state = LState::Empty; self.pos = 0; self.clr_a = self.clr_a.max(n); return; }
        // fade the seam so the loop point never clicks
        let f = FADE.min(n / 2);
        for i in 0..f {
            let g = i as f32 / f as f32;
            for c in 0..2 { self.a[i * 2 + c] *= g; self.a[(n - 1 - i) * 2 + c] *= g; }
        }
        self.len = n; self.pos = 0; self.state = LState::Play;
    }

    /// `drums_run`: the drum machine is running, so recording is quantized to its bars (v12).
    pub fn command(&mut self, c: Cmd, bars_idx: usize, bpm: f32, sr: f32, drums_run: bool) {
        match c {
            Cmd::RecDub => match self.state {
                LState::Empty => if !self.clearing() {
                    let bars = BARS[bars_idx.min(4)];
                    self.target = if bars > 0 { ((bars as f32) * 4.0 * 60.0 / bpm.clamp(20.0, 300.0) * sr) as usize } else { 0 };
                    self.target = if self.target == 0 { 0 } else { self.target.min(self.cap) };
                    if drums_run { self.state = LState::Armed; } else { self.start_rec(); } // v12: wait for the drum downbeat
                },
                LState::Armed => self.state = LState::Empty, // pressing REC again cancels
                // v12: a free-length take (drums running) closes at the next bar so the loop is a whole number of bars
                LState::Rec => if drums_run && self.target == 0 && !self.stop_pending { self.stop_pending = true; } else { self.finish_rec() },
                LState::Play => if self.clr_b == 0 { self.state = LState::Dub },
                LState::Dub => self.state = LState::Play,
                LState::Stop => if self.clr_b == 0 && self.len > 0 { self.pos = 0; self.state = LState::Dub },
            },
            Cmd::PlayStop => match self.state {
                LState::Play | LState::Dub => self.state = LState::Stop,
                LState::Stop => if self.len > 0 { self.pos = 0; self.state = LState::Play },
                LState::Rec => { self.finish_rec(); }
                LState::Empty => {}
                LState::Armed => self.state = LState::Empty,
            },
            Cmd::Undo => if matches!(self.state, LState::Play | LState::Dub | LState::Stop) {
                self.clr_b = self.clr_b.max(self.len); // overdub layer is muted until the progressive clear finishes
                if self.state == LState::Dub { self.state = LState::Play; }
            },
            Cmd::Clear => {
                let used = self.len.max(if self.state == LState::Rec { self.pos } else { 0 });
                // v28 FIX: a second Clear while the first was still running reset the counters to 0 (len is already 0),
                // abandoning the wipe - the old overdub then played back underneath the next take.
                self.clr_a = self.clr_a.max(used); self.clr_b = self.clr_b.max(self.len);
                self.state = LState::Empty; self.len = 0; self.pos = 0; self.target = 0; self.stop_pending = false;
            }
        }
    }

    /// Call once per render block: advances the background clears.
    pub fn background(&mut self) {
        if self.clr_a > 0 { let n = self.clr_a.min(CLEAR_CHUNK); let lo = self.clr_a - n; self.a[lo * 2..self.clr_a * 2].fill(0.0); self.clr_a = lo; }
        if self.clr_b > 0 { let n = self.clr_b.min(CLEAR_CHUNK); let lo = self.clr_b - n; self.b[lo * 2..self.clr_b * 2].fill(0.0); self.clr_b = lo; }
    }

    /// Process one stereo frame. `l`/`r` = live signal (what gets recorded). Returns the loop playback.
    #[inline] pub fn process(&mut self, l: f32, r: f32, vol: f32) -> (f32, f32) {
        match self.state {
            LState::Empty | LState::Stop | LState::Armed => (0.0, 0.0),
            LState::Rec => {
                let i = self.pos * 2;
                self.a[i] = l; self.a[i + 1] = r;
                self.pos += 1;
                let limit = if self.target > 0 { self.target } else { self.cap };
                if self.pos >= limit { self.finish_rec(); }
                (0.0, 0.0)
            }
            LState::Play | LState::Dub => {
                let i = self.pos * 2;
                let muted = self.clr_b > 0;
                let (bl, br) = if muted { (0.0, 0.0) } else { (self.b[i], self.b[i + 1]) };
                let out = ((self.a[i] + bl) * vol, (self.a[i + 1] + br) * vol);
                if self.state == LState::Dub && !muted {
                    self.b[i] = (self.b[i] + l).clamp(-2.0, 2.0); self.b[i + 1] = (self.b[i + 1] + r).clamp(-2.0, 2.0);
                }
                self.pos += 1; if self.pos >= self.len { self.pos = 0; }
                out
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SR: f32 = 8000.0;

    fn run(lp: &mut Looper, frames: usize, f: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..frames).map(|n| { if n % 16 == 0 { lp.background(); } lp.process(f(n), f(n), 1.0).0 }).collect()
    }

    #[test]
    fn records_exact_bars_then_loops_seamlessly() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false); // 1 bar @120 = 2 s
        assert_eq!(lp.state, LState::Rec);
        run(&mut lp, 16000, |n| (n as f32 * 0.05).sin());
        assert_eq!(lp.state, LState::Play);
        assert_eq!(lp.len_frames(), 16000);
        // loop plays back the recording (after the seam fade)
        let out = run(&mut lp, 16000, |_| 0.0);
        for n in [500usize, 4000, 9000, 15000] { assert!((out[n] - (n as f32 * 0.05).sin()).abs() < 1e-5, "frame {n}"); }
        assert!(out[0].abs() < 1e-6 && out[15999].abs() < 0.2, "seam fade");
        // second lap identical
        let out2 = run(&mut lp, 16000, |_| 0.0);
        assert_eq!(out[7777], out2[7777]);
    }

    #[test]
    fn overdub_adds_and_undo_removes_without_blocking() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false);
        run(&mut lp, 16000, |_| 0.25);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false); // -> Dub
        assert_eq!(lp.state, LState::Dub);
        run(&mut lp, 16000, |_| 0.25); // one full pass of overdub
        lp.command(Cmd::RecDub, 1, 120.0, SR, false); // -> Play
        let out = run(&mut lp, 16000, |_| 0.0);
        assert!((out[8000] - 0.5).abs() < 1e-5, "overdub summed: {}", out[8000]);
        lp.command(Cmd::Undo, 1, 120.0, SR, false);
        let out = run(&mut lp, 16000, |_| 0.0);
        assert!((out[8000] - 0.25).abs() < 1e-5, "undo removed overdub: {}", out[8000]);
        // clear -> empty, silent, and a fresh recording is not polluted by old data
        lp.command(Cmd::Clear, 1, 120.0, SR, false);
        assert_eq!(lp.state, LState::Empty);
        run(&mut lp, 4000, |_| 0.0);
        assert!(!lp.is_clearing());
        lp.command(Cmd::RecDub, 1, 120.0, SR, false);
        run(&mut lp, 16000, |_| 0.1);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false); lp.command(Cmd::RecDub, 1, 120.0, SR, false); // Dub then Play, silent pass
        let out = run(&mut lp, 16000, |_| 0.0);
        assert!((out[8000] - 0.1).abs() < 1e-5, "fresh take only: {}", out[8000]);
    }

    #[test]
    fn pressing_clear_twice_still_wipes_the_overdub_layer() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false);
        run(&mut lp, 16000, |_| 0.25);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false);
        run(&mut lp, 16000, |_| 0.25);
        lp.command(Cmd::Clear, 1, 120.0, SR, false);
        lp.command(Cmd::Clear, 1, 120.0, SR, false);
        run(&mut lp, 4000, |_| 0.0);
        lp.command(Cmd::RecDub, 1, 120.0, SR, false);
        run(&mut lp, 16000, |_| 0.1);
        let out = run(&mut lp, 16000, |_| 0.0);
        assert!((out[8000] - 0.1).abs() < 1e-5, "stale overdub: {}", out[8000]);
    }

    #[test]
    fn free_length_and_stop_start() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 0, 120.0, SR, false); // free
        run(&mut lp, 5000, |_| 0.3);
        lp.command(Cmd::RecDub, 0, 120.0, SR, false); // finish
        assert_eq!((lp.state, lp.len_frames()), (LState::Play, 5000));
        lp.command(Cmd::PlayStop, 0, 120.0, SR, false);
        assert_eq!(lp.state, LState::Stop);
        assert!(run(&mut lp, 100, |_| 0.0).iter().all(|&x| x == 0.0));
        lp.command(Cmd::PlayStop, 0, 120.0, SR, false);
        assert_eq!(lp.state, LState::Play);
        // too-short takes are discarded instead of creating a broken loop
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 0, 120.0, SR, false); run(&mut lp, 10, |_| 0.3); lp.command(Cmd::RecDub, 0, 120.0, SR, false);
        assert_eq!(lp.state, LState::Empty);
    }

    #[test]
    fn armed_start_waits_for_the_bar_and_can_be_cancelled() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 1, 120.0, SR, true);
        assert_eq!(lp.state, LState::Armed);
        let out = run(&mut lp, 1000, |_| 0.5);           // nothing is recorded or played while armed
        assert!(out.iter().all(|&x| x == 0.0));
        lp.command(Cmd::RecDub, 1, 120.0, SR, true);     // cancel
        assert_eq!(lp.state, LState::Empty);
        lp.command(Cmd::RecDub, 1, 120.0, SR, true);
        lp.on_bar();
        assert_eq!(lp.state, LState::Rec);
        run(&mut lp, 16000, |_| 0.5);
        assert_eq!((lp.state, lp.len_frames()), (LState::Play, 16000));
    }

    #[test]
    fn free_take_closes_on_the_next_bar() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 0, 120.0, SR, true);
        lp.on_bar();
        run(&mut lp, 9000, |_| 0.3);
        lp.command(Cmd::RecDub, 0, 120.0, SR, true);     // request the end
        assert_eq!((lp.state, lp.ui_state()), (LState::Rec, 6));
        run(&mut lp, 7000, |_| 0.3);                      // keeps recording until the bar
        lp.on_bar();
        assert_eq!((lp.state, lp.len_frames()), (LState::Play, 16000));
    }

    #[test]
    fn stopping_the_drums_never_leaves_the_looper_waiting() {
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 2, 120.0, SR, true);
        lp.on_bar();                                      // (engine calls on_bar every block while drums are stopped)
        assert_eq!(lp.state, LState::Rec);
        let mut lp = Looper::new(SR);
        lp.command(Cmd::RecDub, 0, 120.0, SR, true); lp.on_bar();
        run(&mut lp, 5000, |_| 0.3);
        lp.command(Cmd::RecDub, 0, 120.0, SR, true);
        lp.on_bar();
        assert_eq!(lp.state, LState::Play);
        // Clear while armed / pending resets everything
        lp.command(Cmd::Clear, 0, 120.0, SR, true);
        assert_eq!(lp.state, LState::Empty);
    }
}
