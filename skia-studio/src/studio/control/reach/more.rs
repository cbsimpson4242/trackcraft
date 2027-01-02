// SPDX-License-Identifier: GPL-3.0-or-later
//! The song beyond strips and slots: notes as steps, markers, automation
//! curves, clips of the arrangement, modulators, user knobs and the message on
//! the screen. All of it goes the way that the pointer goes, so there is one
//! step to undo for each change.
use super::{
    places::{Mover as M, Song as G, Steps as P, User as U},
    *,
};
use crate::studio::midi::sheet::steps::{Shown, Step as Cell};
use audio::modulation::{Home, Kind as Moves};
use session::{key, sequence::PPQ};

/// The window on the notes of the open clip.
pub(super) struct Grid {
    size: f64,
    first: usize,
    key: u8,
    scale: bool,
    extent: (usize, usize),
    /// The notes for one version of the project, and what is open.
    seen: Option<((u64, usize, midi::sheet::Look), Option<Shown>)>,
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            size: 0.25,
            first: 0,
            key: 36,
            scale: false,
            extent: (BANK, BANK),
            seen: None,
        }
    }
}
impl Grid {
    /// What somebody set stays for the next project.
    pub(super) fn moved_on(&mut self) {
        (self.first, self.seen) = (0, None);
    }
    fn ticks(&self) -> f64 {
        (self.size * PPQ as f64).max(1.)
    }
}

/// Whose modulators are meant.
type Seat = ((Owner, session::rig::Way), Home);
type Lane = (Owner, Param);

impl Reach<'_> {
    /// Whatever is only there while nobody plays or records says so itself.
    fn ok<T>(&mut self, done: Result<T>) {
        self.say(done.map(drop));
    }

    // ---------------------------------------------------------------- steps

    fn shown(&mut self) -> Option<&Shown> {
        let of = (self.a.now.id, self.a.now.track, self.a.sheet_look());
        if self.c.steps.seen.as_ref().is_none_or(|s| s.0 != of) {
            let shown = self.a.steps_shown();
            self.c.steps.seen = Some((of, shown));
        }
        self.c.steps.seen.as_ref()?.1.as_ref()
    }
    /// The key of a row, counted from below.
    fn row_key(&self, row: usize) -> Option<u8> {
        let base = self.c.steps.key;
        let scale = self.a.now.session.tonal.at(self.a.cursor);
        let k = match scale.filter(|_| self.c.steps.scale) {
            Some(k) => {
                let same = |x: &u8| key::in_scale(*x as i32, k.root as i16, k.scale as i16);
                return (base..128).filter(same).nth(row);
            }
            None => base as usize + row,
        };
        (k < 128).then_some(k as u8)
    }
    /// The step under a cell of the window, and the last tick of the clip.
    fn step_at(&mut self, at: &[Index]) -> Told<Option<(Cell, u32)>> {
        let (column, row) = (Self::nth(at, 0)?, Self::nth(at, 1)?);
        let (w, h) = self.c.steps.extent;
        let size = self.c.steps.ticks();
        let n = (self.c.steps.first + column) as f64;
        let Some(key) = self.row_key(row).filter(|_| column < w && row < h) else {
            return Ok(None);
        };
        let Some(shown) = self.shown() else {
            return Ok(None);
        };
        let tick = |n: f64| shown.from + (n * size).round() as u32;
        let end = shown.from + shown.ticks;
        let (from, to) = (tick(n), tick(n + 1.));
        Ok((from < end).then_some((
            Cell {
                from,
                to: to.min(end),
                key,
            },
            end,
        )))
    }
    fn read_steps(&mut self, what: P, at: &[Index]) -> Told<Value> {
        Ok(match what {
            P::Ready => self.shown().is_some().into(),
            P::Clip => match (self.a.sheet_track(), self.a.sheet_place()) {
                (Some(t), Some(p)) => match (p, t.lane.at_place(p)) {
                    (session::takes::Place::Slot(j), _) => {
                        self.a.slot_name(self.a.now.track, j).into()
                    }
                    (_, Some(c)) => c.name().into(),
                    _ => Value::None,
                },
                _ => Value::None,
            },
            P::Count => {
                let size = self.c.steps.ticks();
                let ticks = self.shown().map_or(0, |s| s.ticks);
                ((ticks as f64 / size - 1e-6).ceil().max(0.) as usize).into()
            }
            P::Size => self.c.steps.size.into(),
            P::First => (self.c.steps.first + 1).into(),
            P::Key => (self.c.steps.key as usize).into(),
            P::Scale => self.c.steps.scale.into(),
            P::Width => self.c.steps.extent.0.into(),
            P::Height => self.c.steps.extent.1.into(),
            P::Playing => {
                let size = self.c.steps.ticks();
                let from = self.shown().map(|s| s.from as f64);
                let head = self.a.steps_playhead();
                let n = head.zip(from).map(|(at, from)| (at - from + 0.5) / size);
                let n = n.filter(|n| *n >= 0.).map(|n| n as usize);
                let n = n.and_then(|n| n.checked_sub(self.c.steps.first));
                n.filter(|n| *n < self.c.steps.extent.0)
                    .map_or(0, |n| n + 1)
                    .into()
            }
            P::RowKey => {
                let k = self.row_key(Self::nth(at, 0)?);
                k.map_or(Value::None, |k| (k as usize).into())
            }
            P::State | P::On | P::Velocity | P::Length => {
                let size = self.c.steps.ticks();
                let Some((cell, _)) = self.step_at(at)? else {
                    return Ok(match what {
                        P::On => false.into(),
                        _ => Value::None,
                    });
                };
                let notes = self.shown().map_or(&[][..], |s| &s.notes);
                let first = notes.iter().find(|n| cell.begins(n));
                match (what, first) {
                    (P::On, n) => n.is_some().into(),
                    (P::Velocity, Some(n)) => (f64::from(n.velocity) / 127.).into(),
                    (P::Length, Some(n)) => (f64::from(n.len) / size).into(),
                    (P::State, Some(_)) => "start".into(),
                    (P::State, _) if notes.iter().any(|n| cell.holds(n)) => "held".into(),
                    (P::State, _) => "empty".into(),
                    _ => Value::None,
                }
            }
            _ => Value::None,
        })
    }
    /// The last step that the window can begin with.
    fn steps_go(&mut self, first: i64) {
        let size = self.c.steps.ticks();
        let ticks = self.shown().map_or(0, |s| s.ticks);
        let count = (ticks as f64 / size).ceil() as i64;
        let last = (count - self.c.steps.extent.0 as i64).max(0);
        self.c.steps.first = first.clamp(0, last) as usize;
    }
    fn write_steps(&mut self, what: P, at: &[Index], n: f64, v: &Value) -> Told<()> {
        let whole = n.round() as usize;
        match what {
            P::Size => {
                self.c.steps.size = n;
                self.steps_go(0);
            }
            P::First => self.steps_go(whole as i64 - 1),
            P::Key => self.c.steps.key = whole.min(127) as u8,
            P::Scale => self.c.steps.scale = v.yes(),
            P::Width => {
                self.c.steps.extent.0 = whole;
                self.steps_go(self.c.steps.first as i64);
            }
            P::Height => self.c.steps.extent.1 = whole,
            _ => {
                let hard = match v {
                    // A pad or a switch that has nothing more to say.
                    Value::Bool(true) => 0.8,
                    v => number(v)?.clamp(0., 1.),
                };
                if what == P::Press && hard == 0. {
                    return Ok(());
                }
                let Some((cell, end)) = self.step_at(at)? else {
                    return Ok(());
                };
                let notes = self.shown().map_or(&[][..], |s| &s.notes);
                let there = notes.iter().any(|n| cell.begins(n));
                let done = match (what, there) {
                    (P::Length, true) => {
                        let ticks = (n * self.c.steps.ticks()).round() as u32;
                        self.a.step_last(cell, ticks, end)
                    }
                    (P::On, true) if hard > 0. => Ok(()),
                    (P::Press | P::On, true) => self.a.step_clear(cell),
                    (P::Velocity, true) if hard == 0. => self.a.step_clear(cell),
                    (P::On, false) if hard > 0. => self.a.step_put(cell, 0.8),
                    (P::Velocity | P::Press, _) if hard > 0. => self.a.step_put(cell, hard),
                    _ => Ok(()),
                };
                self.say(done);
            }
        }
        Ok(())
    }
    fn steps_clear(&mut self) {
        let size = self.c.steps.ticks();
        let (w, h) = self.c.steps.extent;
        let first = self.c.steps.first as f64;
        let keys: Vec<u8> = (0..h).filter_map(|r| self.row_key(r)).collect();
        let Some(shown) = self.shown() else { return };
        let tick = |n: f64| shown.from + (n * size).round() as u32;
        let range = tick(first)..tick(first + w as f64).min(shown.from + shown.ticks);
        let done = self.a.steps_change("Clear steps", |notes| {
            notes.retain(|n| !(range.contains(&n.tick) && keys.contains(&n.key)));
        });
        self.say(done);
    }

    // ----------------------------------------------------------------- song

    fn write_key(&mut self, root: Option<u8>, scale: Option<&str>) -> Told<()> {
        let now = self.a.key_here();
        let scale = match scale.map(str::trim) {
            Some("") => {
                let done = now.map_or(Ok(()), |_| self.a.key_put(None));
                self.say(done);
                return Ok(());
            }
            Some(name) => {
                let same = |s: &key::Scale| {
                    s.name.eq_ignore_ascii_case(name) || s.short.eq_ignore_ascii_case(name)
                };
                let i = key::SCALES.iter().position(same);
                Some(i.ok_or_else(|| told!("There is no scale called {name}", name = own(name)))? as u8)
            }
            None => None,
        };
        let mut k = now.unwrap_or_else(|| key::Key::new(0, 0));
        (k.root, k.scale) = (root.unwrap_or(k.root), scale.unwrap_or(k.scale));
        if now != Some(k) {
            let done = self.a.key_put(Some(k));
            self.say(done);
        }
        Ok(())
    }
    /// The setting whose automation curve is meant.
    fn curve(&mut self) -> Option<Lane> {
        let address = self.c.curve.clone();
        self.a.setting_at(&address)
    }
    /// A clip of the cursor track, counted in time.
    fn clip_at(&self, at: &[Index]) -> Told<Option<(usize, usize)>> {
        let i = self.c.at(self.a);
        let n = Self::nth(at, 0)?;
        Ok(self.a.clips_in_time(i).get(n).map(|j| (i, *j)))
    }
    fn read_song(&mut self, what: G, at: &[Index]) -> Told<Value> {
        let cues = &self.a.now.session.cues;
        Ok(match what {
            G::Markers => cues.len().into(),
            G::Marker => match cues.partition_point(|f| f.frame <= self.a.cursor) {
                0 => Value::None,
                n => n.into(),
            },
            G::MarkerName | G::MarkerAt => match (cues.get(Self::nth(at, 0)?), what) {
                (Some(f), G::MarkerName) => f.name.as_str().into(),
                (Some(f), _) => self.a.beat_of(f.frame).into(),
                _ => Value::None,
            },
            G::Lane if self.curve().is_none() => Value::None,
            G::Lane => self.c.curve.as_str().into(),
            G::LaneName => {
                let found = self.curve();
                let info = found.and_then(|(o, p)| auto::info(&self.a.now.session, o, &p));
                info.map_or(Value::None, |i| i.label().into())
            }
            G::Points | G::PointAt | G::PointValue | G::PointText => {
                let Some((owner, param)) = self.curve() else {
                    return Ok(match what {
                        G::Points => 0usize.into(),
                        _ => Value::None,
                    });
                };
                let points = self.a.strand_points(owner, &param);
                if what == G::Points {
                    return Ok(points.len().into());
                }
                let Some(p) = points.get(Self::nth(at, 0)?) else {
                    return Ok(Value::None);
                };
                match what {
                    G::PointAt => self.a.beat_of(p.at).into(),
                    G::PointValue => p.value.into(),
                    _ => self.a.strand_value(owner, &param, p.value).into(),
                }
            }
            G::Clips => self.a.clips_in_time(self.c.at(self.a)).len().into(),
            G::ClipName | G::ClipStart | G::ClipLength | G::ClipChosen => {
                let Some((i, j)) = self.clip_at(at)? else {
                    return Ok(Value::None);
                };
                let c = &self.a.now.session.tracks[i].lane.clips[j];
                let beat = |frame| self.a.beat_of(frame);
                match what {
                    G::ClipName => c.name().into(),
                    G::ClipStart => beat(c.start).into(),
                    G::ClipLength => (beat(c.end()) - beat(c.start)).into(),
                    _ => self.a.picked().contains(&(i, j)).into(),
                }
            }
            _ => Value::None,
        })
    }
    fn write_song(&mut self, what: G, at: &[Index], n: f64, v: &Value) -> Told<()> {
        match what {
            G::MarkerName => {
                let name: String = v.show().trim().chars().take(80).collect();
                let found = self.a.now.session.cues.get(Self::nth(at, 0)?);
                if let Some(f) = found.filter(|f| f.name != name).map(|f| f.frame) {
                    let done = self.a.flag_name(f, &name);
                    self.say(done);
                }
            }
            G::Lane => {
                let address = v.show();
                if !address.is_empty() && self.a.setting_at(&address).is_none() {
                    return Err(told!("There is no setting at {address}", address));
                }
                self.c.curve = address;
            }
            G::PointAt | G::PointValue => {
                let i = Self::nth(at, 0)?;
                let Some(lane) = self.curve() else {
                    return Ok(());
                };
                let done = match what {
                    G::PointAt => {
                        let to = self.beat_frame(n);
                        self.a.point_move(&lane, i, Some(to), None)
                    }
                    _ => self.a.point_move(&lane, i, None, Some(n as f32)),
                };
                self.say(done);
            }
            _ => {}
        }
        Ok(())
    }
    /// A beat of the song, also behind its end.
    fn beat_frame(&self, beat: f64) -> u64 {
        let map = self.a.now.session.sections();
        tempo::frame(&map, beat.max(0.)).min(session::MAX_FRAMES)
    }
    fn do_song(&mut self, what: G, at: &[Index], args: &[Value]) -> Told<()> {
        let arg = |i: usize| args.get(i).map(number).transpose();
        match what {
            G::MarkerAdd => {
                let name = args.first().map_or(String::new(), Value::show);
                let done = self.a.flag_put(name.trim());
                self.say(done);
            }
            G::MarkerJump => {
                let f = self.a.now.session.cues.get(Self::nth(at, 0)?).cloned();
                if let Some(f) = f {
                    let done = match self.a.capturing() || self.a.live.running {
                        true => Err(anyhow!(commands::TAKING)),
                        false => self.a.flag_go(&f),
                    };
                    self.say(done);
                }
            }
            G::PointAdd | G::PointRemove => {
                let Some(lane) = self.curve() else {
                    return Err(crate::lang::say("Choose a setting first, with automation.setting").into());
                };
                let done = match what {
                    G::PointAdd => {
                        let beat = arg(0)?.ok_or("A position is missing")?;
                        let value = arg(1)?.ok_or("A value is missing")?;
                        let frame = self.beat_frame(beat);
                        self.a.point_add(&lane, frame, value.clamp(0., 1.) as f32)
                    }
                    _ => self.a.point_remove(&lane, Self::nth(at, 0)?),
                };
                self.say(done);
            }
            _ => {
                let Some(clip) = self.clip_at(at)? else {
                    return Ok(());
                };
                let by = arg(0)?;
                let done = match (what, by) {
                    (G::ClipSelect, _) => {
                        // A cursor of its own comes along with nobody.
                        self.a.clip_select(clip)
                    }
                    (G::ClipMove, Some(by)) => self.a.clip_carry(clip, by.clamp(-1e6, 1e6)),
                    (G::ClipSplit, Some(at)) => self.a.clip_split(clip, at),
                    (G::ClipDuplicate, _) => self.a.clip_repeat(clip),
                    (G::ClipDelete, _) => self.a.clip_delete(clip),
                    _ => return Err(crate::lang::say("A number of beats is missing").into()),
                };
                self.say(done);
            }
        }
        Ok(())
    }

    // ----------------------------------------------------------- modulators

    fn seat_of_movers(&self) -> Option<Seat> {
        use remote::Place as D;
        let (way, place) = self.device()?.2.split();
        let home = match place {
            D::Instrument => Home::Instrument,
            D::Plugin => Home::Plugin,
            D::Notes(id) => Home::Notes(id),
            D::Player(i) => Home::Player(i),
            D::Patch => Home::Patch,
            D::Module(id) => Home::Module(id),
            D::Insert(id) => Home::Insert(id),
            D::Container => Home::Rig,
            D::Modulators => Home::Track,
            D::External | D::Project | D::Within(..) => return None,
        };
        Some(((Owner::Track(self.c.at(self.a)), way), home))
    }
    /// The seat, and the identity of the modulator of a path.
    fn mover(&self, at: &[Index]) -> Told<Option<(Seat, u16)>> {
        let n = Self::nth(at, 0)?;
        let seat = self.seat_of_movers();
        Ok(seat.and_then(|s| Some((s, self.a.movers(s.0, s.1).get(n)?.0.id))))
    }
    /// What it moves with the assignment of a path, by its identity.
    fn mover_goal(&self, at: &[Index]) -> Told<Option<(Seat, u16, u16)>> {
        let n = Self::nth(at, 1)?;
        let found = self.mover(at)?;
        Ok(found.and_then(|(seat, id)| {
            let all = self.a.movers(seat.0, seat.1);
            let m = all.iter().find(|m| m.0.id == id)?;
            Some((seat, id, m.0.routes.get(n)?.id))
        }))
    }
    fn read_mover(&mut self, what: M, at: &[Index]) -> Told<Value> {
        let Some(seat) = self.seat_of_movers() else {
            return Ok(match what {
                M::Count => 0usize.into(),
                _ => Value::None,
            });
        };
        let all = self.a.movers(seat.0, seat.1);
        if what == M::Count {
            return Ok(all.len().into());
        }
        let Some((m, title)) = all.get(Self::nth(at, 0)?) else {
            return Ok(Value::None);
        };
        Ok(match what {
            M::Name => title.as_str().into(),
            M::Kind => m.kind.name().into(),
            M::On => m.on.into(),
            M::Goals => m.routes.len().into(),
            M::GoalName => match m.routes.get(Self::nth(at, 1)?) {
                Some(r) => {
                    let ((owner, way), _) = seat;
                    let to = r.to.clone().under(way);
                    let info = auto::info(&self.a.now.session, owner, &to);
                    info.map_or(r.label.clone(), |i| i.label()).into()
                }
                None => Value::None,
            },
            _ => Value::None,
        })
    }
    fn do_mover(&mut self, what: M, at: &[Index], args: &[Value]) -> Told<()> {
        if what == M::Add {
            let name = args.first().map_or(String::new(), Value::show);
            let mut all = Moves::ALL.iter();
            let kind = all.find(|k| k.name().eq_ignore_ascii_case(name.trim()));
            let Some(kind) = kind else {
                return Err(told!("There is no modulator called {name}", name));
            };
            let done = match self.seat_of_movers() {
                Some((whose, home)) => self.a.mover_add(whose, home, *kind),
                None => Err(anyhow!("This device takes no modulators")),
            };
            self.ok(done);
            return Ok(());
        }
        if what == M::Release {
            if let Some(((whose, _), id, route)) = self.mover_goal(at)? {
                let done = self.a.mover_release(whose, id, route);
                self.say(done);
            }
            return Ok(());
        }
        let Some(((whose, _), id)) = self.mover(at)? else {
            return Ok(());
        };
        let done = match what {
            M::Remove => self.a.mover_remove(whose, id),
            _ => {
                let name = args.first().map_or(String::new(), Value::show);
                let amount = args.get(1).map_or(Ok(0.5), number)?.clamp(-1., 1.);
                let all = self.a.addresses(whose.0);
                let Some(found) = all.iter().find(|x| x.0 == name) else {
                    return Err(told!("There is no setting at {name}", name));
                };
                self.a.mover_assign(whose, id, &found.1, amount as f32)
            }
        };
        self.say(done);
        Ok(())
    }

    // ------------------------------------------------- what they all come by

    /// The setting behind one of these places.
    pub(super) fn knob_more(&mut self, spot: Spot, at: &[Index]) -> Told<Option<Knob>> {
        Ok(match spot {
            Spot::Mover(_) => self.mover_goal(at)?.map(|(((owner, way), _), id, route)| {
                let param = Param::Route {
                    modulator: id,
                    route,
                };
                Knob::Param(owner, param.under(way))
            }),
            Spot::User(_) => Some(Knob::User(Self::nth(at, 0)?)).filter(|k| match k {
                Knob::User(n) => *n < user::COUNT,
                _ => false,
            }),
            _ => None,
        })
    }
    pub(super) fn read_more(&mut self, spot: Spot, at: &[Index]) -> Option<Told<Value>> {
        Some(match spot {
            Spot::Remote(what) => Ok(self.read_remote(what)),
            Spot::Steps(what) => self.read_steps(what, at),
            Spot::Song(what) => self.read_song(what, at),
            Spot::Mover(what) => self.read_mover(what, at),
            Spot::Layers => Ok(self.layers().len().into()),
            Spot::Layer(what) => self.read_layer(what, at),
            Spot::User(U::Message) => Ok(self.a.notice().unwrap_or("").into()),
            Spot::User(what) => Self::nth(at, 0).map(|n| match what {
                _ if n >= user::COUNT => Value::None,
                U::Name => self.a.user_name(n).into(),
                _ => self.a.user_text(n).into(),
            }),
            _ => return None,
        })
    }
    /// A value for one of these places, and what it is as a number.
    pub(super) fn write_more(
        &mut self,
        spot: Spot,
        at: &[Index],
        n: f64,
        v: &Value,
    ) -> Option<Told<()>> {
        Some(match spot {
            Spot::Steps(what) => self.write_steps(what, at, n, v),
            Spot::Song(what) => self.write_song(what, at, n, v),
            Spot::Mover(_) => self.mover(at).map(|found| {
                let Some(((whose, home), id)) = found else {
                    return;
                };
                let all = self.a.movers(whose, home);
                let now = all.iter().find(|m| m.0.id == id).map(|m| m.0.on);
                self.flip(now == Some(true), v.yes(), |a| {
                    a.mover_turn(whose, id, v.yes())
                });
            }),
            Spot::Layer(what) => self.write_layer(what, at, v),
            Spot::User(U::Message) => {
                self.a.control.notice.show(&v.show(), Instant::now());
                Ok(())
            }
            Spot::User(what) => Self::nth(at, 0).map(|n| {
                if n < user::COUNT {
                    match what {
                        U::Name => self.a.user_call(n, &v.show()),
                        _ => self.a.user_write(n, &v.show()),
                    }
                }
            }),
            Spot::Root => self.write_key(Some(n.round() as u8), None),
            Spot::Scale => self.write_key(None, Some(&v.show())),
            _ => return None,
        })
    }
    pub(super) fn do_more(
        &mut self,
        spot: Spot,
        at: &[Index],
        args: &[Value],
        way: i64,
    ) -> Option<Told<()>> {
        Some(match spot {
            Spot::Remote(what) => {
                self.do_remote(what, way, args);
                Ok(())
            }
            Spot::Steps(P::Clear) => {
                self.steps_clear();
                Ok(())
            }
            Spot::Steps(_) => {
                let arg = |i: usize| args.get(i).map_or(Ok(0.), number);
                arg(0).and_then(|x| Ok((x, arg(1)?))).map(|(x, y)| {
                    let by = |v: f64| v.round().clamp(-1e6, 1e6) as i64;
                    self.steps_go(self.c.steps.first as i64 + by(x));
                    let key = self.c.steps.key as i64 + by(y);
                    self.c.steps.key = key.clamp(0, 127) as u8;
                })
            }
            Spot::Song(what) => self.do_song(what, at, args),
            Spot::Mover(what) => self.do_mover(what, at, args),
            _ => return None,
        })
    }
    /// How far the next number in the path of one of these places goes.
    pub(super) fn count_more(&self, spot: Spot, at: &[Index]) -> Option<usize> {
        Some(match (spot, at.len()) {
            (Spot::Steps(P::RowKey), _) => self.c.steps.extent.1,
            (Spot::Steps(_), 0) => self.c.steps.extent.0,
            (Spot::Steps(_), _) => self.c.steps.extent.1,
            (Spot::Song(G::MarkerName | G::MarkerAt | G::MarkerJump), _) => {
                self.a.now.session.cues.len()
            }
            (Spot::Song(G::PointAt | G::PointValue | G::PointText | G::PointRemove), _) => {
                self.points_now()
            }
            (Spot::Song(_), _) => self.a.clips_in_time(self.c.at(self.a)).len(),
            (Spot::Mover(_), 0) => {
                let seat = self.seat_of_movers();
                seat.map_or(0, |s| self.a.movers(s.0, s.1).len())
            }
            (Spot::Mover(_), _) => {
                let found = self.mover(at).ok().flatten();
                let all = found.and_then(|((whose, home), id)| {
                    let all = self.a.movers(whose, home);
                    all.iter().find(|m| m.0.id == id).map(|m| m.0.routes.len())
                });
                all.unwrap_or(0)
            }
            (Spot::User(_), _) => user::COUNT,
            _ => return None,
        })
    }
    /// Points of the automation curve, for those who only look.
    fn points_now(&self) -> usize {
        let c = &self.c.curve;
        let found = c.match_indices('/').find_map(|(i, _)| {
            let (owner, _) = self.a.owner_at(&c[..i])?;
            let all = addresses(&self.a.now.session, owner);
            let p = all.into_iter().find(|x| x.0 == c[i + 1..])?.1;
            Some(self.a.strand_points(owner, &p).len())
        });
        found.unwrap_or(0)
    }
}
