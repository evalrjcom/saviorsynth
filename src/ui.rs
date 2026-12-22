//! FLTK user interface: custom knobs / sliders / views, preset browser, on-screen + computer keyboard.
//! All widgets read parameter values straight from the lock-free store when they draw, so a preset
//! change (or MIDI/automation) only needs a redraw.

use crate::params::*;
use crate::presets::{self, Preset};
use crate::shared::{Event as SynthEvent, Shared, SCOPE_LEN};
use crate::wavetable::{self, Harm, WaveBank, N_HARM, N_TABLES, N_USER};
use crate::wavimport::{self, AddSpec, Source};
use crate::{audio, midi, APP_ID, APP_VERSION};
use fltk::{app, browser, button, dialog, draw, draw::LineStyle, enums::*, frame, group, menu, prelude::*, widget, window};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

// ------------------------------------------------------------------ theme
const BG: u32 = 0x12141a;
const PANEL: u32 = 0x1b1f28;
const PANEL2: u32 = 0x262c39;
const EDGE: u32 = 0x303746;
const TXT: u32 = 0xc3cad8;
const DIM: u32 = 0x7a8396;
const ACC: u32 = 0x2fd0e6;
const ACC2: u32 = 0xf0a030;
const TRACK: u32 = 0x363e4e;
fn col(h: u32) -> Color { Color::from_hex(h) }

// v27: what the pointer is over (parameter index + widget kind) and a transient message; the status bar reads both.
const K_KNOB: u8 = 0;
const K_TOGGLE: u8 = 1;
const K_CHOICE: u8 = 2;
thread_local! {
    static HOVER: Cell<Option<(usize, u8)>> = const { Cell::new(None) };
    static NOTE: RefCell<String> = const { RefCell::new(String::new()) };
    static PRESET: RefCell<String> = const { RefCell::new(String::new()) }; // v28: "name  12/372  edited"
}
fn help_window() {
    let mut w = window::Window::new(0, 0, 560, 420, "saviorsynth - shortcuts").center_screen();
    w.set_color(col(BG));
    w.make_modal(true);
    let rows: &[(&str, &str)] = &[
        ("Play", "A W S E D F T G Y H U J K O L P ;   = notes      Z / X = octave down / up"),
        ("Presets", "PgUp / PgDn = previous / next      / or Ctrl+F = find by name or category"),
        ("Pages", "F2 = Synth      F3 = Drums + looper      F4 = Layer + split keyboard"),
        ("Knobs", "drag = change      Shift+drag = fine      mouse wheel = step"),
        ("", "double-click = reset to default      middle-click = type an exact value"),
        ("MIDI", "right-click a control = MIDI learn      Ctrl+right-click = clear its mapping"),
        ("Edit", "Ctrl+Z = undo      Ctrl+Y or Ctrl+Shift+Z = redo"),
        ("Safety", "Esc = panic (all notes off)      Panic button does the same"),
        ("Status bar", "hover any control to see its full name, value and the gestures that work on it"),
        ("Help", "F1 = this window"),
    ];
    let mut y = 18;
    let mut t = label(20, y, 520, 22, "KEYBOARD AND MOUSE SHORTCUTS", ACC, 14); t.set_label_font(Font::HelveticaBold);
    y += 36;
    for (a, b) in rows {
        let mut l = label(20, y, 90, 20, a, ACC2, 11); l.set_label_font(Font::HelveticaBold);
        label(112, y, 440, 20, b, TXT, 11);
        y += 30;
    }
    let mut ok = button::Button::new(230, 376, 100, 28, "Close");
    style_button(&mut ok);
    { let mut ww = w.clone(); ok.set_callback(move |_| ww.hide()); }
    w.end(); w.show();
    while w.shown() { app::wait(); }
    app::delete_widget(w); // v28 FIX: hidden windows are not freed; every F1 press leaked one
}

fn hover_set(p: Option<(usize, u8)>) { HOVER.with(|h| h.set(p)); }
fn hover_is(p: usize) -> bool { HOVER.with(|h| h.get().map(|x| x.0) == Some(p)) }
fn note_set(t: &str) { NOTE.with(|n| *n.borrow_mut() = t.to_string()); }
fn status_key() -> (Option<(usize, u8)>, String, String) { (HOVER.with(|h| h.get()), NOTE.with(|n| n.borrow().clone()), PRESET.with(|n| n.borrow().clone())) }

/// Parse a typed number (accepts a comma as decimal separator and a trailing %).
fn parse_num(t: &str) -> Option<f32> {
    let t = t.trim().trim_end_matches('%').trim().replace(',', ".");
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// v27: middle-click a control to type an exact value (percent of the range; whole numbers for stepped controls).
fn type_value(sh: &Shared, p: usize) {
    let def = &PARAMS[p];
    let cur = sh.params.get(p);
    let r = match def.kind {
        Kind::Enum(_) | Kind::Bool => return,
        Kind::Int => dialog::input_default(&format!("{}  ({} to {})", def.name, def.min, def.max), &format!("{}", cur.round())).and_then(|t| parse_num(&t)),
        _ => dialog::input_default(&format!("{}  - position in percent (0 - 100)", def.name), &format!("{:.1}", def.to_norm(cur) * 100.0)).and_then(|t| parse_num(&t).map(|v| def.from_norm((v / 100.0).clamp(0.0, 1.0)))),
    };
    if let Some(v) = r { sh.params.set(p, def.clamp(v)); }
}

/// Parameters that belong to the *session*, not the patch: tempo, humanize, drum machine, looper.
/// They are kept when you browse presets (except "Beats" demos and files you load yourself).
fn is_global(i: usize) -> bool { let k = PARAMS[i].key; k == "BPM" || k == "TRANSPOSE" || k == "KEY_ROOT" || k == "KEY_SCALE" || k.starts_with("DR_") || k.starts_with("LP_") || k.starts_with("HUM_") }

/// Chord / progression / arpeggiator settings (the performance stage).
fn is_perf(i: usize) -> bool { let k = PARAMS[i].key; k.starts_with("CH_") || k.starts_with("PR_") || k.starts_with("AR_") }
/// Preset categories that carry their own performance settings (they replace the running stage's setup).
fn carries_perf(cat: &str) -> bool { matches!(cat, "Chords" | "Progressions" | "Arps" | "Beats" | "User") }

/// Merge a preset into the running session. Session settings (tempo, drums, looper, humanize) survive normal browsing;
/// while a progression/arpeggiator is playing, a plain *instrument* preset keeps the stage and its latched keys, so you
/// can change sounds without it stopping. Returns true when the performance stage was active (-> soft sound change).
/// v10: Transpose and Key Lock belong to the player, not the patch: they survive *every* preset load (even Beats / User).
fn is_session(i: usize) -> bool { let k = PARAMS[i].key; k == "TRANSPOSE" || k == "KEY_ROOT" || k == "KEY_SCALE" || k.starts_with("SPLIT_") || k.starts_with("LAYER_") }

/// v15: preset morphing - two captured sounds and the blend position between them.
#[derive(Default)]
struct MorphState { a: Option<Vec<f32>>, b: Option<Vec<f32>>, t: f32 }

/// Parameters that make up "the sound" (everything except tempo/drums/looper, transpose/key and the chord/arp stage).
fn is_sound(i: usize) -> bool { !is_global(i) && !is_perf(i) && !is_session(i) }

fn apply_morph(sh: &Shared, st: &MorphState, refresh: &Refresh) {
    if let (Some(a), Some(b)) = (&st.a, &st.b) {
        let v = crate::morph::morph(a, b, &sh.params.snapshot(), st.t, is_sound);
        sh.params.load(&v); // one atomic batch: the audio thread never sees a half-morphed patch
        for r in refresh.borrow().iter() { r(); }
        app::redraw();
    }
}

/// v11: apply one undo/redo step to the parameter store and refresh every widget.
fn apply_history(sh: &Shared, hist: &Rc<RefCell<crate::history::History>>, refresh: &Refresh, undo: bool) {
    let cur = sh.params.snapshot();
    let target = { let mut h = hist.borrow_mut(); if undo { h.undo(&cur) } else { h.redo(&cur) } };
    if let Some(v) = target {
        sh.params.load(&v);
        hist.borrow_mut().rebase(&sh.params.snapshot());
        for r in refresh.borrow().iter() { r(); }
        app::redraw();
    }
}

fn merge_preset(vals: &mut [f32], now: &[f32], cat: &str) -> bool {
    for i in 0..PARAM_COUNT { if is_session(i) { vals[i] = now[i]; } }
    let perf_on = now[CH_MODE] >= 0.5 || now[AR_ON] >= 0.5;
    if cat != "Beats" && cat != "User" {
        for i in 0..PARAM_COUNT { if is_global(i) { vals[i] = now[i]; } }
    }
    if perf_on && !carries_perf(cat) {
        for i in 0..PARAM_COUNT { if is_perf(i) { vals[i] = now[i]; } }
    }
    perf_on
}

type Refresh = Rc<RefCell<Vec<Box<dyn Fn()>>>>;

#[derive(Clone)]
struct Ctx { sh: Arc<Shared>, bank: Arc<WaveBank>, refresh: Refresh, slots: Rc<RefCell<Vec<Option<Source>>>>, labs: Rc<RefCell<Vec<window::Window>>> }

#[derive(Clone, Copy, PartialEq)]
enum Style { Knob, VSlider, HSlider }

// v28 FIX: FLTK menus also treat '|' as "next item", a leading '_' as a divider and '\' as an escape, so a preset or MIDI
// port name containing them shifted every later index (the wrong preset loaded).
fn esc(s: &str) -> String {
    let t = s.replace('\\', "\\\\").replace('&', "&&").replace('/', "\\/").replace('|', "\u{a6}");
    if t.starts_with('_') { format!("\\{t}") } else { t }
}
/// v28 FIX: browser lists need different escaping from menus ('@' is a format code; '/' and '&' are literal).
fn esc_line(s: &str) -> String { if s.starts_with('@') { format!("@.{s}") } else { s.to_string() } }

// ------------------------------------------------------------------ small widgets

fn panel(x: i32, y: i32, w: i32, h: i32, title: &str) {
    let mut f = widget::Widget::new(x, y, w, h, "");
    let t = title.to_string();
    f.draw(move |f| {
        draw::set_draw_color(col(PANEL));
        draw::draw_rounded_rectf(f.x(), f.y(), f.w(), f.h(), 6);
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(f.x() + 1, f.y() + 1, f.w() - 2, f.h() - 2);
        draw::set_font(Font::HelveticaBold, 11);
        draw::set_draw_color(col(ACC));
        draw::draw_text2(&t, f.x() + 8, f.y() + 3, f.w() - 16, 14, Align::Left | Align::Inside);
    });
}

fn label(x: i32, y: i32, w: i32, h: i32, text: &str, color: u32, size: i32) -> frame::Frame {
    let mut f = frame::Frame::new(x, y, w, h, "");
    f.set_label(text);
    f.set_label_color(col(color));
    f.set_label_size(size);
    f.set_align(Align::Left | Align::Inside);
    f
}

fn style_choice(ch: &mut menu::Choice) {
    ch.set_color(col(PANEL2));
    ch.set_text_color(col(TXT));
    ch.set_text_size(11);
    ch.set_frame(FrameType::FlatBox);
    ch.set_down_frame(FrameType::FlatBox);
    ch.clear_visible_focus();
}

/// v17: tell the user what a finished take produced (only when something is worth saying).
fn report_take(path: &std::path::Path, o: &crate::recorder::Outcome) {
    if o.error.is_some() || o.dropped > 0 {
        let mut m = format!("Saved {} ({:.1} MB).", path.display(), o.bytes as f64 / 1e6);
        if let Some(e) = &o.error { m.push_str(&format!("\nStopped early: {e}.")); }
        if o.dropped > 0 { m.push_str(&format!("\n{} samples were dropped (disk too slow) - the take has gaps.", o.dropped)); }
        dialog::alert_default(&m);
    }
}

fn style_button(b: &mut button::Button) {
    b.set_color(col(PANEL2));
    b.set_selection_color(col(ACC));
    b.set_label_color(col(TXT));
    b.set_label_size(11);
    b.set_frame(FrameType::FlatBox);
    b.set_down_frame(FrameType::FlatBox);
    b.clear_visible_focus();
}

fn choice(c: &Ctx, x: i32, y: i32, w: i32, h: i32, p: usize) -> menu::Choice {
    let mut ch = menu::Choice::new(x, y, w, h, "");
    style_choice(&mut ch);
    if let Kind::Enum(names) = PARAMS[p].kind { for n in names.iter() { ch.add_choice(&esc(n)); } }
    ch.set_value(c.sh.params.get(p) as i32);
    let sh = c.sh.clone();
    ch.set_callback(move |cc| sh.params.set(p, cc.value().max(0) as f32));
    let (sh2, ch2) = (c.sh.clone(), ch.clone());
    c.refresh.borrow_mut().push(Box::new(move || { let mut k = ch2.clone(); k.set_value(sh2.params.get(p) as i32); }));
    ch.handle(move |_, ev| { match ev { Event::Enter => hover_set(Some((p, K_CHOICE))), Event::Leave => hover_set(None), _ => {} } false });
    ch
}

/// v13: right-click = MIDI learn for this parameter (click again to cancel, Ctrl+right-click clears its mapping).
fn learn_click(sh: &Shared, p: usize) -> bool {
    if app::event_mouse_button() != app::MouseButton::Right { return false; }
    if app::event_state().contains(EventState::Ctrl) { sh.unmap_param(p); sh.learn.store(u32::MAX, std::sync::atomic::Ordering::Relaxed); }
    else if sh.learn.load(std::sync::atomic::Ordering::Relaxed) == p as u32 { sh.learn.store(u32::MAX, std::sync::atomic::Ordering::Relaxed); }
    else { sh.learn.store(p as u32, std::sync::atomic::Ordering::Relaxed); }
    app::redraw();
    true
}

/// v13: orange frame while waiting for a CC, small "CCn" tag when a controller drives the parameter.
fn learn_overlay(sh: &Shared, p: usize, x: i32, y: i32, w: i32, h: i32) {
    if sh.learn.load(std::sync::atomic::Ordering::Relaxed) == p as u32 {
        draw::set_draw_color(col(0xe0a030));
        draw::draw_rect(x, y, w, h);
        draw::draw_rect(x + 1, y + 1, w - 2, h - 2);
    } else if let Some(cc) = sh.cc_of(p) {
        draw::set_font(Font::Helvetica, 8);
        draw::set_draw_color(col(0xe0a030));
        draw::draw_text2(&format!("CC{cc}"), x, y, w, 9, Align::Right);
    }
}

fn toggle(c: &Ctx, x: i32, y: i32, w: i32, h: i32, p: usize, text: &str) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let (sh, lab) = (c.sh.clone(), text.to_string());
    let shd = c.sh.clone();
    wd.draw(move |w| {
        let on = sh.params.get(p) >= 0.5;
        let hot = hover_is(p);
        draw::set_draw_color(col(match (on, hot) { (true, true) => 0x6fe2f2, (true, false) => ACC, (false, true) => 0x343c4d, _ => PANEL2 }));
        draw::draw_rounded_rectf(w.x(), w.y(), w.w(), w.h(), 4);
        draw::set_font(Font::HelveticaBold, 10);
        draw::set_draw_color(col(if on { BG } else { DIM }));
        draw::draw_text2(&lab, w.x(), w.y(), w.w(), w.h(), Align::Center);
        learn_overlay(&shd, p, w.x(), w.y(), w.w(), w.h());
    });
    let sh = c.sh.clone();
    wd.handle(move |w, ev| match ev {
        Event::Push if learn_click(&sh, p) => true,
        Event::Push => { let v = if sh.params.get(p) >= 0.5 { 0.0 } else { 1.0 }; sh.params.set(p, v); w.redraw(); true }
        Event::Enter => { hover_set(Some((p, K_TOGGLE))); w.redraw(); true }
        Event::Leave => { hover_set(None); w.redraw(); true }
        _ => false,
    });
    wd
}

/// Knob / vertical slider / horizontal slider bound to parameter `p`.
fn ctl(c: &Ctx, x: i32, y: i32, w: i32, h: i32, p: usize, text: &str, style: Style) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let (sh, lab) = (c.sh.clone(), text.to_string());
    let dragging = Rc::new(Cell::new(false));
    let hover = Rc::new(Cell::new(false));
    let (dr1, hv1) = (dragging.clone(), hover.clone());
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        let def = &PARAMS[p];
        let v = sh.params.get(p);
        let n = def.to_norm(v);
        draw::set_draw_color(col(PANEL));
        draw::draw_rectf(x, y, ww, hh);
        let active = dr1.get();
        let lab_h = if style == Style::HSlider { 0 } else { 13 };
        match style {
            Style::Knob => {
                let d = (ww - 8).min(hh - lab_h - 4).clamp(16, 38);
                let r = d / 2;
                let (cx, cy) = (x + ww / 2, y + (hh - lab_h) / 2);
                draw::draw_circle_fill(cx - r + 3, cy - r + 3, d - 6, col(PANEL2));
                draw::set_line_style(LineStyle::Solid | LineStyle::CapRound, 3);
                draw::set_draw_color(col(if hv1.get() && !active { 0x4a5468 } else { TRACK }));
                draw::draw_arc(cx - r, cy - r, d, d, -45.0, 225.0);
                let ang = 225.0 - 270.0 * n as f64;
                let bipolar = def.min < 0.0 && def.max > 0.0 && def.kind == Kind::Lin;
                draw::set_draw_color(col(if active { 0x8af0ff } else { ACC }));
                if bipolar { let (a, b) = if ang >= 90.0 { (90.0, ang) } else { (ang, 90.0) }; draw::draw_arc(cx - r, cy - r, d, d, a, b); }
                else { draw::draw_arc(cx - r, cy - r, d, d, ang, 225.0); }
                draw::set_line_style(LineStyle::Solid, 2);
                draw::set_draw_color(col(TXT));
                let rad = ang.to_radians();
                let (ix, iy) = (cx as f64 + (r as f64 - 2.0) * rad.cos(), cy as f64 - (r as f64 - 2.0) * rad.sin());
                let (jx, jy) = (cx as f64 + (r as f64 * 0.35) * rad.cos(), cy as f64 - (r as f64 * 0.35) * rad.sin());
                draw::draw_line(jx as i32, jy as i32, ix as i32, iy as i32);
                draw::set_line_style(LineStyle::Solid, 0);
            }
            Style::VSlider => {
                let (cx, top, bot) = (x + ww / 2, y + 4, y + hh - lab_h - 3);
                draw::set_draw_color(col(TRACK));
                draw::draw_rectf(cx - 2, top, 4, bot - top);
                let ty = bot - ((bot - top) as f32 * n) as i32;
                draw::set_draw_color(col(ACC));
                draw::draw_rectf(cx - 2, ty, 4, bot - ty);
                draw::set_draw_color(col(if active { 0x8af0ff } else { TXT }));
                draw::draw_rounded_rectf(cx - 9, ty - 4, 18, 8, 3);
            }
            Style::HSlider => {
                let (left, right, cy) = (x + 6, x + ww - 6, y + hh / 2);
                draw::set_draw_color(col(TRACK));
                draw::draw_rectf(left, cy - 2, right - left, 4);
                let tx = left + ((right - left) as f32 * n) as i32;
                let zero = if def.min < 0.0 { left + (right - left) / 2 } else { left };
                draw::set_draw_color(col(ACC));
                draw::draw_rectf(zero.min(tx), cy - 2, (tx - zero).abs().max(1), 4);
                draw::set_draw_color(col(if active { 0x8af0ff } else { TXT }));
                draw::draw_rounded_rectf(tx - 4, cy - 8, 8, 16, 3);
                if active || hv1.get() {
                    draw::set_font(Font::Helvetica, 10);
                    draw::set_draw_color(col(ACC2));
                    draw::draw_text2(&def.format(v), x, y - 1, ww, 11, Align::Center);
                }
            }
        }
        if lab_h > 0 {
            draw::set_font(Font::Helvetica, 10);
            let (t, c) = if active || hv1.get() { (def.format(v), ACC2) } else { (lab.clone(), DIM) };
            draw::set_draw_color(col(c));
            draw::draw_text2(&t, x, y + hh - lab_h, ww, lab_h, Align::Center);
        }
        learn_overlay(&sh, p, x, y, ww, hh);
    });

    let sh = c.sh.clone();
    let (start_n, start_x, start_y) = (Rc::new(Cell::new(0.0f32)), Rc::new(Cell::new(0i32)), Rc::new(Cell::new(0i32)));
    wd.handle(move |w, ev| {
        let def = &PARAMS[p];
        let discrete = def.is_discrete();
        let span = (def.max - def.min).max(1.0);
        match ev {
            Event::Push if learn_click(&sh, p) => true,
            Event::Push if app::event_button() == 2 => { type_value(&sh, p); w.redraw(); true }
            Event::Push => {
                if app::event_button() != 1 { return false; }
                if app::event_clicks() { sh.params.set(p, def.def); w.redraw(); return true; }
                start_n.set(def.to_norm(sh.params.get(p)));
                start_x.set(app::event_x()); start_y.set(app::event_y());
                dragging.set(true);
                if style != Style::Knob { drag_abs(&sh, w, p, style); }
                w.redraw(); true
            }
            Event::Drag => {
                if !dragging.get() { return false; }
                match style {
                    Style::Knob => {
                        let dy = (start_y.get() - app::event_y()) as f32;
                        let fine = app::event_state().contains(EventState::Shift);
                        let per_px = if discrete { 1.0 / (10.0 * span) } else if fine { 1.0 / 1600.0 } else { 1.0 / 180.0 };
                        sh.params.set(p, def.from_norm(start_n.get() + dy * per_px));
                    }
                    _ => drag_abs(&sh, w, p, style),
                }
                w.redraw(); true
            }
            Event::Released => { dragging.set(false); w.redraw(); true }
            Event::MouseWheel => {
                let dy = -(app::event_dy_value() as f32);
                if dy == 0.0 { return false; }
                let cur = sh.params.get(p);
                if discrete { sh.params.set(p, cur + dy.signum()); }
                else {
                    let step = if app::event_state().contains(EventState::Shift) { 0.002 } else { 0.02 };
                    sh.params.set(p, def.from_norm(def.to_norm(cur) + dy.signum() * step));
                }
                w.redraw(); true
            }
            Event::Enter => { hover.set(true); hover_set(Some((p, K_KNOB))); w.redraw(); true }
            Event::Leave => { hover.set(false); hover_set(None); w.redraw(); true }
            _ => false,
        }
    });
    wd
}

fn drag_abs(sh: &Shared, w: &widget::Widget, p: usize, style: Style) {
    let def = &PARAMS[p];
    let n = match style {
        Style::VSlider => { let (top, bot) = (w.y() + 4, w.y() + w.h() - 16); 1.0 - (app::event_y() - top) as f32 / (bot - top).max(1) as f32 }
        _ => { let (l, r) = (w.x() + 6, w.x() + w.w() - 6); (app::event_x() - l) as f32 / (r - l).max(1) as f32 }
    };
    sh.params.set(p, def.from_norm(n));
}

// ------------------------------------------------------------------ v22: user wavetables

fn user_tables_path() -> Option<std::path::PathBuf> { crate::midimap::config_dir().map(|d| d.join("user_tables.txt")) }

fn save_user_slots(c: &Ctx) {
    let Some(path) = user_tables_path() else { return };
    if let Some(dir) = path.parent() { if std::fs::create_dir_all(dir).is_err() { return; } }
    let _ = write_atomic(&path, &wavimport::slots_to_text(&c.slots.borrow()));
}

/// Reloads the user tables that were in use last session (missing / unreadable files are simply skipped).
fn restore_user_tables(c: &Ctx) {
    let Some(path) = user_tables_path() else { return };
    let Ok(text) = presets::read_limited(&path) else { return };
    let slots = wavimport::slots_from_text(&text, N_USER);
    for (i, src) in slots.iter().enumerate() {
        let Some(src) = src else { continue };
        if let Ok(t) = wavimport::load(src) { if c.sh.install_table(i, Arc::new(t)) { c.slots.borrow_mut()[i] = Some(src.clone()); } }
    }
}

/// Loads `src` into user slot `slot`, points oscillator `osc` at it and remembers it.
fn load_user_table(c: &Ctx, src: &Source, slot: usize, osc: usize) -> bool {
    match wavimport::load(src) {
        Ok(t) => {
            if !c.sh.install_table(slot, Arc::new(t)) { dialog::alert_default("The audio engine is busy - try again."); return false; }
            c.slots.borrow_mut()[slot] = Some(src.clone());
            save_user_slots(c);
            c.sh.params.set(OSC[osc].wt, (N_TABLES + slot) as f32);
            for r in c.refresh.borrow().iter() { r(); }
            app::redraw();
            true
        }
        Err(e) => { dialog::alert_default(&format!("Could not import:\n{e}")); false }
    }
}

fn import_dialog(c: &Ctx, osc: usize) {
    let mut win = window::Window::new(200, 120, 560, 470, "Import wavetable");
    win.set_color(col(BG)); win.make_modal(true);
    let mut b_dir = button::Button::new(10, 10, 170, 26, "Pick folder…");
    let mut b_file = button::Button::new(186, 10, 170, 26, "Pick .wav file…");
    for b in [&mut b_dir, &mut b_file] { style_button(b); }
    let mut info = frame::Frame::new(10, 40, 540, 34, "A folder of single-cycle .wav files becomes a morphing table (up to 32 files, evenly spaced). A multi-frame .wav (2048-sample frames, Serum style) becomes a table directly. Sub-folders are scanned (e.g. the whole AKWF set).");
    info.set_label_color(col(DIM)); info.set_label_size(10); info.set_align(Align::Inside | Align::Left | Align::Wrap);
    let mut list = browser::HoldBrowser::new(10, 80, 540, 300, "");
    list.set_color(col(PANEL2)); list.set_selection_color(col(ACC)); list.set_text_size(11);
    let mut status = frame::Frame::new(10, 386, 540, 18, "");
    status.set_label_color(col(DIM)); status.set_label_size(10); status.set_align(Align::Inside | Align::Left);
    let mut slot_l = frame::Frame::new(10, 410, 90, 24, "Load into:");
    slot_l.set_label_color(col(TXT));
    let mut slot = menu::Choice::new(104, 410, 110, 24, "");
    style_choice(&mut slot);
    for i in 1..=N_USER { slot.add_choice(&format!("User {i}")); }
    let cur = c.sh.params.get(OSC[osc].wt) as usize;
    let first_free = (0..N_USER).find(|&i| c.slots.borrow()[i].is_none()).unwrap_or(0);
    slot.set_value(if cur >= N_TABLES { (cur - N_TABLES) as i32 } else { first_free as i32 });
    let mut b_load = button::Button::new(224, 410, 120, 24, "Load");
    let mut b_close = button::Button::new(430, 410, 120, 24, "Close");
    for b in [&mut b_load, &mut b_close] { style_button(b); }
    win.end(); win.show();

    let entries: Rc<RefCell<Vec<wavimport::Entry>>> = Rc::new(RefCell::new(Vec::new()));
    let fill = {
        let (entries, list, status) = (entries.clone(), list.clone(), status.clone());
        move |v: Vec<wavimport::Entry>| {
            let (mut l, mut st) = (list.clone(), status.clone());
            l.clear();
            for e in v.iter() { l.add(&esc_line(&e.label)); }
            st.set_label(&format!("{} item(s) found", v.len()));
            *entries.borrow_mut() = v;
            l.redraw(); st.redraw();
        }
    };
    {
        let fill = fill.clone();
        b_dir.set_callback(move |_| {
            let mut fc = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseDir);
            fc.show();
            let path = fc.filename();
            if path.as_os_str().is_empty() { return; }
            fill(wavimport::scan(&path));
        });
    }
    {
        let fill = fill.clone();
        b_file.set_callback(move |_| {
            let mut fc = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseFile);
            fc.set_filter("WAV audio\t*.{wav,WAV}");
            fc.show();
            let path = fc.filename();
            if path.as_os_str().is_empty() { return; }
            let label = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            fill(vec![wavimport::Entry { label, src: Source::File(path) }]);
        });
    }
    let do_load = {
        let (c, entries, list, slot, status) = (c.clone(), entries.clone(), list.clone(), slot.clone(), status.clone());
        move || {
            let idx = list.value();
            if idx < 1 { let mut st = status.clone(); st.set_label("Select an item first."); return; }
            let Some(e) = entries.borrow().get(idx as usize - 1).cloned() else { return };
            let sl = slot.value().max(0) as usize;
            let ok = load_user_table(&c, &e.src, sl, osc);
            let mut st = status.clone();
            st.set_label(&if ok { format!("Loaded into User {} and selected on OSC {}", sl + 1, if osc == 0 { "A" } else { "B" }) } else { "Import failed.".to_string() });
        }
    };
    { let f = do_load.clone(); b_load.set_callback(move |_| f()); }
    { let f = do_load.clone(); list.set_callback(move |_| { if app::event() == Event::Released && app::event_clicks() { f(); } }); }
    { let mut w = win.clone(); b_close.set_callback(move |_| w.hide()); }
    while win.shown() { app::wait(); }
    app::delete_widget(win); // v28 FIX: the import window leaked on every open
    app::redraw();
}

struct HarmEd { h: [Harm; 2], cur: usize, morph: bool }

/// v24: additive editor - 64 harmonic bars for two spectra (A / B) that are morphed spectrally across the table.
fn harmonic_editor(c: &Ctx, osc: usize, x: i32, y: i32) {
    let st = Rc::new(RefCell::new(HarmEd { h: [Harm::saw(), Harm::square()], cur: 0, morph: true }));
    panel(x, y, 446, 258, "ADDITIVE / SPECTRAL EDITOR");
    let (bx, by, bw, bh) = (x + 8, y + 22, 430, 110);
    let mut bars = widget::Widget::new(bx, by, bw, bh, "");
    {
        let st2 = st.clone();
        bars.draw(move |w| {
            let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
            draw::set_draw_color(col(BG)); draw::draw_rectf(x, y, ww, hh);
            let s = st2.borrow();
            let cw = ww as f32 / N_HARM as f32;
            for (idx, who) in [(1 - s.cur, false), (s.cur, true)] {
                for k in 0..N_HARM {
                    let a = s.h[idx].amp[k].clamp(0.0, 1.0);
                    let bh2 = (a * (hh - 2) as f32) as i32;
                    let (x0, wd) = (x + (k as f32 * cw) as i32, (cw as i32 - 1).max(1));
                    if who { draw::set_draw_color(col(ACC)); draw::draw_rectf(x0, y + hh - 1 - bh2, wd, bh2.max(0)); }
                    else if bh2 > 0 { draw::set_draw_color(col(0x3a5662)); draw::draw_rect(x0, y + hh - 1 - bh2, wd, 1); }
                }
            }
            draw::set_draw_color(col(EDGE)); draw::draw_rect(x, y, ww, hh);
        });
        let st = st.clone();
        bars.handle(move |w, ev| match ev {
            Event::Push | Event::Drag => {
                let (mx, my) = (app::event_x() - w.x(), app::event_y() - w.y());
                let k = ((mx as f32 / w.w() as f32) * N_HARM as f32).floor();
                if k < 0.0 || k >= N_HARM as f32 { return true; }
                let a = if app::event_mouse_button() == app::MouseButton::Right { 0.0 } else { (1.0 - my as f32 / (w.h() - 2) as f32).clamp(0.0, 1.0) };
                { let mut s = st.borrow_mut(); let cur = s.cur; s.h[cur].amp[k as usize] = a; }
                w.redraw(); true
            }
            Event::Released => true,
            _ => false,
        });
    }
    label(x + 8, by + bh + 2, 430, 12, "Drag to paint harmonics 1-64 (right-drag erases).  Grey outline = the other spectrum.", DIM, 9);
    let mut tab_a = button::Button::new(x + 8, y + 150, 50, 22, "Edit A");
    let mut tab_b = button::Button::new(x + 62, y + 150, 50, 22, "Edit B");
    let mut mt = button::Button::new(x + 120, y + 150, 120, 22, "Morph A>B: on");
    for b in [&mut tab_a, &mut tab_b] { style_button(b); }
    style_button(&mut mt);
    let tabs = Rc::new(RefCell::new((tab_a.clone(), tab_b.clone())));
    let paint_tabs = { let (tabs, st) = (tabs.clone(), st.clone()); move || { let (mut a, mut b) = tabs.borrow().clone(); let cur = st.borrow().cur; a.set_label_color(col(if cur == 0 { ACC } else { TXT })); b.set_label_color(col(if cur == 1 { ACC } else { TXT })); a.redraw(); b.redraw(); } };
    paint_tabs();
    { let (st, bars, p) = (st.clone(), bars.clone(), paint_tabs.clone()); tab_a.set_callback(move |_| { st.borrow_mut().cur = 0; p(); bars.clone().redraw(); }); }
    { let (st, bars, p) = (st.clone(), bars.clone(), paint_tabs.clone()); tab_b.set_callback(move |_| { st.borrow_mut().cur = 1; p(); bars.clone().redraw(); }); }
    { let st = st.clone(); mt.set_callback(move |b| { let m = !st.borrow().morph; st.borrow_mut().morph = m; b.set_label(if m { "Morph A>B: on" } else { "Morph A>B: off" }); b.redraw(); }); }
    // presets act on the spectrum being edited
    let mut x0 = x + 8;
    let names = ["Saw", "Square", "Tri", "Odd", "Even", "Random", "Clear", "Grab"];
    for (i, nm) in names.iter().enumerate() {
        let mut b = button::Button::new(x0, y + 178, 50, 22, *nm);
        style_button(&mut b); x0 += 54;
        if *nm == "Grab" { b.set_tooltip("Analyse the harmonics of this oscillator's current table frame into the spectrum being edited"); }
        let (st, bars, c2) = (st.clone(), bars.clone(), c.clone());
        b.set_callback(move |_| {
            {
                let mut s = st.borrow_mut(); let cur = s.cur;
                match i {
                    0 => s.h[cur] = Harm::saw(), 1 => s.h[cur] = Harm::square(), 2 => s.h[cur] = Harm::triangle(),
                    3 => for k in (1..N_HARM).step_by(2) { s.h[cur].amp[k] = 0.0; },
                    4 => for k in (0..N_HARM).step_by(2) { s.h[cur].amp[k] = 0.0; },
                    5 => { let mut r = (app::event_x() as u32).wrapping_mul(2654435761) ^ 0x9E3779B9 ^ (cur as u32); // cheap per-click seed
                        for k in 0..N_HARM { r ^= r << 13; r ^= r >> 17; r ^= r << 5; s.h[cur].amp[k] = (r % 1000) as f32 / 1000.0 / (1.0 + k as f32 * 0.25); s.h[cur].ph[k] = 0.0; } }
                    6 => s.h[cur] = Harm::default(),
                    _ => {
                        let p = &OSC[osc];
                        let wt = c2.sh.params.get(p.wt) as usize;
                        let fr = ((c2.sh.params.get(p.pos) * (wavetable::N_FRAMES - 1) as f32).round() as usize).min(wavetable::N_FRAMES - 1);
                        let cyc: Option<Vec<f32>> = if wt >= N_TABLES { c2.sh.user_table(wt - N_TABLES).map(|t| t.slice(fr, 0).to_vec()) } else { Some(c2.bank.slice(wt, fr, 0).to_vec()) };
                        if let Some(cy) = cyc { s.h[cur] = wavetable::analyze(&cy); }
                    }
                }
            }
            bars.clone().redraw();
        });
    }
    label(x + 8, y + 208, 60, 22, "Build into", DIM, 11);
    let mut slot = menu::Choice::new(x + 72, y + 206, 100, 22, "");
    style_choice(&mut slot);
    for i in 1..=N_USER { slot.add_choice(&format!("User {i}")); }
    let cur = c.sh.params.get(OSC[osc].wt) as usize;
    slot.set_value(if cur >= N_TABLES { (cur - N_TABLES) as i32 } else { (N_USER - 1 - osc) as i32 });
    let mut build = button::Button::new(x + 180, y + 206, 120, 22, "Build table");
    style_button(&mut build);
    { let (st, c2, slot) = (st.clone(), c.clone(), slot.clone());
      build.set_callback(move |_| {
        let s = st.borrow();
        let spec = AddSpec::new(&s.h[0], &s.h[1], s.morph);
        load_user_table(&c2, &Source::Additive(Box::new(spec)), slot.value().max(0) as usize, osc);
      }); }
    label(x + 8, y + 232, 430, 22, "Spectral morph: amplitude and phase blend per harmonic over 32 frames.", DIM, 9);
}

/// v23: one lab window per oscillator (hidden until its "Lab" button is pressed).
fn texture_window(c: &Ctx) -> window::Window {
    let mut w = window::Window::new(260, 200, 380, 250, "");
    w.set_label("Texture oscillator"); w.set_color(col(BG));
    label(12, 8, 300, 16, "TEXTURE OSCILLATOR", ACC, 12);
    toggle(c, 300, 8, 60, 18, TEX_ON, "ON");
    choice(c, 12, 32, 200, 22, TEX_TYPE);
    ctl(c, 20, 68, 90, 80, TEX_LEVEL, "Level", Style::Knob);
    ctl(c, 120, 68, 90, 80, TEX_COLOR, "Color", Style::Knob);
    ctl(c, 220, 68, 90, 80, TEX_DENS, "Density", Style::Knob);
    label(12, 156, 356, 84, "A third, noise-based source. Pitched Noise: noise resonating at the note (Color = resonance). Dust: random clicks (Density = rate, Color = darker). Tuned Crackle: dust ringing at the note. Stepped Random: pitch-locked random steps (Density = step rate, Color = smoothing). It is mixed into the Noise route, so the Filter panel's Noise switch decides whether it is filtered.", DIM, 10)
        .set_align(Align::Inside | Align::Left | Align::Top | Align::Wrap);
    w.end();
    w
}

fn lab_window(c: &Ctx, osc: usize) -> window::Window {
    let p = &OSC[osc];
    let name = if osc == 0 { "A" } else { "B" };
    let other = if osc == 0 { "B" } else { "A" };
    let mut w = window::Window::new(120 + 40 * osc as i32, 60 + 30 * osc as i32, 470, 560, "");
    w.set_label(&format!("Oscillator {name} lab"));
    w.set_color(col(BG));
    label(12, 6, 300, 16, &format!("OSC {name} LAB"), ACC, 12);
    wt_view(c, 12, 26, 446, 84, osc);
    choice(c, 12, 118, 190, 22, p.wt);
    let mut imp = button::Button::new(208, 118, 100, 22, "Import…");
    style_button(&mut imp);
    { let c2 = c.clone(); imp.set_callback(move |_| import_dialog(&c2, osc)); }
    label(318, 118, 50, 22, "Morph", DIM, 11);
    choice(c, 362, 118, 96, 22, p.morph);
    panel(12, 150, 446, 98, "TABLE + PHASE-MOD MATRIX");
    ctl(c, 20, 170, 62, 72, p.pos, "Position", Style::Knob);
    ctl(c, 88, 170, 62, 72, p.warp, "Warp", Style::Knob);
    ctl(c, 190, 170, 80, 72, p.fmin, &format!("FM {other}>{name}"), Style::Knob);
    ctl(c, 276, 170, 80, 72, p.fb, &format!("Feedback {name}"), Style::Knob);
    label(366, 172, 90, 60, &format!("FM In: oscillator {other} phase-modulates {name}, even at Level 0.\nFeedback: {name} modulates itself."), DIM, 9)
        .set_align(Align::Inside | Align::Left | Align::Top | Align::Wrap);
    label(12, 252, 446, 34, "Morph: Crossfade blends neighbouring frames linearly, Smooth eases the blend, Stepped jumps frame to frame. FM and feedback run 2x oversampled.", DIM, 10)
        .set_align(Align::Inside | Align::Left | Align::Top | Align::Wrap);
    harmonic_editor(c, osc, 12, 290);
    w.end();
    w
}

// ------------------------------------------------------------------ views

fn wt_view(c: &Ctx, x: i32, y: i32, w: i32, h: i32, osc: usize) {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let (sh, bank) = (c.sh.clone(), c.bank.clone());
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, ww, hh);
        let p = &OSC[osc];
        let mut buf = vec![0.0f32; ww.max(2) as usize];
        let pos = sh.params.get(p.pos);
        let dim = sh.params.get(p.on) < 0.5;
        // ghost frames either side of the current position
        for (off, c) in [(-0.06f32, 0x24404a), (0.06, 0x24404a), (0.0, if dim { 0x4a5a60 } else { ACC })] {
            let wt = sh.params.get(p.wt) as usize;
            match if wt >= N_TABLES { sh.user_table(wt - N_TABLES) } else { None } {
                Some(t) => t.preview((pos + off).clamp(0.0, 1.0), &mut buf),
                None => bank.preview(wt.min(N_TABLES - 1), (pos + off).clamp(0.0, 1.0), &mut buf),
            }
            draw::set_draw_color(col(c));
            draw::set_line_style(LineStyle::Solid, if off == 0.0 { 2 } else { 1 });
            draw::begin_line();
            for (i, v) in buf.iter().enumerate() { draw::vertex((x + i as i32) as f64, (y + hh / 2) as f64 - (*v * (hh as f32 * 0.42)) as f64); }
            draw::end_line();
        }
        draw::set_line_style(LineStyle::Solid, 0);
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(x, y, ww, hh);
    });
}

fn env_view(c: &Ctx, x: i32, y: i32, w: i32, h: i32, e: usize) {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let sh = c.sh.clone();
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, ww, hh);
        let ep = &ENV[e];
        let g = |i: usize| sh.params.get(i);
        let seg = |t: f32| t.max(0.0005).powf(0.4);
        let (a, hd, d, r) = (seg(g(ep.a)), if g(ep.h) > 0.0006 { seg(g(ep.h)) } else { 0.0 }, seg(g(ep.d)), seg(g(ep.r)));
        let sus = g(ep.s);
        let sus_w = 0.35 * (a + hd + d + r).max(0.5);
        let total = a + hd + d + sus_w + r;
        let sx = (ww - 8) as f32 / total;
        let (bx, by0, by1) = (x + 4, y + hh - 4, y + 4);
        let ypos = |l: f32| by0 as f32 - l * (by0 - by1) as f32;
        draw::set_draw_color(col(ACC));
        draw::set_line_style(LineStyle::Solid, 2);
        draw::begin_line();
        let mut t = 0.0;
        draw::vertex(bx as f64, by0 as f64);
        t += a; draw::vertex((bx as f32 + t * sx) as f64, by1 as f64);
        t += hd; draw::vertex((bx as f32 + t * sx) as f64, by1 as f64);
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            let lvl = sus + (1.0 - sus) * (1.0 - f).powi(2);
            draw::vertex((bx as f32 + (t + d * f) * sx) as f64, ypos(lvl) as f64);
        }
        t += d; t += sus_w; draw::vertex((bx as f32 + t * sx) as f64, ypos(sus) as f64);
        for i in 1..=8 {
            let f = i as f32 / 8.0;
            draw::vertex((bx as f32 + (t + r * f) * sx) as f64, ypos(sus * (1.0 - f).powi(2)) as f64);
        }
        draw::end_line();
        draw::set_line_style(LineStyle::Solid, 0);
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(x, y, ww, hh);
    });
}

fn lfo_view(c: &Ctx, x: i32, y: i32, w: i32, h: i32, l: usize) {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let sh = c.sh.clone();
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, ww, hh);
        let shape = sh.params.get(LFO[l].shape) as usize;
        draw::set_draw_color(col(ACC));
        draw::set_line_style(LineStyle::Solid, 2);
        draw::begin_line();
        for i in 0..(ww - 8) {
            let ph = i as f32 / (ww - 9) as f32;
            let v = match shape {
                0 => (2.0 * std::f32::consts::PI * ph).sin(),
                1 => 1.0 - 4.0 * (ph - 0.5).abs(),
                2 => 2.0 * ph - 1.0,
                3 => 1.0 - 2.0 * ph,
                4 => if ph < 0.5 { 1.0 } else { -1.0 },
                5 => (4.0 * std::f32::consts::PI * ph).sin() * 0.6 + (9.0 * ph).sin() * 0.3,
                _ => [0.6, -0.4, 0.9, -0.8, 0.2, -0.1][((ph * 6.0) as usize).min(5)],
            };
            draw::vertex((x + 4 + i) as f64, (y + hh / 2) as f64 - (v * (hh as f32 * 0.4)) as f64);
        }
        draw::end_line();
        draw::set_line_style(LineStyle::Solid, 0);
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(x, y, ww, hh);
    });
}

fn scope_view(sh: Arc<Shared>, x: i32, y: i32, w: i32, h: i32) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, ww, hh);
        let n = (ww - 4).max(8) as usize;
        let total = (n + 220).min(SCOPE_LEN);
        let end = sh.scope_pos.load(std::sync::atomic::Ordering::Relaxed);
        let samples: Vec<f32> = (0..total).map(|i| f32::from_bits(sh.scope[(end + SCOPE_LEN - total + i) % SCOPE_LEN].load(std::sync::atomic::Ordering::Relaxed))).collect();
        let mut start = 0;
        for i in 0..total.saturating_sub(n + 1) { if samples[i] <= 0.0 && samples[i + 1] > 0.0 { start = i; break; } }
        draw::set_draw_color(col(0x23424c));
        draw::draw_line(x, y + hh / 2, x + ww, y + hh / 2);
        draw::set_draw_color(col(ACC));
        draw::begin_line();
        for i in 0..n.min(total - start) {
            let v = samples[start + i].clamp(-1.0, 1.0);
            draw::vertex((x + 2 + i as i32) as f64, (y + hh / 2) as f64 - (v * (hh as f32 * 0.45)) as f64);
        }
        draw::end_line();
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(x, y, ww, hh);
    });
    wd
}

fn meter_view(sh: Arc<Shared>, x: i32, y: i32, w: i32, h: i32) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, ww, hh);
        let (l, r) = sh.get_peaks();
        for (i, pk) in [l, r].iter().enumerate() {
            let db = 20.0 * pk.max(1e-6).log10();
            let f = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
            let bh = ((hh - 4) as f32 * f) as i32;
            let bx = x + 3 + i as i32 * (ww / 2);
            draw::set_draw_color(col(if db > -1.0 { 0xe03a3a } else if db > -9.0 { ACC2 } else { 0x3ad08a }));
            draw::draw_rectf(bx, y + hh - 2 - bh, ww / 2 - 5, bh);
        }
        draw::set_draw_color(col(EDGE));
        draw::draw_rect(x, y, ww, hh);
    });
    wd
}

// ------------------------------------------------------------------ keyboard + wheels

const KB_LOW: i32 = 36; // C2
const KB_WHITES: i32 = 36; // C2..C7 (35 whites + final C)
const WHITE_IDX: [i32; 12] = [0, 0, 1, 1, 2, 3, 3, 4, 4, 5, 5, 6];
const IS_BLACK: [bool; 12] = [false, true, false, true, false, false, true, false, true, false, true, false];
const KEY_W: i32 = 32;
const BLACK_W: i32 = 20;

fn white_x(n: i32) -> i32 { (((n - KB_LOW) / 12) * 7 + WHITE_IDX[(n % 12) as usize]) * KEY_W }
fn key_rect(n: i32, kh: i32) -> (i32, i32, i32, i32) {
    if IS_BLACK[(n % 12) as usize] { (white_x(n - 1) + KEY_W - BLACK_W / 2, 0, BLACK_W, kh * 6 / 10) } else { (white_x(n), 0, KEY_W, kh) }
}

type Pressed = Rc<RefCell<[u8; 128]>>;

fn press(sh: &Shared, pressed: &Pressed, n: u8, vel: u8) { pressed.borrow_mut()[n as usize] += 1; sh.note_on(n, vel); }
fn release(sh: &Shared, pressed: &Pressed, n: u8) {
    let mut p = pressed.borrow_mut();
    if p[n as usize] > 0 { p[n as usize] -= 1; if p[n as usize] == 0 { sh.note_off(n); } }
}

fn keyboard(sh: Arc<Shared>, pressed: Pressed, x: i32, y: i32, h: i32) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, KB_WHITES * KEY_W, h, "");
    let (pr, ) = (pressed.clone(), );
    let sh_d = sh.clone();
    wd.draw(move |w| {
        let (x, y, kh) = (w.x(), w.y(), w.h());
        draw::set_draw_color(col(BG));
        draw::draw_rectf(x, y, w.w(), kh);
        let down = pr.borrow();
        // v16: split keyboard - lead zone is tinted blue, with a marker line at the split point
        let split = if sh_d.params.get(SPLIT_ON) >= 0.5 { sh_d.params.get(SPLIT_KEY) as i32 } else { i32::MAX };
        for pass in 0..2 {
            for n in KB_LOW..=(KB_LOW + 60) {
                let blk = IS_BLACK[(n % 12) as usize];
                if (pass == 0) == blk { continue; }
                let (kx, ky, kw, khh) = key_rect(n, kh);
                let on = down[n as usize] > 0;
                let lead = n >= split;
                draw::set_draw_color(col(if on { ACC } else if blk { if lead { 0x0a2038 } else { 0x0c0e12 } } else if lead { 0xb9d4f2 } else { 0xdfe3ea }));
                draw::draw_rectf(x + kx, y + ky, kw, khh);
                draw::set_draw_color(col(if blk { 0x2a2f3a } else { 0x8a92a3 }));
                draw::draw_rect(x + kx, y + ky, kw, khh);
                if n % 12 == 0 && !on {
                    draw::set_font(Font::Helvetica, 9);
                    draw::set_draw_color(col(0x5a6272));
                    draw::draw_text2(&format!("C{}", n / 12 - 1), x + kx, y + khh - 14, kw, 12, Align::Center);
                }
            }
        }
        if (KB_LOW..=KB_LOW + 60).contains(&split) {
            let (kx, _, _, _) = key_rect(split, kh);
            let lx = x + if IS_BLACK[(split % 12) as usize] { kx + BLACK_W / 2 } else { kx };
            draw::set_draw_color(col(ACC2));
            draw::draw_rectf(lx - 1, y, 3, kh);
            draw::set_font(Font::HelveticaBold, 9);
            draw::draw_text2("LEAD >", lx + 4, y + 2, 50, 12, Align::Left);
            draw::draw_text2("< CHORDS", lx - 58, y + 2, 54, 12, Align::Right);
        }
    });
    let cur: Rc<Cell<Option<u8>>> = Rc::new(Cell::new(None));
    let hit = move |w: &widget::Widget| -> Option<(u8, u8)> {
        let (mx, my) = (app::event_x() - w.x(), app::event_y() - w.y());
        let kh = w.h();
        for pass in [true, false] {
            for n in KB_LOW..=(KB_LOW + 60) {
                if IS_BLACK[(n % 12) as usize] != pass { continue; }
                let (kx, ky, kw, khh) = key_rect(n, kh);
                if mx >= kx && mx < kx + kw && my >= ky && my < ky + khh {
                    let vel = (45.0 + 80.0 * (my as f32 / khh as f32).clamp(0.0, 1.0)) as u8;
                    return Some((n as u8, vel));
                }
            }
        }
        None
    };
    wd.handle(move |w, ev| match ev {
        Event::Push => {
            if app::event_button() != 1 { return false; }
            if let Some((n, v)) = hit(w) { press(&sh, &pressed, n, v); cur.set(Some(n)); w.redraw(); }
            true
        }
        Event::Drag => {
            if let Some((n, v)) = hit(w) {
                if cur.get() != Some(n) {
                    if let Some(o) = cur.get() { release(&sh, &pressed, o); }
                    press(&sh, &pressed, n, v); cur.set(Some(n)); w.redraw();
                }
            }
            true
        }
        Event::Released => { if let Some(o) = cur.take() { release(&sh, &pressed, o); w.redraw(); } true }
        _ => false,
    });
    wd
}

fn wheel(sh: Arc<Shared>, x: i32, y: i32, w: i32, h: i32, is_bend: bool) {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let s1 = sh.clone();
    wd.draw(move |w| {
        let (x, y, ww, hh) = (w.x(), w.y(), w.w(), w.h());
        draw::set_draw_color(col(PANEL2));
        draw::draw_rounded_rectf(x, y, ww, hh, 5);
        let n = if is_bend { (s1.get_bend() + 1.0) * 0.5 } else { s1.get_mod() };
        let ty = y + hh - 8 - ((hh - 16) as f32 * n) as i32;
        draw::set_draw_color(col(ACC));
        draw::draw_rounded_rectf(x + 3, ty - 5, ww - 6, 10, 3);
        draw::set_font(Font::Helvetica, 9);
        draw::set_draw_color(col(DIM));
        draw::draw_text2(if is_bend { "PB" } else { "MW" }, x, y + 2, ww, 11, Align::Center);
    });
    wd.handle(move |w, ev| match ev {
        Event::Push | Event::Drag => {
            let n = 1.0 - ((app::event_y() - w.y() - 8) as f32 / (w.h() - 16).max(1) as f32);
            if is_bend { sh.set_bend(n * 2.0 - 1.0); } else { sh.set_mod(n); }
            w.redraw(); true
        }
        Event::Released => { if is_bend { sh.set_bend(0.0); w.redraw(); } true }
        _ => false,
    });
}

// ------------------------------------------------------------------ preset browser

struct Browser {
    sh: Arc<Shared>,
    refresh: Refresh,
    presets: Vec<Preset>,
    cats: Vec<String>,
    cat: usize, // 0 = All
    filtered: Vec<usize>,
    cur: usize,
    loaded: Vec<f32>, // v28: values right after the last load / save (to show "edited")
    query: String, // v27: preset name / category filter (empty = none)
    layer_cb: Rc<RefCell<Option<Box<dyn FnMut(&str)>>>>, // v18: tells the LAYER page which patch layer B now holds
    cat_choice: menu::Choice,
    preset_choice: menu::Choice,
    win: window::Window,
}

impl Browser {
    fn rebuild_cats(&mut self) {
        self.cats.clear();
        for p in &self.presets { if !self.cats.contains(&p.cat) { self.cats.push(p.cat.clone()); } }
        self.cat_choice.clear();
        self.cat_choice.add_choice("All");
        for c in &self.cats { self.cat_choice.add_choice(&esc(c)); }
        self.cat_choice.set_value(self.cat as i32);
    }
    fn rebuild_list(&mut self) {
        let q = self.query.to_lowercase();
        self.filtered = (0..self.presets.len())
            .filter(|&i| self.cat == 0 || self.presets[i].cat == self.cats[self.cat - 1])
            .filter(|&i| q.is_empty() || self.presets[i].name.to_lowercase().contains(&q) || self.presets[i].cat.to_lowercase().contains(&q))
            .collect();
        self.preset_choice.clear();
        for &i in &self.filtered { self.preset_choice.add_choice(&esc(&self.presets[i].name)); }
        self.preset_choice.set_value(self.filtered.iter().position(|&i| i == self.cur).map(|v| v as i32).unwrap_or(-1));
    }
    fn load(&mut self, idx: usize) {
        if idx >= self.presets.len() { return; }
        self.cur = idx;
        let mut vals = self.presets[idx].vals.clone();
        let now = self.sh.params.snapshot();
        let perf_on = merge_preset(&mut vals, &now, &self.presets[idx].cat);
        self.sh.params.load(&vals);
        // v18: a layered preset restores layer B's patch and the layer switches (they are session params, so merge_preset kept the old ones)
        if let Some(l) = &self.presets[idx].layer {
            self.sh.layer.load(l);
            for &k in &[LAYER_ON, LAYER_MIX, LAYER_VEL] { self.sh.params.set(k, self.presets[idx].vals[k]); }
            if let Some(cb) = self.layer_cb.borrow_mut().as_mut() { cb(&format!("{} (from preset)", self.presets[idx].name)); }
        }
        // while the chord/arp stage plays, only swap the sound (keys, latch, progression position and arp clock continue)
        let _ = perf_on;
        self.loaded = self.sh.params.snapshot();
        self.sh.push(SynthEvent::SoundChange); // AUDIT: keeps pedal state; with an idle stage it just releases the old sound
        if self.cat != 0 && self.presets[idx].cat != self.cats[self.cat - 1] {
            self.cat = self.cats.iter().position(|c| *c == self.presets[idx].cat).map(|i| i + 1).unwrap_or(0);
            self.cat_choice.set_value(self.cat as i32);
            self.rebuild_list();
        } else {
            self.preset_choice.set_value(self.filtered.iter().position(|&i| i == idx).map(|v| v as i32).unwrap_or(-1));
        }
        for r in self.refresh.borrow().iter() { r(); }
        self.win.redraw();
    }
    /// v28: the current sound differs from what was loaded (sound parameters only).
    fn edited(&self) -> bool {
        let now = self.sh.params.snapshot();
        !self.loaded.is_empty() && (0..PARAM_COUNT).any(|i| is_sound(i) && now[i] != self.loaded[i])
    }
    fn describe(&self) -> String {
        let Some(p) = self.presets.get(self.cur) else { return String::new() };
        let pos = self.filtered.iter().position(|&i| i == self.cur).map(|v| format!("{}/{}", v + 1, self.filtered.len())).unwrap_or_default();
        format!("{}   {}{}", p.name, pos, if self.edited() { "   \u{2022} edited" } else { "" })
    }
    /// v27: filter the list by a substring of the preset name or category and load the first match.
    fn search(&mut self, q: &str) {
        let q = q.trim().to_string();
        let old = std::mem::replace(&mut self.query, q.clone());
        self.cat = 0; self.cat_choice.set_value(0);
        self.rebuild_list();
        if self.filtered.is_empty() {
            self.query = old; self.rebuild_list();
            note_set(&format!("No preset matches \"{q}\""));
            return;
        }
        note_set(&if q.is_empty() { String::new() } else { format!("Preset filter \"{q}\": {} matches  (press / to change, empty to clear)", self.filtered.len()) });
        if !self.filtered.contains(&self.cur) { let first = self.filtered[0]; self.load(first); }
    }
    fn step(&mut self, dir: i32) {
        if self.filtered.is_empty() { return; }
        let n = self.filtered.len() as i32;
        // v28 FIX: with the current preset outside the list, "next" skipped the first entry
        let pos = self.filtered.iter().position(|&i| i == self.cur).map(|p| p as i32).unwrap_or(if dir > 0 { -1 } else { 0 });
        let next = self.filtered[((pos + dir).rem_euclid(n)) as usize];
        self.load(next);
    }
    fn add_user(&mut self, p: Preset) {
        self.presets.push(p);
        self.query.clear(); // v28 FIX: an active search filter hid the preset that was just loaded from file
        self.rebuild_cats();
        let idx = self.presets.len() - 1;
        self.cat = self.cats.iter().position(|c| *c == self.presets[idx].cat).map(|i| i + 1).unwrap_or(0);
        self.cat_choice.set_value(self.cat as i32);
        self.rebuild_list();
        self.load(idx);
    }
}


// ------------------------------------------------------------------ drum machine + looper widgets

const DG_NAMEW: i32 = 58; // track-name column
const DG_CW: i32 = 32;    // step cell width
const DG_RH: i32 = 30;    // row height
const DG_HEAD: i32 = 14;  // step-number header

/// 8 x 16 step grid. Click toggles a step, drag paints; the playhead follows the sequencer.
fn drum_grid(c: &Ctx, x: i32, y: i32) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, DG_NAMEW + 16 * DG_CW, DG_HEAD + 8 * DG_RH, "");
    let sh = c.sh.clone();
    wd.draw(move |w| {
        let playhead = sh.drum_step.load(std::sync::atomic::Ordering::Relaxed);
        draw::set_font(Font::Helvetica, 9);
        for s in 0..16 {
            draw::set_draw_color(col(if s % 4 == 0 { TXT } else { DIM }));
            draw::draw_text2(&format!("{}", s + 1), w.x() + DG_NAMEW + s * DG_CW, w.y(), DG_CW, DG_HEAD, Align::Center);
        }
        for t in 0..8usize {
            let ry = w.y() + DG_HEAD + t as i32 * DG_RH;
            let muted = sh.params.get(DR_M1 + t * 5) >= 0.5;
            draw::set_font(Font::HelveticaBold, 11);
            draw::set_draw_color(col(if muted { 0x4a5163 } else { TXT }));
            draw::draw_text2(crate::drums::NAMES[t], w.x() + 4, ry, DG_NAMEW - 6, DG_RH, Align::Left);
            let mask = sh.params.get(DR_T1 + t * 5) as u32;
            for s in 0..16i32 {
                let rx = w.x() + DG_NAMEW + s * DG_CW;
                let on = mask & (1 << s) != 0;
                let base = if (s / 4) % 2 == 0 { PANEL2 } else { 0x303849 };
                draw::set_draw_color(col(if on { if muted { 0x1a6a76 } else { ACC } } else { base }));
                draw::draw_rounded_rectf(rx + 2, ry + 3, DG_CW - 4, DG_RH - 6, 4);
                if playhead == s as u32 {
                    draw::set_draw_color(col(ACC2));
                    draw::set_line_style(LineStyle::Solid, 2);
                    draw::draw_rect(rx + 2, ry + 3, DG_CW - 4, DG_RH - 6);
                    draw::set_line_style(LineStyle::Solid, 0);
                }
            }
        }
    });
    let sh = c.sh.clone();
    let paint: Rc<Cell<Option<bool>>> = Rc::new(Cell::new(None));
    wd.handle(move |w, ev| {
        let cell = |w: &widget::Widget| -> Option<(usize, i32)> {
            let (mx, my) = (app::event_x() - w.x() - DG_NAMEW, app::event_y() - w.y() - DG_HEAD);
            if mx < 0 || my < 0 { return None; }
            let (s, t) = (mx / DG_CW, (my / DG_RH) as usize);
            if s >= 16 || t >= 8 { None } else { Some((t, s)) }
        };
        match ev {
            Event::Push | Event::Drag => {
                let Some((t, s)) = cell(w) else { return true };
                let p = DR_T1 + t * 5;
                let m = sh.params.get(p) as u32;
                let want = match paint.get() { Some(v) if ev == Event::Drag => v, _ => { let v = m & (1 << s) == 0; paint.set(Some(v)); v } };
                let nm = if want { m | (1 << s) } else { m & !(1 << s) };
                if nm != m {
                    sh.params.set(p, nm as f32);
                    if want { sh.push(SynthEvent::Drum(t as u8, 110)); }
                    w.redraw();
                }
                true
            }
            Event::Released => { paint.set(None); true }
            _ => false,
        }
    });
    wd
}

/// Looper state + progress bar (read-only, redrawn by the UI timer).
fn loop_view(sh: Arc<Shared>, x: i32, y: i32, w: i32, h: i32) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    wd.draw(move |w| {
        let st = sh.loop_state.load(std::sync::atomic::Ordering::Relaxed);
        let pos = f32::from_bits(sh.loop_pos.load(std::sync::atomic::Ordering::Relaxed)).clamp(0.0, 1.0);
        let (txt, c) = match st { 1 => ("RECORDING", 0xe05050), 6 => ("RECORDING - closes at the next bar", 0xe05050), 5 => ("ARMED - starts on the next bar", ACC2), 2 => ("PLAYING", 0x40d080), 3 => ("OVERDUBBING", ACC2), 4 => ("STOPPED", DIM), _ => ("EMPTY - press REC", DIM) };
        draw::set_draw_color(col(BG));
        draw::draw_rounded_rectf(w.x(), w.y(), w.w(), w.h(), 4);
        let fw = (w.w() as f32 * pos) as i32;
        draw::set_draw_color(col(if st == 1 || st == 6 { 0x6a2a2a } else if st == 3 { 0x6a4a1a } else { 0x1a5a68 }));
        if st != 0 && st != 5 { draw::draw_rectf(w.x(), w.y(), fw, w.h()); }
        for i in 1..16 { draw::set_draw_color(col(EDGE)); draw::draw_line(w.x() + w.w() * i / 16, w.y(), w.x() + w.w() * i / 16, w.y() + if i % 4 == 0 { w.h() } else { w.h() / 3 }); }
        draw::set_font(Font::HelveticaBold, 13);
        draw::set_draw_color(col(c));
        draw::draw_text2(txt, w.x() + 10, w.y(), w.w() - 20, w.h(), Align::Left);
    });
    wd
}

/// Always-visible numeric readout of a parameter (e.g. "120 bpm").
fn readout(c: &Ctx, x: i32, y: i32, w: i32, h: i32, p: usize) -> widget::Widget {
    let mut wd = widget::Widget::new(x, y, w, h, "");
    let sh = c.sh.clone();
    wd.draw(move |w| {
        draw::set_draw_color(col(PANEL));
        draw::draw_rectf(w.x(), w.y(), w.w(), w.h());
        draw::set_font(Font::HelveticaBold, 10);
        // v10: orange = tempo frozen by an existing loop
        draw::set_draw_color(col(if p == BPM && sh.params.bpm_locked() { 0xe0a030 } else { ACC2 }));
        draw::draw_text2(&PARAMS[p].format(sh.params.get(p)), w.x(), w.y(), w.w(), w.h(), Align::Left);
    });
    wd
}

/// v10: indicator box with decrement / increment buttons (click - / +, Shift = octave step for Transpose, wheel over the box,
/// double-click the box to reset). Enum parameters (Key) wrap around.
fn stepper(c: &Ctx, x: i32, y: i32, w: i32, h: i32, p: usize) {
    let bw = 16;
    let mut dec = button::Button::new(x, y, bw, h, "-");
    let mut inc = button::Button::new(x + w - bw, y, bw, h, "+");
    style_button(&mut dec); style_button(&mut inc);
    let step = move |sh: &Shared, dir: f32, big: bool| {
        let def = &PARAMS[p];
        let n = (def.max - def.min) as i32 + 1;
        let mut v = sh.params.get(p).round() + dir * if big && p == TRANSPOSE { 12.0 } else { 1.0 };
        if matches!(def.kind, Kind::Enum(_)) { v = ((v - def.min) as i32).rem_euclid(n) as f32 + def.min; }
        sh.params.set(p, v);
        app::redraw();
    };
    { let sh = c.sh.clone(); dec.set_callback(move |_| step(&sh, -1.0, app::event_state().contains(EventState::Shift))); }
    { let sh = c.sh.clone(); inc.set_callback(move |_| step(&sh, 1.0, app::event_state().contains(EventState::Shift))); }
    let mut disp = widget::Widget::new(x + bw, y, w - 2 * bw, h, "");
    { let sh = c.sh.clone(); disp.draw(move |wd| {
        draw::set_draw_color(col(PANEL));
        draw::draw_rectf(wd.x(), wd.y(), wd.w(), wd.h());
        draw::set_font(Font::HelveticaBold, 11);
        let active = sh.params.get(p) != PARAMS[p].def || (p == KEY_ROOT && sh.params.get(KEY_SCALE) >= 0.5);
        draw::set_draw_color(col(if active { ACC2 } else { DIM }));
        draw::draw_text2(&PARAMS[p].format(sh.params.get(p)), wd.x(), wd.y(), wd.w(), wd.h(), Align::Center);
    }); }
    { let sh = c.sh.clone(); disp.handle(move |wd, ev| match ev {
        Event::Push if app::event_clicks() => { sh.params.set(p, PARAMS[p].def); wd.redraw(); true }
        Event::Push => true,
        Event::MouseWheel => { let d = -(app::event_dy_value() as f32); if d != 0.0 { step(&sh, d.signum(), false); } true }
        _ => false,
    }); }
    let d2 = disp.clone();
    c.refresh.borrow_mut().push(Box::new(move || d2.clone().redraw()));
}

/// Tap-tempo button: averages the last few taps (resets after a 2.5 s pause) and writes BPM.
fn tap_button(c: &Ctx, x: i32, y: i32, w: i32, h: i32) -> button::Button {
    let mut b = button::Button::new(x, y, w, h, "Tap");
    style_button(&mut b);
    let (sh, taps): (Arc<Shared>, Rc<RefCell<Vec<std::time::Instant>>>) = (c.sh.clone(), Rc::new(RefCell::new(Vec::new())));
    b.set_callback(move |_| {
        let now = std::time::Instant::now();
        let mut t = taps.borrow_mut();
        if t.last().is_some_and(|l| now.duration_since(*l).as_secs_f32() > 2.5) { t.clear(); }
        t.push(now);
        if t.len() > 6 { t.remove(0); }
        if t.len() >= 2 {
            let span = now.duration_since(t[0]).as_secs_f32() / (t.len() - 1) as f32;
            if span > 0.0 { sh.params.set(BPM, (60.0 / span).clamp(PARAMS[BPM].min, PARAMS[BPM].max)); }
        }
        app::redraw();
    });
    b
}

fn randomize(sh: &Shared) {
    let mut s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1;
    let mut r = move || { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s >> 11) as f32 / (1u64 << 53) as f32 };
    let mut v = default_patch();
    let now = sh.params.snapshot();
    for i in 0..PARAM_COUNT { if is_global(i) { v[i] = now[i]; } }
    let mut set = |k: usize, x: f32| v[k] = PARAMS[k].clamp(x);
    let exp = |lo: f32, hi: f32, t: f32| lo * (hi / lo).powf(t);
    for o in &OSC[..2] {
        set(o.wt, (r() * 16.0).floor()); set(o.pos, r()); set(o.uni, 1.0 + (r() * r() * 6.0).floor());
        set(o.det, 0.1 + r() * 0.4); set(o.rand, if r() > 0.5 { 1.0 } else { 0.0 });
        set(o.wmode, if r() > 0.6 { (r() * 7.0).floor() } else { 0.0 }); set(o.warp, r() * 0.6);
        set(o.oct, if r() > 0.7 { -1.0 } else { 0.0 });
    }
    set(OSC[1].on, if r() > 0.45 { 1.0 } else { 0.0 }); set(OSC[1].fine, (r() - 0.5) * 24.0);
    set(OSC[1].level, 0.4 + r() * 0.3);
    set(SUB_ON, if r() > 0.7 { 1.0 } else { 0.0 });
    set(F_TYPE, [0.0, 1.0, 1.0, 1.0, 4.0, 2.0][(r() * 6.0) as usize % 6]);
    set(F_CUT, exp(250.0, 14000.0, r())); set(F_RES, r() * 0.5); set(F_ENV, (r() - 0.25) * 1.2);
    set(ENV[0].a, exp(0.001, 1.5, r() * r())); set(ENV[0].d, exp(0.2, 3.0, r())); set(ENV[0].s, if r() > 0.4 { 0.6 + r() * 0.4 } else { 0.0 });
    set(ENV[0].r, exp(0.08, 2.5, r()));
    set(ENV[1].d, exp(0.1, 2.0, r())); set(ENV[1].a, exp(0.001, 0.6, r() * r())); set(ENV[1].s, r() * 0.5);
    set(LFO[0].shape, (r() * 5.0).floor()); set(LFO[0].rate, exp(0.1, 12.0, r()));
    set(MODS[0].src, 3.0); set(MODS[0].dst, [1.0, 2.0, 11.0, 14.0][(r() * 4.0) as usize % 4]); set(MODS[0].amt, (r() - 0.3) * 0.9);
    set(R_ON, if r() > 0.4 { 1.0 } else { 0.0 }); set(R_MIX, 0.1 + r() * 0.3); set(R_SIZE, 0.4 + r() * 0.5);
    set(DL_ON, if r() > 0.55 { 1.0 } else { 0.0 }); set(DL_SYNC, 4.0); set(DL_FB, 0.3 + r() * 0.3);
    set(C_ON, if r() > 0.55 { 1.0 } else { 0.0 });
    set(D_ON, if r() > 0.8 { 1.0 } else { 0.0 }); set(D_TYPE, (r() * 4.0).floor()); set(D_DRIVE, r() * 0.5);
    sh.params.load(&v);
}

pub(crate) fn write_atomic(path: &std::path::Path, data: &str) -> std::io::Result<()> {
    use std::io::Write;
    // v28 FIX: append ".tmp" (replacing the extension gave midi_map.scpreset.tmp and could collide between sibling files)
    let mut tmp = path.as_os_str().to_owned(); tmp.push(".tmp"); let tmp = std::path::PathBuf::from(tmp);
    let _ = std::fs::remove_file(&tmp);
    let res = (|| { let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?; f.write_all(data.as_bytes())?; f.sync_all()?; std::fs::rename(&tmp, path) })();
    if res.is_err() { let _ = std::fs::remove_file(&tmp); } // AUDIT: a failed save no longer leaves a stray .tmp file behind
    res
}

// ------------------------------------------------------------------ main window

pub fn run(bank: Arc<WaveBank>, list: Vec<Preset>) {
    let app = app::App::default().with_scheme(app::Scheme::Gtk);
    app::background(18, 20, 26);
    app::background2(27, 31, 40);
    app::foreground(195, 202, 216);
    app::set_visible_focus(false);
    app::set_font_size(11);

    let sh = Shared::new();
    sh.params.load(&list[1.min(list.len() - 1)].vals);
    let audio_res = audio::start(sh.clone(), bank.clone());
    let audio_info = match &audio_res {
        Ok(a) => a.info.clone(),
        Err(e) => { let mut t: String = format!("NO AUDIO ({e})").chars().take(52).collect(); t.push('…'); t }
    };
    // v14: the stream lives in a slot so the UI timer can drop a dead one and re-open the device (see audio::Recovery)
    let audio_ok = audio_res.is_ok();
    let audio_slot: Rc<RefCell<Option<audio::AudioHandle>>> = Rc::new(RefCell::new(audio_res.ok()));
    let recovery = Rc::new(RefCell::new({ let mut r = audio::Recovery::new(); if !audio_ok { r.failed(0.0); } r }));
    let t0 = std::time::Instant::now();
    let refresh: Refresh = Rc::new(RefCell::new(Vec::new()));
    let c = Ctx { sh: sh.clone(), bank: bank.clone(), refresh: refresh.clone(), slots: Rc::new(RefCell::new(vec![None; N_USER])), labs: Rc::new(RefCell::new(Vec::new())) };
    restore_user_tables(&c); // v22
    let hist = Rc::new(RefCell::new(crate::history::History::new(&sh.params.snapshot()))); // v11
    let pressed: Pressed = Rc::new(RefCell::new([0u8; 128]));

    let mut win = window::Window::new(60, 40, 1240, 842, "");
    win.set_label(&format!("{} {}", APP_ID, APP_VERSION));
    win.set_color(col(BG));
    win.make_resizable(false);
    // ---------------------------------------------------- top bar
    {
        let mut logo = label(14, 6, 180, 24, "SAVIORSYNTH", ACC, 18);
        logo.set_label_font(Font::HelveticaBold);
        label(16, 28, 220, 14, &format!("{} {}", APP_ID, APP_VERSION), DIM, 9);
    }
    let mut prev = button::Button::new(236, 12, 26, 24, "@<");
    let mut cat_choice = menu::Choice::new(268, 12, 104, 24, "");
    let mut preset_choice = menu::Choice::new(378, 12, 230, 24, "");
    let mut next = button::Button::new(614, 12, 26, 24, "@>");
    let mut b_save = button::Button::new(654, 12, 54, 24, "Save");
    let mut b_load = button::Button::new(712, 12, 54, 24, "Load");
    let mut b_rand = button::Button::new(770, 12, 64, 24, "Random");
    let mut b_init = button::Button::new(838, 12, 50, 24, "Init");
    for b in [&mut prev, &mut next, &mut b_save, &mut b_load, &mut b_rand, &mut b_init] { style_button(b); }
    style_choice(&mut cat_choice); style_choice(&mut preset_choice);
    // v28: tooltips on the toolbar
    prev.set_tooltip("Previous preset (PgUp)"); next.set_tooltip("Next preset (PgDn)");
    cat_choice.set_tooltip("Preset category"); preset_choice.set_tooltip("Preset (press / to search)");
    b_save.set_tooltip("Save the current sound to a .scpreset file"); b_load.set_tooltip("Load a .scpreset file");
    b_rand.set_tooltip("Generate a random patch (Ctrl+Z to go back)"); b_init.set_tooltip("Reset to the Init Saw patch");
    let mut b_synth = button::Button::new(900, 12, 62, 24, "SYNTH");
    let mut b_drums = button::Button::new(966, 12, 66, 24, "DRUMS");
    let mut b_layer = button::Button::new(1036, 12, 62, 24, "LAYER");
    style_button(&mut b_synth); style_button(&mut b_drums); style_button(&mut b_layer);
    b_drums.set_tooltip("Drum machine + looper");
    let mut midi_choice = menu::Choice::new(1096, 14, 92, 22, "");
    let mut chan_choice = menu::Choice::new(1192, 14, 40, 22, "");
    style_choice(&mut midi_choice); style_choice(&mut chan_choice);
    chan_choice.set_tooltip("MIDI channel filter (All = omni)");
    chan_choice.add_choice("All"); for n in 1..=16 { chan_choice.add_choice(&n.to_string()); }
    chan_choice.set_value(0);
    { let sh = sh.clone(); chan_choice.set_callback(move |ch| {
        sh.midi_chan.store(ch.value().max(0) as u32, std::sync::atomic::Ordering::Relaxed);
        sh.push(SynthEvent::AllOff); sh.set_bend(0.0); // v28 FIX: NoteOffs of held keys would now be filtered out
    }); }
    label(1096, 1, 90, 12, "MIDI input", DIM, 9); label(1192, 1, 40, 12, "Chan", DIM, 9);
    let audio_lbl = label(236, 38, 470, 12, &format!("Audio: {}", audio_info), if audio_ok { DIM } else { 0xe05050 }, 9);

    // v11: undo / redo (also Ctrl+Z, Ctrl+Y / Ctrl+Shift+Z)
    let mut b_undo = button::Button::new(712, 36, 44, 14, "Undo");
    let mut b_redo = button::Button::new(760, 36, 44, 14, "Redo");
    for b in [&mut b_undo, &mut b_redo] { style_button(b); b.set_label_size(9); }
    b_undo.set_tooltip("Undo the last parameter change (Ctrl+Z)");
    b_redo.set_tooltip("Redo (Ctrl+Y or Ctrl+Shift+Z)");
    { let (sh, h, rf) = (sh.clone(), hist.clone(), refresh.clone()); b_undo.set_callback(move |_| apply_history(&sh, &h, &rf, true)); }
    { let (sh, h, rf) = (sh.clone(), hist.clone(), refresh.clone()); b_redo.set_callback(move |_| apply_history(&sh, &h, &rf, false)); }

    // v15: preset morphing - [A] [B] capture the current sound, the slider blends between them
    let morph_st: Rc<RefCell<MorphState>> = Rc::new(RefCell::new(MorphState::default()));
    let mut b_ma = button::Button::new(810, 36, 20, 14, "A");
    let mut b_mb = button::Button::new(832, 36, 20, 14, "B");
    for b in [&mut b_ma, &mut b_mb] { style_button(b); b.set_label_size(9); }
    b_ma.set_tooltip("Morph: capture the current sound as point A (slider 0 %)");
    b_mb.set_tooltip("Morph: capture the current sound as point B (slider 100 %)");
    let mut morph_w = widget::Widget::new(856, 36, 150, 14, "");
    morph_w.set_tooltip("Preset morph: load a preset and press A, load another and press B, then drag to blend (switch-type settings flip at 50 %)");
    { let ms = morph_st.clone(); morph_w.draw(move |w| {
        let st = ms.borrow();
        draw::set_draw_color(col(BG)); draw::draw_rounded_rectf(w.x(), w.y(), w.w(), w.h(), 3);
        let ready = st.a.is_some() && st.b.is_some();
        if ready { draw::set_draw_color(col(0x1a5a68)); draw::draw_rectf(w.x() + 1, w.y() + 1, ((w.w() - 2) as f32 * st.t) as i32, w.h() - 2); }
        draw::set_font(Font::Helvetica, 9);
        draw::set_draw_color(col(if ready { ACC2 } else { DIM }));
        let txt = if ready { format!("MORPH  {:.0}%", st.t * 100.0) } else { "MORPH: capture A and B".to_string() };
        draw::draw_text2(&txt, w.x(), w.y(), w.w(), w.h(), Align::Center);
    }); }
    { let (sh, ms, rf) = (sh.clone(), morph_st.clone(), refresh.clone()); morph_w.handle(move |w, ev| match ev {
        Event::Push | Event::Drag => {
            if ms.borrow().a.is_none() || ms.borrow().b.is_none() { return true; }
            let t = ((app::event_x() - w.x()) as f32 / w.w().max(1) as f32).clamp(0.0, 1.0);
            ms.borrow_mut().t = t;
            apply_morph(&sh, &ms.borrow(), &rf);
            w.redraw(); true
        }
        _ => false,
    }); }
    { let (sh, ms, mw) = (sh.clone(), morph_st.clone(), morph_w.clone()); b_ma.set_callback(move |b| {
        { let mut st = ms.borrow_mut(); st.a = Some(sh.params.snapshot()); st.t = 0.0; }
        b.set_label_color(col(ACC2)); mw.clone().redraw();
    }); }
    { let (sh, ms, mw) = (sh.clone(), morph_st.clone(), morph_w.clone()); b_mb.set_callback(move |b| {
        { let mut st = ms.borrow_mut(); st.b = Some(sh.params.snapshot()); st.t = 1.0; }
        b.set_label_color(col(ACC2)); mw.clone().redraw();
    }); }

    let g_synth = group::Group::new(0, 50, 1240, 554, "");
    // ---------------------------------------------------- row 1: oscillators, sub/noise, filter, master
    let (r1, r1h) = (50, 236);
    for (o, x) in [(0usize, 8i32), (1, 312)] {
        let p = &OSC[o];
        panel(x, r1, 300, r1h, &format!("OSC {}", if o == 0 { "A" } else { "B" }));
        toggle(&c, x + 252, r1 + 3, 40, 14, p.on, "ON");
        wt_view(&c, x + 8, r1 + 22, 284, 52, o);
        choice(&c, x + 8, r1 + 78, 112, 20, p.wt);
        {
            let mut ib = button::Button::new(x + 123, r1 + 78, 35, 20, "Lab");
            style_button(&mut ib); ib.set_tooltip("Oscillator lab: frame morph mode, FM / feedback matrix, wavetable import");
            let labs = c.labs.clone();
            ib.set_callback(move |_| { let w = labs.borrow().get(o).cloned(); if let Some(mut w) = w { w.show(); w.show(); } });
        }
        choice(&c, x + 162, r1 + 78, 130, 20, p.wmode);
        let k = |i: i32| x + 6 + i * 41;
        let (ya, yb) = (r1 + 104, r1 + 164);
        ctl(&c, k(0), ya, 41, 56, p.pos, "Pos", Style::Knob);
        ctl(&c, k(1), ya, 41, 56, p.warp, "Warp", Style::Knob);
        ctl(&c, k(2), ya, 41, 56, p.oct, "Oct", Style::Knob);
        ctl(&c, k(3), ya, 41, 56, p.semi, "Semi", Style::Knob);
        ctl(&c, k(4), ya, 41, 56, p.fine, "Fine", Style::Knob);
        ctl(&c, k(5), ya, 41, 56, p.level, "Level", Style::Knob);
        ctl(&c, k(6), ya, 41, 56, p.pan, "Pan", Style::Knob);
        ctl(&c, k(0), yb, 41, 56, p.uni, "Unison", Style::Knob);
        ctl(&c, k(1), yb, 41, 56, p.det, "Detune", Style::Knob);
        ctl(&c, k(2), yb, 41, 56, p.blend, "Blend", Style::Knob);
        ctl(&c, k(3), yb, 41, 56, p.spread, "Spread", Style::Knob);
        ctl(&c, k(4), yb, 41, 56, p.phase, "Phase", Style::Knob);
        ctl(&c, k(5), yb, 41, 56, p.rand, "Rand", Style::Knob);
    }
    // sub + noise
    {
        let x = 616;
        panel(x, r1, 140, r1h, "SUB");
        toggle(&c, x + 92, r1 + 3, 40, 14, SUB_ON, "ON");
        choice(&c, x + 8, r1 + 22, 124, 20, SUB_SHAPE);
        ctl(&c, x + 8, r1 + 48, 58, 56, SUB_OCT, "Octave", Style::Knob);
        ctl(&c, x + 70, r1 + 48, 58, 56, SUB_LEVEL, "Level", Style::Knob);
        label(x + 8, r1 + 114, 100, 14, "NOISE", ACC, 11).set_label_font(Font::HelveticaBold);
        toggle(&c, x + 92, r1 + 113, 40, 14, NOISE_ON, "ON");
        choice(&c, x + 8, r1 + 134, 124, 20, NOISE_TYPE);
        ctl(&c, x + 36, r1 + 162, 68, 60, NOISE_LEVEL, "Level", Style::Knob);
        {
            let mut tb = button::Button::new(x + 104, r1 + 200, 30, 20, "Tex");
            style_button(&mut tb); tb.set_tooltip("Texture oscillator: pitched noise, dust, tuned crackle, stepped random (uses the Noise route switch)");
            let labs = c.labs.clone();
            tb.set_callback(move |_| { let w = labs.borrow().get(2).cloned(); if let Some(mut w) = w { w.show(); } });
        }
    }
    // filter
    {
        let x = 760;
        panel(x, r1, 250, r1h, "FILTER");
        toggle(&c, x + 202, r1 + 3, 40, 14, F_ON, "ON");
        choice(&c, x + 9, r1 + 22, 232, 22, F_TYPE);
        label(x + 9, r1 + 50, 60, 14, "Route:", DIM, 10);
        for (i, (p, t)) in [(F_RA, "A"), (F_RB, "B"), (F_RS, "Sub"), (F_RN, "Noise")].iter().enumerate() {
            toggle(&c, x + 52 + i as i32 * 48, r1 + 49, 44, 16, *p, t);
        }
        let k = |i: i32| x + 9 + i * 58;
        ctl(&c, k(0), r1 + 76, 58, 66, F_CUT, "Cutoff", Style::Knob);
        ctl(&c, k(1), r1 + 76, 58, 66, F_RES, "Reso", Style::Knob);
        ctl(&c, k(2), r1 + 76, 58, 66, F_DRIVE, "Drive", Style::Knob);
        ctl(&c, k(3), r1 + 76, 58, 66, F_KEY, "Key Trk", Style::Knob);
        ctl(&c, k(0), r1 + 150, 58, 66, F_ENV, "Env2 Amt", Style::Knob);
        ctl(&c, k(1), r1 + 150, 58, 66, F_MIX, "Mix", Style::Knob);
    }
    // master / output
    let scope = {
        let x = 1014;
        panel(x, r1, 218, r1h, "OUTPUT");
        let scope = scope_view(sh.clone(), x + 8, r1 + 22, 202, 58);
        let k = |i: i32| x + 6 + i * 52;
        ctl(&c, k(0), r1 + 86, 52, 58, MASTER, "Master", Style::Knob);
        ctl(&c, k(1), r1 + 86, 52, 58, GLIDE, "Glide", Style::Knob);
        ctl(&c, k(2), r1 + 86, 52, 58, BEND, "Bend Rng", Style::Knob);
        ctl(&c, k(3), r1 + 86, 52, 58, BPM, "BPM", Style::Knob);
        ctl(&c, k(0), r1 + 150, 52, 58, VOICES, "Voices", Style::Knob);
        choice(&c, x + 62, r1 + 162, 84, 20, MODE);
        let m = meter_view(sh.clone(), x + 154, r1 + 150, 56, 58);
        (scope, m)
    };
    let mut voices_lbl = label(1020, r1 + 212, 66, 16, "Voices: 0", DIM, 10);
    let mut b_rec = button::Button::new(1090, r1 + 210, 66, 20, "REC WAV");
    style_button(&mut b_rec);
    b_rec.set_tooltip("Record the master output to a 16-bit stereo WAV in your Music folder (click again to stop)");
    let mut b_panic = button::Button::new(1160, r1 + 210, 54, 20, "Panic");
    style_button(&mut b_panic);
    // v17: WAV recorder state (recorder + start time), polled by the UI timer
    let rec_slot: Rc<RefCell<Option<(crate::recorder::Recorder, std::time::Instant)>>> = Rc::new(RefCell::new(None));
    {
        let (sh, rs) = (sh.clone(), rec_slot.clone());
        b_rec.set_callback(move |b| {
            let taken = rs.borrow_mut().take();
            if let Some((r, _)) = taken {
                let path = r.path.clone(); let o = r.stop(&sh);
                b.set_label("REC WAV"); b.set_label_color(col(TXT)); b.redraw();
                report_take(&path, &o);
            } else {
                match crate::recorder::Recorder::start(&sh, &crate::recorder::default_dir()) {
                    Ok(r) => { *rs.borrow_mut() = Some((r, std::time::Instant::now())); b.set_label_color(col(0xe05050)); b.set_label("0:00"); b.redraw(); }
                    Err(e) => dialog::alert_default(&format!("Could not start recording:\n{e}")),
                }
            }
        });
    }

    // ---------------------------------------------------- row 2: envelopes + LFOs
    let r2 = 290;
    for e in 0..3usize {
        let x = 8 + e as i32 * 244;
        panel(x, r2, 240, 150, ["ENV 1  (AMP)", "ENV 2", "ENV 3"][e]);
        env_view(&c, x + 8, r2 + 20, 224, 34, e);
        let ep = &ENV[e];
        for (i, (p, t)) in [(ep.a, "A"), (ep.h, "H"), (ep.d, "D"), (ep.s, "S"), (ep.r, "R")].iter().enumerate() {
            ctl(&c, x + 10 + i as i32 * 44, r2 + 58, 44, 88, *p, t, Style::VSlider);
        }
    }
    for l in 0..4usize {
        let x = 740 + l as i32 * 124;
        panel(x, r2, 120, 150, &format!("LFO {}", l + 1));
        let lp = &LFO[l];
        choice(&c, x + 6, r2 + 20, 108, 18, lp.shape);
        lfo_view(&c, x + 6, r2 + 41, 108, 28, l);
        ctl(&c, x + 6, r2 + 72, 54, 54, lp.rate, "Rate", Style::Knob);
        ctl(&c, x + 60, r2 + 72, 54, 54, lp.fade, "Fade", Style::Knob);
        choice(&c, x + 6, r2 + 128, 66, 18, lp.sync);
        toggle(&c, x + 76, r2 + 128, 38, 18, lp.trig, "Trig");
    }

    // ---------------------------------------------------- row 3: mod matrix + FX
    let r3 = 444;
    panel(8, r3, 560, 156, "MOD MATRIX");
    for i in 0..8usize {
        let (col_i, row_i) = ((i / 4) as i32, (i % 4) as i32);
        let (x, y) = (14 + col_i * 276, r3 + 24 + row_i * 32);
        choice(&c, x, y, 84, 20, MODS[i].src);
        choice(&c, x + 88, y, 100, 20, MODS[i].dst);
        ctl(&c, x + 192, y, 76, 22, MODS[i].amt, "", Style::HSlider);
    }
    {
        let x = 572;
        panel(x, r3, 150, 156, "DISTORTION");
        toggle(&c, x + 102, r3 + 3, 40, 14, D_ON, "ON");
        choice(&c, x + 8, r3 + 22, 134, 20, D_TYPE);
        ctl(&c, x + 14, r3 + 56, 58, 66, D_DRIVE, "Drive", Style::Knob);
        ctl(&c, x + 78, r3 + 56, 58, 66, D_MIX, "Mix", Style::Knob);
    }
    {
        let x = 726;
        panel(x, r3, 150, 156, "CHORUS");
        toggle(&c, x + 102, r3 + 3, 40, 14, C_ON, "ON");
        ctl(&c, x + 6, r3 + 24, 46, 60, C_RATE, "Rate", Style::Knob);
        ctl(&c, x + 52, r3 + 24, 46, 60, C_DEPTH, "Depth", Style::Knob);
        ctl(&c, x + 98, r3 + 24, 46, 60, C_DELAY, "Delay", Style::Knob);
        ctl(&c, x + 52, r3 + 90, 46, 60, C_MIX, "Mix", Style::Knob);
    }
    {
        let x = 880;
        panel(x, r3, 190, 156, "DELAY");
        toggle(&c, x + 142, r3 + 3, 40, 14, DL_ON, "ON");
        choice(&c, x + 8, r3 + 22, 70, 20, DL_SYNC);
        toggle(&c, x + 84, r3 + 23, 70, 18, DL_PP, "Ping-Pong");
        ctl(&c, x + 4, r3 + 52, 46, 66, DL_TIME, "Time", Style::Knob);
        ctl(&c, x + 50, r3 + 52, 46, 66, DL_FB, "Feedbk", Style::Knob);
        ctl(&c, x + 96, r3 + 52, 46, 66, DL_TONE, "Tone", Style::Knob);
        ctl(&c, x + 142, r3 + 52, 46, 66, DL_MIX, "Mix", Style::Knob);
    }
    {
        let x = 1074;
        panel(x, r3, 158, 156, "REVERB");
        toggle(&c, x + 110, r3 + 3, 40, 14, R_ON, "ON");
        ctl(&c, x + 6, r3 + 40, 48, 66, R_SIZE, "Size", Style::Knob);
        ctl(&c, x + 54, r3 + 40, 48, 66, R_DAMP, "Damp", Style::Knob);
        ctl(&c, x + 102, r3 + 40, 48, 66, R_MIX, "Mix", Style::Knob);
    }

    g_synth.end();

    // ---------------------------------------------------- page 2: drum machine + looper
    let mut g_drum = group::Group::new(0, 50, 1240, 554, "");
    let pat_slot: Rc<RefCell<Option<menu::Choice>>> = Rc::new(RefCell::new(None));
    let (grid_w, loop_w) = {
        let (x, y) = (8, 50);
        panel(x, y, 770, 338, "DRUM MACHINE   (click or drag to paint steps, 16 steps = one bar)");
        toggle(&c, x + 8, y + 22, 56, 22, DR_RUN, "RUN");
        let mut pat = menu::Choice::new(x + 70, y + 22, 160, 22, "");
        style_choice(&mut pat);
        pat.add_choice("-- custom pattern --"); pat.add_choice("(clear all steps)");
        for p in crate::drums::PATTERNS.iter() { pat.add_choice(&esc(p.name)); }
        pat.set_value(crate::drums::match_pattern(&std::array::from_fn(|t| sh.params.get(DR_T1 + t * 5) as u32 as u16)) as i32);
        { let sh = sh.clone(); pat.set_callback(move |ch| {
            let v = ch.value();
            if v < 1 { return; }
            let m = if v == 1 { [0u16; crate::drums::TRACKS] } else { crate::drums::pattern_masks((v - 2) as usize) };
            for t in 0..crate::drums::TRACKS { sh.params.set(DR_T1 + t * 5, m[t] as f32); }
            ch.set_value(v); app::redraw(); // v16: keep the loaded pattern's name shown (the timer reverts it to "custom" once steps are edited)
        }); }
        *pat_slot.borrow_mut() = Some(pat.clone());
        label(x + 240, y + 26, 40, 14, "SWING", DIM, 9); ctl(&c, x + 276, y + 22, 90, 22, DR_SWING, "", Style::HSlider);
        label(x + 376, y + 26, 40, 14, "LEVEL", DIM, 9); ctl(&c, x + 410, y + 22, 90, 22, DR_VOL, "", Style::HSlider);
        label(x + 510, y + 26, 30, 14, "BPM", DIM, 9); ctl(&c, x + 536, y + 22, 90, 22, BPM, "", Style::HSlider);
        readout(&c, x + 630, y + 24, 56, 18, BPM); tap_button(&c, x + 690, y + 22, 40, 22);
        let gy = y + 52;
        label(x + 586, gy, 40, 12, "MUTE", DIM, 8); label(x + 640, gy, 60, 12, "LEVEL", DIM, 8);
        let grid = drum_grid(&c, x + 8, gy);
        for t in 0..crate::drums::TRACKS {
            let ry = gy + DG_HEAD + t as i32 * DG_RH + 4;
            toggle(&c, x + 586, ry, 40, 22, DR_M1 + t * 5, "M");
            ctl(&c, x + 636, ry, 120, 22, DR_V1 + t * 5, "", Style::HSlider);
        }
        // sound shaping
        let sx = 782;
        panel(sx, y, 450, 338, "DRUM SOUNDS");
        label(sx + 10, y + 26, 30, 14, "KIT", DIM, 9); choice(&c, sx + 40, y + 22, 128, 22, DR_KIT);
        label(sx + 176, y + 26, 40, 14, "ROOM", DIM, 9); ctl(&c, sx + 214, y + 22, 150, 22, DR_ROOM, "", Style::HSlider);
        label(sx + 80, gy, 100, 12, "TUNE", DIM, 8); label(sx + 262, gy, 100, 12, "DECAY", DIM, 8);
        for t in 0..crate::drums::TRACKS {
            let ry = gy + DG_HEAD + t as i32 * DG_RH + 4;
            label(sx + 10, ry + 4, 60, 14, crate::drums::NAMES[t], TXT, 11);
            ctl(&c, sx + 72, ry, 170, 22, DR_TUNE1 + t * 5, "", Style::HSlider);
            ctl(&c, sx + 254, ry, 170, 22, DR_DEC1 + t * 5, "", Style::HSlider);
        }
        // looper
        let ly = 396;
        panel(8, ly, 1224, 150, "LOOPER   (records the live mix: synth + drums)");
        let mut b_rec = button::Button::new(20, ly + 28, 130, 46, "REC / DUB");
        let mut b_play = button::Button::new(156, ly + 28, 130, 46, "PLAY / STOP");
        let mut b_undo = button::Button::new(292, ly + 28, 100, 46, "UNDO DUB");
        let mut b_clear = button::Button::new(398, ly + 28, 100, 46, "CLEAR");
        for (b, cmd) in [(&mut b_rec, 0u8), (&mut b_play, 1), (&mut b_undo, 2), (&mut b_clear, 3)] {
            style_button(b); b.set_label_size(12);
            let sh = sh.clone(); b.set_callback(move |_| sh.push(SynthEvent::Loop(cmd)));
        }
        label(520, ly + 24, 100, 11, "LENGTH", DIM, 8); choice(&c, 520, ly + 38, 110, 22, LP_BARS);
        label(650, ly + 24, 100, 11, "LOOP LEVEL", DIM, 8); ctl(&c, 650, ly + 38, 170, 22, LP_VOL, "", Style::HSlider);
        let lv = loop_view(sh.clone(), 20, ly + 84, 1200, 28);
        label(20, ly + 118, 1200, 26, "REC records the chosen number of bars (length from BPM) and then loops. With the drums RUNning, REC waits (ARMED) and starts exactly on the next bar; in Free length the take then closes on a bar line when you press REC again. press REC again to overdub, again to stop overdubbing. In Free length, press REC again to set the loop length. UNDO DUB removes all overdubs. CLEAR empties the loop. While a loop exists the tempo is frozen (orange BPM) so the loop and drums stay in sync.", DIM, 9);
        (grid, lv)
    };
    g_drum.end();
    g_drum.hide();

    // ---------------------------------------------------- v18 page: LAYER (second synth + crossfade)
    let layer_cb: Rc<RefCell<Option<Box<dyn FnMut(&str)>>>> = Rc::new(RefCell::new(None));
    let mut g_layer = group::Group::new(0, 50, 1240, 554, "");
    {
        panel(8, 56, 1224, 150, "LAYER  -  two synths on one keyboard");
        let t = |t: &str, x: i32, y: i32, w: i32| { label(x, y, w, 12, t, DIM, 9); };
        let mut on = toggle(&c, 22, 96, 96, 30, LAYER_ON, "LAYER B");
        on.set_tooltip("Play a second complete patch (layer B) together with the main patch (layer A)");
        t("A  <----  CROSSFADE (equal power)  ---->  B", 140, 84, 400);
        ctl(&c, 140, 98, 700, 26, LAYER_MIX, "", Style::HSlider);
        readout(&c, 850, 99, 70, 24, LAYER_MIX);
        let mut vx = toggle(&c, 940, 96, 176, 30, LAYER_VEL, "VELOCITY CROSSFADE");
        vx.set_tooltip("Soft playing = layer A, hard playing = layer B. The crossfade slider becomes the crossover velocity.");
        label(20, 140, 1190, 14, "Layer A is the main patch (edit it on the SYNTH page). Layer B has its own oscillators, filter, envelopes, LFOs and mod matrix.", TXT, 11);
        label(20, 158, 1190, 14, "Effects, drums, looper, arpeggiator / chords and all global settings come from the main patch and apply to both layers. Layer B plays the same notes as A (polyphony is unchanged), at roughly twice the CPU per note.", DIM, 10);
        label(20, 176, 1190, 14, "Tip: right-click the crossfade slider to MIDI-learn it (e.g. a mod wheel substitute) and morph between the two sounds live.", DIM, 10);

        panel(8, 346, 1224, 100, "SPLIT KEYBOARD  -  choose the instrument for each side");
        {
            let mut sp = toggle(&c, 22, 384, 96, 30, SPLIT_ON, "SPLIT");
            sp.set_tooltip("Same switch as the SPLIT button on the SYNTH page (split point and lead octave are set there)");
            t("LOWER ZONE PLAYS", 140, 376, 200); choice(&c, 140, 390, 200, 24, SPLIT_LO);
            t("UPPER ZONE PLAYS", 360, 376, 200); choice(&c, 360, 390, 200, 24, SPLIT_UP);
            label(580, 380, 640, 14, "Main (A) = the patch on the SYNTH page.  Layer B = the patch loaded above (LAYER switch not needed).", DIM, 10);
            label(580, 396, 640, 14, "Blend = follows the crossfade above (plain Main when LAYER B is off). Lower zone = chords / arp / progression.", DIM, 10);
            label(580, 412, 640, 14, "Both zones use the main patch's effects. Split point and lead octave are on the SYNTH page.", DIM, 10);
        }
        panel(8, 216, 1224, 120, "LAYER B  -  patch");
        t("CATEGORY", 22, 244, 100); t("PRESET", 238, 244, 100);
        let mut cat = menu::Choice::new(22, 258, 208, 24, ""); style_choice(&mut cat);
        let mut pre = menu::Choice::new(238, 258, 330, 24, ""); style_choice(&mut pre);
        let mut cats: Vec<String> = vec![];
        for p in &list { if !cats.contains(&p.cat) { cats.push(p.cat.clone()); } }
        cat.add_choice("All"); for c_ in &cats { cat.add_choice(&esc(c_)); }
        cat.set_value(0);
        let filt: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new((0..list.len()).collect()));
        for &i in filt.borrow().iter() { pre.add_choice(&esc(&list[i].name)); }
        pre.set_value(-1);
        let name_lbl = label(22, 292, 560, 16, "Layer B patch: Init (default)", ACC2, 11);
        {
            let (list2, filt2, mut pre2, cats2) = (list.clone(), filt.clone(), pre.clone(), cats.clone());
            cat.set_callback(move |cc| {
                let v = cc.value().max(0) as usize;
                let f: Vec<usize> = (0..list2.len()).filter(|&i| v == 0 || cats2.get(v - 1).map_or(false, |c_| *c_ == list2[i].cat)).collect();
                pre2.clear(); for &i in &f { pre2.add_choice(&esc(&list2[i].name)); }
                pre2.set_value(-1); *filt2.borrow_mut() = f;
            });
        }
        {
            let (list2, filt2, sh2, mut nl) = (list.clone(), filt.clone(), sh.clone(), name_lbl.clone());
            pre.set_callback(move |pc| {
                let v = pc.value();
                let Some(&idx) = (v >= 0).then(|| filt2.borrow().get(v as usize).copied()).flatten().as_ref() else { return };
                sh2.layer.load(&list2[idx].vals);
                nl.set_label(&format!("Layer B patch: {}", list2[idx].name)); nl.redraw();
            });
        }
        { let mut nl = name_lbl.clone(); *layer_cb.borrow_mut() = Some(Box::new(move |n: &str| { nl.set_label(&format!("Layer B patch: {n}")); nl.redraw(); })); }
        let mut b_copy = button::Button::new(600, 258, 150, 24, "Copy main -> B");
        style_button(&mut b_copy);
        b_copy.set_tooltip("Load the current main patch into layer B (then change layer A on the SYNTH page to build a stack)");
        { let (sh2, mut nl) = (sh.clone(), name_lbl.clone()); b_copy.set_callback(move |_| { sh2.layer.load(&sh2.params.snapshot()); nl.set_label("Layer B patch: copy of the main patch"); nl.redraw(); }); }
        let mut b_init = button::Button::new(758, 258, 110, 24, "Init B");
        style_button(&mut b_init);
        { let (sh2, mut nl) = (sh.clone(), name_lbl.clone()); b_init.set_callback(move |_| { sh2.layer.reset(); nl.set_label("Layer B patch: Init (default)"); nl.redraw(); }); }
        label(900, 258, 320, 40, "Save (with Layer B on) stores layer B inside the preset file,\nso the whole stack recalls from Load or the browser.", DIM, 10);
    }
    g_layer.end();
    g_layer.hide();

    // ---------------------------------------------------- performance: chords / progressions / arpeggiator
    let r4 = 604;
    let ph = 124;
    let mut chord_lbl = label(500, r4 + 60, 160, 34, "", ACC2, 20);
    {
        let x = 8;
        panel(x, r4, 660, ph, "CHORDS  &  PROGRESSIONS   (play ONE key)");
        let h = |t: &str, px: i32, py: i32| { label(px, py, 100, 11, t, DIM, 8); };
        let mut px = x + 6;
        for (t, p, w) in [("MODE", CH_MODE, 100), ("SCALE", CH_SCALE, 94), ("DEGREE", CH_DEG, 58), ("QUALITY", CH_QUAL, 78), ("VARIATION", CH_EXT, 90), ("INVERSION", CH_INV, 70)] {
            h(t, px, r4 + 17); choice(&c, px, r4 + 29, w, 20, p); px += w + 6;
        }
        toggle(&c, px, r4 + 29, 44, 20, CH_OPEN, "Open"); toggle(&c, px + 48, r4 + 29, 44, 20, CH_BASS, "Bass");
        h("PROGRESSION", x + 6, r4 + 54); choice(&c, x + 6, r4 + 66, 124, 20, PR_PAT);
        h("STEP LENGTH", x + 136, r4 + 54); choice(&c, x + 136, r4 + 66, 74, 20, PR_LEN);
        h("CUSTOM STEPS (when Progression = Custom)", x + 216, r4 + 54);
        for (i, p) in [PR_S1, PR_S2, PR_S3, PR_S4].iter().enumerate() { choice(&c, x + 216 + i as i32 * 62, r4 + 66, 58, 20, *p); }
        // v16: split keyboard - lower zone feeds chords / progression / arp (latchable), upper zone plays a direct lead
        h("SPLIT KEYBOARD", x + 474, r4 + 54);
        let mut sp = toggle(&c, x + 474, r4 + 66, 40, 20, SPLIT_ON, "Split");
        sp.set_tooltip("Split: keys below the split point drive the chord / progression / arp (use Latch to hold it); keys at and above it play a normal lead on top");
        stepper(&c, x + 518, r4 + 66, 82, 20, SPLIT_KEY);
        stepper(&c, x + 604, r4 + 66, 52, 20, SPLIT_OCT);
        h("TEMPO (arp, progression, drums, looper)", x + 6, r4 + 91);
        ctl(&c, x + 6, r4 + 100, 200, 20, BPM, "", Style::HSlider);
        readout(&c, x + 212, r4 + 101, 64, 18, BPM); tap_button(&c, x + 282, r4 + 100, 44, 20);
        let mut latch = toggle(&c, x + 340, r4 + 100, 60, 20, CH_LATCH, "Latch");
        latch.set_tooltip("Latch: keep the chord / progression playing after you let go of the key");
        // v10: key signature + transpose indicator boxes
        h("KEY", x + 406, r4 + 91); stepper(&c, x + 406, r4 + 100, 84, 20, KEY_ROOT);
        h("KEY LOCK", x + 494, r4 + 91); choice(&c, x + 494, r4 + 100, 62, 20, KEY_SCALE);
        h("TRANSPOSE", x + 564, r4 + 91); stepper(&c, x + 564, r4 + 100, 90, 20, TRANSPOSE);
    }
    {
        let x = 672;
        panel(x, r4, 560, ph, "ARPEGGIATOR  +  HUMANIZE");
        let h = |t: &str, px: i32, py: i32| { label(px, py, 100, 11, t, DIM, 8); };
        toggle(&c, x + 6, r4 + 29, 44, 20, AR_ON, "ON");
        let mut px = x + 56;
        for (t, p, w) in [("PATTERN", AR_PAT, 112), ("RATE", AR_RATE, 58), ("OCTAVES", AR_OCT, 66), ("INVERSION CYCLE", AR_INVM, 100)] {
            h(t, px, r4 + 17); choice(&c, px, r4 + 29, w, 20, p); px += w + 6;
        }
        toggle(&c, px, r4 + 29, 52, 20, AR_LATCH, "Latch");
        let mut ds = toggle(&c, px + 58, r4 + 29, 78, 20, DR_SYNC, "Drum Sync");
        ds.set_tooltip("Drum Sync: arp / chords / progressions follow the drum machine's clock (no drift) and start on the next grid line while the drums run");
        for (i, (t, p)) in [("GATE", AR_GATE), ("SWING", AR_SWING), ("ACCENT", AR_ACC)].iter().enumerate() {
            let sx = x + 8 + i as i32 * 132;
            h(t, sx, r4 + 54); ctl(&c, sx, r4 + 64, 126, 22, *p, "", Style::HSlider);
        }
        h("BPM", x + 408, r4 + 54); ctl(&c, x + 408, r4 + 64, 90, 22, BPM, "", Style::HSlider);
        tap_button(&c, x + 502, r4 + 64, 48, 22);
        label(x + 8, r4 + 98, 70, 14, "HUMANIZE", ACC2, 10);
        for (i, (t, p)) in [("TIME", HUM_TIME), ("VELOCITY", HUM_VEL), ("GATE", HUM_GATE)].iter().enumerate() {
            let sx = x + 78 + i as i32 * 160;
            label(sx, r4 + 99, 50, 12, t, DIM, 8); ctl(&c, sx + 42, r4 + 94, 104, 22, *p, "", Style::HSlider);
        }
    }
    chord_lbl.set_label_font(Font::HelveticaBold);

    // ---------------------------------------------------- keyboard
    let r5 = r4 + ph + 4;
    wheel(sh.clone(), 8, r5, 28, 76, true);
    wheel(sh.clone(), 40, r5, 28, 76, false);
    let mut kb = keyboard(sh.clone(), pressed.clone(), 76, r5, 76);
    let octave = Rc::new(Cell::new(48i32));
    // v27: status bar - full name + value of the control under the pointer, with the gestures that work on it
    let mut status_w = widget::Widget::new(0, 818, 1240, 24, "");
    {
        let shs = sh.clone();
        status_w.draw(move |w| {
            draw::set_draw_color(col(PANEL)); draw::draw_rectf(w.x(), w.y(), w.w(), w.h());
            draw::set_draw_color(col(EDGE)); draw::draw_line(w.x(), w.y(), w.x() + w.w(), w.y());
            let (hv, note, preset) = status_key();
            let (left, right): (String, String) = match hv {
                Some((p, k)) => {
                    let d = &PARAMS[p];
                    let hint = match k {
                        K_KNOB => "drag = change   Shift = fine   wheel = step   double-click = reset   middle-click = type a value   right-click = MIDI learn",
                        K_TOGGLE => "click = switch   right-click = MIDI learn   Ctrl+right-click = clear mapping",
                        _ => "click = open the list   wheel = step through   right-click = MIDI learn",
                    };
                    (format!("{}   {}", d.name, d.format(shs.params.get(p))), hint.to_string())
                }
                None if !note.is_empty() => (note, String::new()),
                None => (preset, "F1 = help   PgUp / PgDn = presets   / = find preset   F2 F3 F4 = pages   Esc = panic   Ctrl+Z = undo".to_string()),
            };
            draw::set_font(Font::HelveticaBold, 11);
            draw::set_draw_color(col(ACC2));
            draw::draw_text2(&left, w.x() + 12, w.y() + 1, 420, w.h() - 1, Align::Left);
            draw::set_font(Font::Helvetica, 10);
            draw::set_draw_color(col(DIM));
            draw::draw_text2(&right, w.x() + 430, w.y() + 1, w.w() - 442, w.h() - 1, Align::Right);
        });
    }
    win.end();
    for o in 0..2 { let lw = lab_window(&c, o); c.labs.borrow_mut().push(lw); }
    { let tw = texture_window(&c); c.labs.borrow_mut().push(tw); } // v25: index 2 // v23: hidden oscillator lab windows

    // page switching
    let pager: Rc<RefCell<Box<dyn FnMut(usize)>>> = Rc::new(RefCell::new(Box::new(|_| {})));
    {
        let (mut gs, mut gd, mut gl) = (g_synth.clone(), g_drum.clone(), g_layer.clone());
        let (mut bs, mut bd, mut bl) = (b_synth.clone(), b_drums.clone(), b_layer.clone());
        let mut show = move |page: usize| {
            hover_set(None); // v28 FIX: a hidden widget never gets Leave, so the status bar kept describing it
            gs.hide(); gd.hide(); gl.hide();
            match page { 1 => gd.show(), 2 => gl.show(), _ => gs.show() }
            bs.set_color(col(if page == 0 { ACC } else { PANEL })); bd.set_color(col(if page == 1 { ACC } else { PANEL })); bl.set_color(col(if page == 2 { ACC } else { PANEL }));
            bs.redraw(); bd.redraw(); bl.redraw(); app::redraw();
        };
        let mut s1 = show.clone(); b_synth.set_callback(move |_| s1(0));
        let mut s2 = show.clone(); b_drums.set_callback(move |_| s2(1));
        let mut s3 = show.clone(); b_layer.set_callback(move |_| s3(2));
        *pager.borrow_mut() = Box::new(show.clone());
        show(0);
    }

    // ---------------------------------------------------- preset browser wiring
    let browser = Rc::new(RefCell::new(Browser {
        sh: sh.clone(), refresh: refresh.clone(), presets: list, cats: vec![], cat: 0, filtered: vec![], cur: 1, query: String::new(), loaded: Vec::new(), layer_cb: layer_cb.clone(),
        cat_choice: cat_choice.clone(), preset_choice: preset_choice.clone(), win: win.clone(),
    }));
    {
        let mut b = browser.borrow_mut();
        b.rebuild_cats(); b.rebuild_list();
        let idx = b.cur.min(b.presets.len() - 1);
        b.load(idx);
    }
    { let b = browser.clone(); cat_choice.set_callback(move |ch| { let mut b = b.borrow_mut(); b.cat = ch.value().max(0) as usize; b.rebuild_list(); let first = b.filtered.first().copied(); if let Some(i) = first { b.load(i); } }); }
    { let b = browser.clone(); preset_choice.set_callback(move |ch| { let mut b = b.borrow_mut(); let v = ch.value(); if v >= 0 { if let Some(&i) = b.filtered.get(v as usize) { b.load(i); } } }); }
    { let b = browser.clone(); prev.set_callback(move |_| b.borrow_mut().step(-1)); }
    { let b = browser.clone(); next.set_callback(move |_| b.borrow_mut().step(1)); }
    { let (b, sh) = (browser.clone(), sh.clone()); b_rand.set_callback(move |_| { randomize(&sh); let b = b.borrow(); for r in b.refresh.borrow().iter() { r(); } b.win.clone().redraw(); }); }
    { let b = browser.clone(); b_init.set_callback(move |_| { let mut b = b.borrow_mut(); if let Some(i) = b.presets.iter().position(|p| p.name == "Init Saw") { b.load(i); } }); }
    { let sh = sh.clone(); b_panic.set_callback(move |_| { sh.push(SynthEvent::AllOff); sh.set_bend(0.0); }); }
    {
        let (b, sh) = (browser.clone(), sh.clone());
        b_save.set_callback(move |_| {
            let cur_name = { let b = b.borrow(); b.presets.get(b.cur).map(|p| p.name.clone()).unwrap_or_default() };
            let Some(name) = dialog::input_default("Preset name:", &cur_name) else { return };
            let name = presets::sanitize_name(&name);
            let mut fc = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseSaveFile);
            fc.set_option(dialog::NativeFileChooserOptions::SaveAsConfirm);
            fc.set_filter("Presets\t*.scpreset");
            fc.set_preset_file(&format!("{}.scpreset", crate::offline::file_stem(&name)));
            fc.show();
            let mut path = fc.filename();
            if path.as_os_str().is_empty() { return; }
            if path.extension().is_none() { path.set_extension("scpreset"); }
            let vals = sh.params.snapshot();
            // v18: with layering on, the preset carries layer B's patch too (a recallable stack)
            let layer = (vals[LAYER_ON] >= 0.5).then(|| sh.layer.snapshot());
            let p = Preset { name, cat: "User".into(), vals, layer };
            match write_atomic(&path, &presets::to_text(&p, APP_ID)) {
                Ok(()) => { b.borrow_mut().loaded = p.vals.clone(); note_set(&format!("Saved {}", path.display())); }
                Err(e) => dialog::alert_default(&format!("Could not save preset:\n{e}")),
            }
        });
    }
    {
        let b = browser.clone();
        b_load.set_callback(move |_| {
            let mut fc = dialog::NativeFileChooser::new(dialog::NativeFileChooserType::BrowseFile);
            fc.set_filter("Presets\t*.scpreset");
            fc.show();
            let path = fc.filename();
            if path.as_os_str().is_empty() { return; }
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "User".into());
            // AUDIT: bounded regular-file read (see presets::read_limited)
            let text = match presets::read_limited(&path) { Ok(t) => t, Err(e) => { dialog::alert_default(&format!("Could not read preset:\n{e}")); return; } };
            // AUDIT: cap the number of loaded user presets (each load used to grow the list without limit)
            if b.borrow().presets.len() >= 2000 { dialog::alert_default("Too many presets loaded (limit 2000)."); return; }
            match presets::from_text(&text, &presets::sanitize_name(&stem)) {
                Ok(p) => b.borrow_mut().add_user(p),
                Err(e) => dialog::alert_default(&format!("Not a valid preset file: {e}")),
            }
        });
    }

    // v28: closing the window with unsaved sound edits asks first
    {
        let b = browser.clone();
        win.set_callback(move |_| {
            if app::event() != Event::Close { return; } // Esc must not close the synth
            let edited = b.try_borrow().map(|b| b.edited()).unwrap_or(false);
            if !edited || dialog::choice2_default("The current sound has unsaved changes.", "Keep playing", "Quit", "") == Some(1) { app::quit(); }
        });
    }

    // ---------------------------------------------------- MIDI
    crate::midimap::load(&sh); // v13: restore learned controller assignments
    let midi_ports = midi::list_ports();
    midi_choice.add_choice("(none)");
    for p in &midi_ports { midi_choice.add_choice(&esc(p)); }
    midi_choice.set_value(0);
    let midi_conn: Rc<RefCell<Option<midi::MidiConn>>> = Rc::new(RefCell::new(None));
    {
        let (sh, mc) = (sh.clone(), midi_conn.clone());
        midi_choice.set_callback(move |ch| {
            *mc.borrow_mut() = None;
            sh.push(SynthEvent::AllOff); sh.set_bend(0.0); // v28 FIX: the old port can no longer send its NoteOffs
            let v = ch.value();
            if v > 0 {
                match midi::connect((v - 1) as usize, sh.clone()) {
                    Ok(conn) => *mc.borrow_mut() = Some(conn),
                    Err(e) => { ch.set_value(0); dialog::alert_default(&format!("MIDI: {e}")) } // AUDIT: show "(none)" when the connection failed
                }
            }
        });
    }
    if let Some(i) = (!midi_ports.is_empty()).then_some(0usize) {
        if let Ok(conn) = midi::connect(i, sh.clone()) { *midi_conn.borrow_mut() = Some(conn); midi_choice.set_value(1); }
    }

    // ---------------------------------------------------- computer keyboard
    let held_keys: Rc<RefCell<HashMap<char, u8>>> = Rc::new(RefCell::new(HashMap::new()));
    let pressed_t = pressed.clone();
    {
        let (sh, pr, oct, mut kbw) = (sh.clone(), pressed.clone(), octave.clone(), kb.clone());
        let held = held_keys.clone();
        const KEYS: &str = "awsedftgyhujkolp;";
        let (hist_k, refresh_k) = (hist.clone(), refresh.clone());
        let (browser_k, pager_k) = (browser.clone(), pager.clone());
        win.handle(move |_, ev| {
            match ev {
                Event::KeyDown | Event::Shortcut => {
                    // v11: Ctrl+Z undo, Ctrl+Y or Ctrl+Shift+Z redo
                    let st = app::event_state();
                    // v27: F1 help, F2-F4 pages, PgUp/PgDn presets, Esc panic, / or Ctrl+F find preset
                    let k = app::event_key();
                    if k == Key::F1 { help_window(); return true; }
                    if k == Key::F2 || k == Key::F3 || k == Key::F4 {
                        let pg = if k == Key::F2 { 0 } else if k == Key::F3 { 1 } else { 2 };
                        (pager_k.borrow_mut())(pg); return true;
                    }
                    if k == Key::PageUp || k == Key::PageDown {
                        if let Ok(mut b) = browser_k.try_borrow_mut() { b.step(if k == Key::PageDown { 1 } else { -1 }); }
                        return true;
                    }
                    if k == Key::Escape { sh.push(SynthEvent::AllOff); sh.set_bend(0.0); return true; }
                    let find = k.to_char() == Some('/') || (st.intersects(EventState::Ctrl | EventState::Command) && k.to_char().map(|c| c.to_ascii_lowercase()) == Some('f'));
                    if find {
                        let q = browser_k.try_borrow().map(|b| b.query.clone()).unwrap_or_default();
                        if let Some(t) = dialog::input_default("Find preset (part of a name or category; empty = show all):", &q) {
                            if let Ok(mut b) = browser_k.try_borrow_mut() { b.search(&t); }
                        }
                        return true;
                    }
                    if st.intersects(EventState::Ctrl | EventState::Command) {
                        match app::event_key().to_char().map(|c| c.to_ascii_lowercase()) {
                            Some('z') => { apply_history(&sh, &hist_k, &refresh_k, !st.contains(EventState::Shift)); return true; }
                            Some('y') => { apply_history(&sh, &hist_k, &refresh_k, false); return true; }
                            _ => {}
                        }
                    }
                    if app::event_state().intersects(EventState::Ctrl | EventState::Alt | EventState::Command) { return false; }
                    let Some(ch) = app::event_key().to_char().map(|c| c.to_ascii_lowercase()) else { return false };
                    if ch == 'z' || ch == 'x' {
                        oct.set((oct.get() + if ch == 'x' { 12 } else { -12 }).clamp(12, 84));
                        note_set(&format!("Computer keyboard octave: C{}", oct.get() / 12 - 1));
                        return true;
                    }
                    if let Some(i) = KEYS.find(ch) {
                        if held.borrow().contains_key(&ch) { return true; } // auto-repeat
                        let n = (oct.get() + i as i32).clamp(0, 127) as u8;
                        held.borrow_mut().insert(ch, n);
                        press(&sh, &pr, n, 100);
                        kbw.redraw();
                        return true;
                    }
                    false
                }
                Event::KeyUp => {
                    let Some(ch) = app::event_key().to_char().map(|c| c.to_ascii_lowercase()) else { return false };
                    if let Some(n) = held.borrow_mut().remove(&ch) { release(&sh, &pr, n); kbw.redraw(); return true; }
                    false
                }
                Event::Unfocus | Event::Hide => {
                    for (_, n) in held.borrow_mut().drain() { release(&sh, &pr, n); }
                    false
                }
                _ => false,
            }
        });
    }

    // ---------------------------------------------------- UI refresh timer (scope, meter, voice count)
    {
        let (mut scope_w, mut meter_w) = (scope.0.clone(), scope.1.clone());
        let (sh, mut kbw) = (sh.clone(), kb.clone());
        let (mut gridw, mut loopw) = (grid_w.clone(), loop_w.clone());
        let last = Rc::new(Cell::new(u32::MAX));
        let pat_t = pat_slot.clone();
        let (rec_t, mut b_rec_t) = (rec_slot.clone(), b_rec.clone());
        let mut last_bpm = (u32::MAX, false);
        let mut chord_w = chord_lbl.clone();
        let last_chord = Rc::new(RefCell::new(String::new()));
        let mut audio_lbl = audio_lbl.clone();
        let (audio_slot_t, recovery_t, bank_t) = (audio_slot.clone(), recovery.clone(), bank.clone());
        let (hist_t, mut bu, mut br) = (hist.clone(), b_undo.clone(), b_redo.clone());
        let (browser_t, refresh_t) = (browser.clone(), refresh.clone());
        let (mut status_t, last_status) = (status_w.clone(), Rc::new(RefCell::new((None, String::new(), String::new(), 0u32))));
        let mut note_seen = (String::new(), 0.0f64);
        let held_t = held_keys.clone();
        app::add_timeout3(0.04, move |h| {
            // v27: repaint the status bar only when its text could have changed
            { if let Ok(b) = browser_t.try_borrow() { PRESET.with(|t| *t.borrow_mut() = b.describe()); }
              // transient messages disappear after ~4 s
              let n = status_key().1;
              if n != note_seen.0 { note_seen = (n, t0.elapsed().as_secs_f64()); } else if !note_seen.0.is_empty() && t0.elapsed().as_secs_f64() - note_seen.1 > 4.0 { note_set(""); }
              let (hv, note, preset) = status_key(); let val = hv.map(|(p, _)| sh.params.get(p).to_bits()).unwrap_or(0); let cur = (hv, note, preset, val); if *last_status.borrow() != cur { *last_status.borrow_mut() = cur; status_t.redraw(); } }
            // v28 FIX: a dialog swallows the KeyUp of a held computer key (stuck note) - let go when one is open
            if app::modal().is_some() && !held_t.borrow().is_empty() {
                for (_, n) in held_t.borrow_mut().drain() { release(&sh, &pressed_t, n); }
            }
            // v13: MIDI program change -> preset; MIDI-moved parameters -> redraw widgets; learned map -> save
            let pc = sh.midi_pc.swap(u32::MAX, std::sync::atomic::Ordering::Relaxed);
            if pc != u32::MAX { if let Ok(mut b) = browser_t.try_borrow_mut() { b.load(pc as usize); } }
            if sh.ui_dirty.swap(0, std::sync::atomic::Ordering::Relaxed) != 0 { for r in refresh_t.borrow().iter() { r(); } app::redraw(); }
            if sh.map_dirty.swap(0, std::sync::atomic::Ordering::Relaxed) != 0 { crate::midimap::save(&sh); app::redraw(); }
            // v11: feed the undo history; grey the buttons out when there is nothing to do
            {
                let mut hs = hist_t.borrow_mut();
                hs.tick(&sh.params.snapshot());
                if hs.can_undo() { if !bu.active() { bu.activate(); } } else if bu.active() { bu.deactivate(); }
                if hs.can_redo() { if !br.active() { br.activate(); } } else if br.active() { br.deactivate(); }
            }
            let r = sh.chord_root.load(std::sync::atomic::Ordering::Relaxed);
            let name = if r == u32::MAX { String::new() } else { crate::perform::chord_name(r as i32, sh.chord_mask.load(std::sync::atomic::Ordering::Relaxed)) };
            if *last_chord.borrow() != name { chord_w.set_label(&name); chord_w.redraw(); *last_chord.borrow_mut() = name; }
            // v14: device lost / stream died -> drop it, tell the user, and keep trying to re-open the output
            {
                let now = t0.elapsed().as_secs_f64();
                let mut slot = audio_slot_t.borrow_mut();
                let mut rec = recovery_t.borrow_mut();
                if sh.audio_err.load(std::sync::atomic::Ordering::Relaxed) != 0 && slot.is_some() {
                    *slot = None; // dropping the stream stops the dead callback and frees the old engine
                    rec.lost(now);
                    audio_lbl.set_label("AUDIO DEVICE LOST - reconnecting...");
                    audio_lbl.set_label_color(col(0xe05050)); audio_lbl.redraw();
                }
                if slot.is_none() && rec.due(now) {
                    match audio::start(sh.clone(), bank_t.clone()) {
                        Ok(a) => {
                            sh.audio_err.store(0, std::sync::atomic::Ordering::Relaxed);
                            audio_lbl.set_label(&format!("Audio: {}", a.info));
                            audio_lbl.set_label_color(col(DIM)); audio_lbl.redraw();
                            *slot = Some(a); rec.ok();
                        }
                        Err(e) => {
                            let wait = rec.failed(now);
                            let short: String = e.chars().take(36).collect();
                            let msg = format!("NO AUDIO ({short}...) - retry in {wait:.0} s");
                            audio_lbl.set_label(&msg); audio_lbl.set_label_color(col(0xe05050)); audio_lbl.redraw();
                        }
                    }
                }
            }
            // v16: BPM changed by any route (tap, MIDI, undo, preset, other panel) or its lock flipped -> repaint every BPM readout
            {
                let cur = (sh.params.get(BPM).to_bits(), sh.params.bpm_locked());
                if cur != last_bpm { last_bpm = cur; app::redraw(); }
            }
            // v17: recorder - show elapsed time, and if the writer stopped on its own (size cap / disk error) finish the take
            {
                let mut finished = None;
                if let Some((r, t0)) = rec_t.borrow().as_ref() {
                    if r.active() { let e = t0.elapsed().as_secs(); b_rec_t.set_label(&format!("{}:{:02}", e / 60, e % 60)); b_rec_t.redraw(); }
                    else { finished = Some(()); }
                }
                if finished.is_some() {
                    // v28 FIX: take() into a local first - the RefCell stayed mutably borrowed while the alert's event loop ran
                    let taken = rec_t.borrow_mut().take();
                    if let Some((r, _)) = taken {
                        let path = r.path.clone(); let o = r.stop(&sh);
                        b_rec_t.set_label("REC WAV"); b_rec_t.set_label_color(col(TXT)); b_rec_t.redraw();
                        report_take(&path, &o);
                    }
                }
            }
            // v16: pattern chooser always names what the grid holds (loaded pattern, clear, or custom after edits)
            if let Some(pc) = pat_t.borrow_mut().as_mut() {
                let want = crate::drums::match_pattern(&std::array::from_fn(|t| sh.params.get(DR_T1 + t * 5) as u32 as u16)) as i32;
                if pc.value() != want { pc.set_value(want); pc.redraw(); }
            }
            scope_w.redraw(); meter_w.redraw(); kbw.redraw();
            if gridw.visible() { gridw.redraw(); loopw.redraw(); }
            let n = sh.voices.load(std::sync::atomic::Ordering::Relaxed);
            if n != last.get() { last.set(n); voices_lbl.set_label(&format!("Voices: {}", n)); voices_lbl.redraw(); }
            app::repeat_timeout3(0.04, h);
        });
    }

    win.show();
    let _ = &mut kb;
    let _ = app.run();
    drop(audio_slot);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::params::default_patch;

    fn with(pairs: &[(usize, f32)]) -> Vec<f32> { let mut v = default_patch(); for &(i, x) in pairs { v[i] = x; } v }

    #[test]
    fn menu_labels_cannot_add_extra_entries() {
        let mut ch = menu::Choice::new(0, 0, 10, 10, "");
        for n in ["a|b|c", "_x", "back\\slash", "plain"] { ch.add_choice(&esc(n)); }
        assert_eq!(ch.size() - 1, 4, "one menu item per name (size includes the terminator)");
    }

    #[test]
    fn instrument_change_keeps_running_progression_and_arp() {
        let now = with(&[(CH_MODE, 3.0), (PR_PAT, 1.0), (AR_ON, 1.0), (AR_PAT, 4.0), (CH_LATCH, 1.0), (BPM, 97.0)]);
        let mut new = with(&[(A_UNI, 7.0)]);          // a plain instrument preset: no chords, no arp
        let on = merge_preset(&mut new, &now, "Pad");
        assert!(on);
        assert_eq!((new[CH_MODE], new[PR_PAT], new[AR_ON], new[AR_PAT], new[CH_LATCH], new[BPM]), (3.0, 1.0, 1.0, 4.0, 1.0, 97.0));
        assert_eq!(new[A_UNI], 7.0, "the sound itself changes");
    }

    #[test]
    fn playable_presets_replace_the_stage_and_idle_stage_follows_the_preset() {
        let now = with(&[(CH_MODE, 3.0), (AR_ON, 1.0)]);
        let mut chords = with(&[(CH_MODE, 1.0)]);
        assert!(merge_preset(&mut chords, &now, "Chords"));
        assert_eq!((chords[CH_MODE], chords[AR_ON]), (1.0, 0.0), "Chords presets bring their own stage setup");
        let idle = default_patch();
        let mut arp = with(&[(AR_ON, 1.0)]);
        assert!(!merge_preset(&mut arp, &idle, "Pad"));
        assert_eq!(arp[AR_ON], 1.0, "no running stage -> preset applies unchanged");
    }
}
