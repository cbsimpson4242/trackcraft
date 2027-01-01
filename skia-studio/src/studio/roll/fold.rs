// SPDX-License-Identifier: GPL-3.0-or-later
//! Rows of the piano roll. Usually there is one for each key. Folded, only the
//! rows of the project's key, of notes, or of drum pads are left.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fold {
    #[default]
    Off,
    /// Notes of the key. Other keys stay while they hold notes, so that no
    /// note is ever out of sight.
    Key,
    /// Rows that hold notes.
    Used,
}
impl Fold {
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Off, "All rows"),
        (Self::Key, "Rows in key"),
        (Self::Used, "Rows with notes"),
    ];
}

/// Keys with a row of their own, lowest first, and above them the lanes of
/// drums, which have numbers from `deck::LANES` on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rows {
    keys: [u8; 128],
    count: u8,
    lanes: u8,
}
impl Default for Rows {
    fn default() -> Self {
        Self {
            keys: std::array::from_fn(|i| i as u8),
            count: 128,
            lanes: 0,
        }
    }
}
impl Rows {
    /// The rows of some keys, or of all if there are none.
    pub fn of(fits: impl Fn(u8) -> bool) -> Self {
        let mut out = Self {
            keys: [0; 128],
            count: 0,
            lanes: 0,
        };
        for key in (0..128).filter(|k| fits(*k)) {
            out.keys[usize::from(out.count)] = key;
            out.count += 1;
        }
        if out.count == 0 {
            return Self::default();
        }
        out
    }
    /// So many lanes on top of the keys, or lanes alone.
    pub fn with_lanes(mut self, lanes: usize, alone: bool) -> Self {
        self.lanes = lanes as u8;
        if alone && lanes > 0 {
            self.count = 0;
        }
        self
    }
    /// All rows, with the lanes.
    pub fn count(&self) -> i32 {
        i32::from(self.count) + i32::from(self.lanes)
    }
    pub fn all(&self) -> &[u8] {
        &self.keys[..usize::from(self.count)]
    }
    /// Whether there is something at this number that notes can lie on.
    pub fn holds(&self, key: i32) -> bool {
        (0..128 + i32::from(self.lanes)).contains(&key)
    }
    /// The closest of those numbers.
    pub fn within(&self, key: i32) -> u8 {
        key.clamp(0, 127 + i32::from(self.lanes)) as u8
    }
    /// The row of a key, or the one above the place where it is left out. Keys
    /// outside the range go on as if every one had a row.
    pub fn row(&self, key: i32) -> i32 {
        match key {
            ..0 => key,
            0..128 => self.all().partition_point(|k| i32::from(*k) < key) as i32,
            _ => i32::from(self.count) + key - 128,
        }
    }
    pub fn key(&self, row: i32) -> i32 {
        match usize::try_from(row) {
            Err(_) => row,
            Ok(i) => match self.all().get(i) {
                Some(k) => (*k).into(),
                None => 128 + row - i32::from(self.count),
            },
        }
    }
    pub fn has(&self, key: u8) -> bool {
        match key.checked_sub(super::deck::LANES) {
            Some(lane) => lane < self.lanes,
            None => self.all().binary_search(&key).is_ok(),
        }
    }
    /// So many rows up or down from a key, inside the range.
    pub fn walk(&self, key: u8, by: i32) -> u8 {
        let here = self.row(key.into());
        // Below a row that is left out lies the one before.
        let here = here - i32::from(by > 0 && !self.has(key));
        let last = self.count() - 1;
        self.key((here + by).clamp(0, last)) as u8
    }
    /// The closest key that has a row.
    pub fn near(&self, key: u8) -> u8 {
        let at = self.row(key.into());
        let beside = [at, at - 1].map(|r| self.key(r.clamp(0, self.count() - 1)) as u8);
        let far = |k: &u8| k.abs_diff(key);
        beside.into_iter().min_by_key(far).unwrap_or(key)
    }
}

impl Roll {
    /// The key of the project where a note of the sequence is heard.
    pub fn key_at(&self, tick: u32) -> Option<ProjectKey> {
        tools::key_among(&self.tools.keys, tick)
    }
    /// The key that names the rows at the left edge.
    pub fn key_in_view(&self) -> Option<ProjectKey> {
        self.key_at(self.start.max(0.) as u32)
    }
    /// Whether drums are shown as pads.
    pub fn drumming(&self) -> bool {
        self.tools.drums && !self.tools.pads.is_empty() && self.deck.lanes.is_empty()
    }
    /// Whether up and down go by notes of the key.
    pub fn stepping(&self) -> bool {
        !self.drumming() && (self.tools.in_key || self.tools.fold == Fold::Key)
    }
    /// The key that holds a new or moved note at a tick, if one does.
    pub(super) fn guide(&self, tick: u32) -> Option<ProjectKey> {
        self.key_at(tick).filter(|_| self.stepping())
    }
    /// Work out the rows again. The middle of the view stays on its key.
    pub fn refold(&mut self) {
        // Notes of locked clips are only seen, and keep their rows, too.
        let locked = |t: usize| self.deck.cards.iter().any(|c| c.track == t && !c.open);
        let used = |key: u8| {
            let seen = |g: &tools::Ghost| g.key == key && locked(g.track);
            self.notes.iter().any(|n| n.key == key) || self.around.iter().any(seen)
        };
        let rows = if self.drumming() {
            Rows::of(|k| self.tools.pads.iter().any(|p| p.0 == k) || used(k))
        } else {
            match self.tools.fold {
                Fold::Off => Rows::default(),
                Fold::Used => Rows::of(used),
                Fold::Key => {
                    // Without any key every row belongs.
                    let free = self.tools.keys.is_empty();
                    let inside = |k: u8| {
                        let keys = &mut self.tools.keys.iter();
                        free || keys.any(|m| m.1.is_none_or(|m| m.has(k.into())))
                    };
                    Rows::of(|k| inside(k) || used(k))
                }
            }
        };
        let rows = rows.with_lanes(self.deck.lanes.len(), self.deck.drums);
        if rows == self.rows {
            return;
        }
        // The view may end above the last row.
        let row = (self.middle.floor() as i32).clamp(0, self.rows.count() - 1);
        let key = self.rows.key(row).clamp(0, 255);
        self.rows = rows;
        self.middle = rows.row(key) as f32 + 0.5;
        self.cursor.1 = rows.near(self.cursor.1);
    }
}
