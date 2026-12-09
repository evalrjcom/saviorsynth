//! v20: modern flagship-hardware and premium-plugin archetypes (Prophet-6/Rev2, OB-6, Moog One/Sub 37/Matriarch, Virus, Blofeld/Quantum,
//! Nord Lead, Peak, Kronos, Jupiter-X, Montage, Digitone ... and Omnisphere / Massive / Razor / Absynth / Zebra / Hive / Pigments / Vital /
//! Spire / Nexus style instruments). Original patches that aim at each instrument's *character* on this engine; no samples, vendor presets
//! or circuit models are used, and the names only say which sound a patch is going for.

use super::super::{Preset, B};

pub fn add(out: &mut Vec<Preset>) {
    macro_rules! p {
        ($cat:expr, $name:expr, |$b:ident| $body:block) => {{ let mut $b = B::new($name); $body; out.push($b.done($cat)); }};
    }
    // shared recipes
    fn poly_pad(b: &mut B, cut: f32) { b.saw('A', 3.0, 0.14, 0.55).osc('B', "Pulse Width", 0.5, 3.0, 0.12, 0.45).n("B_FINE", 6.0).n("A_RAND", 0.8)
        .filt("LP 24", cut, 0.12).env(1, 0.45, 1.0, 1.0, 1.1).chorus(0.45).reverb(0.65, 0.3); }
    fn brass(b: &mut B, cut: f32) { b.saw('A', 3.0, 0.1, 0.6).saw('B', 3.0, 0.1, 0.5).n("B_FINE", 7.0).filt("LP 24", cut, 0.15).n("F_ENV", 0.45)
        .env(2, 0.07, 0.5, 0.5, 0.3).env(1, 0.04, 0.9, 0.9, 0.25).chorus(0.25).reverb(0.4, 0.15); }
    fn pluck(b: &mut B, cut: f32, dec: f32) { b.saw('A', 3.0, 0.12, 0.6).osc('B', "Pulse Width", 0.4, 1.0, 0.0, 0.4).filt("LP 24", cut, 0.25).n("F_ENV", 0.6)
        .env(2, 0.001, dec, 0.0, 0.2).env(1, 0.002, dec * 1.6, 0.0, 0.25).chorus(0.25).delay("1/8.", 0.3, 0.18).reverb(0.45, 0.2); }
    fn bass(b: &mut B, cut: f32, res: f32) { b.saw('A', 2.0, 0.1, 0.7).osc('B', "Pulse Width", 0.5, 1.0, 0.0, 0.5).n("B_OCT", -1.0).on("SUB_ON", true).n("SUB_LEVEL", 0.35)
        .filt("LP 24", cut, res).n("F_ENV", 0.5).env(2, 0.002, 0.28, 0.2, 0.12).env(1, 0.002, 0.6, 0.85, 0.1).mono(0.03, true); }

    // ===================================================================== Flagship hardware
    const H: &str = "Flagship HW";
    p!(H, "Prophet-6 Vintage Brass", |b| { brass(&mut b, 1500.0); b.n("F_RES", 0.18); });
    p!(H, "Prophet-6 Poly Pad", |b| { poly_pad(&mut b, 3200.0); b.lfo(1, "Triangle", 0.18, "Free").m(1, "LFO 1", "B Position", 0.25); });
    p!(H, "Prophet Rev2 Stacked Pad", |b| {
        b.saw('A', 5.0, 0.2, 0.5).n("A_RAND", 1.0).osc('B', "Analog Saw>Sq", 0.3, 5.0, 0.2, 0.45).n("B_OCT", 1.0).filt("LP 24", 2400.0, 0.12)
         .lfo(1, "Smooth Rnd", 0.4, "Free").m(1, "LFO 1", "Cutoff", 0.2).env(1, 0.6, 1.0, 1.0, 1.4).chorus(0.5).reverb(0.7, 0.32);
    });
    p!(H, "Prophet-10 Dual Strings", |b| {
        b.saw('A', 5.0, 0.18, 0.5).saw('B', 5.0, 0.18, 0.45).n("B_FINE", 8.0).n("A_RAND", 1.0).filt("LP 12", 4200.0, 0.06)
         .env(1, 0.35, 1.0, 1.0, 0.8).chorus(0.6).delay("1/4", 0.25, 0.1).reverb(0.6, 0.25);
    });
    p!(H, "Prophet Take 5 Round Bass", |b| { bass(&mut b, 520.0, 0.25); b.dist("Tube", 0.15, 0.4); });
    p!(H, "OB-6 Brass Stack", |b| { brass(&mut b, 1900.0); b.n("A_UNI", 5.0).n("A_DET", 0.12).dist("Tube", 0.15, 0.4); });
    p!(H, "OB-6 Sweep Pad", |b| {
        poly_pad(&mut b, 900.0);
        b.n("F_ENV", 0.55).env(2, 2.2, 1.5, 0.3, 1.2).n("F_RES", 0.3).lfo(1, "Sine", 0.12, "Free").m(1, "LFO 1", "Pan", 0.4);
    });
    p!(H, "OB-X8 Brass Stab", |b| { brass(&mut b, 2600.0); b.env(1, 0.01, 0.35, 0.0, 0.3).env(2, 0.01, 0.3, 0.0, 0.2).n("F_ENV", 0.6).delay("1/8", 0.3, 0.15); });
    p!(H, "Moog One Tri-Timbral Pad", |b| {
        b.saw('A', 5.0, 0.2, 0.5).osc('B', "Bowed Strings", 0.5, 3.0, 0.15, 0.4).filt("LP 24", 1800.0, 0.2).n("F_DRIVE", 0.15)
         .lfo(1, "Triangle", 0.15, "Free").m(1, "LFO 1", "Cutoff", 0.3).env(1, 0.8, 1.0, 1.0, 1.6).chorus(0.4).reverb(0.75, 0.35);
    });
    p!(H, "Moog Sub 37 Growl Bass", |b| {
        bass(&mut b, 420.0, 0.55);
        b.n("F_DRIVE", 0.45).lfo(1, "Sine", 3.0, "1/8T").m(1, "LFO 1", "Cutoff", 0.35).dist("Soft", 0.3, 0.6);
    });
    p!(H, "Moog Matriarch Paraphonic Drone", |b| {
        b.saw('A', 3.0, 0.1, 0.6).osc('B', "Pulse Width", 0.5, 3.0, 0.1, 0.5).n("B_SEMI", 7.0).on("SUB_ON", true).n("SUB_LEVEL", 0.4).filt("LP 24", 800.0, 0.4)
         .lfo(1, "Smooth Rnd", 0.25, "Free").m(1, "LFO 1", "Cutoff", 0.4).env(1, 1.2, 1.0, 1.0, 2.0).delay("1/4.", 0.5, 0.3).reverb(0.8, 0.4);
    });
    p!(H, "Voyager Thick Lead", |b| {
        b.saw('A', 1.0, 0.0, 0.7).osc('B', "Pulse Width", 0.5, 1.0, 0.0, 0.55).n("B_FINE", 6.0).osc('A', "Analog Saw>Sq", 0.0, 3.0, 0.08, 0.7)
         .on("SUB_ON", true).n("SUB_LEVEL", 0.3).filt("LP 24", 3200.0, 0.3).n("F_DRIVE", 0.25).n("F_ENV", 0.3).env(2, 0.004, 0.5, 0.5, 0.25)
         .mono(0.06, true).vibrato(2, 1, 0.012).dist("Tube", 0.25, 0.5).delay("1/8", 0.3, 0.15);
    });
    p!(H, "Access Virus Hoover Lead", |b| {
        b.saw('A', 7.0, 0.5, 0.6).n("A_RAND", 1.0).n("A_SPREAD", 1.0).saw('B', 7.0, 0.5, 0.5).n("B_FINE", -11.0).filt("LP 12", 5200.0, 0.2)
         .env(1, 0.01, 1.0, 1.0, 0.3).lfo(1, "Sine", 5.0, "Free").m(1, "LFO 1", "A Pitch", 0.01).mono(0.12, true).dist("Hard", 0.3, 0.5).chorus(0.4).reverb(0.4, 0.15);
    });
    p!(H, "Access Virus Supersaw Lead", |b| {
        b.saw('A', 7.0, 0.32, 0.65).n("A_RAND", 0.9).n("A_SPREAD", 1.0).saw('B', 7.0, 0.3, 0.4).n("B_OCT", 1.0).filt("LP 24", 8500.0, 0.1)
         .env(1, 0.005, 1.0, 1.0, 0.25).chorus(0.3).delay("1/8.", 0.35, 0.2).reverb(0.5, 0.2);
    });
    p!(H, "Access Virus Ice Pad", |b| {
        b.osc('A', "Hollow Glass", 0.5, 5.0, 0.18, 0.5).osc('B', "Spectral Comb", 0.4, 3.0, 0.12, 0.35).n("B_OCT", 1.0).filt("LP 12", 9000.0, 0.08)
         .lfo(1, "Triangle", 0.3, "Free").m(1, "LFO 1", "A Position", 0.4).env(1, 0.9, 1.0, 1.0, 1.8).chorus(0.5).delay("1/4.", 0.4, 0.25).reverb(0.85, 0.45);
    });
    p!(H, "Blofeld Wavetable Pad", |b| {
        b.osc('A', "Harmonic Sweep", 0.1, 3.0, 0.15, 0.55).osc('B', "Sync Sweep", 0.2, 3.0, 0.12, 0.4).filt("LP 12", 7000.0, 0.1)
         .lfo(1, "Triangle", 0.12, "Free").m(1, "LFO 1", "A Position", 0.7).m(2, "LFO 1", "B Position", -0.5).env(1, 0.7, 1.0, 1.0, 1.5).chorus(0.4).reverb(0.7, 0.32);
    });
    p!(H, "Quantum Evolving Texture", |b| {
        b.osc('A', "Spectral Comb", 0.2, 3.0, 0.2, 0.5).osc('B', "Metal FM", 0.3, 3.0, 0.2, 0.35).n("B_OCT", -1.0).filt("BP", 1800.0, 0.25)
         .lfo(1, "Smooth Rnd", 0.2, "Free").m(1, "LFO 1", "A Position", 0.6).lfo(2, "Smooth Rnd", 0.13, "Free").m(2, "LFO 2", "Cutoff", 0.4).m(3, "LFO 2", "B Position", 0.5)
         .env(1, 1.5, 1.0, 1.0, 2.5).chorus(0.5).delay("1/4.", 0.5, 0.3).reverb(0.9, 0.5);
    });
    p!(H, "Waldorf Q Formant Voice", |b| {
        b.osc('A', "Formant Vowels", 0.2, 3.0, 0.1, 0.65).filt("LP 12", 6000.0, 0.1).lfo(1, "Triangle", 0.3, "Free").m(1, "LFO 1", "A Position", 0.55)
         .env(1, 0.15, 1.0, 1.0, 0.6).vibrato(2, 2, 0.008).chorus(0.35).reverb(0.6, 0.28);
    });
    p!(H, "Kyra Digital Bell", |b| {
        b.osc('A', "FM Bell", 0.35, 1.0, 0.0, 0.6).osc('B', "Metal FM", 0.2, 1.0, 0.0, 0.3).n("B_OCT", 1.0).env(1, 0.001, 2.2, 0.0, 1.2).env(2, 0.001, 0.6, 0.0, 0.4)
         .m(1, "Env 2", "A Position", 0.4).filt("LP 12", 12000.0, 0.05).chorus(0.25).reverb(0.7, 0.35);
    });
    p!(H, "Nord Lead 4 Sync Lead", |b| {
        b.saw('A', 1.0, 0.0, 0.7).e("A_WMODE", "Sync").n("A_WARP", 0.4).saw('B', 3.0, 0.1, 0.35).filt("LP 24", 6000.0, 0.2)
         .env(2, 0.001, 0.8, 0.3, 0.25).m(1, "Env 2", "A Warp", 0.5).env(1, 0.004, 1.0, 1.0, 0.2).mono(0.05, true).vibrato(2, 1, 0.01).delay("1/8", 0.3, 0.15).reverb(0.4, 0.15);
    });
    p!(H, "Nord Lead Pluck Stab", |b| { pluck(&mut b, 2200.0, 0.3); b.saw('A', 3.0, 0.2, 0.6); });
    p!(H, "Peak Chaos Bass", |b| {
        b.osc('A', "Bass Growl", 0.3, 1.0, 0.0, 0.7).osc('B', "Metal FM", 0.2, 1.0, 0.0, 0.4).n("B_OCT", -1.0).e("B_WMODE", "FM from other").n("B_WARP", 0.3)
         .filt("LP 24", 600.0, 0.5).n("F_DRIVE", 0.4).lfo(1, "Sample&Hold", 6.0, "1/16").m(1, "LFO 1", "Cutoff", 0.3).env(1, 0.002, 0.5, 0.9, 0.1).mono(0.0, true).dist("Fold", 0.4, 0.6);
    });
    p!(H, "Peak Wide Pad", |b| {
        b.saw('A', 5.0, 0.22, 0.5).n("A_RAND", 1.0).osc('B', "Hollow Glass", 0.6, 3.0, 0.15, 0.4).filt("LP 12", 4200.0, 0.15).lfo(1, "Sine", 0.1, "Free").m(1, "LFO 1", "Cutoff", 0.3)
         .env(1, 0.7, 1.0, 1.0, 1.6).chorus(0.55).reverb(0.8, 0.4);
    });
    p!(H, "Kronos Electric Piano", |b| {
        b.osc('A', "E-Piano", 0.45, 1.0, 0.0, 0.7).osc('B', "FM Bell", 0.3, 1.0, 0.0, 0.22).n("B_OCT", 2.0).filt("LP 12", 7000.0, 0.05).env(1, 0.002, 2.0, 0.0, 0.5)
         .m(1, "Velocity", "B Level", 0.5).chorus(0.35).reverb(0.4, 0.15);
    });
    p!(H, "Wavestate Motion Pad", |b| {
        b.osc('A', "Choir", 0.4, 3.0, 0.15, 0.5).osc('B', "Organ", 0.3, 3.0, 0.1, 0.3).filt("LP 12", 6500.0, 0.08).lfo(1, "Square", 1.0, "1/4").m(1, "LFO 1", "A Level", 0.25)
         .lfo(2, "Smooth Rnd", 0.2, "Free").m(2, "LFO 2", "A Position", 0.5).env(1, 0.5, 1.0, 1.0, 1.3).chorus(0.4).delay("1/8.", 0.4, 0.22).reverb(0.75, 0.38);
    });
    p!(H, "Prologue Analog Lead", |b| {
        b.saw('A', 3.0, 0.12, 0.65).osc('B', "Pulse Width", 0.5, 1.0, 0.0, 0.45).n("B_FINE", 5.0).filt("LP 24", 4200.0, 0.3).n("F_ENV", 0.3).env(2, 0.004, 0.45, 0.5, 0.2)
         .mono(0.05, true).vibrato(2, 1, 0.01).dist("Tube", 0.2, 0.5).chorus(0.2).delay("1/8", 0.3, 0.15).reverb(0.4, 0.15);
    });
    p!(H, "Jupiter-Xm Strings", |b| {
        b.saw('A', 5.0, 0.2, 0.5).saw('B', 5.0, 0.2, 0.4).n("B_FINE", -7.0).n("A_RAND", 1.0).filt("LP 12", 5200.0, 0.06).env(1, 0.3, 1.0, 1.0, 0.8).chorus(0.65).reverb(0.6, 0.25);
    });
    p!(H, "System-8 Poly Brass", |b| { brass(&mut b, 2200.0); b.env(2, 0.03, 0.4, 0.4, 0.25).delay("1/8", 0.25, 0.12); });
    p!(H, "Fantom Orchestral Pad", |b| {
        b.osc('A', "Bowed Strings", 0.5, 5.0, 0.15, 0.5).osc('B', "Choir", 0.5, 3.0, 0.12, 0.35).filt("LP 12", 4500.0, 0.06).env(1, 0.9, 1.0, 1.0, 1.4).chorus(0.4).reverb(0.85, 0.42);
    });
    p!(H, "Montage FM-X Tines", |b| {
        b.osc('A', "E-Piano", 0.55, 1.0, 0.0, 0.6).osc('B', "FM Bell", 0.2, 1.0, 0.0, 0.3).n("B_OCT", 2.0).env(1, 0.001, 1.6, 0.0, 0.5).env(2, 0.001, 0.3, 0.0, 0.2).m(1, "Env 2", "B Level", 0.5)
         .filt("LP 12", 9000.0, 0.05).chorus(0.4).reverb(0.4, 0.15);
    });
    p!(H, "Digitone FM Bell Pluck", |b| {
        b.osc('A', "FM Bell", 0.5, 1.0, 0.0, 0.6).osc('B', "Metal FM", 0.3, 1.0, 0.0, 0.3).n("B_OCT", 1.0).e("A_WMODE", "FM from other").n("A_WARP", 0.25)
         .env(1, 0.001, 0.9, 0.0, 0.5).env(2, 0.001, 0.15, 0.0, 0.1).m(1, "Env 2", "A Warp", 0.4).delay("1/8.", 0.4, 0.25).reverb(0.5, 0.25);
    });
    p!(H, "Pro 2 Sequencer Bass", |b| { bass(&mut b, 380.0, 0.45); b.env(2, 0.001, 0.14, 0.0, 0.08).n("F_ENV", 0.65).dist("Hard", 0.2, 0.4); });
    p!(H, "Buchla Easel Pluck", |b| {
        b.osc('A', "Basic Shapes", 0.0, 1.0, 0.0, 0.65).osc('B', "Basic Shapes", 0.5, 1.0, 0.0, 0.3).n("B_SEMI", 7.0).e("A_WMODE", "FM from other").n("A_WARP", 0.35)
         .e("B_WMODE", "Mirror").n("B_WARP", 0.4).env(1, 0.001, 0.5, 0.0, 0.3).env(2, 0.001, 0.2, 0.0, 0.1).m(1, "Env 2", "A Warp", 0.5).reverb(0.5, 0.25);
    });
    p!(H, "Eurorack Dual Osc Drone", |b| {
        b.saw('A', 3.0, 0.08, 0.6).osc('B', "Pulse Width", 0.3, 3.0, 0.08, 0.5).n("B_SEMI", 7.0).n("B_FINE", 4.0).filt("LP 24", 700.0, 0.55)
         .lfo(1, "Smooth Rnd", 0.15, "Free").m(1, "LFO 1", "Cutoff", 0.5).m(2, "LFO 1", "B Position", 0.5).env(1, 2.0, 1.0, 1.0, 3.0).dist("Fold", 0.2, 0.3).delay("1/4.", 0.55, 0.3).reverb(0.85, 0.45);
    });

    // ===================================================================== Premium plugin styles
    const V: &str = "Premium VI";
    p!(V, "Omnisphere Hardware Texture", |b| {
        b.osc('A', "Spectral Comb", 0.3, 3.0, 0.2, 0.5).osc('B', "Bowed Strings", 0.6, 3.0, 0.15, 0.4).filt("LP 12", 5500.0, 0.1).lfo(1, "Smooth Rnd", 0.16, "Free")
         .m(1, "LFO 1", "A Position", 0.6).m(2, "LFO 1", "Pan", 0.4).env(1, 1.1, 1.0, 1.0, 2.2).chorus(0.5).delay("1/4.", 0.45, 0.28).reverb(0.9, 0.5);
    });
    p!(V, "Omnisphere Soundscape Drone", |b| {
        b.osc('A', "Hollow Glass", 0.4, 3.0, 0.25, 0.5).osc('B', "Noise Rough", 0.2, 1.0, 0.0, 0.2).on("NOISE_ON", true).n("NOISE_LEVEL", 0.12).e("NOISE_TYPE", "Pink").filt("BP", 1400.0, 0.2)
         .lfo(1, "Smooth Rnd", 0.1, "Free").m(1, "LFO 1", "Cutoff", 0.5).env(1, 2.5, 1.0, 1.0, 4.0).reverb(0.95, 0.6);
    });
    p!(V, "Omnisphere Organic Pluck", |b| { pluck(&mut b, 3200.0, 0.35); b.osc('B', "Hollow Glass", 0.3, 1.0, 0.0, 0.4).reverb(0.7, 0.3); });
    p!(V, "Massive Dub Bass", |b| {
        b.osc('A', "Basic Shapes", 0.0, 1.0, 0.0, 0.75).osc('B', "Basic Shapes", 0.5, 1.0, 0.0, 0.4).n("B_OCT", -1.0).filt("LP 24", 300.0, 0.45).n("F_DRIVE", 0.3)
         .lfo(1, "Sine", 2.0, "1/4").m(1, "LFO 1", "Cutoff", 0.45).env(1, 0.002, 0.5, 1.0, 0.1).mono(0.0, true).dist("Soft", 0.3, 0.6);
    });
    p!(V, "Massive Wobble Lead", |b| {
        b.saw('A', 3.0, 0.15, 0.6).saw('B', 3.0, 0.15, 0.45).n("B_OCT", 1.0).filt("LP 24", 1800.0, 0.5).lfo(1, "Triangle", 4.0, "1/8").m(1, "LFO 1", "Cutoff", 0.5)
         .env(1, 0.004, 1.0, 1.0, 0.2).mono(0.04, true).dist("Hard", 0.25, 0.5).delay("1/8.", 0.35, 0.2);
    });
    p!(V, "Massive Evolving Pad", |b| {
        b.osc('A', "Harmonic Sweep", 0.2, 3.0, 0.18, 0.5).osc('B', "Organ", 0.4, 3.0, 0.12, 0.35).filt("LP 12", 6000.0, 0.15).lfo(1, "Triangle", 0.14, "Free").m(1, "LFO 1", "A Position", 0.6)
         .lfo(2, "Smooth Rnd", 0.3, "Free").m(2, "LFO 2", "Cutoff", 0.3).env(1, 0.8, 1.0, 1.0, 1.6).chorus(0.45).reverb(0.75, 0.38);
    });
    p!(V, "Massive X Wide Bass", |b| {
        b.saw('A', 5.0, 0.22, 0.6).saw('B', 5.0, 0.22, 0.4).n("B_OCT", -1.0).on("SUB_ON", true).n("SUB_LEVEL", 0.4).filt("LP 24", 700.0, 0.3).n("F_ENV", 0.4).env(2, 0.002, 0.4, 0.3, 0.15)
         .env(1, 0.002, 0.8, 1.0, 0.12).mono(0.0, true).dist("Soft", 0.3, 0.6).chorus(0.25);
    });
    p!(V, "Razor Additive Sheen Lead", |b| {
        b.osc('A', "Spectral Comb", 0.5, 5.0, 0.2, 0.55).n("A_RAND", 0.8).osc('B', "Harmonic Sweep", 0.8, 3.0, 0.1, 0.35).filt("HP 12", 400.0, 0.1).env(1, 0.01, 1.0, 1.0, 0.3).lfo(1, "Sine", 5.5, "Free")
         .m(1, "LFO 1", "A Pitch", 0.008).delay("1/8.", 0.35, 0.2).reverb(0.55, 0.25);
    });
    p!(V, "Razor Glass Arp", |b| {
        b.osc('A', "Hollow Glass", 0.6, 3.0, 0.1, 0.55).osc('B', "FM Bell", 0.4, 1.0, 0.0, 0.25).n("B_OCT", 1.0).env(1, 0.001, 0.35, 0.0, 0.3).env(2, 0.001, 0.2, 0.0, 0.1).m(1, "Env 2", "A Position", 0.4)
         .arp("Up", "1/16", "2 Oct", 0.5).delay("1/8.", 0.4, 0.25).reverb(0.6, 0.3);
    });
    p!(V, "Monark Mono Bass", |b| { bass(&mut b, 360.0, 0.4); b.n("F_DRIVE", 0.3).dist("Tube", 0.2, 0.4); });
    p!(V, "Absynth Dark Drone", |b| {
        b.osc('A', "Metal FM", 0.3, 3.0, 0.2, 0.45).osc('B', "Bowed Strings", 0.2, 3.0, 0.2, 0.4).n("B_OCT", -1.0).filt("LP 12", 1400.0, 0.25).lfo(1, "Smooth Rnd", 0.09, "Free")
         .m(1, "LFO 1", "A Position", 0.7).lfo(2, "Smooth Rnd", 0.07, "Free").m(2, "LFO 2", "Cutoff", 0.5).env(1, 3.0, 1.0, 1.0, 4.0).dist("Fold", 0.15, 0.3).reverb(0.95, 0.6);
    });
    p!(V, "Absynth Metallic Pluck", |b| {
        b.osc('A', "Metal FM", 0.4, 1.0, 0.0, 0.6).osc('B', "Basic Shapes", 0.5, 1.0, 0.0, 0.3).n("B_SEMI", 12.0).e("B_WMODE", "Ring other").n("B_WARP", 0.4).env(1, 0.001, 0.7, 0.0, 0.5)
         .env(2, 0.001, 0.2, 0.0, 0.1).m(1, "Env 2", "A Position", 0.4).filt("LP 12", 9000.0, 0.1).delay("1/8.", 0.4, 0.25).reverb(0.6, 0.3);
    });
    p!(V, "Reaktor Prism Bell", |b| {
        b.osc('A', "FM Bell", 0.6, 1.0, 0.0, 0.55).osc('B', "Hollow Glass", 0.5, 1.0, 0.0, 0.35).n("B_OCT", 2.0).env(1, 0.001, 2.6, 0.0, 1.5).filt("LP 12", 14000.0, 0.05).chorus(0.3).reverb(0.8, 0.42);
    });
    p!(V, "Zebra Cinematic Sweep", |b| {
        b.saw('A', 5.0, 0.2, 0.5).osc('B', "Metal FM", 0.3, 3.0, 0.15, 0.3).filt("BP", 600.0, 0.3).n("F_ENV", 0.9).env(2, 4.0, 1.0, 1.0, 2.0).env(1, 2.5, 1.0, 1.0, 2.5)
         .lfo(1, "Smooth Rnd", 0.3, "Free").m(1, "LFO 1", "B Position", 0.5).chorus(0.4).delay("1/4.", 0.5, 0.3).reverb(0.9, 0.5);
    });
    p!(V, "Hive Trance Pluck", |b| { pluck(&mut b, 3500.0, 0.22); b.saw('A', 5.0, 0.25, 0.6).delay("1/8.", 0.4, 0.28); });
    p!(V, "Repro-5 Brass", |b| { brass(&mut b, 1700.0); b.dist("Tube", 0.12, 0.35); });
    p!(V, "Repro-1 Sync Lead", |b| {
        b.saw('A', 1.0, 0.0, 0.7).e("A_WMODE", "Sync").n("A_WARP", 0.5).osc('B', "Pulse Width", 0.5, 1.0, 0.0, 0.35).filt("LP 24", 5000.0, 0.3).env(2, 0.001, 0.7, 0.3, 0.25).m(1, "Env 2", "A Warp", 0.5)
         .env(1, 0.004, 1.0, 1.0, 0.2).mono(0.05, true).vibrato(2, 1, 0.01).delay("1/8", 0.3, 0.15);
    });
    p!(V, "Pigments Wavetable Motion", |b| {
        b.osc('A', "Sync Sweep", 0.1, 5.0, 0.18, 0.5).osc('B', "Harmonic Sweep", 0.7, 3.0, 0.12, 0.4).filt("LP 12", 8000.0, 0.12).lfo(1, "Triangle", 0.5, "1/2").m(1, "LFO 1", "A Position", 0.7)
         .lfo(2, "Sine", 0.25, "Free").m(2, "LFO 2", "B Position", -0.6).env(1, 0.3, 1.0, 1.0, 1.0).chorus(0.4).delay("1/8.", 0.35, 0.2).reverb(0.65, 0.3);
    });
    p!(V, "Pigments Shimmer Texture", |b| {
        b.osc('A', "Hollow Glass", 0.5, 5.0, 0.2, 0.5).osc('B', "Spectral Comb", 0.5, 3.0, 0.15, 0.35).n("B_OCT", 1.0).filt("HP 12", 500.0, 0.1).lfo(1, "Smooth Rnd", 0.2, "Free").m(1, "LFO 1", "B Position", 0.6)
         .env(1, 1.4, 1.0, 1.0, 2.8).chorus(0.5).delay("1/4.", 0.55, 0.35).reverb(0.95, 0.6);
    });
    p!(V, "Vital Spectral Warp Lead", |b| {
        b.osc('A', "Spectral Comb", 0.3, 5.0, 0.15, 0.55).e("A_WMODE", "Bend +").n("A_WARP", 0.3).osc('B', "Sync Sweep", 0.5, 3.0, 0.1, 0.3).filt("LP 24", 7500.0, 0.2).env(2, 0.005, 0.6, 0.4, 0.3)
         .m(1, "Env 2", "A Warp", 0.4).env(1, 0.005, 1.0, 1.0, 0.25).mono(0.04, true).vibrato(2, 1, 0.01).delay("1/8.", 0.35, 0.2).reverb(0.5, 0.22);
    });
    p!(V, "Vital Wavetable Bass", |b| {
        b.osc('A', "Bass Growl", 0.2, 1.0, 0.0, 0.7).on("SUB_ON", true).n("SUB_LEVEL", 0.4).filt("LP 24", 800.0, 0.3).lfo(1, "Sine", 1.0, "1/4").m(1, "LFO 1", "A Position", 0.6).env(1, 0.002, 0.6, 1.0, 0.1)
         .mono(0.0, true).dist("Soft", 0.25, 0.5);
    });
    p!(V, "Phase Plant Modular Pluck", |b| {
        b.osc('A', "Basic Shapes", 0.0, 1.0, 0.0, 0.6).osc('B', "Basic Shapes", 0.5, 1.0, 0.0, 0.35).n("B_SEMI", 12.0).e("A_WMODE", "FM from other").n("A_WARP", 0.3).env(1, 0.001, 0.4, 0.0, 0.3).env(2, 0.001, 0.12, 0.0, 0.1)
         .m(1, "Env 2", "A Warp", 0.5).filt("LP 12", 6000.0, 0.15).delay("1/16.", 0.35, 0.2).reverb(0.5, 0.22);
    });
    p!(V, "Spire Trance Lead", |b| {
        b.saw('A', 7.0, 0.3, 0.6).n("A_RAND", 0.9).n("A_SPREAD", 1.0).saw('B', 7.0, 0.28, 0.4).n("B_OCT", 1.0).filt("LP 24", 9000.0, 0.1).env(1, 0.004, 1.0, 1.0, 0.25)
         .vibrato(1, 1, 0.006).chorus(0.3).delay("1/8.", 0.4, 0.25).reverb(0.55, 0.25);
    });
    p!(V, "Spire Supersaw Pluck", |b| { pluck(&mut b, 4500.0, 0.25); b.saw('A', 7.0, 0.3, 0.6).n("A_SPREAD", 1.0).chorus(0.35); });
    p!(V, "Nexus Epic Stab", |b| { brass(&mut b, 3000.0); b.saw('A', 5.0, 0.2, 0.55).env(1, 0.005, 0.5, 0.0, 0.35).env(2, 0.005, 0.4, 0.0, 0.2).n("F_ENV", 0.6).delay("1/8", 0.3, 0.15).reverb(0.6, 0.3); });
    p!(V, "Nexus Trance Pluck Arp", |b| { pluck(&mut b, 3000.0, 0.2); b.arp("Up", "1/16", "2 Oct", 0.45).delay("1/8.", 0.45, 0.3); });
    p!(V, "Trilian Sub Bass", |b| {
        b.osc('A', "Basic Shapes", 0.0, 1.0, 0.0, 0.8).on("SUB_ON", true).e("SUB_SHAPE", "Triangle").n("SUB_LEVEL", 0.35).filt("LP 24", 700.0, 0.1).env(1, 0.003, 0.5, 1.0, 0.12).mono(0.0, true).dist("Soft", 0.1, 0.3);
    });
    p!(V, "Jup-8 V Sweep Pad", |b| { poly_pad(&mut b, 1800.0); b.n("F_ENV", 0.4).env(2, 1.5, 1.0, 0.4, 1.0).n("F_RES", 0.25).lfo(1, "Sine", 0.12, "Free").m(1, "LFO 1", "Pan", 0.3); });
    p!(V, "CS-80 V Brass II", |b| {
        b.saw('A', 3.0, 0.12, 0.6).saw('B', 3.0, 0.1, 0.5).n("B_FINE", 9.0).filt("LP 12", 1400.0, 0.2).n("F_ENV", 0.5).env(2, 0.12, 0.8, 0.6, 0.4).env(1, 0.08, 1.0, 1.0, 0.4).vibrato(2, 1, 0.012)
         .dist("Tube", 0.15, 0.4).chorus(0.3).reverb(0.5, 0.25);
    });
    p!(V, "Falcon Hybrid Pad", |b| {
        b.osc('A', "Bowed Strings", 0.5, 5.0, 0.16, 0.5).osc('B', "Spectral Comb", 0.4, 3.0, 0.14, 0.35).n("B_OCT", 1.0).filt("LP 12", 6000.0, 0.1).lfo(1, "Smooth Rnd", 0.2, "Free").m(1, "LFO 1", "B Position", 0.6)
         .env(1, 1.0, 1.0, 1.0, 2.0).chorus(0.5).delay("1/4.", 0.4, 0.25).reverb(0.85, 0.45);
    });
    p!(V, "Arcade Vocal Chop Lead", |b| {
        b.osc('A', "Formant Vowels", 0.4, 1.0, 0.0, 0.65).osc('B', "Choir", 0.5, 1.0, 0.0, 0.35).filt("LP 12", 7000.0, 0.1).lfo(1, "Sample&Hold", 4.0, "1/8").m(1, "LFO 1", "A Position", 0.5)
         .env(1, 0.003, 0.3, 0.6, 0.2).mono(0.0, false).delay("1/8.", 0.4, 0.25).reverb(0.5, 0.25);
    });
    p!(V, "Heavy Cinematic Braam", |b| {
        b.saw('A', 5.0, 0.18, 0.6).saw('B', 5.0, 0.2, 0.5).n("B_OCT", -1.0).on("SUB_ON", true).n("SUB_LEVEL", 0.5).filt("LP 24", 500.0, 0.3).n("F_ENV", 0.7).env(2, 0.15, 1.5, 0.3, 1.5)
         .env(1, 0.08, 2.0, 0.7, 2.0).dist("Hard", 0.4, 0.5).chorus(0.3).reverb(0.9, 0.5);
    });
}
