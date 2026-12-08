//! Persistence of the MIDI-learn map (v13): one small text file `midi_map.txt` in the user's config folder.
//! Format: `CC74=FILTER_CUTOFF` per line (parameter *keys*, so the file survives parameter re-ordering between versions).
//! Reading is bounded and hostile-input safe: size cap, line cap, unknown keys / reserved or out-of-range CCs ignored.

use crate::params::{index_of, PARAMS};
use crate::shared::{cc_reserved, Shared};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const MAX_LINES: usize = 400;

/// `<config>/saviorsynth` (XDG / APPDATA / ~/.config). None when no home can be determined.
pub fn config_dir() -> Option<PathBuf> {
    let base = if cfg!(windows) { std::env::var_os("APPDATA").map(PathBuf::from) }
    else { std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()).map(|h| PathBuf::from(h).join(".config"))) };
    base.filter(|b| b.is_absolute()).map(|b| b.join("saviorsynth"))
}

pub fn to_text(sh: &Shared) -> String {
    let mut s = String::from("# saviorsynth MIDI learn map: CC<number>=<parameter key>\n");
    for (cc, e) in sh.cc_map.iter().enumerate() {
        let p = e.load(Ordering::Relaxed) as usize;
        if p < PARAMS.len() { s.push_str(&format!("CC{}={}\n", cc, PARAMS[p].key)); }
    }
    s
}

/// Applies a map file. Returns the number of bindings accepted.
pub fn apply_text(sh: &Shared, text: &str) -> usize {
    for e in &sh.cc_map { e.store(u32::MAX, Ordering::Relaxed); }
    let mut n = 0;
    for line in text.lines().take(MAX_LINES) {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("CC") else { continue };
        let Some((cc, key)) = rest.split_once('=') else { continue };
        let (Ok(cc), Some(p)) = (cc.trim().parse::<u8>(), index_of(key.trim())) else { continue };
        if cc > 127 || cc_reserved(cc) { continue; }
        // one CC per parameter: a later line for the same parameter wins
        for e in &sh.cc_map { if e.load(Ordering::Relaxed) == p as u32 { e.store(u32::MAX, Ordering::Relaxed); } }
        sh.cc_map[cc as usize].store(p as u32, Ordering::Relaxed);
        n += 1;
    }
    n
}

pub fn load(sh: &Shared) {
    let Some(path) = config_dir().map(|d| d.join("midi_map.txt")) else { return };
    if let Ok(text) = crate::presets::read_limited(&path) { apply_text(sh, &text); }
}

pub fn save(sh: &Shared) {
    let Some(dir) = config_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() { return; }
    let _ = crate::ui::write_atomic(&dir.join("midi_map.txt"), &to_text(sh));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;

    #[test]
    fn roundtrip_and_hostile_input() {
        let a = Shared::new();
        a.cc_map[74].store(MASTER as u32, Ordering::Relaxed);
        a.cc_map[21].store(BPM as u32, Ordering::Relaxed);
        let t = to_text(&a);
        assert!(t.contains("CC74=MASTER") && t.contains("CC21=BPM"));
        let b = Shared::new();
        assert_eq!(apply_text(&b, &t), 2);
        assert_eq!((b.cc_of(MASTER), b.cc_of(BPM)), (Some(74), Some(21)));
        // hostile: reserved CC, out of range, unknown key, junk, huge number, duplicate parameter, very many lines
        let evil = "CC64=MASTER\nCC200=MASTER\nCC5=NOPE\nCCx=MASTER\nCC99999999999=MASTER\nCC10=MASTER\nCC11=MASTER\n=\nCC\n";
        let c = Shared::new();
        assert_eq!(apply_text(&c, &evil), 2);
        assert_eq!(c.cc_of(MASTER), Some(11), "later line wins, one CC per parameter");
        let flood = "CC20=MASTER\n".repeat(100_000);
        assert!(apply_text(&Shared::new(), &flood) <= MAX_LINES);
    }
}
