// SPDX-License-Identifier: GPL-3.0-or-later
//! The pages that the eight knobs go through: of the device, for its kind, of
//! the track and of the project.
use super::{
    places::Remote as R,
    remote::{Level, Seat},
    *,
};

/// The page of the knobs, which is asked for many times in a row.
pub(super) struct Sight {
    of: (u64, u64, Seat),
    level: Level,
    page: Option<(Page, usize, usize)>,
}

impl Reach<'_> {
    pub(super) fn seat(&self) -> Seat {
        match self.c.own {
            true => Seat::own(self.c.track, self.c.focus),
            false => self.a.seat(),
        }
    }
    fn sight(&mut self) -> &Sight {
        let seat = self.seat();
        let of = (self.a.now.id, self.a.control.kinds_at, seat);
        if self.c.sight.as_ref().is_none_or(|s| s.of != of) {
            self.c.sight = Some(Sight {
                level: self.a.seat_level(&seat),
                page: self.a.seat_page(&seat),
                of,
            });
        }
        self.c.sight.as_ref().expect("made just now")
    }
    fn slot(&mut self, n: usize) -> Option<session::control::Slot> {
        let page = &self.sight().page.as_ref()?.0;
        page.slots.get(n)?.clone()
    }
    pub(super) fn remote_knob(&mut self, n: usize) -> Option<Knob> {
        let slot = self.slot(n)?;
        let level = self.sight().level;
        let owner = self.a.seat_owner(&self.seat(), level, &slot)?;
        Some(Knob::Param(owner, slot.param))
    }
    /// The name that the page gives a knob, if it gives it one.
    pub(super) fn remote_named(&mut self, n: usize) -> Option<String> {
        self.slot(n).map(|s| s.name).filter(|n| !n.is_empty())
    }
    pub(super) fn read_remote(&mut self, what: R) -> Value {
        let seat = self.seat();
        if let R::Clip | R::ClipTurn(_) = what {
            let session::control::Strip::Track(i) = self.a.seat_strip(&seat) else {
                return Value::None;
            };
            return match what {
                R::ClipTurn(what) => self.column_turn(i, what),
                _ => self.column_clip(i),
            };
        }
        let s = self.sight();
        let level = s.level;
        match what {
            R::Level => (level as usize + 1).into(),
            R::LevelName => level.name().into(),
            R::Owner => self.a.seat_title(&seat, level).into(),
            R::Pages => s.page.as_ref().map_or(0, |p| p.2).into(),
            R::Page => s.page.as_ref().map_or(Value::None, |p| (p.1 + 1).into()),
            R::Name => match &s.page {
                Some(p) => p.0.name.as_str().into(),
                None => Value::None,
            },
            R::Tags => match &s.page {
                Some(p) => p.0.tags.join(", ").into(),
                None => Value::None,
            },
            _ => Value::None,
        }
    }
    pub(super) fn write_remote(&mut self, what: R, to: usize) {
        let mut f = self.seat().focus;
        match what {
            R::Level => f.level = Level::ALL[to.min(Level::ALL.len() - 1)],
            _ => {
                let s = self.sight();
                let last = s.page.as_ref().map_or(0, |p| p.2.saturating_sub(1));
                let level = s.level;
                f.turn(level, to.min(last));
            }
        }
        self.c.look(self.a, f);
    }
    pub(super) fn do_remote(&mut self, what: R, way: i64, args: &[Value]) {
        let seat = self.seat();
        let tag = || args.first().map_or(String::new(), Value::show);
        let a = &*self.a;
        let to = match what {
            R::Turn => a.seat_turn(&seat, way as i32),
            R::Step => a.seat_step(&seat, way as i32),
            R::Find => a.seat_tagged(&seat, &tag(), None),
            R::FindOf(false) => a.seat_tagged(&seat, &tag(), Some(Level::Device)),
            R::FindOf(true) => a.seat_tagged(&seat, &tag(), Some(Level::Strip)),
            _ => return,
        };
        match to {
            Ok(f) => self.c.look(self.a, f),
            Err(e) => self.a.status = said!("{e:#}", e),
        }
    }
}
