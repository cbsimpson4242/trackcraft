// SPDX-License-Identifier: GPL-3.0-or-later
//! The launcher as a table: a track, folder or bus in each row, and the scenes
//! in the columns. Its heads start whole scenes and choose tracks.
use super::{
    names::{room, Card, Room},
    tree::Role,
    *,
};
use launch::groups::Row;

impl Studio {
    /// Where a row of the launcher is. The rows are put together once for each
    /// tree.
    fn grid_line(&self, row: Row) -> usize {
        let mut kept = self.access.lines.borrow_mut();
        let all = kept.get_or_insert_with(|| self.grid_rows());
        let from = self.live.top.min(all.len());
        // Those in view are looked at first.
        let near = all[from..].iter().position(|r| *r == row).map(|k| k + from);
        near.or_else(|| all.iter().position(|r| *r == row)).unwrap_or(0)
    }
    fn grid_rooms(&self) -> Vec<Room> {
        vec![self.page_room(), room("grid", Role::Table, "Tracks and scenes")]
    }
    /// A slot, or the head of a row or of a scene, in its place.
    pub(super) fn in_grid(&self, name: String, row: Option<Row>, scene: Option<usize>) -> Card {
        let line = row.map_or(0, |r| self.grid_line(r) + 1);
        let role = match (row, scene) {
            (None, _) => Role::ColumnHead,
            (_, None) => Role::RowHead,
            _ => Role::Cell,
        };
        let mut c = Card::new(role, name, self.grid_rooms());
        let mut kept = self.access.lines.borrow_mut();
        let rows = kept.get_or_insert_with(|| self.grid_rows()).len();
        c.cell = Some([line, scene.map_or(0, |j| j + 1)]);
        c.grid = [rows + 1, self.now.session.scene_count() + 1];
        c
    }
}
