//! v21: objective sound-quality measurements (`--alias-report`).
//! Aliasing is measured with a *bin-aligned* test: a single note is rendered with unison / modulation / time-based effects off,
//! a 4-term Blackman-Harris windowed FFT is taken, and the energy that is NOT within a few bins of a harmonic of the note
//! (folded back from above Nyquist, or created by a non-linearity) is compared with the energy that is.
//! The result is "alias-to-signal ratio" in dB (more negative = cleaner).

use crate::offline::render;
use crate::params::*;
use crate::wavetable::WaveBank;
use std::f64::consts::PI;
use std::sync::Arc;

const N: usize = 32768;

/// Magnitude-squared spectrum (bins 0..N/2) of `x[..N]` with a Blackman-Harris window.
fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let n = N;
    let (a0, a1, a2, a3) = (0.35875, 0.48829, 0.14128, 0.01168);
    let mut re: Vec<f64> = (0..n).map(|i| {
        let t = 2.0 * PI * i as f64 / (n - 1) as f64;
        x[i] as f64 * (a0 - a1 * t.cos() + a2 * (2.0 * t).cos() - a3 * (3.0 * t).cos())
    }).collect();
    let mut im = vec![0.0f64; n];
    // iterative radix-2 FFT
    let mut j = 0usize;
    for i in 1..n { let mut bit = n >> 1; while j & bit != 0 { j ^= bit; bit >>= 1; } j |= bit; if i < j { re.swap(i, j); im.swap(i, j); } }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for s in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (ur, ui) = (re[s + k], im[s + k]);
                let (vr, vi) = (re[s + k + len / 2] * cr - im[s + k + len / 2] * ci, re[s + k + len / 2] * ci + im[s + k + len / 2] * cr);
                re[s + k] = ur + vr; im[s + k] = ui + vi; re[s + k + len / 2] = ur - vr; im[s + k + len / 2] = ui - vi;
                let t = cr * wr - ci * wi; ci = cr * wi + ci * wr; cr = t;
            }
        }
        len <<= 1;
    }
    (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// Alias-to-signal ratio in dB for `tweaks` applied to a plain single-oscillator patch playing `note`.
pub fn alias_db(bank: &Arc<WaveBank>, tweaks: &[(usize, f32)], note: u8, sr: f32) -> f64 {
    let mut v = default_patch();
    v[A_ON] = 1.0; v[A_LEVEL] = 0.35; v[A_UNI] = 1.0; v[F_ON] = 0.0; v[B_ON] = 0.0; v[MASTER] = 0.5;
    for (i, x) in tweaks { v[*i] = *x; }
    let buf = render(bank, &v, &[note], 1.6, 10.0, sr);
    // mono, skip the first 0.5 s (envelope / smoothing settle)
    let start = (0.5 * sr) as usize;
    let mono: Vec<f32> = (0..N).map(|i| 0.5 * (buf[(start + i) * 2] + buf[(start + i) * 2 + 1])).collect();
    let ps = power_spectrum(&mono);
    let f0 = 440.0 * 2f64.powf((note as f64 - 69.0) / 12.0);
    let bin_hz = sr as f64 / N as f64;
    let hb = f0 / bin_hz; // harmonic spacing in bins
    let (mut sig, mut alias) = (0.0f64, 0.0f64);
    for (k, p) in ps.iter().enumerate().skip(8) {
        // distance (in bins) to the nearest harmonic of f0
        let m = (k as f64 / hb).round().max(1.0);
        let d = (k as f64 - m * hb).abs();
        if d <= 5.0 { sig += p; } else { alias += p; }
    }
    10.0 * (alias.max(1e-30) / sig.max(1e-30)).log10()
}

/// (name, alias dB at note 84, alias dB at note 96)
pub fn alias_report(bank: &Arc<WaveBank>, sr: f32) -> Vec<(String, f64, f64)> {
    let saw = [(A_WT, 1.0)]; // Analog Saw>Sq (pos 0 = saw)
    let mut sc: Vec<(String, Vec<(usize, f32)>)> = vec![("Saw wavetable".into(), saw.to_vec())];
    for (name, mode, amt) in [("Warp Sync 0.7", 1.0, 0.7), ("Warp Bend+ 0.8", 2.0, 0.8), ("Warp Bend- 0.8", 3.0, 0.8), ("Warp PWM 0.5", 4.0, 0.5), ("Warp Mirror 0.8", 5.0, 0.8), ("Warp Quantize 0.8", 6.0, 0.8)] {
        sc.push((name.into(), vec![(A_WT, 1.0), (A_WMODE, mode), (A_WARP, amt)]));
    }
    for (name, ty) in [("Dist Soft drive 1.0", 0.0), ("Dist Hard drive 1.0", 1.0), ("Dist Fold drive 1.0", 2.0), ("Dist Tube drive 1.0", 3.0)] {
        sc.push((name.into(), vec![(A_WT, 1.0), (D_ON, 1.0), (D_TYPE, ty), (D_DRIVE, 1.0), (D_MIX, 1.0)]));
    }
    sc.push(("FM B->A 0.5 (B +1 oct)".into(), vec![(A_WT, 0.0), (B_ON, 1.0), (B_WT, 0.0), (B_OCT, 1.0), (B_LEVEL, 0.0), (A_FMIN, 0.5)]));
    sc.push(("Feedback FM 1.0".into(), vec![(A_WT, 0.0), (A_FB, 1.0)]));
    sc.push(("Filter drive 1.0 (LP24 open)".into(), vec![(A_WT, 1.0), (F_ON, 1.0), (F_TYPE, 1.0), (F_CUT, 16000.0), (F_RES, 0.3), (F_DRIVE, 1.0)]));
    sc.push(("Filter drive 1.0 (LP24 4 kHz)".into(), vec![(A_WT, 1.0), (F_ON, 1.0), (F_TYPE, 1.0), (F_CUT, 4000.0), (F_RES, 0.3), (F_DRIVE, 1.0)]));
    sc.into_iter().map(|(n, t)| { let a = alias_db(bank, &t, 84, sr); let b = alias_db(bank, &t, 96, sr); (n, a, b) }).collect()
}

pub fn print_report(bank: &Arc<WaveBank>, sr: f32) {
    println!("alias-to-signal ratio, bin-aligned FFT test at {sr} Hz (lower = cleaner)");
    println!("{:<34} {:>10} {:>10}", "scenario", "C6 (dB)", "C7 (dB)");
    for (n, a, b) in alias_report(bank, sr) { println!("{:<34} {:>10.1} {:>10.1}", n, a, b); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank() -> Arc<WaveBank> { Arc::new(WaveBank::generate()) }

    #[test]
    fn oversampled_distortion_and_warp_stay_clean() {
        let b = bank();
        let soft = alias_db(&b, &[(A_WT, 1.0), (D_ON, 1.0), (D_TYPE, 0.0), (D_DRIVE, 1.0), (D_MIX, 1.0)], 84, 48000.0);
        assert!(soft < -32.0, "soft clip alias {soft} dB");
        let bend = alias_db(&b, &[(A_WT, 1.0), (A_WMODE, 2.0), (A_WARP, 0.8)], 84, 48000.0);
        assert!(bend < -26.0, "bend alias {bend} dB");
    }

    #[test]
    fn ladder_filters_are_stable_and_finite_at_extreme_settings() {
        let b = bank();
        for ty in [6.0f32, 7.0] {
            for (cut, res, drv) in [(20.0, 1.0, 1.0), (200.0, 1.0, 1.0), (8000.0, 1.0, 0.0), (20000.0, 0.99, 1.0), (60.0, 0.0, 0.0)] {
                let mut v = default_patch();
                v[A_ON] = 1.0; v[F_ON] = 1.0; v[F_TYPE] = ty; v[F_CUT] = cut; v[F_RES] = res; v[F_DRIVE] = drv;
                let buf = render(&b, &v, &[48, 72], 1.0, 0.8, 48000.0);
                let peak = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(buf.iter().all(|x| x.is_finite()), "non-finite: type {ty} cut {cut} res {res}");
                assert!(peak < 8.0, "unstable: type {ty} cut {cut} res {res} peak {peak}");
            }
        }
    }

    #[test]
    fn ladder_24_attenuates_above_cutoff_more_than_ladder_12() {
        let b = bank();
        let rms = |ty: f32| {
            let mut v = default_patch();
            v[A_ON] = 1.0; v[A_WT] = 1.0; v[F_ON] = 1.0; v[F_TYPE] = ty; v[F_CUT] = 500.0; v[F_RES] = 0.1;
            let buf = render(&b, &v, &[72], 0.8, 10.0, 48000.0);
            let s = &buf[20000..];
            (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt()
        };
        assert!(rms(6.0) < rms(7.0), "24 dB ladder should be quieter than 12 dB at a high note");
    }

    fn patch(tweaks: &[(usize, f32)]) -> Vec<f32> {
        let mut v = default_patch();
        v[A_ON] = 1.0; v[A_UNI] = 1.0; v[A_WT] = 1.0; v[F_ON] = 0.0; v[B_ON] = 0.0;
        for (i, x) in tweaks { v[*i] = *x; }
        v
    }
    fn rms(b: &[f32]) -> f32 { (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt() }
    fn diff_rms(a: &[f32], b: &[f32]) -> f32 { rms(&a.iter().zip(b).map(|(x, y)| x - y).collect::<Vec<_>>()) }

    #[test]
    fn morph_modes_step_ease_and_crossfade() {
        let b = bank();
        let fr = |i: f32| i / 31.0;
        let r = |mode: f32, pos: f32| render(&b, &patch(&[(A_MORPH, mode), (A_POS, pos)]), &[57], 0.5, 10.0, 48000.0);
        // Stepped: 16.2 rounds to frame 16, identical to sitting exactly on frame 16
        let (s1, s2) = (r(2.0, fr(16.2)), r(2.0, fr(16.0)));
        assert!(diff_rms(&s1, &s2) < 1e-5, "stepped should snap to the nearest frame");
        // Crossfade and Smooth differ between frames, agree on frames
        let (c, e) = (r(0.0, fr(16.25)), r(1.0, fr(16.25)));
        assert!(diff_rms(&c, &e) > 1e-4 * rms(&c).max(1e-3), "smooth must ease differently from linear");
        assert!(diff_rms(&r(0.0, fr(16.0)), &r(1.0, fr(16.0))) < 1e-5);
        assert!(c.iter().chain(e.iter()).all(|x| x.is_finite()));
    }

    #[test]
    fn fm_matrix_modulates_and_feedback_is_bounded() {
        let b = bank();
        let plain = render(&b, &patch(&[(B_ON, 1.0), (B_OCT, 1.0), (B_LEVEL, 0.0)]), &[60], 0.5, 10.0, 48000.0);
        let fm = render(&b, &patch(&[(B_ON, 1.0), (B_OCT, 1.0), (B_LEVEL, 0.0), (A_FMIN, 0.6)]), &[60], 0.5, 10.0, 48000.0);
        assert!(diff_rms(&plain, &fm) > 0.1 * rms(&plain), "B should phase-modulate A even at level 0");
        // and the other direction
        let fm2 = render(&b, &patch(&[(A_LEVEL, 0.0), (B_ON, 1.0), (B_WT, 1.0), (B_FMIN, 0.6)]), &[60], 0.5, 10.0, 48000.0);
        assert!(rms(&fm2) > 0.01);
        for (fmin, fb) in [(1.0, 1.0), (1.0, 0.0), (0.0, 1.0)] {
            let v = patch(&[(A_UNI, 7.0), (A_FMIN, fmin), (A_FB, fb), (B_ON, 1.0), (B_UNI, 7.0), (B_FMIN, fmin), (B_FB, fb)]);
            let buf = render(&b, &v, &[36, 60, 84, 96], 1.0, 0.6, 48000.0);
            let peak = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(buf.iter().all(|x| x.is_finite()) && peak < 6.0, "fmin {fmin} fb {fb} peak {peak}");
        }
    }

    #[test]
    fn fm_stays_reasonably_clean() {
        let b = bank();
        let a = alias_db(&b, &[(A_WT, 0.0), (B_ON, 1.0), (B_OCT, 1.0), (B_LEVEL, 0.0), (A_FMIN, 0.5)], 84, 48000.0);
        assert!(a < -12.0, "FM alias {a} dB");
    }

    fn tex_patch(ty: f32, color: f32, dens: f32) -> Vec<f32> {
        let mut v = default_patch();
        v[A_ON] = 0.0; v[B_ON] = 0.0; v[F_ON] = 0.0; v[NOISE_ON] = 0.0;
        v[TEX_ON] = 1.0; v[TEX_TYPE] = ty; v[TEX_LEVEL] = 1.0; v[TEX_COLOR] = color; v[TEX_DENS] = dens; v[F_RN] = 0.0;
        v
    }
    fn tone(buf: &[f32], hz: f64, sr: f64) -> f64 {
        let w = 2.0 * PI * hz / sr;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, f) in buf.chunks(2).enumerate().skip(4800) { re += f[0] as f64 * (w * i as f64).cos(); im += f[0] as f64 * (w * i as f64).sin(); }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn texture_types_are_audible_bounded_and_deterministically_finite() {
        let b = bank();
        for ty in 0..4 {
            for (color, dens) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
                let buf = render(&b, &tex_patch(ty as f32, color, dens), &[48, 72, 96], 1.0, 0.7, 48000.0);
                let peak = buf.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(buf.iter().all(|x| x.is_finite()) && peak < 6.0, "type {ty} color {color} dens {dens} peak {peak}");
                assert!(rms(&buf[9600..40000]) > 1e-4, "type {ty} color {color} dens {dens} is silent");
            }
        }
        // switched off: contributes nothing
        let mut off = tex_patch(0.0, 0.5, 0.5); off[TEX_ON] = 0.0;
        assert!(rms(&render(&b, &off, &[60], 0.5, 0.5, 48000.0)) < 1e-6);
    }

    #[test]
    fn pitched_noise_and_tuned_crackle_follow_the_note() {
        let b = bank();
        for ty in [0.0f32, 2.0] {
            let lo = render(&b, &tex_patch(ty, 0.9, 1.0), &[60], 1.5, 5.0, 48000.0);
            let hi = render(&b, &tex_patch(ty, 0.9, 1.0), &[72], 1.5, 5.0, 48000.0);
            let (f60, f72) = (261.6256, 523.2511);
            assert!(tone(&lo, f60, 48000.0) > 2.0 * tone(&lo, f72, 48000.0), "type {ty}: C4 should peak near 262 Hz");
            assert!(tone(&hi, f72, 48000.0) > 2.0 * tone(&hi, f60, 48000.0), "type {ty}: C5 should peak near 523 Hz");
        }
    }
}
