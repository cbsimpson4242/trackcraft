// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn as a picture, as lists: the points of every kind of curve, the
//! cables of a patch and the zones of a sampler. A row of them has the keys, is
//! raised and lowered, and shows where the keys of its page go on from.
use super::{
    model::{Row, Sheet, Way},
    names::room,
    tree::Role,
    *,
};
use crate::{
    audio::{
        automation::{Owner, Param, Point},
        modular::{Cable, Patch},
    },
    studio::{patch::At, strands::{self as lanes, Place}},
};

/// A curve whose points are a list.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Line {
    /// That of the automation page, and that of a lane.
    Page,
    Lane(Owner, Param),
    /// That of notes and events, and that of the audio clip.
    Carried,
    Clip,
}
impl Line {
    fn key(&self) -> String {
        match self {
            Self::Page => "curve points".into(),
            Self::Lane(o, p) => format!("lane points {o:?} {p:?}"),
            Self::Carried => "event curve points".into(),
            Self::Clip => "wave points".into(),
        }
    }
}
/// What is about a point besides its place and value.
fn more(p: &Point, last: bool) -> String {
    let shape = match last {
        true => String::new(),
        false => lang::lower(carried::shape_name(p.shape)),
    };
    let wide = match p.spread() {
        0. => String::new(),
        s => told!("random range {number}", number = say::value(&told!("±{number:.0}%", number = s * 100.))),
    };
    say::list([&*shape, &wide])
}

impl Studio {
    /// The points of a curve with their times and values in words.
    fn tell_points(
        &self,
        s: &mut Sheet,
        parent: usize,
        line: &Line,
        name: String,
        points: &[(u64, String)],
        chosen: &[u64],
    ) {
        let key = line.key();
        let at = match chosen {
            [] => None,
            [t, ..] => points.iter().position(|p| p.0 == *t),
        };
        let all = room(key.clone(), Role::List, name);
        s.list(parent, &all, points.len(), at, |i| {
            let (t, text) = &points[i];
            let way = Way::Point(line.clone(), *t);
            let mut r = Row::new(format!("{key} {i}"), text.clone(), way);
            (r.chosen, r.steps) = (chosen.contains(t), true);
            r
        });
    }
    /// The list that a lane is, in the order of its points.
    pub(super) fn tell_lane_points(&self, s: &mut Sheet, place: &Place) {
        let (owner, param) = (place.owner, &place.param);
        let own = &self.now.session;
        let points = self.strand_points(owner, param);
        let (group, name) = self.strand_name(owner, param);
        let of = points.len();
        let rows = points.iter().enumerate().map(|(i, p)| {
            let value = say::value(&self.strand_value(owner, param, p.value));
            let text = say::list([
                &*told!("Point {number}, {at}", number = i + 1, at = say::frame(own, p.at)),
                &value,
                &more(p, i + 1 == of),
            ]);
            (p.at, text)
        });
        let rows: Vec<_> = rows.collect();
        let name = say::line(&say::list([name.as_str(), &group]));
        let name = told!("Automation curve of {owner}, {name}", owner = self.strand_owner(owner), name);
        let line = Line::Lane(owner, param.clone());
        let chosen = self.arrange.strands.times(owner, param);
        self.tell_points(s, s.frame, &line, name, &rows, chosen);
    }
    /// The curves below the tracks of the arrangement.
    pub(super) fn tell_strands(&self, s: &mut Sheet, hits: &[Hit]) {
        for h in hits {
            use arrange::Part::Strand;
            if let Action::Arrange(Strand(strands::Part::Graph(n))) = h.action {
                if let Some(l) = self.arrange.strands.seen.get(usize::from(n)) {
                    self.tell_lane_points(s, &l.place);
                }
            }
        }
    }
    /// What the page shows as pictures.
    pub(super) fn tell_pictures(&self, s: &mut Sheet) {
        if self.curve_ready() && self.rows_at().is_none() {
            self.tell_curve_points(s);
        }
        if self.wave_ready() && !self.events_shown() {
            self.tell_wave_points(s);
        }
        if self.carried_shown() && !self.carried_choosing() {
            self.tell_carried_points(s);
        }
        if self.patch_ready() {
            self.tell_cables(s);
        }
        self.tell_zones(s);
        self.tell_cuts(s);
        self.tell_bands(s);
    }
    fn tell_curve_points(&self, s: &mut Sheet) {
        let p = self.curve_page();
        if p.name.is_empty() || p.chooser.is_some() {
            return;
        }
        let of = p.points.len();
        let rows = p.points.iter().enumerate().map(|(i, x)| {
            let at = match &p.whole {
                Some(w) => say::place(w.map.spell(x.at)),
                None => say::frame(&self.now.session, x.at),
            };
            let value = say::value(&p.show(x.value));
            let text = told!("Point {number}, {at}", number = i + 1, at);
            (x.at, say::list([&*text, &value, &more(x, i + 1 == of)]))
        });
        let rows: Vec<_> = rows.collect();
        let page = s.rooms(&[self.page_room()]);
        let name = told!("Points of {name}", name = say::line(&p.name));
        self.tell_points(s, page, &Line::Page, name, &rows, &p.selected);
    }
    fn tell_carried_points(&self, s: &mut Sheet) {
        let shown = self.carried();
        let Some(t) = &shown.trace else { return };
        let of = t.points.len();
        let rows = t.points.iter().enumerate().map(|(i, p)| {
            let to = carried::amount_name((p.value * 2. - 1.) * t.amount);
            let at = say::value(&carried::time_name(t, p.at));
            let text = told!("Point {number}, {at}", number = i + 1, at);
            (p.at, say::list([&*text, &say::value(&to), &more(p, i + 1 == of)]))
        });
        let rows: Vec<_> = rows.collect();
        let page = s.rooms(&self.carried_rooms());
        let chosen = &self.carried_desk().chosen;
        self.tell_points(s, page, &Line::Carried, say("Points of this curve").into(), &rows, chosen);
    }
    /// The curve over an audio clip, and the markers that hold its time.
    fn tell_wave_points(&self, s: &mut Sheet) {
        let Some(c) = self.wave_clip() else { return };
        let w = &self.wave;
        let Ok(map) = w.settled(c) else { return };
        let page = s.rooms(&[self.page_room()]);
        let secs = |f: f64| say::value(&told!("{what:.3} s", what = f / RATE as f64));
        let marks = map.markers();
        let all = room("warp markers", Role::List, "Warp markers");
        let at = w.marker.and_then(|m| marks.iter().position(|x| x.0 == m));
        if !marks.is_empty() {
            s.list(page, &all, marks.len(), at, |i| {
                let source = marks[i].0;
                let at = secs(map.time_of(source as f64));
                let source = secs(source as f64);
                let text = told!("Marker {number}, at {at}, holds {source} of the sound", number = i + 1, at, source);
                Row::new(format!("warp marker {i}"), text, Way::Marker(marks[i].0))
            });
        }
        let what = match w.lane {
            clip::Lane::Warp => return,
            clip::Lane::Gain => "gain",
            clip::Lane::Pitch => "pitch",
        };
        let points = w.points(c, &map);
        let rows = points.iter().enumerate().map(|(i, (at, v))| {
            let v = match w.lane {
                clip::Lane::Gain => clip::decibels(*v),
                _ => told!("{v:+.2} st", v = v / 100.),
            };
            (i as u64, told!("Point {number}, {at}, {v}", number = i + 1, at = secs(*at), v = say::value(&v)))
        });
        let rows: Vec<_> = rows.collect();
        let chosen: Vec<u64> = w.point.map(|p| p as u64).into_iter().collect();
        self.tell_points(s, page, &Line::Clip, told!("Points of {name}", name = what), &rows, &chosen);
    }
    /// A cable from one end to the other.
    pub(super) fn cable_words(p: &Patch, c: &Cable) -> String {
        let end = |id: u16, out: bool, k: u8| {
            let n = p.node(id)?;
            let all = if out { n.kind.info().outs } else { n.kind.info().ins };
            Some(told!("{module} {socket}", module = n.title(), socket = all.get(usize::from(k))?.name))
        };
        let (Some(from), Some(to)) = (end(c.from, true, c.output), end(c.to, false, c.input)) else {
            return say("Cable without an end").into();
        };
        let amount = say::value(&told!("{amount:.0}%", amount = c.amount * 100.));
        told!("From {from} to {to}, {amount}", from, to, amount)
    }
    fn tell_cables(&self, s: &mut Sheet) {
        let Some(p) = self.patch_shown() else { return };
        let c = &self.patch;
        if c.popup.is_some() || p.cables.is_empty() {
            return;
        }
        let page = s.rooms(&[self.page_room()]);
        // Those of the module that the keys are on come first, as what one
        // wants to know there is where they lead.
        let own = c.focus.and_then(|id| p.node(id));
        let mine = |x: &Cable| own.is_some_and(|n| x.from == n.id || x.to == n.id);
        let mut all: Vec<Cable> = p.cables.to_vec();
        all.sort_by_key(|x| !mine(x));
        let here = c.cable.and_then(|x| all.iter().position(|d| d.parallel(&x)));
        let count = all.iter().filter(|x| mine(x)).count();
        let name = match own {
            Some(n) => told!("Cables, {count} of them at {name}", count, name = n.title()),
            None => say("Cables").into(),
        };
        s.list(page, &room("cables", Role::List, name), all.len(), here, |i| {
            let x = all[i];
            let key = format!("cable {} {} {} {}", x.from, x.output, x.to, x.input);
            let mut r = Row::new(key, Self::cable_words(p, &x), Way::Cable(x.from, x.output, x.to, x.input));
            r.steps = true;
            r
        });
    }
    // ------------------------------------------------------- the keys there

    /// The keys go to one of these rows.
    pub(super) fn picture_go(&mut self, way: &Way) -> Result<bool> {
        const GONE: &str = "This is no longer there";
        match way {
            Way::Point(line, t) => match line {
                Line::Page => {
                    self.focus_panel();
                    self.curve_choose(vec![*t]);
                }
                Line::Lane(owner, param) => {
                    let is = |s: &&lanes::Seen| s.place.is(*owner, param);
                    let seen = self.arrange.strands.seen.iter().find(is);
                    let place = seen.map_or_else(|| Place::new(*owner, param.clone()), |s| s.place.clone());
                    self.strand_select(*owner);
                    self.strand_give(place);
                    let l = &mut self.arrange.strands;
                    l.chosen = vec![lanes::Chosen {
                        owner: *owner,
                        param: param.clone(),
                        times: vec![*t],
                    }];
                    (l.pen, l.mark) = (None, None);
                }
                Line::Carried => {
                    self.focus_panel();
                    self.carried.focus = true;
                    self.carried.chosen = vec![*t];
                }
                Line::Clip => {
                    self.focus_panel();
                    self.wave.point = Some(usize::try_from(*t)?);
                    self.wave.marker = None;
                }
            },
            Way::Marker(at) => {
                self.focus_panel();
                self.wave.marker = Some(*at);
                self.wave.point = None;
            }
            Way::Cable(from, output, to, input) => {
                self.focus_panel();
                let p = self.patch_shown().context(GONE)?;
                let end = (*from, *output, *to, *input);
                let is = |c: &&Cable| (c.from, c.output, c.to, c.input) == end;
                let c = *p.cables.iter().find(is).context(GONE)?;
                (self.patch.panel, self.patch.mark) = (None, None);
                if self.patch.focus.is_none() {
                    (self.patch.focus, self.patch.at) = (Some(*from), At::Out(*output));
                }
                self.patch.cable = Some(c);
            }
            Way::Zone(i, _) => self.zone_go(*i)?,
            Way::Cut(m) => self.mark_go(*m)?,
            Way::Slice(i, _) => self.cut_go(*i)?,
            Way::Band(i, _) => self.band_go(*i)?,
            Way::Wire(to) => self.wire_go(*to)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    /// One step up or down with it.
    pub(super) fn picture_step(&mut self, way: &Way, d: i32) -> Result<bool> {
        let up = i8::try_from(d).unwrap_or(1);
        match way {
            Way::Point(line, _) => {
                self.picture_go(way)?;
                match line {
                    Line::Page => self.curve_key(envelope::Key::Raise(d), false)?,
                    Line::Lane(..) => self.strand_key(lanes::Key::Raise(d))?,
                    Line::Carried => {
                        self.carried_command(carried::Key::Raise(up, false))?;
                        self.carried_key_up()?;
                    }
                    Line::Clip => self.wave_key(clip::Key::Level(up, false), false)?,
                }
            }
            Way::Cable(..) => {
                self.picture_go(way)?;
                self.patch_key(patch::Key::Adjust(d, false), false)?;
            }
            Way::Zone(i, c) => self.zone_step(*i, *c, d)?,
            Way::Cut(m) => self.mark_step(*m, d)?,
            Way::Slice(i, c) => self.cut_step(*i, *c, d)?,
            Way::Band(i, c) => self.band_step(*i, *c, d)?,
            _ => return Ok(false),
        }
        Ok(true)
    }
}
