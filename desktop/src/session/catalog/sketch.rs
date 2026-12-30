// SPDX-License-Identifier: GPL-3.0-or-later
//! A small picture of a project: its rows with their colours, and where their
//! clips lie.
use super::*;

/// Rows and clips that are kept. A picture has no room for more.
const ROWS: usize = 24;
const CLIPS: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Folder,
    Notes,
    Audio,
    Bus,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub sort: Sort,
    pub name: String,
    /// Folders around it.
    pub depth: u8,
    /// Its chosen colour and its place, as the arrangement takes them.
    pub color: (u8, usize),
    /// Where clips begin and end, as shares of the whole length.
    pub clips: Vec<(f32, f32)>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch {
    pub glance: Glance,
    pub lines: Vec<Line>,
    pub folders: usize,
    pub buses: usize,
}
impl Sketch {
    pub(super) fn of(m: &Manifest) -> Self {
        let glance = Glance::of(m);
        let whole = glance.frames.max(1) as f32;
        let parent = |id: u16| {
            m.folders
                .iter()
                .find(|f| f.id == id)
                .map_or(0, |f| f.parent)
        };
        let path = |id: u16| {
            let mut out = vec![];
            let mut at = id;
            // A file may say anything, so a loop has an end.
            while at != 0 && out.len() < folders::MAX_FOLDERS && !out.contains(&at) {
                out.push(at);
                at = parent(at);
            }
            out.reverse();
            out
        };
        let mut lines: Vec<Line> = vec![];
        let mut around: Vec<u16> = vec![];
        let mut enter = |lines: &mut Vec<Line>, all: Vec<u16>| {
            for (depth, id) in all.iter().enumerate() {
                if around.get(depth) == Some(id) {
                    continue;
                }
                let Some(k) = m.folders.iter().position(|f| f.id == *id) else {
                    continue;
                };
                let f = &m.folders[k];
                lines.push(Line {
                    sort: Sort::Folder,
                    name: f.name.clone(),
                    depth: depth.min(255) as u8,
                    color: (f.look.color, k),
                    clips: vec![],
                });
                around.truncate(depth);
                around.push(*id);
            }
            around.truncate(all.len());
        };
        for (i, (l, _)) in m.tracks.iter().enumerate() {
            let empty = |f: &&folders::Folder| {
                f.at == i && m.tracks.iter().all(|t| !path(t.0.folder).contains(&f.id))
            };
            for f in m.folders.iter().filter(empty) {
                enter(&mut lines, path(f.id));
            }
            let all = path(l.folder);
            let depth = all.len().min(255) as u8;
            enter(&mut lines, all);
            let notes = !l.has_appended_audio
                && l.effect_print.is_none()
                && (l.sequence.is_some() || !l.notes.is_empty());
            let shown = l.clips.iter().filter(|c| !c.is_blank()).take(CLIPS);
            let part = |x: u64| (x as f32 / whole).clamp(0., 1.);
            lines.push(Line {
                sort: if notes { Sort::Notes } else { Sort::Audio },
                name: l.name.clone(),
                depth,
                color: (l.look.color, i),
                clips: shown
                    .map(|c| (part(c.start), part(c.start.saturating_add(c.len))))
                    .collect(),
            });
            if lines.len() >= ROWS {
                break;
            }
        }
        for f in m.folders.iter().filter(|f| f.at >= m.tracks.len()) {
            enter(&mut lines, path(f.id));
        }
        let owned = |id: u16| m.folders.iter().any(|f| f.bus == id);
        let buses = m.routing.buses.iter().filter(|b| !owned(b.id));
        for (k, b) in buses.clone().enumerate() {
            lines.push(Line {
                sort: Sort::Bus,
                name: b.name.clone(),
                depth: 0,
                color: (0, k),
                clips: vec![],
            });
        }
        lines.truncate(ROWS);
        Self {
            glance,
            lines,
            folders: m.folders.len(),
            buses: buses.count(),
        }
    }
}
