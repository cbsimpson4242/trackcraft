// SPDX-License-Identifier: GPL-3.0-or-later
//! What is on the pages besides controls: lists, texts, clips, notes, points
//! and modules, and which of all that has the keys. These are told from the
//! model and not from what was drawn, so what is scrolled out of view is there
//! too.
use super::{
    model::{Focus, Row, Sheet, Way},
    names::room,
    tree::{Act, Role, State},
    *,
};
use crate::{
    audio::modular,
    bridge::Spot,
    studio::{
        commands::Context as Layer,
        help::article::{plain, Article, Piece},
        help::book::Entry as Chapter,
        patch::At,
    },
};

/// A list that is searched by typing while the keys go up and down in it. Its
/// field has the focus until a row is gone to, and has it again after typing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Search {
    which: &'static str,
    text: String,
    at: usize,
    rows: bool,
    /// It is on the screen, as of the last tree.
    seen: bool,
}
impl Search {
    /// Another tree comes. One that was not in this one starts anew.
    pub fn again(&mut self) -> bool {
        std::mem::take(&mut self.seen)
    }
}

fn part_key(module: u16, at: At) -> String {
    format!("part {module} {at:?}")
}

/// What can have the keys on a page.
#[derive(Default)]
pub(super) struct Page {
    own: Option<Focus>,
    stretch: Option<Focus>,
    carried: Option<Focus>,
}

/// What a clip holds, where the clips of its track are not all of one kind.
pub(super) fn holds(l: &session::Lane, c: &session::Clip) -> &'static str {
    match l.kind(c) {
        _ if !l.mixed() => "",
        session::mixed::Kind::Notes => "notes",
        session::mixed::Kind::Audio => "audio",
    }
}
impl Studio {
    /// Whether the rows of a list have the keys, or the field above it. Only
    /// what is the user's `own` choice leads from the field to the rows, not
    /// what was chosen for them while a list was filled.
    pub(super) fn on_rows(&self, which: &'static str, text: &str, at: usize, own: bool) -> bool {
        let mut all = self.access.search.borrow_mut();
        let i = all
            .iter()
            .position(|s| s.which == which)
            .unwrap_or_else(|| {
                all.push(Search {
                    which,
                    text: text.into(),
                    at,
                    ..Search::default()
                });
                all.len() - 1
            });
        let kept = &mut all[i];
        match kept.text == text {
            true => kept.rows = own && (kept.rows || kept.at != at),
            false => (kept.text, kept.rows) = (text.into(), false),
        }
        (kept.at, kept.seen) = (at, true);
        kept.rows
    }
    pub(super) fn searched(&self, which: &'static str, text: &str, at: usize, count: usize) -> Focus {
        match count > 0 && self.on_rows(which, text, at, true) {
            true => Focus::Key(format!("{which} {at}")),
            false => Focus::Key(format!("{which} search")),
        }
    }

    // ------------------------------------------------------- the arrangement

    pub(super) fn clip_name(&self, i: usize, j: usize) -> String {
        let s = &self.now.session;
        let Some(t) = s.tracks.get(i) else {
            return String::new();
        };
        let Some(c) = t.lane.clips.get(j) else {
            return String::new();
        };
        let own = c.cue().name.clone();
        let name = match own.is_empty() {
            true => format!("{} {}", self.track_name(i), j + 1),
            false => own,
        };
        let place = format!("{} to {}", say::frame(s, c.start), say::frame(s, c.end()));
        let takes = match &c.takes {
            Some(t) if !t.flat => say::count(t.takes.len(), "take"),
            _ => String::new(),
        };
        let word = |on: bool, word: &'static str| if on { word } else { "" };
        say::list([
            &*format!("Clip {name}"),
            holds(&t.lane, c),
            &place,
            word(c.silent, "muted"),
            word(c.off, "deactivated"),
            &takes,
            word(!c.comment.is_empty(), "with a comment"),
        ])
    }
    /// The tracks with their folders, and the clips of the selected one and of
    /// all that are in view.
    pub(super) fn tell_tracks(&self, s: &mut Sheet, hits: &[Hit]) {
        use session::folders::Row as Line;
        let (own, a) = (&self.now.session, &self.arrange);
        let word = |on: bool, word: &'static str| if on { word } else { "" };
        let deep = |n: u8| match n {
            0 => String::new(),
            n => format!("level {}", n + 1),
        };
        let chosen = |l: &session::folders::Line| match l.row {
            Line::Track(i) => a.folder.is_none() && i == self.now.track,
            Line::Folder(k) => own.folders.get(k).is_some_and(|f| Some(f.id) == a.folder),
        };
        let at = a.rows.iter().position(chosen);
        let all = room("tracks", Role::List, "Tracks");
        s.list(s.frame, &all, a.rows.len(), at, |n| match a.rows[n].row {
            Line::Track(i) => {
                let l = &own.tracks[i].lane;
                let clips = l.clips.iter().filter(|c| !c.is_blank()).count();
                let name = say::list([
                    l.name.as_str(),
                    word(l.mute, "muted"),
                    word(l.solo, "soloed"),
                    word(self.live.armed(i), "armed"),
                    word(l.rest.track, "deactivated"),
                    &say::count(clips, "clip"),
                    &deep(a.rows[n].depth),
                ]);
                let mut r = Row::new(format!("track {i}"), name, Way::Track(i));
                r.chosen = a.tracks.contains(&i);
                r
            }
            Line::Folder(k) => {
                let f = &own.folders[k];
                let name = say::list([&*format!("{}, folder", f.name), &deep(a.rows[n].depth)]);
                let mut r = Row::new(format!("folder {}", f.id), name, Way::Folder(f.id));
                r.folded = Some(f.folded);
                r
            }
        });
        let i = self.now.track;
        let Some(t) = own.tracks.get(i) else { return };
        self.tell_clips(s, i);
        let mut seen = vec![i];
        for h in hits {
            if let Clip(k, _) = h.action {
                if !seen.contains(&k) {
                    seen.push(k);
                    self.tell_clips(s, k);
                }
            }
        }
        if let Some(c) = t.lane.clips.get(self.now.clip) {
            if let Some(k) = c.takes.as_ref().filter(|_| a.lanes_of.is_open(i)) {
                let j = self.now.clip;
                let all = room(format!("takes {i} {j}"), Role::List, "Takes");
                let at = a.lanes_of.focus.then_some(a.lanes_of.take);
                s.list(s.frame, &all, k.takes.len(), at, |n| {
                    let name = take_name(&a.lanes_of, k, n);
                    Row::new(
                        format!("take {i} {j} {n}"),
                        name,
                        Way::Hit(Action::Arrange(arrange::Part::Takes(takes::Part::Take(
                            i, j, n,
                        )))),
                    )
                });
            }
        }
    }
    /// The clips of a track in time.
    fn tell_clips(&self, s: &mut Sheet, i: usize) {
        let own = &self.now.session;
        let Some(t) = own.tracks.get(i) else { return };
        let here = i == self.now.track;
        let same = |u: &&session::Track| u.lane.name == t.lane.name;
        let name = match own.tracks.iter().filter(same).count() {
            1 => format!("Clips of {}", t.lane.name),
            _ => format!("Clips of {}, track {}", t.lane.name, i + 1),
        };
        let shown = |j: &usize| !t.lane.clips[*j].is_blank();
        let clips: Vec<usize> = (0..t.lane.clips.len()).filter(shown).collect();
        let at = clips.iter().position(|j| here && *j == self.now.clip);
        let all = room(format!("clips {i}"), Role::List, name);
        s.list(s.frame, &all, clips.len(), at, |n| {
            let j = clips[n];
            let key = format!("clip {i} {j}");
            let mut r = Row::new(key, self.clip_name(i, j), Way::Clip(i, j));
            r.chosen = self.arrange.clips.contains(&(i, j));
            r
        });
    }
    /// The time that is marked, with what it is about.
    fn tell_time(&self, s: &mut Sheet, (from, to): (u64, u64)) -> Focus {
        let own = &self.now.session;
        let of = match &self.arrange.lanes {
            None => "all tracks".to_string(),
            Some(all) if all.len() == 1 => self.track_name(all[0]),
            Some(all) => say::count(all.len(), "track"),
        };
        let name = format!(
            "Marked time, {} to {}, {of}",
            say::frame(own, from),
            say::frame(own, to)
        );
        self.tell_spot_of(s, "marked time", name, &help::Place::topic("page.arranger"))
    }
    /// A thing on a page that is no control, and has the keys.
    fn tell_spot_of(&self, s: &mut Sheet, key: &str, name: String, place: &help::Place) -> Focus {
        let page = s.rooms(&[self.page_room()]);
        let mut n = s.node(key, Role::Panel, name);
        n.about = self.about(place);
        s.put(page, n, Way::None);
        Focus::Key(key.into())
    }
    /// The automation lane that has the keys, with the point that is chosen.
    fn tell_lane(&self, s: &mut Sheet) -> Option<Focus> {
        let l = &self.arrange.strands;
        let p = l.at.as_ref()?;
        let own = &self.now.session;
        let (group, name) = self.strand_name(p.owner, &p.param);
        let points = self.strand_points(p.owner, &p.param);
        let times = l.times(p.owner, &p.param);
        let point = match times {
            [] => format!(
                "{}, now {}",
                say::count(points.len(), "point"),
                say::value(&self.strand_value(
                    p.owner,
                    &p.param,
                    self.strand_now(p.owner, &p.param)
                ))
            ),
            [t] => match points.binary_search_by_key(t, |q| q.at) {
                Ok(i) => format!(
                    "point {} of {}, {}, {}",
                    i + 1,
                    points.len(),
                    say::frame(own, *t),
                    say::value(&self.strand_value(p.owner, &p.param, points[i].value))
                ),
                Err(_) => String::new(),
            },
            all => format!("{} chosen", say::count(all.len(), "point")),
        };
        let mark = l.mark.map_or(String::new(), |(a, b)| {
            format!("marked {} to {}", say::frame(own, a), say::frame(own, b))
        });
        let pen = l.pen.map_or(String::new(), |(at, v)| {
            let v = say::value(&self.strand_value(p.owner, &p.param, v));
            format!("pencil at {}, {v}", say::frame(own, at))
        });
        let slot = self.live.covered_by(p.owner, &p.param);
        let slot = slot.map_or(String::new(), |s| format!("moved by the launcher, {s}"));
        let text = say::list([
            name.as_str(),
            &group,
            &format!("automation lane of {}", self.strand_owner(p.owner)),
            &point,
            &slot,
            &mark,
            &pen,
        ]);
        let place = help::Place::topic("page.lanes");
        Some(self.tell_spot_of(s, "lane", text, &place))
    }

    // --------------------------------------------------------- the clip page

    /// Audio events that are opened in the arrangement, with no page below.
    pub(super) fn tell_opened(&self, s: &mut Sheet, hits: &[Hit]) {
        let drawn = |h: &Hit| match h.action {
            Action::Event(events::Part::Clip(i, k)) => self.events_told(i, k),
            _ => false,
        };
        if s.known("events").is_none() && hits.iter().any(drawn) {
            self.tell_events(s);
        }
    }
    /// The list of events is about this clip of the arrangement.
    pub(super) fn events_told(&self, track: usize, clip: usize) -> bool {
        self.events_host() == Some((track, session::takes::Place::Clip(clip)))
    }
    fn tell_events(&self, s: &mut Sheet) -> Option<Focus> {
        let scene = self.events_scene().ok()?;
        let page = match self.events_shown() {
            true => s.rooms(&[self.page_room()]),
            false => s.frame,
        };
        let all = room("events", Role::List, "Audio events");
        let secs = |f: i64| say::value(&format!("{:.3} s", f as f64 / RATE as f64));
        let first = self.events.picks.first().copied();
        s.list(page, &all, scene.events().len(), first, |k| {
            let e = &scene.events()[k];
            let from = scene.zero() + e.start as i64;
            let own = e.tag.as_ref().map_or("", |t| t.name.as_str());
            let name = match own {
                "" => format!("Event {}", k + 1),
                name => format!("Event {name}"),
            };
            let place = format!("{} to {}", secs(from), secs(from + e.len as i64));
            let gain = say::value(&clip::decibels(e.level.gain));
            let mute = if e.silent { "muted" } else { "" };
            let mut r = Row::new(
                format!("event {k}"),
                say::list([&*name, &place, &gain, mute]),
                Way::Event(k),
            );
            r.chosen = self.events.is_picked(k);
            r
        });
        Some(match first {
            Some(k) => Focus::Key(format!("event {k}")),
            None => Focus::Key("events".into()),
        })
    }
    /// The cursor in an audio clip, and the marker or point that is chosen.
    fn tell_wave(&self, s: &mut Sheet) -> Option<Focus> {
        let c = self.wave_clip()?;
        let w = &self.wave;
        let secs = |f: f64| say::value(&format!("{:.3} s", f / RATE as f64));
        let map = w.settled(c).ok()?;
        let what = match w.lane {
            clip::Lane::Warp => "warp",
            clip::Lane::Gain => "gain",
            clip::Lane::Pitch => "pitch",
        };
        let points = w.points(c, &map);
        let point = w.point.and_then(|k| Some((k, points.get(k)?)));
        let point = point.map_or(String::new(), |(k, (at, v))| {
            let v = match w.lane {
                clip::Lane::Gain => clip::decibels(*v),
                _ => format!("{:+.2} st", v / 100.),
            };
            let of = points.len();
            format!(
                "{what} point {} of {of}, {}, {}",
                k + 1,
                secs(*at),
                say::value(&v)
            )
        });
        let marker = match w.marker {
            Some(_) => "warp marker chosen",
            None => "",
        };
        let clip = self.clip_name(self.now.track, self.now.clip);
        let page = s.rooms(&[self.page_room(), room("wave clip", Role::Panel, clip)]);
        let name = say::list([
            &*format!("Cursor at {}", secs(w.cursor)),
            &format!("{what} lane"),
            marker,
            &point,
        ]);
        let mut n = s.node("wave", Role::Panel, name);
        n.about = self.about(&help::Place::topic("page.audio-clip"));
        s.put(page, n, Way::None);
        Some(Focus::Key("wave".into()))
    }
    fn note_name(&self, key: u8) -> String {
        let t = self.now.session.tracks.get(self.now.track);
        let hit = t.and_then(|t| crate::workspace::hit_name(t, key));
        let name = say::key(&crate::workspace::key_name(key));
        match hit {
            Some(hit) => format!("{hit}, {name}"),
            None => name,
        }
    }
    /// Notes of the piano roll, and the note cursor.
    fn tell_notes(&self, s: &mut Sheet) -> Option<Focus> {
        let r = &self.midi.roll;
        let page = s.rooms(&[self.page_room()]);
        let place = |tick: u32| {
            let (bar, beat, rest) = r.meters.count(tick);
            let beat_len = r.meters.sizes(tick).1;
            let at = say::place((bar.into(), beat.into(), 1));
            match rest * 4 % beat_len {
                _ if rest == 0 => at,
                0 => say::place((bar.into(), beat.into(), u64::from(rest * 4 / beat_len) + 1)),
                _ => {
                    let part = f64::from(rest) / f64::from(beat_len) * 4. + 1.;
                    format!("bar {bar} beat {beat} part {part:.2}")
                }
            }
        };
        let long = |len: u32| {
            let n = (f64::from(len) / f64::from(session::sequence::BAR) * 400.).round() / 100.;
            format!("{n} {}", if n == 1. { "beat" } else { "beats" })
        };
        let notes = r.notes();
        let word = |i: usize| {
            let n = r.shown(i);
            say::list([
                &*self.note_name(n.key),
                &place(n.tick),
                &long(n.len),
                &format!("velocity {}", n.velocity),
                if n.ops.mute { "muted" } else { "" },
            ])
        };
        let first = r.first();
        let all = room("notes", Role::List, "Notes");
        let near = r.beneath().or(first);
        let list = s.list(page, &all, notes.len(), near, |i| {
            let mut row = Row::new(format!("note {i}"), word(i), Way::Note(i));
            row.chosen = r.picked(i);
            row
        });
        // Only what is selected, not what the cursor is on.
        for k in s.tree.nodes[list].children.clone() {
            let i = s.tree.place(k).unwrap_or(0);
            s.tree.nodes[k].state.put(State::SELECTED, r.picked(i));
        }
        let (tick, key) = r.cursor;
        let under = r.beneath();
        // On the start of a note, that note. Elsewhere, where that is.
        if let Some(i) = under.filter(|i| notes[*i].tick == tick) {
            return Some(Focus::Key(format!("note {i}")));
        }
        let more = match (under, r.count()) {
            (Some(i), _) => format!("inside of note {}", i + 1),
            (None, 0) => "no note".into(),
            (None, n) => format!("no note, {} selected", say::count(n, "note")),
        };
        let name = say::list(["Note cursor", &*self.note_name(key), &place(tick), &more]);
        Some(self.tell_spot_of(s, "note cursor", name, &help::Place::topic("page.piano")))
    }

    // ---------------------------------------------------------------- curves

    /// The graph of the automation page, or the point that is chosen there.
    fn tell_graph(&self, s: &mut Sheet) -> Option<Focus> {
        let p = self.curve_page();
        if let Some(c) = &p.chooser {
            self.tell_settings(s, "curve choice", &c.filter, &c.items, c.at);
            return Some(self.searched("setting", &c.filter, c.at, c.items.len()));
        }
        let own = &self.now.session;
        let name = match p.name.is_empty() {
            true => "No automation curve".to_string(),
            false => format!("Automation curve {}", say::line(&p.name)),
        };
        let point = match p.selected.as_slice() {
            [t] => match p.points.binary_search_by_key(t, |q| q.at) {
                Ok(i) => format!(
                    "point {} of {}, {}, {}",
                    i + 1,
                    p.points.len(),
                    match &p.whole {
                        Some(w) => say::place(w.map.spell(*t)),
                        None => say::frame(own, *t),
                    },
                    say::value(&p.show(p.points[i].value))
                ),
                Err(_) => String::new(),
            },
            [] => say::count(p.points.len(), "point"),
            all => format!("{} chosen", say::count(all.len(), "point")),
        };
        let name = say::list([name.as_str(), &format!("of {}", p.owner), &point]);
        let place = help::Place::topic("page.automation");
        Some(self.tell_spot_of(s, "graph", name, &place))
    }
    /// The list to find a setting in, which should get an automation curve.
    fn tell_settings(
        &self,
        s: &mut Sheet,
        key: &'static str,
        filter: &str,
        items: &[envelope::Item],
        at: usize,
    ) {
        let page = s.rooms(&[self.page_room()]);
        s.entry(page, "setting search", "Find a setting", filter);
        let all = room(key, Role::List, "Settings");
        s.list(page, &all, items.len(), Some(at), |i| {
            let r = &items[i];
            let used = if r.used {
                "has an automation curve"
            } else {
                ""
            };
            let name = say::list([r.name.as_str(), &r.group, &say::value(&r.value), used]);
            let way = match key {
                "curve choice" => Way::Hit(Auto(envelope::Part::Pick(i))),
                _ => Way::Hit(Action::Arrange(arrange::Part::Strand(strands::Part::Pick(
                    i as u16,
                )))),
            };
            let mut row = Row::new(format!("setting {i}"), name, way);
            row.off = r.fixed;
            row
        });
    }

    // ----------------------------------------------------------- the patch

    fn tell_patch(&self, s: &mut Sheet) -> Option<Focus> {
        let p = self.patch_shown()?;
        let c = &self.patch;
        let page = s.rooms(&[self.page_room()]);
        if let Some(popup) = &c.popup {
            let r = room("patch list", Role::Dialog, popup.title);
            let list = s.room(page, &r);
            s.entry(list, "popup search", popup.hint(), &popup.text);
            let all = room("popup rows", Role::List, popup.title);
            s.list(list, &all, popup.rows.len(), Some(popup.pick), |i| {
                let row = popup.row(i);
                let name = row.map_or(String::new(), |r| {
                    say::list([r.label.as_str(), &say::line(&r.side)])
                });
                Row::new(format!("popup {i}"), name, Way::Popup(i))
            });
            return Some(self.searched("popup", &popup.text, popup.pick, popup.rows.len()));
        }
        let all = room("modules", Role::List, "Modules");
        let here = p.nodes.iter().position(|n| Some(n.id) == c.focus);
        s.list(page, &all, p.nodes.len(), here, |i| {
            let n = &p.nodes[i];
            let kind = n.kind.name();
            let kind = if n.name.is_empty() { "" } else { kind };
            let off = if n.on { "" } else { "off" };
            let place = help::Place::topic(help::things::Thing::Module(n.kind).id());
            let key = format!("module {}", n.id);
            let name = say::list([n.title(), kind, off]);
            let mut r = Row::new(key, name, Way::Module(n.id, At::Body));
            r.about = self.about(&place);
            r.chosen = c.chosen.contains(&n.id);
            r
        });
        let texts = (0..p.remarks.len()).map(patch::Mark::Text);
        let frames = (0..p.regions.len()).map(patch::Mark::Frame);
        let marks: Vec<_> = texts.chain(frames).collect();
        if !marks.is_empty() {
            let all = room("patch marks", Role::List, "Texts and frames");
            let here = c.mark.and_then(|m| marks.iter().position(|a| *a == m));
            s.list(page, &all, marks.len(), here, |i| {
                let name = say::line(&patch::mark_whole(p, marks[i]));
                let mut r = Row::new(format!("patch mark {i}"), name, Way::Mark(marks[i]));
                r.about = self.about(&help::Place::topic("page.modular"));
                r
            });
        }
        if let Some(k) = c.panel {
            let part = match k.checked_sub(patch::SETTINGS.len()) {
                None => patch::Part::Setting(k),
                Some(k) => patch::Part::Macro(k),
            };
            return Some(Focus::Hit(Action::Patch(part)));
        }
        if let Some(i) = c.mark.and_then(|m| marks.iter().position(|a| *a == m)) {
            return Some(Focus::Key(format!("patch mark {i}")));
        }
        let Some(n) = c.focus.and_then(|id| p.node(id)) else {
            let name = match p.nodes.len() {
                0 => "Patch canvas, no modules yet".to_string(),
                k => format!("Patch canvas, {}", say::count(k, "module")),
            };
            let place = help::Place::topic("page.modular");
            return Some(self.tell_spot_of(s, "patch", name, &place));
        };
        let wire = match c.wire {
            Some(_) => ", a cable waits for its other end",
            None => "",
        };
        // Its sockets and knobs, in the order that Tab goes through them.
        let own = room(format!("parts {}", n.id), Role::Panel, n.title());
        let own = s.room(page, &own);
        let mut all = c.stops(n);
        if c.at != At::Body && !all.contains(&c.at) {
            all.push(c.at);
        }
        for at in all.into_iter().filter(|at| *at != At::Body) {
            let wire = if at == c.at { wire } else { "" };
            self.tell_part(s, own, (p, n, at), wire);
        }
        if c.at == At::Body {
            let key = format!("module {}", n.id);
            if let (Some(i), false) = (s.known(&key), wire.is_empty()) {
                s.tree.nodes[i].name += wire;
            }
            return Some(Focus::Key(key));
        }
        Some(Focus::Key(part_key(n.id, c.at)))
    }
    /// A socket or knob of a module.
    fn tell_part(
        &self,
        s: &mut Sheet,
        own: usize,
        (p, n, at): (&modular::Patch, &modular::Node, At),
        wire: &str,
    ) {
        let text = say::line(&patch::describe(p, n, at));
        // The module is what it is in.
        let title = format!("{}, ", n.title());
        let text = text.strip_prefix(&title).unwrap_or(&text);
        let key = part_key(n.id, at);
        let param = match at {
            At::Knob(i) | At::Param(i) => Some(i as usize),
            At::Step(i) => Some(modular::STEP_HEAD + i as usize),
            _ => None,
        };
        let mut moves = false;
        let mut about = self.about(&Self::help_part(n, at));
        let mut node = match param {
            Some(i) => {
                let mut k = s.node(&key, Role::Slider, n.kind.info().params[i].name);
                k.value = say::value(&patch::knob_text(n, i));
                let known = self.patch_address(n.id, i as u8);
                if let Some((o, p)) = known {
                    let moved = self.movers_of(o, &p);
                    about = format!("{about} {}", moved.by).trim().into();
                    moves = moved.alone && self.sounding().is_some();
                    if let Some((g, smooth)) = self.gauge(o, &p) {
                        k.number = Some(g);
                        if !smooth {
                            k.role = Role::Spin;
                        }
                    }
                }
                k.acts = vec![Act::Press, Act::Up, Act::Down];
                k
            }
            None => s.node(&key, Role::Button, format!("{text}{wire}")),
        };
        (node.about, node.moves) = (about, moves);
        s.put(own, node, Way::Module(n.id, at));
    }

    // ----------------------------------------------------- over the workspace

    /// Everything that lies over the pages of the window on show. What is
    /// returned has the keys, if any of it does. The ring of a finger is in the
    /// window with the keys, which is `here`.
    pub(super) fn tell_over(&self, s: &mut Sheet, here: bool) -> Option<Focus> {
        let d = &self.desk;
        let mut focus = None;
        if let Some(b) = &d.board {
            focus = self.tell_board(s, b);
        }
        if let Some(b) = &d.bench {
            focus = self.tell_bench(s, b);
        }
        if self.browser.shown.is_some() || self.browser.form.is_some() {
            let at = self.tell_browser(s);
            focus = focus.or(at.filter(|_| self.browsing()));
        }
        if let Some(p) = &d.help.panel {
            let at = self.tell_article(s, "help", Role::Panel, &p.reader);
            focus = if p.focus { at } else { focus };
        }
        if let Some(m) = &d.help.manual {
            focus = self.tell_manual(s, m);
        }
        if let Some(w) = &d.comment {
            let r = room("comment", Role::Dialog, w.title.clone());
            let at = s.room(s.frame, &r);
            s.tree.nodes[at].state |= State::MODAL;
            let caret = w.text[..w.at].chars().count();
            s.caret(at, "comment text", "Comment", &w.text, caret, false);
            let keep = ("Keep", "Keeps this text. Key: Ctrl+Enter");
            let leave = ("Cancel", "Closes this and keeps the text from before. Key: Esc");
            self.tell_choices(s, at, &[(0, keep), (1, leave)]);
            focus = Some(Focus::Key("comment text".into()));
        }
        if let Some(m) = &d.mixing {
            focus = Some(self.tell_mixing(s, m));
        }
        if let Some(e) = &d.entry {
            let r = room("entry", Role::Dialog, e.title.clone());
            let at = s.room(s.frame, &r);
            s.tree.nodes[at].state |= State::MODAL;
            s.tree.nodes[at].about = say::line(&e.note);
            let caret = e.text.chars().count();
            s.caret(at, "entry text", &e.title, &e.text, caret, e.fresh);
            let mut all = vec![
                (0, ("Accept", "Uses what is written. Key: Enter")),
                (1, ("Cancel", "Closes this and changes nothing. Key: Esc")),
            ];
            if e.adds {
                let about = "Adds the number to each of the values. Key: Ctrl+Enter";
                all.insert(0, (2, ("Add to each", about)));
            }
            self.tell_choices(s, at, &all);
            focus = Some(Focus::Key("entry text".into()));
        }
        if let Some(e) = &d.editor {
            focus = self.tell_shortcuts(s, e);
        }
        if let Some(f) = &d.dialog {
            focus = Some(self.tell_dialog(s, f));
        }
        if let Some(p) = &d.palette {
            focus = self.tell_palette(s, p);
        }
        if let Some(a) = &d.ask {
            let r = room("question", Role::Dialog, a.title.clone());
            let at = s.room(s.frame, &r);
            s.tree.nodes[at].state |= State::MODAL;
            s.tree.nodes[at].about = say::line(&a.lines.join(" "));
            for (n, name) in a.choices.iter().enumerate() {
                let mut b = s.node(&format!("choice {n}"), Role::Button, *name);
                b.about = answers::about(name, &a.lines.join(" "));
                s.put(at, b, Way::Choice(n));
            }
            focus = Some(Focus::Key(format!("choice {}", a.at)));
        }
        if let Some(c) = &d.choices {
            focus = Some(self.tell_choice(s, c));
        }
        if here && self.ring().is_some() {
            focus = self.tell_ring(s);
        }
        if let Some(t) = &d.help.tour {
            let r = room("tour", Role::Panel, "Tour");
            let at = s.room(s.frame, &r);
            let text = self.tour_words(t);
            s.label(at, "tour text", &text);
        }
        focus
    }
    /// The buttons of a question, by their numbers.
    fn tell_choices(&self, s: &mut Sheet, at: usize, all: &[(usize, (&str, &str))]) {
        for (n, (name, about)) in all {
            let mut b = s.node(&format!("choice {n}"), Role::Button, *name);
            b.about = (*about).into();
            s.put(at, b, Way::Choice(*n));
        }
    }
    /// What the card of the tour says.
    pub(super) fn tour_words(&self, t: &help::tour::Tour) -> String {
        let g = &self.desk.help;
        let said = g.texts.article(&help::Place::topic(t.id()));
        let end = match t.is_done() {
            true => g.texts.word("done"),
            false => t.note.clone(),
        };
        let text = self.words_of(&said, true).join(" ");
        say::list([text.as_str(), &end])
    }
    /// The browser of a part of the window that has not got the keys.
    pub(super) fn tell_found(&self, s: &mut Sheet) {
        if self.browser.shown.is_some() && self.browser.form.is_none() {
            s.lone = true;
            self.tell_browser(s);
            s.lone = false;
        }
    }
    /// What a control can be, with what it is and what stands in the way.
    fn tell_choice(&self, s: &mut Sheet, c: &choices::Choices) -> Focus {
        let title = match c.title.as_str() {
            "" => "Choices".into(),
            t => format!("Choices for {}", say::line(t)),
        };
        let own = room("choices", Role::Dialog, title.clone());
        let at = s.room(s.frame, &own);
        s.tree.nodes[at].state |= State::MODAL;
        if c.field() {
            s.entry(at, "choices search", "Type to narrow", &c.query);
        }
        let all = room("choices rows", Role::List, title);
        s.list(at, &all, c.found.len(), Some(c.at), |k| {
            let (i, r) = (c.found[k], &c.rows[c.found[k]]);
            let now = if c.now == Some(i) { "chosen now" } else { "" };
            let why = r.why.as_deref().unwrap_or_default();
            let name = say::list([&*say::line(&r.name), &say::line(&r.group), now, why]);
            let mut row = Row::new(format!("choices {k}"), name, Way::Pick(k));
            row.about = match why {
                "" => "Sets the control to this and closes the list".into(),
                _ => format!("Cannot be taken: {why}"),
            };
            row.off = r.why.is_some();
            row
        });
        match c.found.is_empty() {
            true => Focus::Key("choices search".into()),
            false => Focus::Key(format!("choices {}", c.at)),
        }
    }
    fn tell_palette(&self, s: &mut Sheet, p: &palette::Palette) -> Option<Focus> {
        let hint = say::line(p.scope.hint());
        let r = room("palette", Role::Dialog, "Find");
        let at = s.room(s.frame, &r);
        s.tree.nodes[at].state |= State::MODAL;
        s.entry(at, "palette search", &hint, &p.query);
        let all = room("palette rows", Role::List, "Found");
        s.list(at, &all, p.rows.len(), Some(p.at), |i| {
            let e = &p.rows[i];
            let keys = match e.keys.as_str() {
                "" => String::new(),
                k => format!("keys {k}"),
            };
            let why = e.why.unwrap_or_default();
            let pinned = self.palette_command(i).is_some_and(|i| self.desk.pins.has(i));
            let pinned = if pinned { "pinned" } else { "" };
            let name = say::list([&*say::line(&e.name), &say::line(&e.category), &keys, pinned, why]);
            let mut row = Row::new(format!("palette {i}"), name, Way::Palette(i));
            row.about = say::line(&e.about);
            row.off = e.why.is_some();
            row
        });
        Some(self.searched("palette", &p.query, p.at, p.rows.len()))
    }
    fn tell_shortcuts(&self, s: &mut Sheet, e: &palette::Editor) -> Option<Focus> {
        let (map, all) = (&self.desk.map, commands::registry());
        let r = room("shortcuts", Role::Dialog, "Keyboard shortcuts");
        let at = s.room(s.frame, &r);
        s.tree.nodes[at].state |= State::MODAL;
        s.tree.nodes[at].about = say::line(&e.note);
        let choices = e.choices(map);
        let mine = match &e.mode {
            palette::Mode::Ask { at, .. } | palette::Mode::ResetAll { at } => Some(*at),
            _ => None,
        };
        if mine.is_some() {
            let (asks, about) = e.question(map).unwrap_or_default();
            let at = s.room(at, &room("shortcut question", Role::Dialog, asks));
            s.tree.nodes[at].about = about.clone();
            for (n, name) in choices.iter().enumerate() {
                let mut b = s.node(&format!("choice {n}"), Role::Button, *name);
                b.about = answers::about(name, &about);
                s.put(at, b, Way::Choice(n));
            }
        }
        s.entry(at, "shortcut search", "Find an action", &e.query);
        let names = all.categories();
        let of = match e.category.checked_sub(1).and_then(|i| names.get(i)) {
            Some(name) => format!("Actions, {name}"),
            None => "Actions".into(),
        };
        let list = room("shortcut rows", Role::List, of);
        s.list(at, &list, e.rows.len(), Some(e.at), |i| {
            let c = &all.list[e.rows[i]];
            let keys = match help::article::keys(map, e.rows[i]) {
                k if k.is_empty() => "no key".to_string(),
                k => format!("keys {k}"),
            };
            let name = say::list([&*c.name, &keys, c.context.name()]);
            let mut row = Row::new(format!("shortcut {i}"), name, Way::Shortcut(i));
            row.about = match map.keys(e.rows[i]).is_empty() {
                true => format!("{}. {}", c.about, whereis::told(e.rows[i])),
                false => c.about.to_string(),
            };
            row
        });
        for (n, name) in palette::BUTTONS.iter().enumerate() {
            let mut b = s.node(&format!("shortcut button {n}"), Role::Button, *name);
            b.about = answers::about(name, "");
            s.put(at, b, Way::Hit(Overlay(Spot::Button(n as u8))));
        }
        // The question lies over the list, which can still be read.
        if let Some(mine) = mine {
            return Some(Focus::Key(format!("choice {mine}")));
        }
        if !e.typing() {
            // It waits for a key.
            let (asks, about) = e.question(map).unwrap_or_default();
            let mut n = s.node("shortcut wait", Role::Panel, asks);
            n.about = about;
            s.put(at, n, Way::None);
            return Some(Focus::Key("shortcut wait".into()));
        }
        let found = self.searched("shortcut", &e.query, e.at, e.rows.len());
        Some(match e.focus.checked_sub(1) {
            Some(n) => Focus::Key(format!("shortcut button {n}")),
            None => found,
        })
    }
    /// Paragraphs of an article. `short` leaves its lists of settings out.
    fn words_of(&self, a: &Article, short: bool) -> Vec<String> {
        let (texts, map) = (&self.desk.help.texts, &self.desk.map);
        let list = commands::registry();
        let mut out = vec![];
        for (_, piece) in &a.pieces {
            let text = match piece {
                Piece::Text(t) | Piece::Item(t) => plain(texts, map, t),
                _ if short => continue,
                Piece::Picture { title, about, .. } => {
                    format!("{title}: {}", plain(texts, map, about))
                }
                Piece::Heading(t) => format!("{t}."),
                Piece::Setting { name, range, about } => {
                    say::list([name.as_str(), &plain(texts, map, about), range])
                }
                Piece::Command { at, about } => {
                    let keys = help::article::keys(map, *at);
                    say::list([&*list.list[*at].name, &keys, about])
                }
                Piece::Control { control, .. } => say::list([control.label, control.about()]),
                Piece::Link(id) => texts.title(id),
            };
            out.push(text);
        }
        out
    }
    /// A text of the help: the panel, or the right side of the manual.
    fn tell_article(
        &self,
        s: &mut Sheet,
        key: &str,
        role: Role,
        r: &help::Reader,
    ) -> Option<Focus> {
        let a = r.article.as_ref()?;
        let title = format!("Help, {}", a.title);
        let all = s.room(s.frame, &room(key, role, title));
        let words = self.words_of(a, false);
        let mut n = s.node("article", Role::Panel, a.title.clone());
        n.about = words.join(" ");
        let text = s.put(all, n, Way::None);
        s.tree.nodes[text].state |= State::FOCUSABLE;
        for (i, t) in words.iter().enumerate() {
            s.label(text, &format!("article {i}"), t);
        }
        let links = r.links();
        let list = room("links", Role::List, "Links");
        s.list(all, &list, links.len(), r.link, |i| {
            let name = self.desk.help.texts.title(&links[i]);
            Row::new(format!("link {i}"), name, Way::Link(i))
        });
        Some(match r.link {
            Some(i) => Focus::Key(format!("link {i}")),
            None => Focus::Key("article".into()),
        })
    }
    fn tell_manual(&self, s: &mut Sheet, m: &help::Manual) -> Option<Focus> {
        let name = if m.keys { "Key reference" } else { "Manual" };
        let at = s.room(s.frame, &room("manual", Role::Dialog, name));
        s.tree.nodes[at].state |= State::MODAL;
        s.entry(at, "chapter search", "Find in the help", &m.query);
        let (map, reg) = (&self.desk.map, commands::registry());
        let list = room("chapters", Role::List, name);
        let title = &m.reader.place;
        s.list(at, &list, m.rows.len(), Some(m.at), |i| {
            let key = format!("chapter {i}");
            let own = |name: String| Row::new(key.clone(), name, Way::Chapter(i));
            match &m.rows[i] {
                Chapter::Area(a) => {
                    let mut r = own(a.clone());
                    r.folded = Some(m.open.as_ref() != Some(a));
                    r
                }
                Chapter::Group(g) => {
                    let mut r = own(say::line(g));
                    (r.role, r.way) = (Role::Label, Way::None);
                    r
                }
                Chapter::Found(f) => {
                    let mut r = own(say::list([&*say::line(&f.title), &say::line(&f.side)]));
                    // The text beside it, which is that of the chosen row.
                    let a = m
                        .reader
                        .article
                        .as_ref()
                        .filter(|_| i == m.at && f.place == *title);
                    r.about = a.map_or(String::new(), |a| self.words_of(a, false).join(" "));
                    r
                }
                Chapter::Command(n) => {
                    let keys = help::article::keys(map, *n);
                    let keys = if keys.is_empty() {
                        "no key".into()
                    } else {
                        keys
                    };
                    let c = &reg.list[*n];
                    let mut r = own(say::list([&*c.name, &keys]));
                    r.about = c.about.to_string();
                    r
                }
            }
        });
        let found = self.searched("chapter", &m.query, m.at, m.rows.len());
        if !m.keys {
            let own = self.tell_article(s, "manual text", Role::Panel, &m.reader);
            if m.reader.link.is_some() {
                return own;
            }
        }
        Some(found)
    }
    /// The window for colours: three numbers, the fixed colours and what comes
    /// out of it, which is told by its name as well.
    fn tell_mixing(&self, s: &mut Sheet, m: &colors::Mixing) -> Focus {
        use colors::{Part, Row as R};
        let r = room("mixing", Role::Dialog, m.title.clone());
        let at = s.room(s.frame, &r);
        s.tree.nodes[at].state |= State::MODAL;
        s.tree.nodes[at].about = say::line(&format!("Now {}", m.says()));
        for row in [R::Hue, R::Light, R::Strength] {
            let mut n = s.node(&format!("mixing {row:?}"), Role::Slider, row.name());
            n.value = say::value(&m.value(row));
            n.number = Some(super::tree::Number {
                low: 0.,
                high: if row == R::Hue { 359. } else { 100. },
                step: 1.,
                now: m.number(row).into(),
            });
            n.about = row.about().into();
            n.acts = vec![Act::Press, Act::Up, Act::Down];
            s.put(at, n, Way::Tint(row));
        }
        let all = room("mixing fixed", Role::List, R::Fixed.name());
        let chosen = (m.choice as usize <= colors::FIXED).then_some(m.choice as usize);
        s.list(at, &all, colors::FIXED + 1, chosen, |n| {
            let way = Way::Hit(Action::Mixing(Part::Fixed(n as u8)));
            Row::new(format!("fixed {n}"), session::colors::name(n as u32), way)
        });
        let keep = ("Keep", "Gives it this color. Key: Enter");
        let leave = ("Cancel", "Closes this and keeps the color from before. Key: Esc");
        self.tell_choices(s, at, &[(0, keep), (1, leave)]);
        Focus::Key(match m.row {
            R::Fixed => format!("fixed {}", chosen.unwrap_or(0)),
            row => format!("mixing {row:?}"),
        })
    }
    fn tell_board(&self, s: &mut Sheet, b: &curves::Board) -> Option<Focus> {
        let (d, limits) = self.curves_shown()?;
        let r = room("board", Role::Dialog, format!("Drawn curve, {}", b.title));
        let at = s.room(s.frame, &r);
        s.tree.nodes[at].state |= State::MODAL;
        let what = if limits.steps { "Step" } else { "Point" };
        let points = room("board points", Role::List, format!("{what}s"));
        let all = d.points.len();
        s.list(at, &points, all, Some(b.at), |i| {
            let p = &d.points[i];
            let line = match limits.even || i + 1 == all {
                true => String::new(),
                false => p.line.name().to_lowercase(),
            };
            let part = |x: f64| say::value(&format!("{:.1}", x * 100.));
            let name = say::list([
                &*format!("{what} at {}%", part(p.at)),
                &format!("level {}%", part(p.level)),
                &line,
            ]);
            Row::new(format!("shape {i}"), name, Way::Shape(i))
        });
        let list = self.curves_list();
        let shapes = room("board shapes", Role::List, "Shapes");
        s.list(at, &shapes, list.len(), Some(b.pick), |i| {
            let a = &list[i].about;
            let name = say::list([a.name.as_str(), &a.category]);
            let way = Way::Hit(Action::Curves(curves::Part::Row(i as u16)));
            Row::new(format!("picture {i}"), name, way)
        });
        Some(Focus::Key(match b.listing {
            true => format!("picture {}", b.pick),
            false => format!("shape {}", b.at),
        }))
    }
    fn tell_bench(&self, s: &mut Sheet, b: &tables::Bench) -> Option<Focus> {
        use tables::{Face, SPOTS};
        if !self.milling() {
            return None;
        }
        let r = room("bench", Role::Dialog, b.title.clone());
        let at = s.room(s.frame, &r);
        s.tree.nodes[at].state |= State::MODAL;
        let count = self.tables_own().map_or(0, |o| o.cycles());
        let cycles = room("bench cycles", Role::List, "Cycles");
        s.list(at, &cycles, count, Some(b.at), |i| {
            let marked = if b.mark == Some(i) { "marked" } else { "" };
            let name = say::list([&*format!("Cycle {} of {count}", i + 1), marked]);
            Row::new(format!("cycle {i}"), name, Way::Cycle(i))
        });
        let part = |x: f64| say::value(&format!("{:.1}", x * 100.));
        let wave = self.tables_wave().unwrap_or_default();
        let places = room("bench wave", Role::List, "Wave");
        let spots = if wave.is_empty() { 1 } else { SPOTS };
        s.list(at, &places, spots, Some(b.spot), |i| {
            if wave.is_empty() {
                // A built-in table has no wave to show, and says so.
                let name = self.tables_point().unwrap_or_default();
                return Row::new("wave none".into(), name, Way::Mill(Face::Wave, 0));
            }
            let y = f64::from(wave[i * wave.len() / SPOTS]);
            let at = part(i as f64 / SPOTS as f64);
            let name = format!("At {at}%, level {}%", part(y));
            Row::new(format!("wave {i}"), name, Way::Mill(Face::Wave, i))
        });
        let bars = self.tables_bars();
        for (key, title, face) in [
            ("level", "Levels of harmonics", Face::Level),
            ("phase", "Phases of harmonics", Face::Phase),
        ] {
            let all = room(format!("bench {key}"), Role::List, title);
            s.list(at, &all, bars.len(), Some(b.bar - 1), |i| {
                let (level, phase) = bars[i];
                let value = match face {
                    Face::Level => format!("level {}%", part(level)),
                    _ => format!("phase {:.0} degrees", phase * 360.),
                };
                let name = format!("Harmonic {}, {value}", i + 1);
                Row::new(format!("{key} {i}"), name, Way::Mill(face, i))
            });
        }
        let list = self.tables_list();
        let all = room("bench tables", Role::List, "Wavetables");
        s.list(at, &all, list.len(), Some(b.pick), |i| {
            let a = &list[i].about;
            let name = say::list([a.name.as_str(), &a.category]);
            Row::new(format!("table {i}"), name, Way::Mill(Face::Tables, i))
        });
        Some(Focus::Key(match b.face {
            Face::Wave if spots > 1 => format!("wave {}", b.spot),
            Face::Level if !bars.is_empty() => format!("level {}", b.bar - 1),
            Face::Phase if !bars.is_empty() => format!("phase {}", b.bar - 1),
            Face::Tables => format!("table {}", b.pick),
            _ => "wave none".into(),
        }))
    }
    fn tell_browser(&self, s: &mut Sheet) -> Option<Focus> {
        use crate::session::library::query::Facet;
        let b = &self.browser;
        let at = s.room(s.frame, &self.browser_room());
        s.tree.nodes[at]
            .state
            .put(State::MODAL, self.browser_over());
        if let (Some(i), None) = (&b.inside, &b.form) {
            return Some(self.tell_inside(s, at, i));
        }
        s.entry(at, "found search", "Search the browser", &b.filter.text);
        // The window shows all columns at once, the panel one in place of the
        // results.
        let all = b.shown == Some(crate::studio::browser::Place::Popup);
        for (k, f) in Facet::ALL.iter().enumerate() {
            if !all && k != b.focus {
                continue;
            }
            let (values, chosen) = (b.column(k), b.filter.chosen(*f));
            let list = room(format!("values {k}"), Role::List, format!("Only with this {}", f.name()));
            // Without the keys no value is marked, and those in view count.
            let (mark, top) = b.values[k];
            let (mark, near) = if k == b.focus { (Some(mark), mark) } else { (None, top) };
            s.list_near(at, &list, values.len(), mark, near, |i| {
                let (name, n) = &values[i];
                let on = if chosen.contains(name) { "chosen" } else { "" };
                let name = say::list([name.as_str(), &say::count(*n as usize, "result"), on]);
                Row::new(format!("value {k} {i}"), name, Way::Value(k, i))
            });
        }
        let list = room("results", Role::List, "Results");
        s.list(at, &list, b.count(), Some(b.at), |i| {
            let item = b.found.as_ref().and_then(|f| f.item(i));
            let name = item.map_or(String::new(), |x| {
                let kind = x.what.name();
                let star = if x.favourite { "favorite" } else { "" };
                let marked = if b.marked.contains(&x.id) {
                    "marked"
                } else {
                    ""
                };
                let a = &x.about;
                say::list([a.name.as_str(), &a.category, kind, star, marked])
            });
            let mut r = Row::new(format!("found {i}"), name, Way::Found(i));
            r.about = item.map_or(String::new(), |x| x.about.comment.clone());
            if let Some(why) = item.and_then(|x| x.trouble.as_ref()) {
                (r.about, r.off) = (why.clone(), true);
            }
            r
        });
        if let Some(f) = &b.form {
            let at = s.room(s.frame, &room("form", Role::Dialog, f.title.clone()));
            s.tree.nodes[at].state |= State::MODAL;
            s.tree.nodes[at].about = say::line(&f.note);
            for (i, x) in f.fields.iter().enumerate() {
                let k = s.entry(at, &format!("input {i}"), x.name, &x.text);
                s.tree.nodes[k].about = say::line(&x.hint);
                let id = s.tree.nodes[k].id;
                if let Some(spot) = s.ways.get_mut(&id).filter(|_| i != f.at) {
                    spot.way = Way::Input(i);
                }
            }
            return Some(Focus::Key(format!("input {}", f.at)));
        }
        let found = self.searched("found", &b.filter.text, b.at, b.count());
        if b.focus < Facet::ALL.len() {
            let i = b.values[b.focus].0;
            return Some(match b.column(b.focus).is_empty() {
                true => Focus::Key(format!("values {}", b.focus)),
                false => Focus::Key(format!("value {} {i}", b.focus)),
            });
        }
        Some(found)
    }

    // ------------------------------------------------------------- the focus

    /// What a page holds besides controls: its lists and pictures. It is told
    /// whether the page has the keys or not.
    pub(super) fn tell_page(&self, s: &mut Sheet, hits: &[Hit]) -> Page {
        let mut p = Page::default();
        // Beside or below what they belong to.
        if self.stretch_shown() {
            p.stretch = Some(self.tell_stretch(s));
        }
        if self.carried_shown() {
            p.carried = self.tell_carried(s);
        }
        p.own = match () {
            _ if self.start_shown() => self.tell_start(s),
            _ if self.stock_shown() => self.tell_stock(s),
            _ if self.rows_at().is_some() => self.tell_steps(s, hits),
            _ if self.events_shown() => self.tell_events(s),
            _ if self.wave_ready() => self.tell_wave(s),
            _ if self.roll_ready() => self.tell_notes(s),
            _ if self.patch_ready() => self.tell_patch(s),
            _ if self.curve_ready() => self.tell_graph(s),
            _ => None,
        };
        self.tell_pictures(s);
        p
    }
    /// What has the keys on the pages. `p` are the places that it can be at on
    /// the page that is shown.
    pub(super) fn tell_focus(&self, s: &mut Sheet, p: Page) -> Option<Focus> {
        let first = self.layers_below().first().copied();
        match first {
            Some(Layer::Strands | Layer::Blocks) => {
                if self.arrange.strands.finder.is_some() {
                    let all = self.strand_list();
                    let items = self.strand_items(&all);
                    let f = self.arrange.strands.finder.as_ref()?;
                    self.tell_settings(s, "lane choice", &f.filter, &items, f.at);
                    return Some(self.searched("setting", &f.filter, f.at, items.len()));
                }
                let block = self.tell_blocks(s);
                return block.or_else(|| self.tell_lane(s));
            }
            Some(Layer::Pins) => return self.pins_point().map(|p| Focus::Hit(Action::Pins(p))),
            Some(Layer::Events) => return p.own.or_else(|| self.tell_events(s)),
            Some(Layer::Stretch) => return p.stretch,
            Some(Layer::Carried) => return p.carried,
            Some(Layer::Takes) if self.slot_lanes_ready() => {
                let (i, j) = (self.now.track, self.live.slot);
                let n = self.live.lanes.take;
                return Some(Focus::Hit(Grid(launch::Part::Comp(takes::Part::Take(i, j, n)))));
            }
            Some(Layer::Takes) => {
                let (i, j) = (self.now.track, self.now.clip);
                return Some(Focus::Key(format!(
                    "take {i} {j} {}",
                    self.arrange.lanes_of.take
                )));
            }
            _ => {}
        }
        let away = self.arrange.focus || self.inspector.focus;
        if p.carried.is_some() && self.carried_choosing() {
            return p.carried;
        }
        let rows = self.rows_at().is_some() && !self.start_shown() && !self.stock_shown();
        let graph = self.curve_ready() && !rows;
        let takes = if rows { self.rows_ready() } else { !away && !graph };
        if takes && p.own.is_some() {
            let notes = !rows && !self.events_shown() && !self.wave_ready() && self.roll_ready();
            let t = &self.midi.roll.tools;
            if notes && t.focus {
                let item = roll::tools::desk::rows(t.page).nth(t.row)?;
                let k = roll::Key::Desk(item.act, item.way);
                return Some(Focus::Hit(Roll(roll::Part::Do(k))));
            }
            return p.own;
        }
        if self.arrange.focus && !self.inspector.focus {
            if let (arrange::On::Time, Some(range)) = (self.arrange.on, self.arrange.range) {
                return Some(self.tell_time(s, range));
            }
            if let Some(id) = self.arrange.folder {
                return Some(Focus::Key(format!("folder {id}")));
            }
            if self.arrange.on == arrange::On::Tracks {
                return Some(Focus::Hit(Select(self.now.track)));
            }
        }
        match self.help_focus() {
            Some(Curve | Auto(envelope::Part::Do(envelope::Control::Graph))) => p.own,
            Some(a) => {
                if self.curve_page().chooser.is_some() && self.curve_ready() {
                    return p.own;
                }
                Some(Focus::Hit(a))
            }
            None => {
                let i = self.device_point().filter(|_| !away)?;
                self.device_focus()?;
                Some(Focus::Hit(Action::Device(device::Part::Handle(i))))
            }
        }
    }
    /// A place in a list that lies over the pages, or a field there.
    pub(super) fn tell_place(&self, spot: Spot) -> Option<String> {
        let d = &self.desk;
        if let Some(c) = &d.choices {
            return Some(match spot {
                Spot::Row(n) => match c.lines.get(c.top + usize::from(n))? {
                    choices::Line::Row(k) | choices::Line::Why(k, _) => format!("choices {k}"),
                    choices::Line::Head(_) => return None,
                },
                Spot::Field => "choices search".into(),
                Spot::Panel => "choices".into(),
                _ => return None,
            });
        }
        Some(match spot {
            Spot::Row(n) if d.dialog.is_some() && d.palette.is_none() => format!("item {n}"),
            Spot::Row(n) => match (&d.palette, &d.editor) {
                (Some(p), _) => format!("palette {}", p.top + n as usize),
                (_, Some(e)) => format!("shortcut {}", e.top + n as usize),
                _ => return None,
            },
            Spot::Field => match (&d.palette, &d.editor) {
                (Some(_), _) => "palette search".into(),
                (_, Some(_)) => "shortcut search".into(),
                _ if d.comment.is_some() => "comment text".into(),
                _ => "entry text".into(),
            },
            Spot::Button(n) => format!("shortcut button {n}"),
            Spot::Choice(n) => format!("choice {n}"),
            Spot::Panel => match () {
                _ if d.ask.is_some() => "question",
                _ if d.palette.is_some() => "palette",
                _ if d.dialog.is_some() => "dialog",
                _ if d.editor.is_some() => "shortcuts",
                _ if d.comment.is_some() => "comment",
                _ if d.mixing.is_some() => "mixing",
                _ => "entry",
            }
            .into(),
            Spot::Backdrop | Spot::Category(_) | Spot::Shelf | Spot::Pin(_) => return None,
        })
    }
    /// What the help says about something, in a sentence or two: about the
    /// setting or command itself, or else about the topic it is in.
    pub(super) fn help_words(&self, place: &help::Place) -> String {
        let (texts, map) = (&self.desk.help.texts, &self.desk.map);
        let a = texts.article(place);
        let is = |p: &&(Option<String>, Piece)| p.0.is_some() && p.0 == place.row;
        let own = a.pieces.iter().find(is).map(|(_, p)| match p {
            Piece::Setting { about, .. } => plain(texts, map, about),
            Piece::Command { at, about } => match help::article::keys(map, *at) {
                k if k.is_empty() => about.clone(),
                k => format!("{about} Keys: {k}"),
            },
            Piece::Control { control, at } => match (control.about(), at) {
                ("", Some(at)) => commands::registry().list[*at].about.to_string(),
                (about, _) => about.to_string(),
            },
            _ => String::new(),
        });
        let first = || {
            a.pieces.iter().find_map(|(_, p)| match p {
                Piece::Text(t) => Some(plain(texts, map, t)),
                _ => None,
            })
        };
        let own = own.filter(|t| !t.is_empty());
        own.or_else(first).unwrap_or_default()
    }
}
/// A take in a list, with what the comp makes of it.
pub(super) fn take_name(l: &takes::Lanes, t: &session::takes::Takes, n: usize) -> String {
    let used = t.comp.iter().filter(|r| r.take == Some(n as u16)).count();
    let here = match t.comp.get(l.region).map(|r| r.take) {
        Some(Some(x)) if x == n as u16 => {
            format!("heard in part {} of {}", l.region + 1, t.comp.len())
        }
        _ if used > 0 => format!("used {}", say::count(used, "time")),
        _ => "not used".into(),
    };
    let Some(take) = t.takes.get(n) else { return here };
    let marks = match take.mark {
        0 => String::new(),
        n => looper::rounds::marks_text(n),
    };
    say::list([take.name.as_str(), &here, &marks])
}
