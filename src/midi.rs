//! Optional MIDI input (feature "midi"). Messages are validated and pushed onto the lock-free queue.

use crate::shared::{Event, Shared};
use std::sync::Arc;

#[cfg(feature = "midi")]
mod imp {
    use super::*;
    pub struct MidiConn { _c: midir::MidiInputConnection<()> }
    pub fn list_ports() -> Vec<String> {
        match midir::MidiInput::new("list") {
            Ok(m) => m.ports().iter().map(|p| m.port_name(p).unwrap_or_else(|_| "?".into())).collect(),
            Err(_) => vec![],
        }
    }
    pub fn connect(index: usize, shared: Arc<Shared>) -> Result<MidiConn, String> {
        let mut m = midir::MidiInput::new("saviorsynth").map_err(|e| e.to_string())?;
        m.ignore(midir::Ignore::SysexAndTime);
        let ports = m.ports();
        let port = ports.get(index).ok_or("MIDI port vanished")?.clone();
        let c = m.connect(&port, "in", move |_, msg, _| handle(msg, &shared), ()).map_err(|e| e.to_string())?;
        Ok(MidiConn { _c: c })
    }
}
#[cfg(not(feature = "midi"))]
mod imp {
    use super::*;
    pub struct MidiConn;
    pub fn list_ports() -> Vec<String> { vec![] }
    pub fn connect(_i: usize, _s: Arc<Shared>) -> Result<MidiConn, String> { Err("built without MIDI support".into()) }
}
pub use imp::*;

#[allow(dead_code)]
fn handle(msg: &[u8], sh: &Shared) {
    if msg.is_empty() { return; }
    let st = msg[0] & 0xF0;
    // v13: channel filter (0 = omni). System messages (>= 0xF0) have no channel and are ignored below anyway.
    let want = sh.midi_chan.load(std::sync::atomic::Ordering::Relaxed);
    if st < 0xF0 && want != 0 && (msg[0] & 0x0F) as u32 + 1 != want { return; }
    let d1 = msg.get(1).copied().unwrap_or(0) & 0x7F;
    let d2 = msg.get(2).copied().unwrap_or(0) & 0x7F;
    match st {
        0x90 if msg.len() >= 3 => if d2 > 0 { sh.note_on(d1, d2) } else { sh.note_off(d1) },
        0x80 if msg.len() >= 3 => sh.note_off(d1),
        0xE0 if msg.len() >= 3 => sh.set_bend((((d2 as i32) << 7 | d1 as i32) - 8192) as f32 / 8192.0),
        0xB0 if msg.len() >= 3 => match d1 {
            1 => sh.set_mod(d2 as f32 / 127.0),
            64 => sh.push(Event::Sustain(d2 >= 64)),
            120 | 123 => sh.push(Event::AllOff),
            cc => sh.cc(cc, d2), // v13: MIDI learn / mapped controllers
        },
        // v13: program change selects a preset (the UI thread performs the load)
        0xC0 if msg.len() >= 2 => sh.midi_pc.store(d1 as u32, std::sync::atomic::Ordering::Relaxed),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn learn_binds_a_cc_and_then_drives_the_parameter() {
        let sh = Shared::new();
        sh.learn.store(MASTER as u32, Ordering::Relaxed);
        handle(&[0xB0, 74, 0], &sh);                       // first CC while learning binds it (value applied too)
        assert_eq!(sh.cc_of(MASTER), Some(74));
        assert_eq!(sh.learn.load(Ordering::Relaxed), u32::MAX);
        assert_eq!(sh.params.get(MASTER), 0.0);
        handle(&[0xB0, 74, 127], &sh);
        assert!((sh.params.get(MASTER) - 1.0).abs() < 1e-6);
        handle(&[0xB0, 74, 64], &sh);
        assert!((sh.params.get(MASTER) - 64.0 / 127.0).abs() < 1e-5);
        assert_eq!(sh.ui_dirty.load(Ordering::Relaxed), 1);
        // learning the same parameter again moves it to the new CC (one CC per parameter)
        sh.learn.store(MASTER as u32, Ordering::Relaxed);
        handle(&[0xB0, 21, 10], &sh);
        assert_eq!((sh.cc_of(MASTER), sh.cc_map[74].load(Ordering::Relaxed)), (Some(21), u32::MAX));
        sh.unmap_param(MASTER);
        assert_eq!(sh.cc_of(MASTER), None);
    }

    #[test]
    fn reserved_ccs_keep_their_meaning_and_cannot_be_learned() {
        let sh = Shared::new();
        sh.learn.store(MASTER as u32, Ordering::Relaxed);
        for cc in [0u8, 1, 32, 64, 120, 123, 127] { handle(&[0xB0, cc, 100], &sh); }
        assert_eq!(sh.cc_of(MASTER), None, "learn must skip reserved controllers");
        assert_eq!(sh.learn.load(Ordering::Relaxed), MASTER as u32, "still waiting for a usable CC");
        assert!((f32::from_bits(sh.modwheel.load(Ordering::Relaxed)) - 100.0 / 127.0).abs() < 1e-5, "CC1 still drives the mod wheel");
    }

    #[test]
    fn channel_filter_and_program_change() {
        let sh = Shared::new();
        sh.midi_chan.store(3, Ordering::Relaxed);          // only channel 3
        handle(&[0x90, 60, 100], &sh);                     // ch 1 -> ignored
        assert!(sh.events.pop().is_none());
        handle(&[0x92, 60, 100], &sh);                     // ch 3 -> accepted
        assert!(matches!(sh.events.pop(), Some(Event::NoteOn(60, 100))));
        handle(&[0xC1, 5], &sh);                           // program change on ch 2 -> filtered
        assert_eq!(sh.midi_pc.load(Ordering::Relaxed), u32::MAX);
        handle(&[0xC2, 5], &sh);
        assert_eq!(sh.midi_pc.load(Ordering::Relaxed), 5);
        sh.midi_chan.store(0, Ordering::Relaxed);          // omni
        handle(&[0x9F, 61, 90], &sh);
        assert!(matches!(sh.events.pop(), Some(Event::NoteOn(61, 90))));
        // truncated / garbage messages never panic
        for m in [&[0xB0u8][..], &[0xC0], &[0xB0, 74], &[0xF8], &[]] { handle(m, &sh); }
    }
}
