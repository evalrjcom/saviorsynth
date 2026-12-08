//! Preset morphing (v15): blends the *sound* of two captured patches A and B.
//!
//! * continuous parameters are interpolated in their own normalized space (so cutoff / times / rates blend on their
//!   natural log curve instead of jumping in the top octave);
//! * switch-type parameters (Int / Enum / Bool: waveform, warp mode, filter type, ...) cannot be half-way, so they flip
//!   from A to B at 50 %;
//! * only parameters selected by `is_sound` take part - tempo, drums, looper, transpose/key and the chord/arp stage are left
//!   exactly as they are;
//! * t <= 0 returns A's values and t >= 1 returns B's values bit-exactly (no round-trip rounding at the ends).

use crate::params::{Kind, PARAMS, PARAM_COUNT};

/// Returns a full parameter vector: `cur` with every sound parameter replaced by the A/B blend at position `t` (0..1).
pub fn morph(a: &[f32], b: &[f32], cur: &[f32], t: f32, is_sound: impl Fn(usize) -> bool) -> Vec<f32> {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
    let mut out = cur.to_vec();
    for i in 0..PARAM_COUNT.min(a.len()).min(b.len()).min(out.len()) {
        if !is_sound(i) { continue; }
        let (va, vb) = (a[i], b[i]);
        let def = &PARAMS[i];
        out[i] = if t <= 0.0 { va }
        else if t >= 1.0 { vb }
        else if va == vb { va }
        else if def.is_discrete() || matches!(def.kind, Kind::Bool) { if t < 0.5 { va } else { vb } }
        else { let (na, nb) = (def.to_norm(va), def.to_norm(vb)); def.from_norm(na + (nb - na) * t) };
        out[i] = def.clamp(out[i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;
    fn all(_: usize) -> bool { true }

    #[test]
    fn endpoints_are_exact_and_midpoint_blends() {
        let a = default_patch();
        let mut b = default_patch();
        b[A_LEVEL] = 0.25; b[MASTER] = 0.2; b[A_WT] = 5.0; b[F_CUT] = 8000.0;
        let cur = default_patch();
        assert_eq!(morph(&a, &b, &cur, 0.0, all), a);
        assert_eq!(morph(&a, &b, &cur, 1.0, all), b);
        assert_eq!(morph(&a, &b, &cur, -3.0, all), a, "t is clamped");
        assert_eq!(morph(&a, &b, &cur, 9.0, all), b);
        assert_eq!(morph(&a, &b, &cur, f32::NAN, all), a, "NaN position is treated as 0");
        let m = morph(&a, &b, &cur, 0.5, all);
        assert!((m[MASTER] - 0.5 * (a[MASTER] + b[MASTER])).abs() < 1e-5, "linear params blend linearly");
        assert_eq!(m[A_WT], 5.0, "switch parameters flip at 50 %");
        assert_eq!(morph(&a, &b, &cur, 0.49, all)[A_WT], a[A_WT]);
    }

    #[test]
    fn exp_parameters_blend_geometrically() {
        let mut a = default_patch(); let mut b = default_patch();
        a[F_CUT] = 100.0; b[F_CUT] = 10000.0;
        let m = morph(&a, &b, &a, 0.5, all)[F_CUT];
        assert!((m / 1000.0 - 1.0).abs() < 0.02, "geometric mean of 100 and 10000 is 1000, got {m}");
    }

    #[test]
    fn only_sound_parameters_move() {
        let mut a = default_patch(); let mut b = default_patch();
        a[A_LEVEL] = 0.1; b[A_LEVEL] = 0.9; a[BPM] = 80.0; b[BPM] = 160.0; b[TRANSPOSE] = 7.0; b[CH_MODE] = 3.0;
        let mut cur = default_patch(); cur[BPM] = 133.0; cur[TRANSPOSE] = -2.0; cur[CH_MODE] = 1.0;
        let sound = |i: usize| { let k = PARAMS[i].key; !(k == "BPM" || k == "TRANSPOSE" || k.starts_with("CH_")) };
        let m = morph(&a, &b, &cur, 0.7, sound);
        assert_eq!((m[BPM], m[TRANSPOSE], m[CH_MODE]), (133.0, -2.0, 1.0), "tempo / transpose / stage stay as they are");
        assert!((m[A_LEVEL] - 0.66).abs() < 1e-4);
    }

    #[test]
    fn every_factory_pair_morphs_to_valid_values() {
        let list = crate::presets::factory();
        let sound = |i: usize| PARAMS[i].key != "BPM";
        for w in list.windows(2) {
            for t in [0.1f32, 0.37, 0.5, 0.93] {
                let m = morph(&w[0].vals, &w[1].vals, &w[0].vals, t, sound);
                for i in 0..PARAM_COUNT {
                    assert!(m[i].is_finite() && m[i] >= PARAMS[i].min && m[i] <= PARAMS[i].max, "{} -> {} t={t} {}", w[0].name, w[1].name, PARAMS[i].key);
                    if PARAMS[i].is_discrete() { assert_eq!(m[i], m[i].round()); }
                }
            }
        }
    }

    #[test]
    fn short_or_mismatched_inputs_never_panic() {
        let a = default_patch();
        let short = vec![0.0f32; 3];
        let m = morph(&a, &short, &a, 0.5, all);
        assert_eq!(m.len(), a.len());
        assert!(morph(&[], &[], &[], 0.5, all).is_empty());
    }
}
