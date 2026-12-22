//! v22: importing user audio as wavetables.
//! Everything here treats the files as hostile: file sizes are capped, every chunk length is bounds-checked, folder scans
//! never follow symlinks and are limited in depth and count, and no sample value can reach the DSP unsanitised
//! (non-finite -> 0, DC removed, peak-normalised by `UserTable`).

use crate::wavetable::{Harm, UserTable, N_HARM, TABLE_SIZE};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_FRAMES: usize = 16 * 1024 * 1024;
pub const MAX_DEPTH: usize = 5;
pub const MAX_WAV_FILES: usize = 20_000;
pub const MAX_ENTRIES: usize = 30_000;
const MORPH_FILES: usize = 32; // folder -> table: at most this many files are used, evenly spaced

pub struct Wav { pub samples: Vec<f32>, pub frame_hint: Option<usize> }

fn u16le(b: &[u8], o: usize) -> Option<u16> { Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?)) }
fn u32le(b: &[u8], o: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?)) }

/// Parses PCM 8/16/24/32-bit and float 32/64-bit WAV (any channel count <= 16, mixed down to mono).
pub fn parse_wav(b: &[u8]) -> Result<Wav, String> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" { return Err("not a RIFF/WAVE file".into()); }
    let (mut fmt, mut data, mut hint): (Option<(u16, u16, u16, u16)>, Option<&[u8]>, Option<usize>) = (None, None, None);
    let mut o = 12usize;
    while o + 8 <= b.len() {
        let id = &b[o..o + 4];
        let len = u32le(b, o + 4).ok_or("truncated")? as usize;
        let body = o + 8;
        let end = body.saturating_add(len).min(b.len()); // a lying length is clamped to the real file
        let chunk = &b[body..end];
        match id {
            b"fmt " if chunk.len() >= 16 => {
                let mut tag = u16le(chunk, 0).unwrap_or(0);
                if tag == 0xFFFE && chunk.len() >= 26 { tag = u16le(chunk, 24).unwrap_or(0); } // WAVE_FORMAT_EXTENSIBLE sub-format
                fmt = Some((tag, u16le(chunk, 2).unwrap_or(0), u16le(chunk, 12).unwrap_or(0), u16le(chunk, 14).unwrap_or(0)));
            }
            b"data" => { if data.is_none() { data = Some(chunk); } }
            b"clm " => { // Serum / Vital: "<!>2048 ..." gives the frame length
                if let Some(rest) = chunk.strip_prefix(b"<!>") {
                    let digits: String = rest.iter().take_while(|c| c.is_ascii_digit()).take(6).map(|&c| c as char).collect();
                    hint = digits.parse::<usize>().ok().filter(|n| (64..=16384).contains(n));
                }
            }
            _ => {}
        }
        o = match body.checked_add(len).and_then(|e| e.checked_add(len & 1)) { Some(n) => n, None => break };
    }
    let (tag, ch, align, bits) = fmt.ok_or("missing fmt chunk")?;
    let data = data.ok_or("missing data chunk")?;
    let (ch, align, bytes) = (ch as usize, align as usize, (bits as usize + 7) / 8);
    if !(1..=16).contains(&ch) || bytes == 0 || bytes > 8 || align < ch * bytes { return Err("unsupported channel layout".into()); }
    let float = match (tag, bits) { (1, 8 | 16 | 24 | 32) => false, (3, 32 | 64) => true, _ => return Err(format!("unsupported format {tag}/{bits}")) };
    let frames = (data.len() / align).min(MAX_FRAMES);
    if frames < 2 { return Err("file has fewer than 2 samples".into()); }
    let mut samples = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let p = f * align + c * bytes;
            let s = &data[p..p + bytes]; // in range: align >= ch*bytes and f < data.len()/align
            let v = match (float, bits) {
                (false, 8) => (s[0] as f32 - 128.0) / 128.0,
                (false, 16) => i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0,
                (false, 24) => (i32::from_le_bytes([0, s[0], s[1], s[2]]) >> 8) as f32 / 8_388_608.0,
                (false, _) => i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32 / 2_147_483_648.0,
                (true, 32) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                _ => f64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]) as f32,
            };
            acc += if v.is_finite() { v } else { 0.0 };
        }
        samples.push(acc / ch as f32);
    }
    Ok(Wav { samples, frame_hint: hint })
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    // v28 FIX: a remembered path can turn into a FIFO / device node; opening one would freeze the UI at start-up
    if !std::fs::metadata(path).map_err(|e| e.to_string())?.is_file() { return Err("not a regular file".into()); }
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut v = Vec::new();
    f.take(MAX_FILE + 1).read_to_end(&mut v).map_err(|e| e.to_string())?;
    if v.len() as u64 > MAX_FILE { return Err("file too large".into()); }
    Ok(v)
}

/// A file's frames: a multi-frame wavetable (frame length from the `clm ` hint, else 2048) or a single cycle.
fn frames_of(w: &Wav) -> Vec<Vec<f32>> {
    let fl = w.frame_hint.filter(|fl| w.samples.len() % fl == 0 && w.samples.len() / fl >= 2).unwrap_or(TABLE_SIZE);
    if w.samples.len() > fl && w.samples.len() % fl == 0 { w.samples.chunks(fl).take(256).map(|c| c.to_vec()).collect() }
    else { vec![w.samples.clone()] }
}

fn stem(p: &Path) -> String { p.file_stem().and_then(|s| s.to_str()).unwrap_or("table").to_string() }

pub fn load_file(path: &Path) -> Result<UserTable, String> {
    let w = parse_wav(&read_file(path)?)?;
    UserTable::from_frames(&stem(path), &frames_of(&w)).ok_or_else(|| "empty wavetable".into())
}

/// Builds a morphing table from the .wav files directly inside `dir` (sorted by name; at most MORPH_FILES, evenly spaced).
pub fn load_folder(dir: &Path) -> Result<UserTable, String> {
    let files = wavs_in(dir);
    if files.is_empty() { return Err("no .wav files in that folder".into()); }
    let pick: Vec<&PathBuf> = if files.len() <= MORPH_FILES { files.iter().collect() }
        else { (0..MORPH_FILES).map(|i| &files[i * (files.len() - 1) / (MORPH_FILES - 1)]).collect() };
    let mut frames = Vec::new();
    for f in pick {
        if let Ok(bytes) = read_file(f) { if let Ok(w) = parse_wav(&bytes) { frames.push(frames_of(&w).swap_remove(0)); } }
    }
    UserTable::from_frames(&format!("{} (morph)", stem(dir)), &frames).ok_or_else(|| "no readable .wav files".into())
}

fn is_wav(p: &Path) -> bool { p.extension().and_then(|e| e.to_str()).map_or(false, |e| e.eq_ignore_ascii_case("wav")) }

/// .wav files directly inside `dir`, sorted, never following symlinks.
pub fn wavs_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_type().map_or(false, |t| t.is_file())).map(|e| e.path()).filter(|p| is_wav(p)).collect();
    v.sort();
    v.truncate(MAX_WAV_FILES);
    v
}

/// v24: an additive table made in the harmonic editor, stored compactly (per frame: 64 amplitudes then 64 phases, 1 byte each).
#[derive(Clone, Debug, PartialEq)]
pub struct AddSpec { pub a: Vec<u8>, pub b: Vec<u8>, pub morph: bool }

fn pack(h: &Harm) -> Vec<u8> {
    let mut v = Vec::with_capacity(2 * N_HARM);
    for k in 0..N_HARM { v.push((h.amp[k].clamp(0.0, 1.0).sqrt() * 255.0).round() as u8); }
    for k in 0..N_HARM { v.push((h.ph[k].rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * 255.0).round() as u8); }
    v
}
fn unpack(v: &[u8]) -> Harm {
    let mut h = Harm::default();
    for k in 0..N_HARM {
        let a = *v.get(k).unwrap_or(&0) as f32 / 255.0; h.amp[k] = a * a;
        h.ph[k] = *v.get(N_HARM + k).unwrap_or(&0) as f32 / 255.0 * std::f32::consts::TAU;
    }
    h
}
impl AddSpec {
    pub fn new(a: &Harm, b: &Harm, morph: bool) -> AddSpec { AddSpec { a: pack(a), b: pack(b), morph } }
    pub fn harmonics(&self) -> (Harm, Harm) { (unpack(&self.a), unpack(&self.b)) }
    fn to_text(&self) -> String {
        let hex = |v: &[u8]| v.iter().map(|b| format!("{:02x}", b)).collect::<String>();
        format!("{}:{}:{}", hex(&self.a), hex(&self.b), self.morph as u8)
    }
    fn from_text(s: &str) -> Option<AddSpec> {
        let mut it = s.split(':');
        let unhex = |t: &str| -> Option<Vec<u8>> {
            if t.len() != 4 * N_HARM || !t.is_ascii() { return None; }
            (0..t.len() / 2).map(|i| u8::from_str_radix(&t[2 * i..2 * i + 2], 16).ok()).collect()
        };
        let (a, b, m) = (unhex(it.next()?)?, unhex(it.next()?)?, it.next()?.trim());
        if it.next().is_some() || !(m == "0" || m == "1") { return None; }
        Some(AddSpec { a, b, morph: m == "1" })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source { File(PathBuf), Folder(PathBuf), Additive(Box<AddSpec>) }

#[derive(Clone, Debug)]
pub struct Entry { pub label: String, pub src: Source }

/// Recursively lists importable items under `root`: every folder holding 2+ .wav files (as a morph table) and every file.
pub fn scan(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut budget = MAX_WAV_FILES;
    scan_dir(root, root, 0, &mut out, &mut budget);
    out
}

fn scan_dir(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Entry>, budget: &mut usize) {
    if depth > MAX_DEPTH || out.len() >= MAX_ENTRIES { return; }
    let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/");
    let files = wavs_in(dir);
    let files: Vec<PathBuf> = files.into_iter().take(*budget).collect();
    *budget -= files.len();
    if files.len() >= 2 {
        let name = if dir == root { stem(dir) } else { rel(dir) };
        out.push(Entry { label: format!("[morph] {} ({} waves)", name, files.len()), src: Source::Folder(dir.to_path_buf()) });
    }
    for f in &files { if out.len() < MAX_ENTRIES { out.push(Entry { label: rel(f), src: Source::File(f.clone()) }); } }
    let mut subs: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .filter(|e| e.file_type().map_or(false, |t| t.is_dir())).map(|e| e.path()).collect();
    subs.sort();
    for d in subs { if *budget == 0 { break; } scan_dir(root, &d, depth + 1, out, budget); }
}

pub fn load(src: &Source) -> Result<UserTable, String> {
    match src {
        Source::File(p) => load_file(p),
        Source::Folder(p) => load_folder(p),
        Source::Additive(s) => { let (a, b) = s.harmonics(); UserTable::from_harmonics("Additive", &a, &b, s.morph).ok_or_else(|| "the harmonic editor is empty".into()) }
    }
}

// ---- remembering the slots between sessions: lines of  slot <TAB> F|D <TAB> path
pub fn slots_to_text(slots: &[Option<Source>]) -> String {
    let mut s = String::from("# saviorsynth user wavetable slots: slot<TAB>F|D<TAB>path\n");
    for (i, e) in slots.iter().enumerate() {
        let Some(src) = e else { continue };
        if let Source::Additive(a) = src { s.push_str(&format!("{}\tS\t{}\n", i, a.to_text())); continue; }
        let (k, p) = match src { Source::File(p) => ("F", p), Source::Folder(p) => ("D", p), Source::Additive(_) => continue };
        if let Some(p) = p.to_str() { if !p.contains(['\t', '\n', '\r']) { s.push_str(&format!("{}\t{}\t{}\n", i, k, p)); } }
    }
    s
}

pub fn slots_from_text(text: &str, n: usize) -> Vec<Option<Source>> {
    let mut v = vec![None; n];
    for line in text.lines().take(200) {
        let mut it = line.splitn(3, '\t');
        let (Some(i), Some(k), Some(p)) = (it.next(), it.next(), it.next()) else { continue };
        let Ok(i) = i.trim().parse::<usize>() else { continue };
        if i >= n || p.is_empty() { continue; }
        v[i] = match k { "F" => Some(Source::File(PathBuf::from(p))), "D" => Some(Source::Folder(PathBuf::from(p))), "S" => AddSpec::from_text(p.trim()).map(|a| Source::Additive(Box::new(a))), _ => None };
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn make_wav(samples: &[i16], ch: u16, extra: &[u8]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut v = b"RIFF".to_vec();
        v.extend(((36 + extra.len() + data.len()) as u32).to_le_bytes()); v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes()); v.extend(1u16.to_le_bytes()); v.extend(ch.to_le_bytes());
        v.extend(44100u32.to_le_bytes()); v.extend((44100 * 2 * ch as u32).to_le_bytes()); v.extend((2 * ch).to_le_bytes()); v.extend(16u16.to_le_bytes());
        v.extend(extra);
        v.extend(b"data"); v.extend((data.len() as u32).to_le_bytes()); v.extend(data);
        v
    }
    fn saw(n: usize) -> Vec<i16> { (0..n).map(|i| ((i as f32 / n as f32 * 2.0 - 1.0) * 20000.0) as i16).collect() }

    #[test]
    fn parses_pcm16_and_mixes_stereo_down() {
        let st: Vec<i16> = (0..200).flat_map(|i| [i as i16 * 100, -(i as i16) * 100]).collect();
        let w = parse_wav(&make_wav(&st, 2, &[])).unwrap();
        assert_eq!(w.samples.len(), 200);
        assert!(w.samples.iter().all(|s| s.abs() < 1e-6)); // L = -R cancels
    }

    #[test]
    fn hostile_headers_are_rejected_not_trusted() {
        assert!(parse_wav(b"").is_err());
        assert!(parse_wav(b"RIFFxxxxWAVE").is_err());
        let mut w = make_wav(&saw(256), 1, &[]);
        let n = w.len();
        // data length claims 4 GB: clamped to the real bytes
        let o = w.windows(4).position(|x| x == b"data").unwrap();
        w[o + 4..o + 8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(parse_wav(&w).unwrap().samples.len(), (n - o - 8) / 2);
        // zero block align / absurd channel count / bad format tag
        let mut bad = make_wav(&saw(64), 1, &[]); bad[32..34].copy_from_slice(&0u16.to_le_bytes());
        assert!(parse_wav(&bad).is_err());
        let mut bad = make_wav(&saw(64), 1, &[]); bad[22..24].copy_from_slice(&60000u16.to_le_bytes());
        assert!(parse_wav(&bad).is_err());
        let mut bad = make_wav(&saw(64), 1, &[]); bad[20..22].copy_from_slice(&99u16.to_le_bytes());
        assert!(parse_wav(&bad).is_err());
        // truncated mid-chunk, and a chunk length that overflows pointer arithmetic
        assert!(parse_wav(&make_wav(&saw(64), 1, &[])[..30]).is_err());
        let mut ov = make_wav(&saw(64), 1, &[]);
        ov.extend(b"junk"); ov.extend(u32::MAX.to_le_bytes());
        assert!(parse_wav(&ov).is_ok());
    }

    #[test]
    fn nan_and_inf_floats_become_silence() {
        let mut v = b"RIFF".to_vec(); v.extend(0u32.to_le_bytes()); v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes()); v.extend(3u16.to_le_bytes()); v.extend(1u16.to_le_bytes());
        v.extend(44100u32.to_le_bytes()); v.extend(176400u32.to_le_bytes()); v.extend(4u16.to_le_bytes()); v.extend(32u16.to_le_bytes());
        v.extend(b"data"); v.extend(16u32.to_le_bytes());
        for x in [f32::NAN, f32::INFINITY, 0.5f32, -0.5] { v.extend(x.to_le_bytes()); }
        let w = parse_wav(&v).unwrap();
        assert_eq!(w.samples, vec![0.0, 0.0, 0.5, -0.5]);
    }

    #[test]
    fn multi_frame_files_use_the_clm_hint_and_single_cycles_stay_single() {
        let mut clm = b"clm ".to_vec(); clm.extend(8u32.to_le_bytes()); clm.extend(b"<!>512  ");
        let w = parse_wav(&make_wav(&saw(512 * 4), 1, &clm)).unwrap();
        assert_eq!(w.frame_hint, Some(512));
        assert_eq!(frames_of(&w).len(), 4); // hint present but the helper only trusts it when frames divide evenly
        let single = parse_wav(&make_wav(&saw(600), 1, &[])).unwrap();
        assert_eq!(frames_of(&single).len(), 1);
        let multi = parse_wav(&make_wav(&saw(2048 * 3), 1, &[])).unwrap();
        assert_eq!(frames_of(&multi).len(), 3);
    }

    #[test]
    fn user_table_is_normalised_band_limited_and_finite() {
        let w = parse_wav(&make_wav(&saw(600), 1, &[])).unwrap();
        let t = UserTable::from_frames("x", &frames_of(&w)).unwrap();
        for mip in 0..crate::wavetable::N_MIPS {
            let s = t.slice(5, mip);
            assert!(s.iter().all(|x| x.is_finite() && x.abs() < 1.6), "mip {mip}");
        }
        let peak = t.slice(0, 0).iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((peak - 0.95).abs() < 0.01, "peak {peak}");
        // a saw has ~equal energy decay: mip 0 must carry more high-frequency content than the top mip
        let rough = |s: &[f32]| s.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>();
        assert!(rough(t.slice(0, 0)) > rough(t.slice(0, 9)));
    }

    #[test]
    fn folder_scan_and_load_work_and_skip_symlinks() {
        let root = std::env::temp_dir().join(format!("savior_scan_{}", std::process::id()));
        let sub = root.join("AKWF_0001");
        std::fs::create_dir_all(&sub).unwrap();
        for i in 0..40 { std::fs::write(sub.join(format!("w{:03}.wav", i)), make_wav(&saw(300 + i), 1, &[])).unwrap(); }
        std::fs::write(sub.join("notes.txt"), b"hi").unwrap();
        std::fs::write(root.join("bad.wav"), b"garbage").unwrap();
        #[cfg(unix)] { let _ = std::os::unix::fs::symlink(&sub, root.join("loop")); }
        let list = scan(&root);
        assert!(list.iter().any(|e| matches!(e.src, Source::Folder(_)) && e.label.contains("40 waves")), "{:?}", list.iter().map(|e| &e.label).collect::<Vec<_>>());
        assert_eq!(list.iter().filter(|e| matches!(e.src, Source::File(_))).count(), 41);
        let t = load(&Source::Folder(sub.clone())).unwrap();
        assert!(t.name.contains("morph"));
        assert!(load(&Source::File(root.join("bad.wav"))).is_err());
        assert!(load(&Source::File(root.join("missing.wav"))).is_err());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn mutated_files_never_panic() {
        let base = make_wav(&saw(700), 1, &[]);
        let mut x = 0x1234_5678u32;
        let mut rnd = move || { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x };
        for round in 0..3000 {
            let mut b = base.clone();
            for _ in 0..1 + rnd() % 6 { let i = rnd() as usize % b.len(); b[i] = rnd() as u8; }
            if rnd() % 4 == 0 { b.truncate(rnd() as usize % (b.len() + 1)); }
            if let Ok(w) = parse_wav(&b) {
                let fr = frames_of(&w);
                if round % 150 == 0 { let _ = UserTable::from_frames("f", &fr); }
            }
        }
    }

    #[test]
    fn analyze_recovers_saw_harmonics_and_additive_table_reproduces_them() {
        use crate::wavetable::{analyze, Harm};
        let saw: Vec<f32> = (0..2048).map(|i| i as f32 / 2048.0 - 0.5).collect();
        let h = analyze(&saw);
        assert!((h.amp[0] - 1.0).abs() < 1e-3);
        assert!((h.amp[1] - 0.5).abs() < 0.02 && (h.amp[3] - 0.25).abs() < 0.02, "{:?}", &h.amp[..4]);
        // single harmonic 3 -> exactly 3 cycles per table (count rising zero crossings)
        let mut one = Harm::default(); one.amp[2] = 1.0;
        let t = UserTable::from_harmonics("h3", &one, &one, false).unwrap();
        let sl = t.slice(10, 0);
        let up = (0..2048).filter(|&i| sl[i] <= 0.0 && sl[(i + 1) % 2048] > 0.0).count();
        assert_eq!(up, 3);
        // spectral morph: frame 0 follows A, last frame follows B
        let (a, b) = (Harm::saw(), Harm::square());
        let m = UserTable::from_harmonics("m", &a, &b, true).unwrap();
        let ha = analyze(m.slice(0, 0)); let hb = analyze(m.slice(31, 0));
        assert!(ha.amp[1] > 0.4, "saw has an even harmonic {}", ha.amp[1]);
        assert!(hb.amp[1] < 0.02, "square has none {}", hb.amp[1]);
        let mid = analyze(m.slice(15, 0));
        assert!(mid.amp[1] > hb.amp[1] && mid.amp[1] < ha.amp[1]);
        // empty / hostile spectra
        assert!(UserTable::from_harmonics("e", &Harm::default(), &Harm::default(), true).is_none());
        let mut bad = Harm::default(); bad.amp[0] = f32::NAN; bad.amp[1] = 1.0; bad.ph[1] = f32::INFINITY;
        let tb = UserTable::from_harmonics("b", &bad, &bad, true);
        assert!(tb.map_or(true, |t| (0..10).all(|mip| t.slice(3, mip).iter().all(|x| x.is_finite()))));
        // lerp takes the short way round the phase circle
        let (mut p, mut q) = (Harm::default(), Harm::default());
        p.amp[0] = 1.0; q.amp[0] = 1.0; p.ph[0] = 0.1; q.ph[0] = std::f32::consts::TAU - 0.1;
        let l = Harm::lerp(&p, &q, 0.5);
        assert!(l.ph[0].sin().abs() < 1e-3 && l.ph[0].cos() > 0.0, "{}", l.ph[0]);
    }

    #[test]
    fn additive_slot_persists_and_malformed_lines_are_rejected() {
        use crate::wavetable::Harm;
        let spec = AddSpec::new(&Harm::saw(), &Harm::triangle(), true);
        let mut v = vec![None; 16];
        v[3] = Some(Source::Additive(Box::new(spec.clone())));
        let back = slots_from_text(&slots_to_text(&v), 16);
        assert_eq!(back[3], Some(Source::Additive(Box::new(spec.clone()))));
        assert!(load(back[3].as_ref().unwrap()).is_ok());
        let (a, b) = spec.harmonics();
        assert!((a.amp[1] - 0.5).abs() < 0.01 && b.amp[0] > 0.98);
        let good = spec.to_text();
        for bad in [good.replace(":1", ":7"), good[..good.len() - 12].to_string(), format!("{good}:x"), "zz:zz:1".to_string(), String::new()] {
            assert!(AddSpec::from_text(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn slot_persistence_round_trips_and_ignores_junk() {
        let mut v = vec![None; 16];
        v[2] = Some(Source::File(PathBuf::from("/a/b.wav"))); v[5] = Some(Source::Folder(PathBuf::from("/x y")));
        let back = slots_from_text(&slots_to_text(&v), 16);
        assert_eq!(back, v);
        let junk = slots_from_text("99\tF\t/x\nzz\n3\tQ\t/x\n\n4\tF\t\n", 16);
        assert!(junk.iter().all(|e| e.is_none()));
    }
}

#[cfg(test)]
mod engine_tests {
    use super::*;
    use crate::engine::Engine;
    use crate::params::*;
    use crate::shared::Shared;
    use crate::wavetable::{WaveBank, N_TABLES};
    use std::sync::Arc;

    fn render_with(sh: &Arc<Shared>, eng: &mut Engine, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        let mut pos = 0;
        while pos < frames { let n = 256.min(frames - pos); eng.fill(&mut out[pos * 2..(pos + n) * 2]); pos += n; }
        let _ = sh; out
    }

    #[test]
    fn user_table_plays_swaps_live_and_empty_slot_falls_back() {
        let bank = Arc::new(WaveBank::generate());
        let sh = Shared::new();
        let mut v = default_patch();
        v[A_ON] = 1.0; v[A_UNI] = 1.0; v[F_ON] = 0.0; v[A_WT] = N_TABLES as f32; // User 1, nothing loaded yet
        sh.params.load(&v);
        let mut eng = Engine::new(48000.0, sh.clone(), bank);
        sh.note_on(60, 100);
        let empty = render_with(&sh, &mut eng, 12000);
        let rms = |b: &[f32]| (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt();
        assert!(rms(&empty[8000..]) > 0.01, "empty slot must fall back to a real table, not silence");
        // install a bright single cycle (ramp) while the note is held; the fallback (Basic Shapes, position 0) is a sine
        let ramp: Vec<f32> = (0..2048).map(|i| i as f32 / 2048.0 - 0.5).collect();
        let t = UserTable::from_frames("ramp", &[ramp]).unwrap();
        assert!(sh.install_table(0, Arc::new(t)));
        let after = render_with(&sh, &mut eng, 24000);
        assert!(after.iter().all(|x| x.is_finite()));
        // a ramp carries a strong 5th harmonic; the fallback sine has none (single-bin DFT at 5 x 261.63 Hz)
        let h5 = |b: &[f32]| {
            let w = 2.0 * std::f64::consts::PI * 5.0 * 261.6256 / 48000.0;
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, f) in b.chunks(2).enumerate() { re += f[0] as f64 * (w * i as f64).cos(); im += f[0] as f64 * (w * i as f64).sin(); }
            ((re * re + im * im).sqrt() / (b.len() / 2) as f64) as f32
        };
        assert!(h5(&after[16000..]) > 10.0 * h5(&empty[8000..]).max(1e-5), "{} vs {}", h5(&after[16000..]), h5(&empty[8000..]));
        assert!(rms(&after[16000..]) > 0.01);
        // replacing the table hands the old one back for UI-side release
        let t2 = UserTable::from_frames("saw", &[(0..300).map(|i| i as f32 / 300.0 - 0.5).collect()]).unwrap();
        assert!(sh.install_table(0, Arc::new(t2)));
        let _ = render_with(&sh, &mut eng, 512);
        assert!(sh.wt_out.len() <= 1);
        // out-of-range slot is refused
        let t3 = UserTable::from_frames("x", &[vec![0.0, 1.0, 0.0, -1.0]]).unwrap();
        assert!(!sh.install_table(99, Arc::new(t3)));
    }
}
