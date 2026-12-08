//! cpal output stream. The callback owns the engine (no locks); it renders interleaved stereo
//! into a pre-allocated scratch buffer and converts to whatever sample format the device wants.

use crate::engine::Engine;
use crate::shared::Shared;
use crate::wavetable::WaveBank;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub struct AudioHandle { _stream: cpal::Stream, pub info: String }

pub fn start(shared: Arc<Shared>, bank: Arc<WaveBank>) -> Result<AudioHandle, String> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no audio output device found")?;
    let name = device.name().unwrap_or_else(|_| "unknown device".into());
    let supported = device.default_output_config().map_err(|e| format!("output config: {e}"))?;
    let sr = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    if channels == 0 || sr < 8000 { return Err("unsupported audio device configuration".into()); }
    shared.sample_rate.store(sr, Ordering::Relaxed);
    let cfg: cpal::StreamConfig = supported.config();
    let err_flag = shared.clone();
    let engine = Engine::new(sr as f32, shared, bank);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build::<f32>(&device, &cfg, engine, channels, err_flag),
        SampleFormat::I16 => build::<i16>(&device, &cfg, engine, channels, err_flag),
        SampleFormat::U16 => build::<u16>(&device, &cfg, engine, channels, err_flag),
        SampleFormat::I32 => build::<i32>(&device, &cfg, engine, channels, err_flag),
        f => Err(format!("unsupported sample format {f:?}")),
    }?;
    stream.play().map_err(|e| format!("cannot start stream: {e}"))?;
    Ok(AudioHandle { _stream: stream, info: format!("{} @ {} Hz", name, sr) })
}

fn build<T>(device: &cpal::Device, cfg: &cpal::StreamConfig, mut engine: Engine, channels: usize, err_flag: Arc<Shared>) -> Result<cpal::Stream, String>
where T: SizedSample + FromSample<f32> {
    const CHUNK: usize = 4096;
    let mut scratch = vec![0.0f32; CHUNK * 2];
    device.build_output_stream(
        cfg,
        move |data: &mut [T], _| {
            let frames = data.len() / channels;
            let mut done = 0;
            while done < frames {
                let n = (frames - done).min(CHUNK);
                engine.fill(&mut scratch[..n * 2]);
                for i in 0..n {
                    let (l, r) = (scratch[2 * i], scratch[2 * i + 1]);
                    let o = &mut data[(done + i) * channels..(done + i + 1) * channels];
                    if channels == 1 { o[0] = T::from_sample(0.5 * (l + r)); }
                    else { for (c, s) in o.iter_mut().enumerate() { *s = T::from_sample(match c { 0 => l, 1 => r, _ => 0.0 }); } }
                }
                done += n;
            }
        },
        // AUDIT: remember the failure so the UI can tell the user (before: only printed to a console nobody sees)
        move |e| { eprintln!("audio stream error: {e}"); err_flag.audio_err.store(1, Ordering::Relaxed); },
        None,
    ).map_err(|e| format!("cannot open audio stream: {e}"))
}

/// v14: retry schedule for re-opening the output device after it was lost (unplugged USB interface, sleep/wake, device
/// switched in the OS). Exponential back-off 1 s, 2 s, 4 s ... capped at 15 s so a missing device is polled cheaply.
pub struct Recovery { next: f64, delay: f64 }

impl Recovery {
    pub fn new() -> Self { Recovery { next: 0.0, delay: 1.0 } }
    /// Is it time for another attempt at `now` (seconds)?
    pub fn due(&self, now: f64) -> bool { now >= self.next }
    /// The stream just died: first retry soon, back-off restarts.
    pub fn lost(&mut self, now: f64) { self.next = now + 0.5; self.delay = 1.0; }
    /// An attempt failed: returns the wait until the next one.
    pub fn failed(&mut self, now: f64) -> f64 { let d = self.delay; self.next = now + d; self.delay = (self.delay * 2.0).min(15.0); d }
    pub fn ok(&mut self) { self.next = 0.0; self.delay = 1.0; }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backoff_schedule() {
        let mut r = Recovery::new();
        assert!(r.due(0.0));
        r.lost(10.0);
        assert!(!r.due(10.2) && r.due(10.5));
        assert_eq!(r.failed(10.5), 1.0);
        assert!(!r.due(11.4) && r.due(11.5));
        assert_eq!(r.failed(11.5), 2.0);
        assert_eq!(r.failed(13.5), 4.0);
        assert_eq!(r.failed(17.5), 8.0);
        assert_eq!(r.failed(25.5), 15.0);
        assert_eq!(r.failed(40.5), 15.0, "capped");
        r.ok();
        assert!(r.due(0.0));
        r.lost(100.0);
        assert_eq!(r.failed(100.5), 1.0, "back-off restarts after a new loss");
    }
}
