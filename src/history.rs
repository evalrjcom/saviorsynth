//! Parameter undo / redo (v11).
//!
//! The UI timer feeds a snapshot of all parameters every tick. A change that keeps changing (a knob drag) is coalesced;
//! once the values have been stable for `SETTLE` ticks the difference to the last committed state becomes ONE undo entry.
//! A whole preset load therefore undoes in a single step as well. Because it only diffs snapshots, no widget code needs
//! to know about history, and it never touches the audio thread.

pub const MAX_ENTRIES: usize = 200;
/// Ticks (at ~25 Hz) the values must stay unchanged before an edit is committed (~320 ms).
pub const SETTLE: u32 = 8;

/// (parameter index, value before, value after)
type Entry = Vec<(usize, f32, f32)>;

pub struct History {
    base: Vec<f32>,   // last committed state
    last: Vec<f32>,   // state seen on the previous tick
    stable: u32,
    undo: Vec<Entry>,
    redo: Vec<Entry>,
}

impl History {
    pub fn new(init: &[f32]) -> Self { History { base: init.to_vec(), last: init.to_vec(), stable: 0, undo: vec![], redo: vec![] } }
    pub fn can_undo(&self) -> bool { !self.undo.is_empty() || self.last != self.base }
    pub fn can_redo(&self) -> bool { !self.redo.is_empty() }

    fn diff(from: &[f32], to: &[f32]) -> Entry {
        from.iter().zip(to).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).collect()
    }

    fn commit(&mut self, cur: &[f32]) {
        let e = Self::diff(&self.base, cur);
        if e.is_empty() { return; }
        self.undo.push(e);
        if self.undo.len() > MAX_ENTRIES { self.undo.remove(0); }
        self.redo.clear(); // a new edit invalidates the redo branch
        self.base = cur.to_vec();
    }

    /// Call once per UI tick with the current parameters. Returns true when an entry was committed.
    pub fn tick(&mut self, cur: &[f32]) -> bool {
        if cur != self.last.as_slice() { self.last = cur.to_vec(); self.stable = 0; return false; }
        if self.stable < SETTLE { self.stable += 1; }
        if self.stable == SETTLE && self.base != cur { self.commit(cur); return true; }
        false
    }

    /// Returns the full parameter vector to load for one undo step (any uncommitted edit is committed first, so it is the
    /// step that gets undone). The caller loads it and then calls `rebase` with what the store really holds.
    pub fn undo(&mut self, cur: &[f32]) -> Option<Vec<f32>> {
        self.commit(cur);
        let e = self.undo.pop()?;
        let mut v = cur.to_vec();
        for &(i, old, _) in &e { v[i] = old; }
        self.redo.push(e);
        Some(v)
    }

    pub fn redo(&mut self, cur: &[f32]) -> Option<Vec<f32>> {
        self.commit(cur); // (clears redo if there was a pending edit, which is the correct semantics)
        let e = self.redo.pop()?;
        let mut v = cur.to_vec();
        for &(i, _, new) in &e { v[i] = new; }
        self.undo.push(e);
        Some(v)
    }

    /// After the caller applied an undo/redo: the store may have refused some values (e.g. a frozen BPM), so adopt the
    /// real state as the new baseline.
    pub fn rebase(&mut self, actual: &[f32]) { self.base = actual.to_vec(); self.last = actual.to_vec(); self.stable = 0; }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settle(h: &mut History, v: &[f32]) { for _ in 0..=SETTLE { h.tick(v); } }

    #[test]
    fn drag_is_one_entry_and_undo_redo_roundtrip() {
        let mut v = vec![0.0f32; 6];
        let mut h = History::new(&v);
        for k in 1..=30 { v[2] = k as f32 * 0.01; h.tick(&v); } // a drag: values change every tick
        settle(&mut h, &v);
        assert_eq!(h.undo.len(), 1, "a whole drag must be a single entry");
        let u = h.undo(&v).unwrap();
        assert_eq!(u[2], 0.0);
        h.rebase(&u);
        assert!(h.can_redo() && !h.can_undo());
        let r = h.redo(&u).unwrap();
        assert!((r[2] - 0.30).abs() < 1e-6);
    }

    #[test]
    fn preset_load_is_one_step_and_new_edit_clears_redo() {
        let mut v = vec![0.0f32; 8];
        let mut h = History::new(&v);
        v.iter_mut().enumerate().for_each(|(i, x)| *x = i as f32 + 1.0); // many params change at once
        settle(&mut h, &v);
        assert_eq!(h.undo.len(), 1);
        let u = h.undo(&v).unwrap();
        assert!(u.iter().all(|x| *x == 0.0), "one undo restores the whole preset change");
        h.rebase(&u);
        let mut w = u.clone(); w[3] = 9.0; settle(&mut h, &w);
        assert!(!h.can_redo(), "new edit invalidates redo");
    }

    #[test]
    fn undo_flushes_a_pending_edit_first() {
        let mut v = vec![0.0f32; 4];
        let mut h = History::new(&v);
        v[0] = 1.0; settle(&mut h, &v);          // committed edit 1
        v[1] = 5.0; h.tick(&v);                   // edit 2 not settled yet
        let u = h.undo(&v).unwrap();
        assert_eq!((u[0], u[1]), (1.0, 0.0), "undo must revert the latest (pending) edit, not an older one");
    }

    #[test]
    fn capped_and_empty_are_safe() {
        let mut v = vec![0.0f32; 2];
        let mut h = History::new(&v);
        assert!(h.undo(&v).is_none() && h.redo(&v).is_none());
        for k in 0..(MAX_ENTRIES + 50) { v[0] = (k + 1) as f32; settle(&mut h, &v); }
        assert_eq!(h.undo.len(), MAX_ENTRIES);
    }

    #[test]
    fn rebase_adopts_what_the_store_really_holds() {
        let mut v = vec![0.0f32; 3];
        let mut h = History::new(&v);
        v[0] = 7.0; settle(&mut h, &v);
        let u = h.undo(&v).unwrap();
        let mut actual = u.clone(); actual[0] = 7.0; // the store refused the change (e.g. locked BPM)
        h.rebase(&actual);
        for _ in 0..20 { assert!(!h.tick(&actual), "no phantom entry after a refused undo"); }
    }
}
