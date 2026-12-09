//! v17: record the master output to a 16-bit stereo WAV file.
//! The audio thread only pushes samples into a lock-free queue (never blocks, never allocates); a writer thread drains it
//! to disk through a buffered file. Robustness: the file is created with `create_new` (never overwrites / follows a
//! pre-planted file), the queue overflowing is counted and reported (a gap is audible, not silent corruption), a hard size
//! cap stops the take cleanly, any I/O error stops the take and is reported, and the RIFF header is patched on every exit
//! path so a finished (or failed) take is always a valid WAV.

use crate::shared::Shared;
use std::fs::OpenOptions;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Hard cap per take (data bytes). WAV sizes are 32-bit; stay well below 4 GiB.
pub const MAX_BYTES: u64 = 1_500_000_000;

pub struct Recorder {
    handle: Option<JoinHandle<Outcome>>,
    sh: Arc<Shared>,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Outcome { pub bytes: u64, pub dropped: u32, pub error: Option<String> }

/// 44-byte canonical PCM header.
pub fn wav_header(data_bytes: u32, sr: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&data_bytes.saturating_add(36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes());          // PCM
    h[22..24].copy_from_slice(&2u16.to_le_bytes());          // stereo
    h[24..28].copy_from_slice(&sr.to_le_bytes());
    h[28..32].copy_from_slice(&(sr.saturating_mul(4)).to_le_bytes()); // byte rate
    h[32..34].copy_from_slice(&4u16.to_le_bytes());          // block align
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data_bytes.to_le_bytes());
    h
}

#[inline]
pub fn to_i16(x: f32) -> i16 { if x.is_finite() { (x.clamp(-1.0, 1.0) * 32767.0).round() as i16 } else { 0 } }

/// Where takes go: ~/Music, else the home folder, else the temp folder.
pub fn default_dir() -> PathBuf {
    let home = if cfg!(windows) { std::env::var_os("USERPROFILE") } else { std::env::var_os("HOME") }
        .filter(|h| !h.is_empty()).map(PathBuf::from).filter(|h| h.is_absolute());
    match home { Some(h) => { let m = h.join("Music"); if m.is_dir() { m } else { h } } None => std::env::temp_dir() }
}

impl Recorder {
    /// Starts a take in `dir`. Err = human readable reason (file could not be created ...).
    pub fn start(sh: &Arc<Shared>, dir: &Path) -> Result<Recorder, String> {
        let sr = sh.sample_rate.load(Ordering::Relaxed).clamp(8000, 384_000);
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut file = None; let mut path = PathBuf::new();
        for n in 0..100 {
            path = dir.join(if n == 0 { format!("saviorsynth_rec_{stamp}.wav") } else { format!("saviorsynth_rec_{stamp}_{n}.wav") });
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(f) => { file = Some(f); break; }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("cannot create {}: {e}", path.display())),
            }
        }
        let Some(file) = file else { return Err("no free file name".into()) };
        while sh.rec_q.pop().is_some() {}          // stale samples from an earlier take
        sh.rec_drop.store(0, Ordering::Relaxed);
        let mut w = BufWriter::with_capacity(1 << 16, file);
        w.write_all(&wav_header(0, sr)).map_err(|e| format!("write failed: {e}"))?;
        sh.rec_on.store(true, Ordering::Release);
        let shc = sh.clone();
        let handle = std::thread::Builder::new().name("saviorsynth-rec".into()).spawn(move || writer(shc, w, sr))
            .map_err(|e| { sh.rec_on.store(false, Ordering::Release); format!("thread: {e}") })?;
        Ok(Recorder { handle: Some(handle), sh: sh.clone(), path })
    }

    /// True while the writer thread is still running (false after a stop, a size cap or an I/O error).
    pub fn active(&self) -> bool { self.handle.as_ref().map_or(false, |h| !h.is_finished()) }

    /// Stops the take, finalizes the file and reports what happened.
    pub fn stop(mut self, _sh: &Shared) -> Outcome {
        self.sh.rec_on.store(false, Ordering::Release);
        match self.handle.take().map(|h| h.join()) {
            Some(Ok(o)) => o,
            _ => Outcome { bytes: 0, dropped: 0, error: Some("writer thread failed".into()) },
        }
    }
}

/// Dropping a live take (window closed, panic unwinding) still finalizes the file so it stays a valid WAV.
impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(h) = self.handle.take() { self.sh.rec_on.store(false, Ordering::Release); let _ = h.join(); }
    }
}

fn writer(sh: Arc<Shared>, mut w: BufWriter<std::fs::File>, sr: u32) -> Outcome {
    let mut bytes: u64 = 0;
    let mut error: Option<String> = None;
    let mut idle_after_stop = false;
    loop {
        let on = sh.rec_on.load(Ordering::Acquire);
        let mut n = 0;
        while let Some(x) = sh.rec_q.pop() {
            if let Err(e) = w.write_all(&to_i16(x).to_le_bytes()) { error = Some(format!("write failed: {e}")); break; }
            bytes += 2; n += 1;
            if bytes >= MAX_BYTES { error = Some("size limit reached".into()); break; }
            if n >= 1 << 16 { break; } // keep checking the flags
        }
        if error.is_some() { break; }
        if sh.sample_rate.load(Ordering::Relaxed) != sr && on { error = Some("audio device sample rate changed".into()); break; }
        if !on { if idle_after_stop { break; } idle_after_stop = n == 0; if n == 0 { break; } continue; }
        if n == 0 { std::thread::sleep(Duration::from_millis(5)); }
    }
    sh.rec_on.store(false, Ordering::Release);
    let bytes = bytes & !3; // whole stereo frames only
    // finalize: flush, then patch the header sizes (also after an error, so the file stays playable)
    let fin = (|| -> std::io::Result<()> {
        w.flush()?;
        let f = w.get_mut();
        f.set_len(44 + bytes)?;
        f.seek(SeekFrom::Start(0))?;
        f.write_all(&wav_header(bytes as u32, sr))?;
        f.sync_all()
    })();
    if let (Err(e), None) = (fin, error.as_ref()) { error = Some(format!("finalize failed: {e}")); }
    Outcome { bytes, dropped: sh.rec_drop.load(Ordering::Relaxed), error }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_is_canonical() {
        let h = wav_header(1000, 48000);
        assert_eq!(&h[0..4], b"RIFF"); assert_eq!(&h[8..12], b"WAVE"); assert_eq!(&h[36..40], b"data");
        assert_eq!(u32::from_le_bytes(h[4..8].try_into().unwrap()), 1036);
        assert_eq!(u32::from_le_bytes(h[24..28].try_into().unwrap()), 48000);
        assert_eq!(u32::from_le_bytes(h[28..32].try_into().unwrap()), 192000);
        assert_eq!(u32::from_le_bytes(h[40..44].try_into().unwrap()), 1000);
    }

    #[test]
    fn sample_conversion_clamps_and_rejects_nan() {
        assert_eq!(to_i16(0.0), 0); assert_eq!(to_i16(1.0), 32767); assert_eq!(to_i16(-5.0), -32767);
        assert_eq!(to_i16(f32::NAN), 0); assert_eq!(to_i16(f32::INFINITY), 0);
    }

    #[test]
    fn take_round_trips_and_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("saviorsynth_rec_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sh = Shared::new();
        let r = Recorder::start(&sh, &dir).unwrap();
        for i in 0..4000 { while sh.rec_q.push(if i % 2 == 0 { 0.5 } else { -0.5 }).is_err() { std::thread::sleep(Duration::from_millis(1)); } }
        std::thread::sleep(Duration::from_millis(50));
        let path = r.path.clone();
        let out = r.stop(&sh);
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.bytes, 8000);
        let data = std::fs::read(&path).unwrap();
        assert_eq!(data.len(), 44 + 8000);
        assert_eq!(u32::from_le_bytes(data[40..44].try_into().unwrap()), 8000);
        assert_eq!(i16::from_le_bytes([data[44], data[45]]), 16384);
        assert_eq!(i16::from_le_bytes([data[46], data[47]]), -16384);
        // a second take in the same second must pick a different name instead of clobbering the first
        let r2 = Recorder::start(&sh, &dir).unwrap();
        assert_ne!(r2.path, path);
        let _ = r2.stop(&sh);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unwritable_directory_reports_error() {
        let sh = Shared::new();
        assert!(Recorder::start(&sh, Path::new("/nonexistent_dir_for_saviorsynth/x")).is_err());
        assert!(!sh.rec_on.load(Ordering::Relaxed));
    }
}
