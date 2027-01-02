// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on automation clips. As with curves, every movement works out
//! anew what becomes of the project from what it was at the press.
use super::{
    super::pointer::{Held, How},
    *,
};
use crate::touch::room;

/// Room beside an edge in which the pointer takes hold of it.
const EDGE: f32 = 6.;

/// What is held of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Move,
    /// Leaves a copy at the new place, which can be linked.
    Copy(bool),
    Start,
    End,
    /// The right edge, for more or fewer rounds.
    Loop,
    /// The right edge, for slower or faster.
    Pace,
    /// What is between the edges.
    Slide,
    /// New time, from this frame on.
    New(u64),
    /// The same with the pencil, over others as well.
    Draw(u64),
    /// The eraser: what it touches, or only the time from this frame on.
    Rub(Option<u64>),
}
impl Grip {
    pub fn label(self) -> &'static str {
        match self {
            Self::Move => "Move automation clips",
            Self::Copy(false) => "Copy automation clips",
            Self::Copy(true) => "Link automation clips",
            Self::Start | Self::End => "Trim automation clips",
            Self::Loop => "Repeat automation clips",
            Self::Pace => "Stretch automation clips",
            Self::Slide => "Slide automation in its clip",
            Self::New(_) | Self::Draw(_) => "Make an automation clip",
            Self::Rub(None) => "Erase automation clips",
            Self::Rub(Some(_)) => "Erase part of automation clips",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Move | Self::Copy(_) | Self::Slide => {
                "Drag moves, Ctrl+drag copies, Ctrl+Alt+drag links a copy, Alt+drag slides what is in it"
            }
            Self::Start => "Drag trims the start",
            Self::End | Self::Loop | Self::Pace => {
                "Drag trims the end, Ctrl+drag repeats, Alt+drag makes it slower or faster"
            }
            Self::New(_) | Self::Draw(_) => {
                "Drag over time to make an automation clip. It sounds the same"
            }
            Self::Rub(_) => "Drag over automation clips to erase them, Alt+drag only a part",
        }
    }
}

impl Studio {
    /// The block of a lane under the pointer, and what of it.
    pub(in crate::studio) fn blocks_grip(&self, n: usize, x: f32) -> Option<(u64, Grip)> {
        let p = &self.arrange.strands.seen.get(n)?.place;
        let h = self.now.session.held(p.owner, &p.param)?;
        let mods = self.midi.roll.mods;
        let frame = self.strand_spot(n, x, 0.).0 as u64;
        let slack = room::reach(EDGE / 2.);
        let sides = |i: usize| {
            let b = h.blocks.get(i)?;
            Some((self.strand_x(n, b.at), self.strand_x(n, b.end())))
        };
        let near = |i: usize| {
            let b = h.blocks.get(i)?;
            let (l, r) = sides(i)?;
            if x < l - slack || x > r + slack {
                return None;
            }
            // Of a narrow block, the middle is left to take hold of all of it.
            let edge = room::or(EDGE, room::LEAST).min((r - l) / room::or(4., 3.));
            let grip = match (x - l < edge, r - x < edge) {
                (true, _) => Grip::Start,
                (_, true) if mods.alt => Grip::Pace,
                (_, true) if mods.ctrl => Grip::Loop,
                (_, true) => Grip::End,
                _ if mods.alt && mods.ctrl => Grip::Copy(true),
                _ if mods.ctrl => Grip::Copy(false),
                _ if mods.alt => Grip::Slide,
                _ => Grip::Move,
            };
            Some((b.at, grip))
        };
        let i = h.blocks.partition_point(|b| b.at <= frame);
        let inside = h.over(frame).and_then(near);
        // Where a finger is near to two of them, it means the nearer one.
        let gap = i.checked_sub(1).and_then(sides).zip(sides(i));
        let later = gap.is_some_and(|(a, b)| b.0 - x < x - a.1) && room::on();
        inside
            .or_else(|| near(i).filter(|_| later))
            .or_else(|| i.checked_sub(1).and_then(near))
            .or_else(|| near(i))
    }
    /// What would be taken hold of here, for the drawing and for help.
    pub(in crate::studio::strands) fn blocks_hover(&mut self, n: Option<usize>, x: f32) {
        let mine = n.filter(|n| {
            let seen = self.arrange.strands.seen.get(*n);
            seen.is_some_and(|s| !s.folded && self.blocky(&s.place))
        });
        let over = mine.and_then(|n| self.blocks_grip(n, x).map(|(at, g)| (n, at, g)));
        // Other tools than the pointer take hold of no edge.
        let over = over.filter(|_| self.strand_hand_tool() == Tool::Point);
        self.arrange.strands.blocks.over = over;
    }
    /// A press in a lane that is about blocks.
    pub(in crate::studio::strands) fn blocks_begin(
        &mut self,
        n: usize,
        x: f32,
        y: f32,
    ) -> Result<()> {
        let place = self.strand_place(n as u16)?;
        let mods = self.midi.roll.mods;
        let Some((at, grip)) = self.blocks_grip(n, x) else {
            let at = self.strand_line(self.strand_spot(n, x, y).0);
            self.blocks_pick(vec![]);
            self.strand_hold(How::Block(Grip::New(at)), place, x, y);
            self.status = Grip::New(0).about().into();
            return Ok(());
        };
        self.blocks_tidy();
        let me = at_of(&place, at);
        if grip == Grip::Move && self.wave.twice() {
            self.wave_clicks(1);
            self.blocks_pick(vec![me]);
            return self.strand_key(Key::Block(Deed::Name));
        }
        let mut picked = self.arrange.strands.blocks.picked.clone();
        let had = picked.contains(&me);
        if !had {
            if !mods.shift && !mods.ctrl {
                picked.clear();
            }
            picked.push(me);
        }
        self.blocks_pick(picked);
        self.blocks_say();
        self.strand_hold(How::Block(grip), place, x, y);
        if let Some(h) = &mut self.arrange.strands.held {
            (h.block, h.chosen_block) = (at, had);
        }
        Ok(())
    }
    /// The right button mutes a block, or lets it be heard again.
    pub(in crate::studio::strands) fn blocks_menu(&mut self, n: usize, x: f32) -> Result<()> {
        let place = self.strand_place(n as u16)?;
        let (at, _) = self.blocks_grip(n, x).context(NONE)?;
        self.blocks_pick(vec![at_of(&place, at)]);
        self.strand_key(Key::Block(Deed::Mute))
    }
    /// What the drag comes to at this place of the pointer.
    pub(in crate::studio::strands) fn blocks_drag(&mut self, grip: Grip, x: f32, y: f32) {
        let Some(h) = &self.arrange.strands.held else {
            return;
        };
        if let Grip::Rub(from) = grip {
            return self.blocks_rub(from, x, y);
        }
        let (place, from, block) = (h.at.clone(), h.from, h.block);
        let (base, all) = (h.base.session.clone(), h.picked.clone());
        let seen = &self.arrange.strands.seen;
        let Some(n) = seen.iter().position(|s| s.place == place) else {
            return;
        };
        let (now, began) = (
            self.strand_spot(n, x, y).0,
            self.strand_spot(n, from.0, from.1).0,
        );
        let by = now - began;
        // Several blocks of one lane can go into another one.
        let other = Some(self.strand_aimed(n, y)).filter(|k| *k != n);
        let other = other.map(|k| self.arrange.strands.seen[k].place.clone());
        let other =
            other.filter(|p| !p.cover && p.param != Param::Tempo && lanes_of(&all).len() == 1);
        let end = |s: &Session, p: &At| {
            let h = s.held(p.owner, &p.param)?;
            Some(h.blocks[h.at(p.at)?].end())
        };
        let mine_end = end(&base, &at_of(&place, block)).unwrap_or(block);
        let line = |at: u64| self.strand_line((at as f64 + by).max(0.));
        let to = match grip {
            Grip::End | Grip::Loop | Grip::Pace => line(mine_end),
            Grip::New(_) | Grip::Draw(_) => self.strand_line(now),
            _ => line(block),
        };
        let first = all.iter().map(|p| p.at).min().unwrap_or(0) as i64;
        let dt = (to as i64 - block as i64).max(-first);
        let dend = to as i64 - mine_end as i64;
        let old = std::mem::replace(&mut self.now.session, base);
        let s = &mut self.now.session;
        let done: Result<Vec<At>> = match grip {
            Grip::New(from) | Grip::Draw(from) if from != to => {
                let span = (from.min(to), from.max(to));
                s.make_block(place.owner, &place.param, span)
                    .map(|p| vec![p])
            }
            Grip::New(_) | Grip::Draw(_) => Ok(vec![]),
            Grip::Move | Grip::Copy(_) => {
                let copy = match grip {
                    Grip::Copy(linked) => Some(linked),
                    _ => None,
                };
                if let Some(to) = &other {
                    s.with_shelf(to.owner, |f| {
                        if let Some(i) = f.at(&to.param) {
                            f.rows[i].blocks = true;
                        }
                    });
                }
                s.place_blocks(&all, copy, |p| {
                    let to = later(p, dt);
                    Some(match &other {
                        Some(o) => at_of(o, to.at),
                        None => to,
                    })
                })
            }
            _ => {
                let one = |p: &At| {
                    let to = end(s, p).map_or(0, |e| (e as i64 + dend).max(p.at as i64 + 1) as u64);
                    let start = (p.at as i64 + dt).max(0) as u64;
                    let units = by_units(s, p.at, by);
                    let at = s.edit_blocks(p.owner, &p.param, |h, g| match grip {
                        Grip::Start => h.trim(p.at, Side::Left, start, &g.map),
                        Grip::Pace => h.stretch(p.at, to - p.at, &g.map).map(|_| p.at),
                        Grip::Slide => h.slide(p.at, units).map(|_| p.at),
                        _ => {
                            let i = h.at(p.at).context(NONE)?;
                            if grip == Grip::Loop && h.blocks[i].cycle.is_none() {
                                h.cycle(p.at, &g.map)?;
                            }
                            h.trim(p.at, Side::Right, to, &g.map)
                        }
                    })?;
                    Ok(At { at, ..p.clone() })
                };
                all.iter().map(one).collect()
            }
        };
        match done {
            Ok(picked) => {
                self.arrange.strands.blocks.picked = picked;
                self.blocks_say();
                self.blocks_hear(&old);
            }
            Err(e) => {
                // It stays where it still fitted.
                self.now.session = old;
                self.status = said!("{e:#}", e);
            }
        }
    }
    /// Playback has every curve that is another than in `old`. Those that it
    /// does not know yet have to wait for the end of the drag.
    pub(super) fn blocks_hear(&self, old: &Session) {
        let Some(play) = &self.play else { return };
        for (o, p) in self.now.session.lanes_unlike(old) {
            play.curve(&self.now.session, o, &p);
        }
    }
    pub(in crate::studio::strands) fn blocks_drop(&mut self, h: Held, grip: Grip) -> Result<bool> {
        if h.moved {
            self.blocks_commit(grip.label(), None, h.base)?;
            return Ok(true);
        }
        if let Grip::Draw(at) = grip {
            self.blocks_draw_here(&h.at, at, h.from.0)?;
            return Ok(true);
        }
        // A click with Ctrl on a selected one takes it out of the selection, and
        // a plain one leaves it alone there.
        let me = at_of(&h.at, h.block);
        let ctrl = matches!(grip, Grip::Copy(_) | Grip::Loop);
        if ctrl && h.chosen_block {
            self.arrange.strands.blocks.picked.retain(|p| *p != me);
            self.blocks_say();
        } else if h.chosen_block && !self.midi.roll.mods.shift {
            self.blocks_pick(vec![me]);
            self.blocks_say();
        }
        Ok(true)
    }
    pub(in crate::studio::strands) fn blocks_cancel(&mut self, h: Held) {
        let old = std::mem::replace(&mut self.now, h.base);
        // The eraser has noted what it touched, which was not selected.
        let rubbed = matches!(h.how, How::Block(Grip::Rub(_)));
        self.arrange.strands.blocks.picked = if rubbed { vec![] } else { h.picked };
        self.blocks_hear(&old.session);
        self.arrange_refresh();
    }
}
/// Frames from a place on in parts of a quarter note, to the nearest 64th of
/// a beat.
fn by_units(s: &Session, at: u64, by: f64) -> i64 {
    let map = s.sections();
    let from = tempo::beat(&map, at as f64);
    let to = tempo::beat(&map, (at as f64 + by).max(0.));
    ((to - from) * 64.).round() as i64 * (tempo::QUARTER / 64) as i64
}
