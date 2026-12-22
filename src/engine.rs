//! Real-time synthesis engine: 16-voice polyphony, two wavetable oscillators with unison + warp,
//! sub + noise, state-variable filter, 3 envelopes, 4 LFOs, 8-slot mod matrix and the FX chain.
//! The audio callback only touches pre-allocated memory, atomics and a lock-free queue.

use crate::fx::{flush, tanh_fast, Fx};
use crate::params::*;
use crate::oversample::Dec2;
use crate::drums::Drums;
use crate::looper::{Cmd as LoopCmd, LState, Looper};
use crate::perform::Performer;
use crate::shared::{Event, Shared, SCOPE_LEN};
use crate::wavetable::{UserTable, WaveBank, N_FRAMES, N_TABLES, N_USER, TABLE_SIZE};
use std::f32::consts::PI;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const BLOCK: usize = 16;
pub const MAX_VOICES: usize = 16;
const MAX_UNI: usize = 7;
const SMOOTH: f32 = 0.18;

// ---------------------------------------------------------------- envelope

#[derive(Clone, Copy, PartialEq)]
enum Stage { Idle, Attack, Hold, Decay, Sustain, Release }

#[derive(Clone, Copy, Default)]
struct EnvCoef { a_inc: f32, h_samples: f32, d_coef: f32, sus: f32, r_coef: f32 }

impl EnvCoef {
    fn from(s: &[f32], e: &EnvP, sr: f32) -> EnvCoef {
        let a = s[e.a].max(0.0005);
        let h = s[e.h];
        let d = s[e.d].max(0.005);
        let r = s[e.r].max(0.005);
        EnvCoef {
            a_inc: 1.0 / (a * sr),
            h_samples: if h > 0.0006 { h * sr } else { 0.0 },
            d_coef: (-6.9078 / (d * sr)).exp(),
            sus: s[e.s],
            r_coef: (-6.9078 / (r * sr)).exp(),
        }
    }
}

#[derive(Clone, Copy)]
struct Env { stage: Stage, level: f32, hold: f32 }
impl Env {
    const fn new() -> Env { Env { stage: Stage::Idle, level: 0.0, hold: 0.0 } }
    fn gate_on(&mut self) { self.stage = Stage::Attack; self.hold = 0.0; }
    fn gate_off(&mut self) { if self.stage != Stage::Idle { self.stage = Stage::Release; } }
    #[inline]
    fn tick(&mut self, c: &EnvCoef) -> f32 {
        match self.stage {
            Stage::Idle => { self.level = 0.0; }
            Stage::Attack => {
                self.level += c.a_inc;
                if self.level >= 1.0 {
                    self.level = 1.0; self.hold = 0.0;
                    self.stage = if c.h_samples > 0.0 { Stage::Hold } else { Stage::Decay };
                }
            }
            Stage::Hold => { self.hold += 1.0; if self.hold >= c.h_samples { self.stage = Stage::Decay; } }
            Stage::Decay => {
                self.level = c.sus + (self.level - c.sus) * c.d_coef;
                if (self.level - c.sus).abs() < 1e-5 { self.level = c.sus; self.stage = Stage::Sustain; }
            }
            Stage::Sustain => { self.level = c.sus; }
            Stage::Release => {
                self.level *= c.r_coef;
                if self.level < 1e-5 { self.level = 0.0; self.stage = Stage::Idle; }
            }
        }
        self.level
    }
}

// ---------------------------------------------------------------- filter

#[derive(Clone, Copy, Default)]
struct Svf { ic1: f32, ic2: f32 }
#[derive(Clone, Copy, Default)]
struct SvfCoef { a1: f32, a2: f32, a3: f32, k: f32 }
impl SvfCoef {
    fn new(g: f32, k: f32) -> SvfCoef { let a1 = 1.0 / (1.0 + g * (g + k)); let a2 = g * a1; SvfCoef { a1, a2, a3: g * a2, k } }
}
#[derive(Clone, Copy, PartialEq)]
enum FMode { Low, High, Band, Notch }
impl Svf {
    #[inline]
    fn tick(&mut self, c: &SvfCoef, x: f32, m: FMode) -> f32 {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = flush(2.0 * v1 - self.ic1);
        self.ic2 = flush(2.0 * v2 - self.ic2);
        match m {
            FMode::Low => v2,
            FMode::High => x - c.k * v1 - v2,
            FMode::Band => c.k * v1,
            FMode::Notch => x - c.k * v1,
        }
    }
}

// ---------------------------------------------------------------- helpers

#[inline] fn polyblep(t: f32, dt: f32) -> f32 {
    if t < dt { let x = t / dt; x + x - x * x - 1.0 }
    else if t > 1.0 - dt { let x = (t - 1.0) / dt; x * x + x + x + 1.0 }
    else { 0.0 }
}
#[inline] fn xorshift(s: &mut u32) -> u32 { let mut x = *s; x ^= x << 13; x ^= x >> 17; x ^= x << 5; *s = x; x }
#[inline] fn rnd_bipolar(s: &mut u32) -> f32 { (xorshift(s) >> 8) as f32 / 8388608.0 - 1.0 }
#[inline] fn rnd_unit(s: &mut u32) -> f32 { (xorshift(s) >> 8) as f32 / 16777216.0 }
#[inline] fn note_to_hz(n: f32) -> f32 { 440.0 * ((n - 69.0) * (1.0 / 12.0)).exp2() }

#[inline]
fn warp_phase(p: f32, mode: usize, amt: f32, other: f32) -> f32 {
    match mode {
        1 => (p * (1.0 + amt * 7.0)).fract(),
        2 => p.powf(1.0 + amt * 3.0),
        3 => 1.0 - (1.0 - p).powf(1.0 + amt * 3.0),
        4 => { let w = (0.5 - 0.47 * amt).max(0.03); if p < w { p / w * 0.5 } else { 0.5 + (p - w) / (1.0 - w) * 0.5 } }
        5 => { let m = if p < 0.5 { 2.0 * p } else { 2.0 - 2.0 * p }; p + (m - p) * amt }
        6 => { let n = 2.0 + (1.0 - amt) * (1.0 - amt) * 254.0; (p * n).floor() / n }
        7 => { let x = p + other * amt * 0.5; x - x.floor() }
        _ => p,
    }
}

#[inline]
fn lfo_shape(shape: usize, ph: f32, cur: f32, next: f32) -> f32 {
    match shape {
        0 => (2.0 * PI * ph).sin(),
        1 => 1.0 - 4.0 * (ph - 0.5).abs(),
        2 => 2.0 * ph - 1.0,
        3 => 1.0 - 2.0 * ph,
        4 => if ph < 0.5 { 1.0 } else { -1.0 },
        5 => { let t = 0.5 - 0.5 * (PI * ph).cos(); cur + (next - cur) * t }
        _ => cur,
    }
}

fn lfo_rate(s: &[f32], i: usize, bpm: f32) -> f32 {
    let sync = (s[LFO[i].sync] as usize).min(11);
    if sync > 0 { bpm / 60.0 / SYNC_BEATS[sync] } else { s[LFO[i].rate] }
}

// ---------------------------------------------------------------- per-block context

struct UniInfo { n: usize, inc_mul: [f32; MAX_UNI], wl: [f32; MAX_UNI], wr: [f32; MAX_UNI], wm: [f32; MAX_UNI] }

struct BlockCtx<'a> {
    snap: &'a [f32],
    bank: &'a WaveBank,
    user: &'a [Option<Arc<UserTable>>],
    sr: f32,
    inv_sr: f32,
    bpm: f32,
    glob_lfo: [f32; 4],
    ecoef: [EnvCoef; 3],
    bend: f32,
    modwheel: f32,
    glide_k: f32,
}

impl<'a> BlockCtx<'a> {
    /// Table slice for wavetable index `wt`: factory tables first, then the user slots (an empty slot plays Basic Shapes).
    #[inline]
    fn table(&self, wt: usize, frame: usize, mip: usize) -> &'a [f32] {
        if wt >= N_TABLES {
            if let Some(Some(t)) = self.user.get(wt - N_TABLES) { return t.slice(frame, mip); }
            return self.bank.slice(0, frame, mip);
        }
        self.bank.slice(wt, frame, mip)
    }
}

// ---------------------------------------------------------------- voice

#[derive(Clone)]
struct Voice {
    active: bool, gate: bool, sustained: bool,
    note: u8, vel: f32, age: u64,
    gmul: f32, // v18: layer crossfade gain applied to this voice's output (1.0 when layering is off)
    lead: bool, // v16: started from the split keyboard's lead zone (so a lead NoteOff never releases a same-numbered chord voice)
    pitch: f32,
    env: [Env; 3],
    lfo_ph: [f32; 4], lfo_last: [f32; 4], lfo_cur: [f32; 4], lfo_next: [f32; 4],
    t_since: f32,
    rnd: f32,
    rng: u32,
    ph: [[f32; MAX_UNI]; 2],
    sub_ph: f32,
    other: [f32; 2],
    txf: Svf, tx_lp: f32, tx_hold: f32, tx_ph: f32, // v25: texture oscillator state
    fbs: [[f32; 2]; 2], // v23: last two mono outputs of each oscillator (feedback FM)
    flt: [[Svf; 2]; 2], // [channel][stage]
    lad: [[f32; 4]; 2], // v21: ladder filter stage states [channel][stage]
    dec: [[Dec2; 3]; 2], // v21: half-band decimators for 2x oversampled warp modes [osc][l,r,mono]
    pink: [f32; 7], brown: f32,
}

impl Voice {
    fn new(seed: u32) -> Voice {
        Voice {
            active: false, gate: false, sustained: false, gmul: 1.0, lead: false, note: 60, vel: 1.0, age: 0, pitch: 60.0,
            env: [Env::new(); 3],
            lfo_ph: [0.0; 4], lfo_last: [0.0; 4], lfo_cur: [0.0; 4], lfo_next: [0.0; 4],
            t_since: 0.0, rnd: 0.0, rng: seed | 1,
            ph: [[0.0; MAX_UNI]; 2], sub_ph: 0.0, other: [0.0; 2], fbs: [[0.0; 2]; 2], txf: Svf::default(), tx_lp: 0.0, tx_hold: 0.0, tx_ph: 0.0,
            lad: [[0.0; 4]; 2],
            dec: std::array::from_fn(|_| std::array::from_fn(|_| Dec2::new(8))),
            flt: [[Svf::default(); 2]; 2], pink: [0.0; 7], brown: 0.0,
        }
    }

    fn start(&mut self, note: u8, vel: u8, start_pitch: f32, s: &[f32], age: u64) {
        let was_idle = !self.active;
        self.active = true; self.gate = true; self.sustained = false;
        self.note = note; self.vel = vel as f32 / 127.0; self.age = age;
        self.pitch = start_pitch;
        for e in self.env.iter_mut() { e.gate_on(); if was_idle { e.level = 0.0; } }
        self.t_since = 0.0;
        self.rnd = rnd_bipolar(&mut self.rng);
        for i in 0..4 {
            self.lfo_ph[i] = 0.0; self.lfo_last[i] = 0.0;
            self.lfo_cur[i] = rnd_bipolar(&mut self.rng); self.lfo_next[i] = rnd_bipolar(&mut self.rng);
        }
        for o in 0..2 {
            let p = &OSC[o];
            let base = s[p.phase]; let rnd = s[p.rand];
            for u in 0..MAX_UNI {
                let r = rnd * rnd_unit(&mut self.rng);
                self.ph[o][u] = (base + r).fract();
            }
        }
        self.sub_ph = 0.0;
        if was_idle { self.flt = [[Svf::default(); 2]; 2]; self.other = [0.0; 2]; }
    }

    fn release(&mut self) { self.gate = false; for e in self.env.iter_mut() { e.gate_off(); } }

    /// Renders BLOCK samples and ADDS them into (ol, or_).
    fn render(&mut self, c: &BlockCtx, ol: &mut [f32; BLOCK], or_: &mut [f32; BLOCK]) {
        let s = c.snap;
        // glide + pitch
        self.pitch += (self.note as f32 - self.pitch) * c.glide_k;
        let block_t = BLOCK as f32 * c.inv_sr;
        self.t_since += block_t;

        // envelopes 2/3 advance a block; env1 per sample below
        let mut e2 = 0.0; let mut e3 = 0.0;
        for _ in 0..BLOCK { e2 = self.env[1].tick(&c.ecoef[1]); e3 = self.env[2].tick(&c.ecoef[2]); }

        // LFOs
        let mut lfo = [0.0f32; 4];
        for i in 0..4 {
            let rate = lfo_rate(s, i, c.bpm);
            let ph = if s[LFO[i].trig] >= 0.5 {
                let mut p = self.lfo_ph[i] + rate * block_t; p -= p.floor(); self.lfo_ph[i] = p; p
            } else { c.glob_lfo[i] };
            if ph < self.lfo_last[i] { self.lfo_cur[i] = self.lfo_next[i]; self.lfo_next[i] = rnd_bipolar(&mut self.rng); }
            self.lfo_last[i] = ph;
            let fade = s[LFO[i].fade];
            let g = if fade > 0.001 { (self.t_since / fade).min(1.0) } else { 1.0 };
            lfo[i] = lfo_shape(s[LFO[i].shape] as usize, ph, self.lfo_cur[i], self.lfo_next[i]) * g;
        }
        let key = ((self.note as f32 - 60.0) / 60.0).clamp(-1.0, 1.0);
        let srcs = [0.0, e2, e3, lfo[0], lfo[1], lfo[2], lfo[3], self.vel, key, c.modwheel, self.rnd];

        // modulation matrix
        let mut d = [0.0f32; MD_COUNT];
        for m in MODS.iter() {
            let src = s[m.src] as usize; let dst = s[m.dst] as usize;
            if src != 0 && dst != 0 { d[dst] += srcs[src.min(10)] * s[m.amt]; }
        }

        // ---------------- oscillator setup
        let mut runs: [OscRun; 2] = [OscRun::off(), OscRun::off()];
        let md_pos = [MD_A_POS, MD_B_POS]; let md_warp = [MD_A_WARP, MD_B_WARP];
        let md_pitch = [MD_A_PITCH, MD_B_PITCH]; let md_level = [MD_A_LEVEL, MD_B_LEVEL];
        for o in 0..2 {
            let p = &OSC[o];
            if s[p.on] < 0.5 { continue; }
            let semis = self.pitch + s[p.oct] * 12.0 + s[p.semi] + s[p.fine] * 0.01 + c.bend + d[md_pitch[o]] * 12.0;
            let base = note_to_hz(semis).clamp(1.0, 20000.0);
            let n = (s[p.uni] as usize).clamp(1, MAX_UNI);
            let det = (s[p.det] + d[MD_DETUNE]).clamp(0.0, 1.0);
            let det_cents = 100.0 * det * det.sqrt();
            let wmode = (s[p.wmode] as usize).min(9);
            let wamt = (s[p.warp] + d[md_warp[o]]).clamp(0.0, 1.0);
            let pos = (s[p.pos] + d[md_pos[o]]).clamp(0.0, 1.0);
            let fp = pos * (N_FRAMES - 1) as f32;
            let (f0, f1, ff) = match (s[p.morph] as usize).min(2) {
                2 => { let n = (fp + 0.5).floor() as usize; (n.min(N_FRAMES - 1), n.min(N_FRAMES - 1), 0.0) } // Stepped: nearest frame
                m => {
                    let f0 = fp.floor() as usize; let f1 = (f0 + 1).min(N_FRAMES - 1); let t = fp - f0 as f32;
                    (f0, f1, if m == 1 { t * t * (3.0 - 2.0 * t) } else { t }) // Smooth: eased cross-fade
                }
            };
            let top = base * (det_cents / 1200.0).exp2() * if wmode == 1 { 1.0 + wamt * 7.0 } else { 1.0 };
            let mip = WaveBank::mip_for(top, c.sr);
            let wt = s[p.wt] as usize;
            let level = (s[p.level] + d[md_level[o]]).clamp(0.0, 1.0);
            let blend = s[p.blend]; let spread = s[p.spread]; let pan = (s[p.pan] + d[MD_PAN]).clamp(-1.0, 1.0);
            let mut uni = UniInfo { n, inc_mul: [0.0; MAX_UNI], wl: [0.0; MAX_UNI], wr: [0.0; MAX_UNI], wm: [0.0; MAX_UNI] };
            let mut raw = [0.0f32; MAX_UNI]; let mut sum2 = 0.0;
            for u in 0..n {
                let off = if n == 1 { 0.0 } else { 2.0 * u as f32 / (n - 1) as f32 - 1.0 };
                uni.inc_mul[u] = (off * det_cents / 1200.0).exp2();
                raw[u] = if n == 1 { 1.0 } else { 0.08 + blend * off.abs() + (1.0 - blend) * (1.0 - off.abs()) };
                sum2 += raw[u] * raw[u];
            }
            let norm = 1.0 / sum2.sqrt().max(1e-6);
            for u in 0..n {
                let off = if n == 1 { 0.0 } else { 2.0 * u as f32 / (n - 1) as f32 - 1.0 };
                let w = raw[u] * norm;
                let pp = (off * spread + pan).clamp(-1.0, 1.0);
                let ang = (pp + 1.0) * PI * 0.25;
                uni.wm[u] = w;
                uni.wl[u] = w * level * ang.cos() * std::f32::consts::SQRT_2;
                uni.wr[u] = w * level * ang.sin() * std::f32::consts::SQRT_2;
            }
            runs[o] = OscRun {
                on: true,
                t0: c.table(wt, f0, mip), t1: c.table(wt, f1, mip), ff,
                inc: base * c.inv_sr, uni, mode: wmode, amt: wamt,
                fmin: (s[p.fmin] * 1.5).clamp(0.0, 1.5), fb: (s[p.fb] * 0.5).clamp(0.0, 0.5),
            };
        }

        // sub + noise setup
        let sub_on = s[SUB_ON] >= 0.5;
        let sub_inc = note_to_hz(self.pitch + c.bend + s[SUB_OCT] * 12.0).clamp(1.0, 5000.0) * c.inv_sr;
        let sub_level = if sub_on { (s[SUB_LEVEL] + d[MD_SUB]).clamp(0.0, 1.0) } else { 0.0 };
        let sub_shape = s[SUB_SHAPE] as usize;
        let noise_level = if s[NOISE_ON] >= 0.5 { (s[NOISE_LEVEL] + d[MD_NOISE]).clamp(0.0, 1.0) } else { 0.0 };
        let noise_type = s[NOISE_TYPE] as usize;
        // v25 texture oscillator setup
        let tex_level = if s[TEX_ON] >= 0.5 { s[TEX_LEVEL].clamp(0.0, 1.0) } else { 0.0 };
        let tex_type = (s[TEX_TYPE] as usize).min(3);
        let tex_color = s[TEX_COLOR].clamp(0.0, 1.0); let tex_dens = s[TEX_DENS].clamp(0.0, 1.0);
        let tex_hz = note_to_hz(self.pitch + c.bend).clamp(20.0, 0.45 * c.sr);
        let tex_q = if tex_type == 2 { 20.0 + tex_color * 100.0 } else { 2.0 + tex_color * tex_color * 80.0 };
        let tex_co = SvfCoef::new((PI * tex_hz * c.inv_sr).tan(), 1.0 / tex_q);
        let tex_comp = 1.0 + 0.45 * tex_q.sqrt(); // ping gain (crackle)
        let tex_norm = (c.sr * tex_q / (PI * tex_hz)).sqrt().clamp(1.0, 60.0) * 0.5; // keeps narrow-band noise at a steady level whatever the Q / pitch
        let tex_rate = (5.0 + tex_dens * tex_dens * 8000.0) * c.inv_sr; // dust events per sample
        let tex_rate_c = (15.0 + tex_dens * tex_dens * 2500.0) * c.inv_sr; // crackle pings per sample
        let tex_a = 1.0 - tex_color * 0.95; // one-pole smoothing (high Color = darker)
        let tex_step = tex_hz * (1.0 + (tex_dens * 7.0).floor()) * c.inv_sr;

        // filter setup
        let f_on = s[F_ON] >= 0.5;
        let ftype = (s[F_TYPE] as usize).min(7);
        let octs = s[F_KEY] * (self.pitch - 60.0) / 12.0 + s[F_ENV] * 7.0 * e2 + d[MD_CUT] * 7.0;
        let fc = (s[F_CUT] * octs.clamp(-12.0, 12.0).exp2()).clamp(20.0, (0.45 * c.sr).min(20000.0));
        let res = (s[F_RES] + d[MD_RES]).clamp(0.0, 1.0);
        let drive = (s[F_DRIVE] + d[MD_DRIVE]).clamp(0.0, 1.0);
        let pre = 1.0 + drive * 8.0;
        let g = (PI * fc * c.inv_sr).tan();
        let q = 0.6 * (40.0f32 / 0.6).powf(res);
        let k1 = 1.0 / q;
        let co1 = SvfCoef::new(g, k1);
        let co2 = SvfCoef::new(g, std::f32::consts::SQRT_2);
        // v21: zero-delay-feedback ladder (Ladder 24 / Ladder 12): G one-pole gain, k resonance feedback
        let ladder = ftype >= 6;
        let lg = g / (1.0 + g); let lb = 1.0 / (1.0 + g);
        let lk = 4.0 * res * 0.995;
        let lden = 1.0 / (1.0 + lk * lg * lg * lg * lg);
        let l12 = ftype == 7;
        let (fmode, two) = match ftype { 6 | 7 => (FMode::Low, false), 0 => (FMode::Low, false), 1 => (FMode::Low, true), 2 => (FMode::High, false), 3 => (FMode::High, true), 4 => (FMode::Band, false), _ => (FMode::Notch, false) };
        let fmix = s[F_MIX];
        let (ra, rb, rs, rn) = (s[F_RA] >= 0.5, s[F_RB] >= 0.5, s[F_RS] >= 0.5, s[F_RN] >= 0.5);

        // amp
        let amp_gain = (1.0 + d[MD_AMP]).clamp(0.0, 2.0) * (0.3 + 0.7 * self.vel) * 0.32;
        let pan_v = d[MD_PAN].clamp(-1.0, 1.0);
        let (pl, pr) = if pan_v >= 0.0 { (1.0 - pan_v, 1.0) } else { (1.0, 1.0 + pan_v) };

        // ---------------- sample loop
        for i in 0..BLOCK {
            let env1 = self.env[0].tick(&c.ecoef[0]);
            // oscillators (A uses B's previous output, B uses A's current)
            let (al, ar, am) = runs[0].sample_os(&mut self.ph[0], self.other[1], 0.5 * (self.fbs[0][0] + self.fbs[0][1]), &mut self.dec[0]);
            let (bl, br, bm) = runs[1].sample_os(&mut self.ph[1], am, 0.5 * (self.fbs[1][0] + self.fbs[1][1]), &mut self.dec[1]);
            self.other = [am, bm];
            self.fbs[0] = [am, self.fbs[0][0]]; self.fbs[1] = [bm, self.fbs[1][0]];
            // sub
            let mut sub = 0.0;
            if sub_level > 0.0 {
                self.sub_ph += sub_inc; self.sub_ph -= self.sub_ph.floor();
                let t = self.sub_ph;
                sub = sub_level * match sub_shape {
                    0 => (2.0 * PI * t).sin(),
                    1 => 4.0 * (t - 0.5).abs() - 1.0,
                    2 => (if t < 0.5 { 1.0 } else { -1.0 }) + polyblep(t, sub_inc) - polyblep((t + 0.5).fract(), sub_inc),
                    _ => 2.0 * t - 1.0 - polyblep(t, sub_inc),
                };
            }
            // noise
            let mut nz = 0.0;
            if noise_level > 0.0 {
                let w = rnd_bipolar(&mut self.rng);
                nz = noise_level * match noise_type {
                    0 => w,
                    1 => {
                        let b = &mut self.pink;
                        b[0] = 0.99886 * b[0] + w * 0.0555179; b[1] = 0.99332 * b[1] + w * 0.0750759;
                        b[2] = 0.96900 * b[2] + w * 0.1538520; b[3] = 0.86650 * b[3] + w * 0.3104856;
                        b[4] = 0.55000 * b[4] + w * 0.5329522; b[5] = -0.7616 * b[5] - w * 0.016898;
                        let out = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + w * 0.5362;
                        b[6] = w * 0.115926;
                        out * 0.22
                    }
                    _ => { self.brown = (self.brown + w * 0.02) / 1.02; self.brown * 3.5 }
                };
            }
            // v25 texture oscillator: mixed into the Noise route
            if tex_level > 0.0 {
                let t = match tex_type {
                    0 => { let w = rnd_bipolar(&mut self.rng); self.txf.tick(&tex_co, w, FMode::Band) * tex_norm }
                    1 => {
                        let x = if rnd_unit(&mut self.rng) < tex_rate { rnd_bipolar(&mut self.rng) * 2.0 } else { 0.0 };
                        self.tx_lp += tex_a * (x - self.tx_lp); self.tx_lp = flush(self.tx_lp);
                        self.tx_lp * (1.0 + 6.0 * tex_color)
                    }
                    2 => {
                        let x = if rnd_unit(&mut self.rng) < tex_rate_c { rnd_bipolar(&mut self.rng) * 3.0 } else { 0.0 };
                        self.txf.tick(&tex_co, x, FMode::Band) * tex_comp * 0.6
                    }
                    _ => {
                        self.tx_ph += tex_step;
                        if self.tx_ph >= 1.0 { self.tx_ph -= self.tx_ph.floor(); self.tx_hold = rnd_bipolar(&mut self.rng); }
                        self.tx_lp += (0.15 + 0.85 * tex_a) * (self.tx_hold - self.tx_lp); self.tx_lp = flush(self.tx_lp);
                        self.tx_lp
                    }
                };
                nz += tex_level * 0.6 * t.clamp(-4.0, 4.0);
            }
            // routing
            let mut fl = 0.0; let mut fr = 0.0; let mut dl = 0.0; let mut dr = 0.0;
            if ra { fl += al; fr += ar; } else { dl += al; dr += ar; }
            if rb { fl += bl; fr += br; } else { dl += bl; dr += br; }
            if rs { fl += sub; fr += sub; } else { dl += sub; dr += sub; }
            if rn { fl += nz; fr += nz; } else { dl += nz; dr += nz; }
            let (mut yl, mut yr) = (fl, fr);
            if f_on {
                let (mut xl, mut xr) = (fl, fr);
                if drive > 0.001 { let inv = 1.0 / pre.sqrt(); xl = tanh_fast(xl * pre) * inv; xr = tanh_fast(xr * pre) * inv; }
                let (mut wl, mut wr);
                if ladder {
                    let mut o = [0.0f32; 2];
                    for (ch, x) in [xl, xr].into_iter().enumerate() {
                        let st = &mut self.lad[ch];
                        let sg = lb * (lg * lg * lg * st[0] + lg * lg * st[1] + lg * st[2] + st[3]);
                        let u = tanh_fast((x - lk * sg) * lden);
                        let mut y = u;
                        let mut tap = 0.0;
                        for (i, s) in st.iter_mut().enumerate() {
                            let v = (y - *s) * lg; y += 0.0; let out = v + *s; *s = flush(out + v); y = out;
                            if i == 1 { tap = out; }
                        }
                        o[ch] = if l12 { tap * 1.4 } else { y };
                    }
                    wl = o[0]; wr = o[1];
                } else {
                    wl = self.flt[0][0].tick(&co1, xl, fmode);
                    wr = self.flt[1][0].tick(&co1, xr, fmode);
                }
                if two { wl = self.flt[0][1].tick(&co2, wl, fmode); wr = self.flt[1][1].tick(&co2, wr, fmode); }
                yl = fl + (wl - fl) * fmix; yr = fr + (wr - fr) * fmix;
            }
            let gain = env1 * amp_gain * self.gmul;
            ol[i] += (yl + dl) * gain * pl;
            or_[i] += (yr + dr) * gain * pr;
        }
        if self.env[0].stage == Stage::Idle || (self.env[0].stage == Stage::Sustain && c.ecoef[0].sus < 1e-4) {
            self.active = false;
        }
    }
}

struct OscRun<'a> {
    on: bool, t0: &'a [f32], t1: &'a [f32], ff: f32, inc: f32, uni: UniInfo, mode: usize, amt: f32,
    fmin: f32, fb: f32, // v23: phase-modulation depth from the other oscillator / from itself (cycles)
}
static EMPTY: [f32; 1] = [0.0];
impl<'a> OscRun<'a> {
    fn off() -> OscRun<'a> {
        OscRun { on: false, t0: &EMPTY, t1: &EMPTY, ff: 0.0, inc: 0.0,
            uni: UniInfo { n: 0, inc_mul: [0.0; MAX_UNI], wl: [0.0; MAX_UNI], wr: [0.0; MAX_UNI], wm: [0.0; MAX_UNI] }, mode: 0, amt: 0.0, fmin: 0.0, fb: 0.0 }
    }
    /// Returns (left, right, mono-for-crossmod).
    #[inline]
    fn sample(&self, ph: &mut [f32; MAX_UNI], other: f32, own: f32) -> (f32, f32, f32) { self.sample_with(ph, other, own, 1.0) }

    /// v21: warp modes create harmonics beyond what the band-limited tables hold, so they run at 2x and are decimated.
    #[inline]
    fn sample_os(&self, ph: &mut [f32; MAX_UNI], other: f32, own: f32, dec: &mut [Dec2; 3]) -> (f32, f32, f32) {
        if !self.on { return (0.0, 0.0, 0.0); }
        if self.mode == 0 && self.fmin == 0.0 && self.fb == 0.0 { return self.sample_with(ph, other, own, 1.0); }
        let a = self.sample_with(ph, other, own, 0.5);
        let b = self.sample_with(ph, other, own, 0.5);
        (dec[0].push(a.0, b.0), dec[1].push(a.1, b.1), dec[2].push(a.2, b.2))
    }

    #[inline]
    fn sample_with(&self, ph: &mut [f32; MAX_UNI], other: f32, own: f32, inc_scale: f32) -> (f32, f32, f32) {
        if !self.on { return (0.0, 0.0, 0.0); }
        let (mut l, mut r, mut m) = (0.0, 0.0, 0.0);
        let ff = self.ff;
        let pm = other * self.fmin + own * self.fb; // phase modulation in cycles
        for u in 0..self.uni.n {
            let mut p = ph[u] + self.inc * inc_scale * self.uni.inc_mul[u];
            p -= p.floor();
            ph[u] = p;
            let wp = warp_phase(p, self.mode, self.amt, other);
            let wp = if pm != 0.0 { let q = wp + pm; q - q.floor() } else { wp };
            let x = wp * TABLE_SIZE as f32;
            let i = x as usize; let fr = x - i as f32;
            let i0 = i & (TABLE_SIZE - 1); let i1 = (i + 1) & (TABLE_SIZE - 1);
            let a = self.t0[i0] + (self.t0[i1] - self.t0[i0]) * fr;
            let b = self.t1[i0] + (self.t1[i1] - self.t1[i0]) * fr;
            let mut sv = a + (b - a) * ff;
            if self.mode == 8 { sv *= 1.0 - self.amt + self.amt * (0.5 + 0.5 * other); }
            else if self.mode == 9 { sv *= 1.0 - self.amt + self.amt * other; }
            l += sv * self.uni.wl[u]; r += sv * self.uni.wr[u]; m += sv * self.uni.wm[u];
        }
        (l, r, m)
    }
}

// ---------------------------------------------------------------- engine

pub struct Engine {
    sr: f32,
    shared: Arc<Shared>,
    bank: Arc<WaveBank>,
    user: Vec<Option<Arc<UserTable>>>, // v22: user wavetable slots (read-only on the audio thread, swapped via shared.wt_in)
    snap: Vec<f32>,
    /// v10: last consistent parameter targets (kept when a preset write is in flight)
    target: Vec<f32>,
    /// v10: sounding note chosen for each incoming key (so NoteOff releases what NoteOn started, even if Transpose changed meanwhile)
    nmap: [u8; 128],
    nzone: [bool; 128], // v16: key went down in the split keyboard's lead zone

    voices: Vec<Voice>,
    // v18: layer B mirrors voice i of layer A (same note / gate / age), rendered with its own patch
    lay_b: bool, // v26: layer B is in use (LAYER switch, or a split zone that plays it)
    voices_b: Vec<Voice>, snap_b: Vec<f32>, target_b: Vec<f32>, glob_lfo_b: [f32; 4],
    fx: Fx,
    glob_lfo: [f32; 4],
    stack: Vec<(u8, u8)>,
    perf: Performer,
    drums: Drums,
    looper: Looper,
    perf_act: bool,
    latch: bool,
    sustain: bool,
    last_mode: usize, // v28 FIX: Poly/Mono/Legato seen last block (a change must not orphan held voices)
    last_pitch: f32,
    age: u64,
    bend_s: f32,
    stage_l: [f32; BLOCK], stage_r: [f32; BLOCK], pos: usize,
    pk_l: f32, pk_r: f32, scope_ctr: u32,
}

#[inline]
fn record_frame(q: &crossbeam_queue::ArrayQueue<f32>, dropped: &std::sync::atomic::AtomicU32, l: f32, r: f32) {
    if q.capacity() - q.len() >= 2 { let _ = q.push(l); let _ = q.push(r); }
    else { dropped.fetch_add(1, Ordering::Relaxed); }
}

#[inline] fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a < 0.8 { x } else { x.signum() * (0.8 + 0.2 * tanh_fast((a - 0.8) * 5.0)) }
}

const NM_NONE: u8 = 255; // no NoteOn recorded for this key
const NM_DROP: u8 = 254; // the note fell outside 0..127 after Transpose and was ignored
const MAJOR: [bool; 12] = [true, false, true, false, true, true, false, true, false, true, false, true];
const MINOR: [bool; 12] = [true, false, true, true, false, true, false, true, true, false, true, false];

impl Engine {
    /// v10: Key Lock (snap a played note down to the nearest scale tone) first, then Transpose.
    /// Chords, progressions and arps are built from the *mapped* note, so they follow both.
    fn map_note(&self, n: u8) -> Option<u8> {
        let mut m = n as i32;
        let sc = (self.snap[KEY_SCALE] as usize).min(2);
        if sc > 0 {
            let mask = if sc == 1 { &MAJOR } else { &MINOR };
            let root = self.snap[KEY_ROOT] as i32;
            for _ in 0..12 { if mask[(m - root).rem_euclid(12) as usize] { break; } m -= 1; }
        }
        m += self.snap[TRANSPOSE] as i32;
        if (0..=127).contains(&m) { Some(m as u8) } else { None }
    }

    pub fn new(sr: f32, shared: Arc<Shared>, bank: Arc<WaveBank>) -> Engine {
        let snap = shared.params.snapshot();
        let snap_b0 = shared.layer.snapshot();
        // v28 FIX: after an audio-device reconnect a *new* engine is built; it used to start with empty user slots,
        // silently turning every imported wavetable into Basic Shapes. Adopt the UI-side copies (not on the audio thread).
        let user = shared.user_tabs.lock().map(|g| g.clone()).unwrap_or_else(|_| vec![None; N_USER]);
        let last_mode = snap[MODE] as usize;
        Engine {
            last_mode, sr, shared, bank, user, target: snap.clone(), nmap: [NM_NONE; 128], nzone: [false; 128], snap,
            voices: (0..MAX_VOICES).map(|i| Voice::new(0x9E3779B9u32.wrapping_mul(i as u32 + 1))).collect(),
            lay_b: false,
            voices_b: (0..MAX_VOICES).map(|i| { let mut v = Voice::new(0x85EBCA6Bu32.wrapping_mul(i as u32 + 7)); v.age = u64::MAX; v }).collect(),
            snap_b: snap_b0.clone(), target_b: snap_b0, glob_lfo_b: [0.0; 4],
            fx: Fx::new(sr), glob_lfo: [0.0; 4],
            stack: Vec::with_capacity(64), perf: Performer::new(), drums: Drums::new(), looper: Looper::new(sr), perf_act: false, latch: false, sustain: false, last_pitch: 60.0, age: 0, bend_s: 0.0,
            stage_l: [0.0; BLOCK], stage_r: [0.0; BLOCK], pos: BLOCK, pk_l: 0.0, pk_r: 0.0, scope_ctr: 0,
        }
    }

    fn voice_limit(&self) -> usize { (self.snap[VOICES] as usize).clamp(1, MAX_VOICES) }

    fn pick_voice(&self, limit: usize, note: u8, lead: bool) -> usize {
        if let Some(i) = (0..limit).find(|&i| self.voices[i].active && self.voices[i].note == note && self.voices[i].lead == lead) { return i; }
        // v28 FIX: prefer a slot whose layer-B twin has also finished, so a new note does not cut off B's release tail
        if let Some(i) = (0..limit).find(|&i| !self.voices[i].active && !(self.lay_b && self.voices_b[i].active)) { return i; }
        if let Some(i) = (0..limit).find(|&i| !self.voices[i].active) { return i; }
        // steal: quietest releasing voice, else oldest
        let mut best = 0usize; let mut score = f32::MAX;
        for i in 0..limit {
            let v = &self.voices[i];
            let sc = if !v.gate { v.env[0].level } else { 10.0 + v.age as f32 };
            if sc < score { score = sc; best = i; }
        }
        best
    }

    fn note_on(&mut self, note: u8, vel: u8, lead: bool) {
        self.age += 1;
        let glide = self.snap[GLIDE] > 0.0015;
        let start = if glide { self.last_pitch } else { note as f32 };
        let mode = self.snap[MODE] as usize;
        if mode == 0 {
            let limit = self.voice_limit();
            let i = self.pick_voice(limit, note, lead);
            self.voices[i].start(note, vel, start, &self.snap, self.age);
            self.voices[i].lead = lead;
        } else {
            self.stack.retain(|&(n, _)| n != note);
            if self.stack.len() >= 60 { self.stack.remove(0); }
            self.stack.push((note, vel));
            let age = self.age;
            let v = &mut self.voices[0];
            if mode == 2 && v.active && v.gate {
                v.note = note; v.vel = vel as f32 / 127.0; v.age = age;
            } else {
                v.start(note, vel, start, &self.snap, age);
            }
            v.lead = lead;
            for j in 1..MAX_VOICES { if self.voices[j].active && self.voices[j].gate { self.voices[j].release(); } }
        }
        self.last_pitch = note as f32;
    }

    fn note_off(&mut self, note: u8, lead: bool) {
        let mode = self.snap[MODE] as usize;
        if mode == 0 {
            for v in self.voices.iter_mut() {
                if v.active && v.gate && v.note == note && v.lead == lead {
                    if self.sustain { v.sustained = true; } else { v.release(); }
                }
            }
            return;
        }
        self.stack.retain(|&(n, _)| n != note);
        // only react when the key that is actually sounding was released
        if self.voices[0].note != note { return; }
        match self.stack.last().copied() {
            Some((n, vel)) => {
                let age = self.age;
                let v = &mut self.voices[0];
                if mode == 1 { let p = v.pitch; v.start(n, vel, p, &self.snap, age); } else { v.note = n; }
            }
            None => {
                let v = &mut self.voices[0];
                if v.active && v.gate { if self.sustain { v.sustained = true; } else { v.release(); } }
            }
        }
    }

    fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            let hold_mono = !self.stack.is_empty() && (self.snap[MODE] as usize) != 0;
            for (i, v) in self.voices.iter_mut().enumerate() {
                if v.active && v.sustained { v.sustained = false; if !(hold_mono && i == 0) { v.release(); } }
            }
        }
    }

    fn all_off(&mut self) {
        self.stack.clear(); self.sustain = false;
        for v in self.voices.iter_mut() { if v.active { v.sustained = false; v.release(); } }
    }

    /// Release every sounding voice but keep the sustain-pedal state (used when the performance stage takes over).
    fn release_voices(&mut self, keep_lead: bool) {
        self.stack.clear();
        // v16: when the chord/arp stage takes over, split-keyboard lead notes that are being held keep sounding
        for v in self.voices.iter_mut() { if v.active && !(keep_lead && v.lead) { v.sustained = false; v.release(); } }
    }

    fn apply_perf(&mut self, n: usize) {
        for i in 0..n {
            let e = self.perf.out[i];
            if e.on { self.note_on(e.note, e.vel, false); } else { self.note_off(e.note, false); }
        }
    }

    /// Chord / progression / arpeggiator stage. Keys are always tracked; they reach the voices
    /// directly only while the stage is inactive, so toggling it mid-note never leaves stuck notes.
    fn run_performance(&mut self) {
        let act = self.snap[CH_MODE] >= 0.5 || self.snap[AR_ON] >= 0.5;
        // either Latch switch holds the keys: Arp latch while the arp runs, Chord latch for chords / progressions
        let latch = (self.snap[AR_ON] >= 0.5 && self.snap[AR_LATCH] >= 0.5) || (self.snap[CH_MODE] >= 0.5 && self.snap[CH_LATCH] >= 0.5);
        if self.latch && !latch { self.perf.unlatch(); }
        self.latch = latch;
        if act && !self.perf_act { self.release_voices(true); }
        let was = self.perf_act;
        self.perf_act = act;
        if act || was || self.perf.info_root >= 0 {
            // v16: follow the drum machine's beat clock (when it runs) so latched chords / arps cannot drift against it
            self.perf.sync = if self.snap[DR_SYNC] >= 0.5 { self.drums.clock() } else { None };
            let n = self.perf.process(&self.snap, self.snap[BPM], self.sr);
            self.apply_perf(n);
            let (r, m) = (self.perf.info_root, self.perf.info_mask);
            self.shared.chord_root.store(if r >= 0 { r as u32 } else { u32::MAX }, Ordering::Relaxed);
            self.shared.chord_mask.store(m, Ordering::Relaxed);
        }
        if was && !act {
            // hand the physically held keys back to the voices as ordinary notes
            for i in 0..self.perf.held().len() { let (k, v) = self.perf.held()[i]; self.note_on(k, v, false); }
        }
    }

    fn drain_events(&mut self) {
        // v22: adopt new user wavetables; the replaced one goes back to the UI thread to be freed there
        while let Some((slot, t)) = self.shared.wt_in.pop() {
            if slot < self.user.len() {
                if let Some(old) = self.user[slot].replace(t) { if let Err(o) = self.shared.wt_out.push(old) { std::mem::forget(o); } }
            }
        }
        // AUDIT: events were lost (queue overflow) -> we cannot know which NoteOffs vanished: release everything
        if self.shared.dropped.swap(0, Ordering::Relaxed) > 0 {
            // discard the stale backlog too: its NoteOns have lost their NoteOffs, replaying them would re-hang the notes
            while self.shared.events.pop().is_some() {}
            self.nmap = [NM_NONE; 128]; self.nzone = [false; 128]; self.perf.reset(); self.all_off();
        }
        for _ in 0..128 {
            match self.shared.events.pop() {
                Some(Event::NoteOn(n, v)) => {
                    // v10: remember what this key turned into; a repeated NoteOn (no NoteOff between) first releases the old mapping
                    let k = (n as usize).min(127);
                    // v16: split keyboard - decided once per key press and remembered in nzone for the matching NoteOff
                    let lead = self.snap[SPLIT_ON] >= 0.5 && n as f32 >= self.snap[SPLIT_KEY];
                    let mapped = self.map_note(n).and_then(|m| if lead { let x = m as i32 + 12 * self.snap[SPLIT_OCT] as i32; if (0..=127).contains(&x) { Some(x as u8) } else { None } } else { Some(m) });
                    // v28 FIX: release the previous mapping when the note OR the zone changes. Comparing only the note left a
                    // voice hanging forever if Split was toggled between two NoteOns of the same key (lead octave 0).
                    let old = self.nmap[k];
                    if old < NM_DROP && (mapped != Some(old) || self.nzone[k] != lead) {
                        if self.nzone[k] { self.note_off(old, true); }
                        else { self.perf.track_off(old, self.latch); if !self.perf_act { self.note_off(old, false); } }
                    }
                    match mapped {
                        Some(m) => {
                            self.nmap[k] = m; self.nzone[k] = lead;
                            if lead { self.note_on(m, v, true); } // lead plays straight on the voices, never through chord/arp/latch
                            else { self.perf.track_on(m, v, self.latch); if !self.perf_act { self.note_on(m, v, false); } }
                        }
                        None => { self.nmap[k] = NM_DROP; self.nzone[k] = false; }
                    }
                }
                Some(Event::NoteOff(n)) => {
                    let k = (n as usize).min(127);
                    let m = std::mem::replace(&mut self.nmap[k], NM_NONE);
                    let lead = std::mem::replace(&mut self.nzone[k], false);
                    if m == NM_DROP { continue; }
                    if lead { self.note_off(m, true); continue; }
                    let m = if m == NM_NONE { n } else { m };
                    self.perf.track_off(m, self.latch); if !self.perf_act { self.note_off(m, false); }
                }
                Some(Event::AllOff) => { self.nmap = [NM_NONE; 128]; self.nzone = [false; 128]; self.perf.reset(); self.all_off(); }
                // AUDIT: a preset change used to call all_off(), which also cleared the sustain-pedal state while the pedal was still down
                Some(Event::SoundChange) => { self.release_voices(false); if self.perf_act { self.perf.resync(); } }
                Some(Event::Sustain(b)) => self.set_sustain(b),
                Some(Event::Loop(c)) => if let Some(cmd) = LoopCmd::from_u8(c) { self.looper.command(cmd, self.snap[LP_BARS] as usize, self.snap[BPM], self.sr, self.snap[DR_RUN] >= 0.5); },
                Some(Event::Drum(t, v)) => { let t = (t as usize).min(7); self.drums.trigger(t, v as f32 / 127.0 * self.snap[DR_V1 + t * 5]); }
                None => break,
            }
        }
    }

    /// v18: keep layer B's voices mirroring layer A's lifecycle, set the equal-power crossfade gains and refresh B's patch.
    fn sync_layer(&mut self) {
        // v26: with the split keyboard on, each zone can play Main (A), Layer B or the layer Blend, so B may be needed without LAYER_ON
        let layer_on = self.snap[LAYER_ON] >= 0.5;
        let split = self.snap[SPLIT_ON] >= 0.5;
        let (lo, up) = ((self.snap[SPLIT_LO] as usize).min(2), (self.snap[SPLIT_UP] as usize).min(2));
        self.lay_b = layer_on || (split && (lo == 1 || up == 1));
        if !self.lay_b {
            for (a, b) in self.voices.iter_mut().zip(self.voices_b.iter_mut()) { a.gmul = 1.0; b.active = false; b.gate = false; b.age = u64::MAX; }
            return;
        }
        self.shared.layer.read_consistent(&mut self.target_b);
        for i in 0..PARAM_COUNT {
            let r = self.target_b[i];
            if PARAMS[i].is_discrete() { self.snap_b[i] = r; } else { self.snap_b[i] += (r - self.snap_b[i]) * SMOOTH; }
        }
        let mix = self.snap[LAYER_MIX].clamp(0.0, 1.0);
        let velx = self.snap[LAYER_VEL] >= 0.5;
        for i in 0..MAX_VOICES {
            let (a, b) = (&mut self.voices[i], &mut self.voices_b[i]);
            // slider: one position for all notes; velocity mode: the mix is the crossover velocity, soft = A, hard = B
            let blend = if !layer_on { 0.0 } else if velx { ((a.vel - mix) * 2.0 + 0.5).clamp(0.0, 1.0) } else { mix };
            // 0 = Main only, 1 = Layer B only, 2 = the crossfade above; without the split every note uses the crossfade
            let zone = if split { if a.lead { up } else { lo } } else { 2 };
            let p = match zone { 0 => 0.0, 1 => 1.0, _ => blend };
            let (mut ga, gb) = ((p * std::f32::consts::FRAC_PI_2).cos(), (p * std::f32::consts::FRAC_PI_2).sin());
            if p >= 1.0 { ga = 0.0; } // exactly silent: A is then not rendered at all (see render_block)
            a.gmul = ga; b.gmul = gb;
            if a.active {
                // start B for a new note (or late, when the crossfade was opened while the key is held)
                if b.age != a.age { // (a B voice that already finished its own envelope is not restarted while A is still held)
                    let fresh = a.t_since == 0.0;
                    if gb > 1e-3 && (a.gate || fresh) {
                        b.start(a.note, (a.vel * 127.0).round() as u8, a.pitch, &self.snap_b, a.age);
                        b.lead = a.lead;
                        if !a.gate { b.release(); }
                    }
                } else if !a.gate && b.gate { b.release(); }
            } else if b.active && b.gate { b.release(); } // A finished: B must not outlive its key
            // a silent A (zone plays Layer B only) is never rendered, so it cannot finish by itself: retire it once released
            if a.active && ga == 0.0 && !a.gate && b.age == a.age { a.active = false; }
        }
    }

    #[cfg(test)] pub fn layer_active(&self) -> usize { self.voices_b.iter().filter(|v| v.active).count() }

    fn render_block(&mut self) {
        // v10: take one consistent copy of the whole parameter set (a preset load in flight keeps last block's values)
        self.shared.params.read_consistent(&mut self.target);
        for i in 0..PARAM_COUNT {
            let r = self.target[i];
            if PARAMS[i].is_discrete() { self.snap[i] = r; } else { self.snap[i] += (r - self.snap[i]) * SMOOTH; }
        }
        // v28 FIX: switching Poly <-> Mono/Legato (menu, undo, morph, MIDI CC) while keys were held left the poly voices
        // ringing forever, because mono NoteOff only looks at voice 0. Release everything and re-trigger the chord/arp stage.
        let mode_now = self.snap[MODE] as usize;
        if mode_now != self.last_mode { self.last_mode = mode_now; self.release_voices(false); self.perf.resync(); }
        self.drain_events();
        self.run_performance();
        self.sync_layer();
        let inv_sr = 1.0 / self.sr;
        let bpm = self.snap[BPM];
        let target_bend = self.shared.get_bend() * self.snap[BEND];
        self.bend_s += (target_bend - self.bend_s) * 0.3;
        for i in 0..4 {
            let rate = lfo_rate(&self.snap, i, bpm);
            let p = self.glob_lfo[i] + rate * BLOCK as f32 * inv_sr;
            self.glob_lfo[i] = p - p.floor();
        }
        let ecoef = [EnvCoef::from(&self.snap, &ENV[0], self.sr), EnvCoef::from(&self.snap, &ENV[1], self.sr), EnvCoef::from(&self.snap, &ENV[2], self.sr)];
        let g = self.snap[GLIDE];
        let glide_k = if g <= 0.0015 { 1.0 } else { 1.0 - (-(BLOCK as f32 * inv_sr) / (g * 0.25)).exp() };
        let mut bl = [0.0f32; BLOCK]; let mut br = [0.0f32; BLOCK];
        let mut nact = 0u32;
        if self.lay_b && self.voices_b.iter().any(|v| v.active) {
            // v18: layer B renders with its own patch (envelopes, LFOs, glide, modulation); effects stay the main patch's
            for i in 0..4 {
                let rate = lfo_rate(&self.snap_b, i, bpm);
                let p = self.glob_lfo_b[i] + rate * BLOCK as f32 * inv_sr;
                self.glob_lfo_b[i] = p - p.floor();
            }
            let ecoef_b = [EnvCoef::from(&self.snap_b, &ENV[0], self.sr), EnvCoef::from(&self.snap_b, &ENV[1], self.sr), EnvCoef::from(&self.snap_b, &ENV[2], self.sr)];
            let gb_ = self.snap_b[GLIDE];
            let glide_kb = if gb_ <= 0.0015 { 1.0 } else { 1.0 - (-(BLOCK as f32 * inv_sr) / (gb_ * 0.25)).exp() };
            let ctx = BlockCtx {
                snap: &self.snap_b, bank: &self.bank, user: &self.user, sr: self.sr, inv_sr, bpm,
                glob_lfo: self.glob_lfo_b, ecoef: ecoef_b, bend: self.bend_s,
                modwheel: self.shared.get_mod(), glide_k: glide_kb,
            };
            for v in self.voices_b.iter_mut() { if v.active { v.render(&ctx, &mut bl, &mut br); } }
        }
        {
            let ctx = BlockCtx {
                snap: &self.snap, bank: &self.bank, user: &self.user, sr: self.sr, inv_sr, bpm,
                glob_lfo: self.glob_lfo, ecoef, bend: self.bend_s,
                modwheel: self.shared.get_mod(), glide_k,
            };
            for v in self.voices.iter_mut() {
                if v.active { if v.gmul > 0.0 { v.render(&ctx, &mut bl, &mut br); } nact += 1; } // gmul == 0: layer-B-only note, A stays silent and unrendered
            }
        }
        // safety net: never let a NaN/inf reach the FX state or the speakers
        if bl.iter().chain(br.iter()).any(|x| !x.is_finite()) {
            for v in self.voices.iter_mut().chain(self.voices_b.iter_mut()) { v.active = false; }
            bl = [0.0; BLOCK]; br = [0.0; BLOCK];
        }
        self.shared.voices.store(nact, Ordering::Relaxed);
        self.shared.loop_state.store(self.looper.ui_state(), Ordering::Relaxed);
        // v10: tempo is frozen while any loop content exists
        self.shared.params.set_bpm_lock(self.looper.state != LState::Empty);
        self.shared.loop_pos.store(self.looper.progress().to_bits(), Ordering::Relaxed);
        self.shared.drum_step.store(if self.drums.cur_step >= 0 { self.drums.cur_step as u32 } else { u32::MAX }, Ordering::Relaxed);
        self.fx.begin_block(&self.snap, bpm);
        let m = self.snap[MASTER];
        let mg = m * m * 2.0;
        // drum machine renders into its own block, mixed ahead of the master (it skips the synth FX chain)
        let (mut dl, mut dr) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        self.drums.process(&self.snap, bpm, self.sr, &mut dl, &mut dr);
        // v12: recording is quantized to the drum bar; while the drums are stopped nothing waits for a bar
        if self.drums.bar_fired || self.snap[DR_RUN] < 0.5 { self.looper.on_bar(); }
        self.looper.background();
        let lvol = self.snap[LP_VOL];
        let rec = self.shared.rec_on.load(Ordering::Acquire);
        for i in 0..BLOCK {
            let (l, r) = self.fx.process(bl[i], br[i]);
            let (l, r) = ((l + dl[i]) * mg, (r + dr[i]) * mg);
            // AUDIT: a non-finite sample must never reach the looper buffer or the speakers
            let (l, r) = if l.is_finite() && r.is_finite() { (l, r) } else { (0.0, 0.0) };
            // the looper records the live mix (never its own playback) and adds the loop back in
            let (ll, lr) = self.looper.process(l, r, lvol);
            let l = soft_clip(l + ll); let r = soft_clip(r + lr);
            self.stage_l[i] = l; self.stage_r[i] = r;
            // v17: WAV recorder tap (lock-free). v28 FIX: push whole frames only - if L fitted and R did not, every later
            // sample of the take landed in the wrong channel. (Single producer, so the free space cannot shrink under us.)
            if rec { record_frame(&self.shared.rec_q, &self.shared.rec_drop, l, r); }
            self.pk_l = (self.pk_l * 0.9998).max(l.abs());
            self.pk_r = (self.pk_r * 0.9998).max(r.abs());
            self.scope_ctr += 1;
            if self.scope_ctr & 3 == 0 {
                let p = self.shared.scope_pos.load(Ordering::Relaxed);
                self.shared.scope[p % SCOPE_LEN].store((0.5 * (l + r)).to_bits(), Ordering::Relaxed);
                self.shared.scope_pos.store((p + 1) % SCOPE_LEN, Ordering::Relaxed);
            }
        }
    }

    /// Fill an interleaved stereo buffer (len must be even).
    pub fn fill(&mut self, out: &mut [f32]) {
        let mut idx = 0;
        while idx + 1 < out.len() {
            if self.pos >= BLOCK { self.render_block(); self.pos = 0; }
            let n = ((out.len() - idx) / 2).min(BLOCK - self.pos);
            for j in 0..n {
                out[idx + 2 * j] = self.stage_l[self.pos + j];
                out[idx + 2 * j + 1] = self.stage_r[self.pos + j];
            }
            idx += 2 * n; self.pos += n;
        }
        self.shared.peak_l.store(self.pk_l.to_bits(), Ordering::Relaxed);
        self.shared.peak_r.store(self.pk_r.to_bits(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod v28_tests {
    use super::*;

    fn engine(v: &[f32]) -> (Arc<Shared>, Engine) {
        let sh = Shared::new();
        sh.params.load(v);
        let e = Engine::new(48000.0, sh.clone(), Arc::new(WaveBank::generate()));
        (sh, e)
    }
    fn run(e: &mut Engine, blocks: usize) { let mut b = [0.0f32; BLOCK * 2]; for _ in 0..blocks { e.fill(&mut b); } }
    fn gated(e: &Engine) -> usize { e.voices.iter().filter(|v| v.active && v.gate).count() }

    #[test]
    fn mode_change_with_keys_held_never_leaves_a_stuck_voice() {
        let (sh, mut e) = engine(&default_patch());
        for n in [60, 64, 67] { sh.note_on(n, 100); }
        run(&mut e, 4);
        assert_eq!(gated(&e), 3);
        sh.params.set(MODE, 1.0);
        run(&mut e, 4);
        for n in [60, 64, 67] { sh.note_off(n); }
        run(&mut e, 4);
        assert_eq!(gated(&e), 0);
    }

    #[test]
    fn repeated_note_on_across_a_split_toggle_releases_the_old_voice() {
        let mut v = default_patch(); v[SPLIT_KEY] = 48.0; v[SPLIT_OCT] = 0.0;
        let (sh, mut e) = engine(&v);
        sh.note_on(60, 100); run(&mut e, 4);
        sh.params.set(SPLIT_ON, 1.0); run(&mut e, 4);
        sh.note_on(60, 100); run(&mut e, 4);
        sh.note_off(60); run(&mut e, 4);
        assert_eq!(gated(&e), 0);
    }

    #[test]
    fn a_new_engine_keeps_the_imported_wavetables() {
        let sh = Shared::new();
        let t = UserTable::from_frames("r", &[vec![0.0, 1.0, 0.0, -1.0]]).unwrap();
        assert!(sh.install_table(2, Arc::new(t)));
        while sh.wt_in.pop().is_some() {} // the previous (lost) engine already consumed the hand-over
        let e = Engine::new(48000.0, sh, Arc::new(WaveBank::generate()));
        assert!(e.user[2].is_some());
    }

    #[test]
    fn layer_release_tail_is_not_cut_by_the_next_note() {
        let mut v = default_patch(); v[LAYER_ON] = 1.0; v[LAYER_MIX] = 0.5; v[ENV[0].r] = 0.005;
        let sh = Shared::new();
        sh.params.load(&v);
        let mut b = default_patch(); b[ENV[0].r] = 3.0;
        sh.layer.load(&b);
        let mut e = Engine::new(48000.0, sh.clone(), Arc::new(WaveBank::generate()));
        sh.note_on(60, 100); run(&mut e, 20);
        sh.note_off(60); run(&mut e, 200); // A has finished, B is still releasing
        sh.note_on(64, 100); run(&mut e, 4);
        assert_eq!(e.layer_active(), 2);
    }

    #[test]
    fn recorder_tap_never_splits_a_stereo_frame() {
        let q = crossbeam_queue::ArrayQueue::new(5);
        let d = std::sync::atomic::AtomicU32::new(0);
        for _ in 0..4 { record_frame(&q, &d, 0.1, 0.2); }
        assert_eq!((q.len(), d.load(Ordering::Relaxed)), (4, 2));
    }
}
