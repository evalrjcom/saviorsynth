//! v21: half-band oversampling building blocks (no allocation after construction, real-time safe).
//! `Dec2` decimates by 2 (anti-alias FIR), `Up2` interpolates by 2 (anti-image FIR) and `Over4` chains two of each
//! around a non-linearity so waveshapers can run at 4x the sample rate. The FIRs are Blackman-windowed half-band
//! designs (every second tap is zero, the centre tap is 0.5), normalized to exactly unity gain at DC.

use std::f64::consts::PI;

pub const MAX_M: usize = 16; // longest supported half-band (2*MAX_M odd taps)

/// Odd-tap weights `c[j]` for offsets +-(2j+1); the centre tap is 0.5.
fn design(m: usize) -> [f32; MAX_M] {
    let mut c = [0.0f64; MAX_M];
    let mut sum = 0.0;
    for j in 0..m {
        let n = (2 * j + 1) as f64;
        let ideal = (if j % 2 == 0 { 1.0 } else { -1.0 }) / (PI * n);
        // Blackman window over the full filter length (offsets up to 2m)
        let t = n / (2.0 * m as f64); // 0..1
        let w = 0.42 + 0.5 * (PI * t).cos() + 0.08 * (2.0 * PI * t).cos();
        c[j] = ideal * w; sum += c[j];
    }
    let scale = 0.25 / sum; // 0.5 + 2*sum(c) must be exactly 1 at DC
    let mut out = [0.0f32; MAX_M];
    for j in 0..m { out[j] = (c[j] * scale) as f32; }
    out
}

/// Decimate by 2: push two input samples (older first), get one output sample. Latency = m samples at the output rate.
#[derive(Clone)]
pub struct Dec2 { m: usize, c: [f32; MAX_M], h: [f32; 128], pos: usize }

impl Dec2 {
    pub fn new(m: usize) -> Dec2 { let m = m.clamp(1, MAX_M); Dec2 { m, c: design(m), h: [0.0; 128], pos: 0 } }
    #[inline]
    pub fn push(&mut self, a: f32, b: f32) -> f32 {
        self.h[self.pos & 127] = a; self.h[(self.pos + 1) & 127] = b; self.pos = (self.pos + 2) & 127;
        // newest sample is at pos-1; the centre tap sits 2m samples before it
        let ctr = self.pos.wrapping_sub(2 + 2 * self.m); // even-aligned centre => integer delay of m output samples
        let mut acc = 0.5 * self.h[ctr & 127];
        for j in 0..self.m {
            let o = 2 * j + 1;
            acc += self.c[j] * (self.h[ctr.wrapping_sub(o) & 127] + self.h[ctr.wrapping_add(o) & 127]);
        }
        acc
    }
    pub fn latency(&self) -> usize { self.m }
    pub fn reset(&mut self) { self.h = [0.0; 128]; }
}

/// Interpolate by 2: push one input sample, get two output samples (older first). Latency = m input samples.
#[derive(Clone)]
pub struct Up2 { m: usize, c: [f32; MAX_M], h: [f32; 64], pos: usize }

impl Up2 {
    pub fn new(m: usize) -> Up2 { let m = m.clamp(1, MAX_M); Up2 { m, c: design(m), h: [0.0; 64], pos: 0 } }
    #[inline]
    pub fn push(&mut self, x: f32) -> (f32, f32) {
        self.h[self.pos & 63] = x; self.pos = (self.pos + 1) & 63;
        let newest = self.pos.wrapping_sub(1);
        let k = newest.wrapping_sub(self.m); // the input sample the pair is centred on
        let even = self.h[k & 63];
        let mut odd = 0.0;
        for j in 0..self.m { odd += self.c[j] * (self.h[k.wrapping_sub(j) & 63] + self.h[k.wrapping_add(1 + j) & 63]); }
        (even, 2.0 * odd)
    }
    pub fn reset(&mut self) { self.h = [0.0; 64]; }
}

/// 4x oversampled processing of one channel around a memoryless (or stateful) function.
#[derive(Clone)]
pub struct Over4 { ua: Up2, ub: Up2, db: Dec2, da: Dec2 }

impl Over4 {
    pub const MA: usize = 10; // 2x stage (39 taps)
    pub const MB: usize = 6;  // 4x stage (23 taps)
    pub fn new() -> Over4 { Over4 { ua: Up2::new(Self::MA), ub: Up2::new(Self::MB), db: Dec2::new(Self::MB), da: Dec2::new(Self::MA) } }
    /// Total delay in base-rate samples.
    pub fn latency() -> usize { 2 * Self::MA + Self::MB }
    #[inline]
    pub fn process(&mut self, x: f32, f: &mut impl FnMut(f32) -> f32) -> f32 {
        let (a0, a1) = self.ua.push(x);              // 2x samples
        let (b0, b1) = self.ub.push(a0);             // 4x samples, first pair
        let (b2, b3) = self.ub.push(a1);             // 4x samples, second pair
        let (y0, y1, y2, y3) = (f(b0), f(b1), f(b2), f(b3));
        let d0 = self.db.push(y0, y1);               // back to 2x
        let d1 = self.db.push(y2, y3);
        self.da.push(d0, d1)                         // back to 1x
    }
    pub fn reset(&mut self) { self.ua.reset(); self.ub.reset(); self.db.reset(); self.da.reset(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, n: usize) -> Vec<f32> { (0..n).map(|i| (2.0 * std::f32::consts::PI * f * i as f32).sin()).collect() }
    fn rms(x: &[f32]) -> f32 { (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt() }

    #[test]
    fn identity_chain_is_transparent_in_band_and_delays_by_latency() {
        let mut o = Over4::new();
        let x = sine(0.05, 4000); // 2.4 kHz at 48k
        let y: Vec<f32> = x.iter().map(|&v| o.process(v, &mut |s| s)).collect();
        let lat = Over4::latency();
        let err: f32 = (500..3500).map(|i| (y[i] - x[i - lat]).abs()).fold(0.0, f32::max);
        assert!(err < 0.01, "in-band error {err}");
    }

    #[test]
    fn dc_gain_is_unity() {
        let mut o = Over4::new();
        let mut last = 0.0;
        for _ in 0..400 { last = o.process(0.5, &mut |s| s); }
        assert!((last - 0.5).abs() < 1e-4, "{last}");
    }

    #[test]
    fn decimator_rejects_content_above_the_new_nyquist() {
        // 2x-rate sine at 0.35 of the *2x* rate (= 0.7 of the output Nyquist... i.e. above it) must vanish; 0.1 must pass
        let mut d = Dec2::new(12);
        let hi = sine(0.35, 4000); let lo = sine(0.10, 4000);
        let yh: Vec<f32> = (0..1900).map(|i| d.push(hi[2 * i], hi[2 * i + 1])).collect();
        let mut d = Dec2::new(12);
        let yl: Vec<f32> = (0..1900).map(|i| d.push(lo[2 * i], lo[2 * i + 1])).collect();
        assert!(rms(&yh[200..]) < 0.01, "stopband {}", rms(&yh[200..]));
        assert!(rms(&yl[200..]) > 0.65, "passband {}", rms(&yl[200..]));
    }
}
