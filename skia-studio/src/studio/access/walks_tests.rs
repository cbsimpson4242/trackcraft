// SPDX-License-Identifier: GPL-3.0-or-later
//! Each kind of picture as a reader walks it over the message bus: a patch, the
//! map of a sampler, a curve, the mixer with its meters, the launcher and a
//! question. What is read there is compared with what the program holds.
use super::*;
use crate::audio::{
    automation as auto,
    instruments::{Kind as Instrument, Patch, Zone},
    modular::Kind as Part,
};

const TABLE: &str = "org.a11y.atspi.Table";
const CELL: &str = "org.a11y.atspi.TableCell";

impl Stage {
    /// What stands directly in this one.
    fn within(&mut self, t: &Thing) -> Vec<Thing> {
        let all = self.all();
        let mut own: Vec<_> = all.into_iter().filter(|x| x.parent == t.path).collect();
        own.sort_by_key(|x| x.index);
        own
    }
    fn names(&mut self, role: &str, name: &str) -> Vec<String> {
        let t = self.find(role, name);
        self.within(&t).into_iter().map(|x| x.name).collect()
    }
    fn size(&mut self, t: &Thing) -> [i64; 2] {
        ["NRows", "NColumns"].map(|n| self.get(&t.path, TABLE, n).whole().unwrap())
    }
    fn cell(&mut self, t: &Thing, row: i32, column: i32) -> Thing {
        let args = vec![row.into(), column.into()];
        let at = self.ask(&t.path, TABLE, "GetAccessibleAt", args).remove(0);
        let path = at.items()[1].text().unwrap().to_string();
        self.thing(&path)
    }
    /// What the head of a cell is called: that of its row or its column.
    fn head(&mut self, t: &Thing, row: bool) -> String {
        let call = if row { "GetRowHeaderCells" } else { "GetColumnHeaderCells" };
        let all = self.ask(&t.path, CELL, call, vec![]).remove(0);
        let path = all.items()[0].items()[1].text().unwrap().to_string();
        self.thing(&path).name
    }
}

#[test]
fn cables_are_listed_followed_and_cut_by_keys() {
    let mut s = stage();
    s.run("go.patch");
    for name in ["saw", "filter"] {
        s.press("A");
        s.types(name);
        s.press("Enter");
    }
    let t = &s.a.now.session.tracks[s.a.now.track];
    let p = &t.lane.modular;
    let [from, to] = [0, 1].map(|i| p.nodes[i].id);
    assert_eq!(p.cables.len(), 0);
    assert_eq!(p.nodes[0].kind, Part::Saw);
    // From the output of one to the input of the other.
    let out = s.find("list item", "Saw");
    s.does(&out, "activate");
    let out = s.find("push button", "output ");
    s.does(&out, "activate");
    let into = s.find("list item", "Filter");
    s.does(&into, "activate");
    let into = s.find("push button", "input Audio");
    s.does(&into, "activate");
    let all = s.names("list", "Cables");
    assert_eq!(all.len(), 1, "{all:?}");
    assert!(all[0].starts_with("From Saw ") && all[0].contains(" to Filter Audio, 100%"), "{all:?}");
    // To its other end, and back.
    let cable = s.find("list item", "From Saw ");
    s.does(&cable, "activate");
    assert!(s.a.patch.cable.is_some());
    let at = s.a.patch.focus;
    s.press("J");
    assert_ne!(s.a.patch.focus, at);
    assert!([from, to].contains(&s.a.patch.focus.unwrap()));
    s.press("J");
    assert_eq!(s.a.patch.focus, at);
    // Its amount, and then away with it.
    let cable = s.find("list item", "From Saw ");
    let n = steps(&s.a);
    s.act(&cable, "decrement");
    s.settle();
    assert_eq!(steps(&s.a), n + 1);
    let less = &s.names("list", "Cables")[0];
    assert!(less.ends_with('%') && !less.ends_with(" 100%"), "{less}");
    s.press("Delete");
    assert!(s.a.now.session.tracks[s.a.now.track].lane.modular.cables.is_empty());
    s.run("edit.undo");
    assert_eq!(s.a.now.session.tracks[s.a.now.track].lane.modular.cables.len(), 1);
}

#[test]
fn zones_are_a_table_that_keys_change() {
    let mut a = song();
    let mut patch = Patch::new(Instrument::Sampler);
    for (i, (low, high)) in [(36, 47), (48, 72)].into_iter().enumerate() {
        let mut z = Zone::new(format!("Hit {}", i + 1), 0, 24_000, 48);
        (z.low, z.high, z.soft, z.loud) = (low, high, 1, 100);
        patch.zones.push(z);
    }
    let mut seq = session::Sequence::new(120, 2);
    seq.play_with(patch);
    let bank = vec![session::bank::keep(&vec![0.; 48_000]).unwrap()];
    a.now.session.tracks[0] =
        session::sequence::instrument_track("Notes".into(), seq, 0, bank).unwrap();
    a.now.track = 0;
    a.open_instrument().unwrap();
    let mut s = Stage::new(a);
    let t = s.find("table", "Zones");
    // With a row and a column of heads.
    assert_eq!(s.size(&t), [3, 8]);
    let low = s.cell(&t, 2, 1);
    assert_eq!((low.name.as_str(), low.role.as_str()), ("C 3", "table cell"));
    assert_eq!(s.head(&low, false), "Lowest key");
    let row = s.head(&low, true);
    assert_eq!(row, "Zone 2 Hit 2, keys C 3 to C 5, velocities 1 to 100");
    let n = steps(&s.a);
    s.act(&low, "increment");
    s.settle();
    assert_eq!(steps(&s.a), n + 1);
    let zones = |s: &Stage| {
        let t = &s.a.now.session.tracks[0];
        t.lane.sequence.as_ref().unwrap().patch.as_ref().unwrap().zones.clone()
    };
    assert_eq!((zones(&s)[1].low, zones(&s)[0].low), (49, 36));
    assert_eq!(s.cell(&t, 2, 1).name, "C sharp 3");
    let loud = s.cell(&t, 1, 4);
    s.act(&loud, "decrement");
    s.settle();
    assert_eq!(zones(&s)[0].loud.to_string(), s.cell(&t, 1, 4).name);
    assert!(zones(&s)[0].loud < 100);
}

#[test]
fn points_of_a_curve_are_listed_with_time_and_value() {
    let mut a = song();
    let points = vec![
        auto::Point::new(0, 0.25, auto::Shape::Linear),
        auto::Point::new(96_000, 0.5, auto::Shape::Linear),
        auto::Point::new(192_000, 0.75, auto::Shape::Linear),
    ];
    let own = auto::Owner::Track(0);
    auto::store(&mut a.now.session, own, &auto::Param::Balance, points).unwrap();
    a.action(Tab(Tab::Tools(10))).unwrap();
    let mut s = Stage::new(a);
    s.a.curve_select(auto::Param::Balance);
    s.settle();
    let all = s.names("list", "Points of Mixer, Pan");
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(all[0].starts_with("Point 1, bar 1, "), "{all:?}");
    assert!(all[2].starts_with("Point 3, bar 3"), "{all:?}");
    let two = s.find("list item", "Point 2, ");
    s.does(&two, "activate");
    let n = steps(&s.a);
    s.act(&two, "increment");
    s.settle();
    assert_eq!(steps(&s.a), n + 1);
    let now = s.a.strand_points(own, &auto::Param::Balance);
    assert!(now[1].value > 0.5 && now[0].value == 0.25, "{now:?}");
    assert_ne!(s.names("list", "Points of Mixer, Pan")[1], all[1]);
}

#[test]
fn strips_have_meters_and_say_who_sends_to_whom() {
    let mut a = song();
    let echo = a.now.session.routing.add("Echo").unwrap();
    let sends = &mut a.now.session.tracks[0].lane.routing.sends;
    sends.push(crate::audio::routing::Send {
        bus: echo,
        level: 0.5,
        pre: true,
    });
    a.arrange_refresh();
    let mut s = Stage::new(a);
    s.run("go.mixer");
    let name = s.a.now.session.tracks[0].lane.name.clone();
    let strip = s.find("panel", &name);
    let inside = s.within(&strip);
    let level = inside.iter().find(|t| t.role == "level bar").unwrap();
    assert_eq!(s.value(level), "silent");
    let n = s.a.mixer.strips.iter().position(|x| x.lane == mixer::Lane::Track(0)).unwrap();
    s.a.mixer.tracks[0].peak = 0.5;
    s.a.mixer.tracks[0].hold = 0.5;
    s.settle();
    // It falls with the time, and the highest point stays for a while.
    let said = s.value(level);
    assert!(said.contains("highest lately -6 decibels"), "{said}");
    let links = inside.iter().find(|t| t.name == "Connections").unwrap();
    let own = s.within(links);
    assert_eq!(own[1].name, "Sends to Echo, -6 decibels, before the fader");
    let bus = s.find("panel", "Echo, bus");
    let links = s.within(&bus).into_iter().find(|t| t.name == "Connections").unwrap();
    let back = s.within(&links);
    let text = format!("{name} sends here, -6 decibels, before the fader");
    let back = back.iter().find(|t| t.name == text).expect("the sender is told").clone();
    // From one end to the other.
    s.does(&back, "activate");
    assert_eq!(s.a.mixer.at, n);
}

#[test]
fn the_launcher_is_a_table_of_tracks_and_scenes() {
    let mut a = song();
    a.slots_with_automation().unwrap();
    a.action(Tab(Tab::Tools(9))).unwrap();
    let mut s = Stage::new(a);
    let t = s.find("table", "Tracks and scenes");
    let [rows, columns] = s.size(&t);
    assert!(rows > 1 && columns > 1, "{rows} {columns}");
    let all = s.within(&t);
    let slot = all.iter().find(|x| x.name.starts_with("Scene 1, Rise, ")).unwrap().clone();
    assert_eq!(slot.role, "table cell");
    assert!(s.head(&slot, true).starts_with("Echo"));
    assert!(s.head(&slot, false).starts_with("Scene 1") || s.head(&slot, false).contains('1'));
}

#[test]
fn a_question_is_read_and_answered() {
    let mut s = stage();
    s.a.ask(entry::Ask {
        matter: entry::Matter::KeySet("Mine".into()),
        title: "Delete the shortcuts Mine?".into(),
        lines: vec!["This cannot be undone.".into()],
        choices: vec!["Delete", "Cancel"],
        at: 1,
    });
    s.settle();
    let d = s.find("dialog", "Delete the shortcuts Mine?");
    assert_eq!(d.about, "This cannot be undone.");
    let all = s.within(&d);
    let said: Vec<_> = all.iter().map(|t| (t.name.as_str(), t.about.is_empty())).collect();
    assert_eq!(said, [("Delete", false), ("Cancel", false)]);
    assert_eq!(s.focused().name, "Cancel");
    s.press("Esc");
    assert_eq!(s.all().iter().filter(|t| t.role == "dialog").count(), 0);
    assert!(s.focused().is("focused"));
}

/// Nothing is worked out for a reader who is not there, however much moves.
#[test]
fn nobody_who_listens_means_no_work() {
    let mut s = Stage::quiet(song(), false);
    let before = s.a.access.makes;
    for k in 0..50 {
        s.a.mixer.master.peak = k as f32 / 50.;
        s.a.status = format!("Exporting Song.wav • {k}%").into();
        s.a.access_tick();
    }
    assert_eq!(s.a.access.makes, before);
    assert!(crate::paint::words::taken().words().is_empty());
}

/// A meter that jumps about is asked for and not read out: of a hundred changes
/// only those over full scale are said, and those but once in a while.
#[test]
fn a_moving_meter_is_quiet_until_it_clips() {
    let mut s = stage();
    s.run("go.mixer");
    s.r.events.clear();
    let mut now = Instant::now();
    for k in 0..100u32 {
        now += Duration::from_millis(50);
        s.a.access.clock = Some(now);
        s.a.mixer.tracks[0].peak = (k * 37 % 100) as f32 / 100.;
        s.a.mixer.master.peak = (k * 61 % 100) as f32 / 100.;
        s.settle();
    }
    let all = std::mem::take(&mut s.r.events);
    assert!(all.is_empty(), "{} events, first {:?}", all.len(), all.first());
    for k in 0..20 {
        now += Duration::from_millis(50);
        s.a.access.clock = Some(now);
        s.a.mixer.tracks[0].peak = 1.1 + k as f32 / 100.;
        s.a.mixer.tracks[0].clip = true;
        s.settle();
    }
    let said = s.heard();
    let clips: Vec<_> = said.iter().filter(|t| t.contains("Clipped: ")).collect();
    assert_eq!((clips.len(), said.len()), (1, 1), "{said:?}");
}

#[test]
fn what_moves_a_control_is_told_with_it() {
    use crate::{
        audio::modulation,
        session::control::{Goal, Mapping, Signal, Source},
    };
    let mut a = song();
    a.sway_add(modulation::Kind::Lfo).unwrap();
    let mut s = Stage::new(a);
    s.run("go.mixer");
    let pan = |s: &mut Stage| {
        let name = s.a.now.session.tracks[0].lane.name.clone();
        let strip = s.find("panel", &name);
        s.within(&strip).into_iter().find(|t| t.name == "Pan").unwrap().about
    };
    assert!(!pan(&mut s).contains("Moved by"), "{}", pan(&mut s));
    let own = auto::Owner::Track(0);
    let points = vec![
        auto::Point::new(0, 0.25, auto::Shape::Linear),
        auto::Point::new(96_000, 0.5, auto::Shape::Linear),
    ];
    let param = auto::Param::Balance;
    auto::store(&mut s.a.now.session, own, &param, points).unwrap();
    s.settle();
    assert!(pan(&mut s).ends_with("Moved by its automation curve."), "{}", pan(&mut s));
    let list = &s.a.now.session.tracks[0].lane.modulation.list;
    let (id, title) = (list[0].id, s.a.now.session.tracks[0].lane.modulation.title(list[0].id));
    modulation::assign(&mut s.a.now.session, own, id, 0, &param, 0.25).unwrap();
    let from = Source { port: String::new(), channel: None, signal: Signal::Cc(20) };
    let heard = Mapping::new(from, Goal::Selected(param.clone()));
    let control = heard.from.signal.name();
    s.a.now.session.mappings.push(heard);
    s.settle();
    let all = format!("Moved by its automation curve, {title} by 25% and the controller {control}.");
    assert!(pan(&mut s).ends_with(&all), "{} and not {all}", pan(&mut s));
}

/// The recording of a zone is a list of its markers, and its slices are a table.
#[test]
fn markers_and_slices_are_lists_that_keys_change() {
    let mut a = song();
    let mut patch = Patch::new(Instrument::Sampler);
    let mut z = Zone::new("Hits".into(), 0, 48_000, 48);
    z.marks = vec![12_000, 24_000];
    patch.zones.push(z);
    let mut seq = session::Sequence::new(120, 2);
    seq.play_with(patch);
    let bank = vec![session::bank::keep(&vec![0.; 96_000]).unwrap()];
    a.now.session.tracks[0] =
        session::sequence::instrument_track("Notes".into(), seq, 0, bank).unwrap();
    a.now.track = 0;
    a.open_instrument().unwrap();
    let mut s = Stage::new(a);
    let zone = |s: &Stage| {
        let t = &s.a.now.session.tracks[0];
        t.lane.sequence.as_ref().unwrap().patch.as_ref().unwrap().zones[0].clone()
    };
    // Two pages on is the recording.
    for _ in 0..2 {
        s.a.midi_tool(0, 1).unwrap();
    }
    s.settle();
    let list = s.find("list", "Markers of Hits");
    let names: Vec<_> = s.all().into_iter().filter(|t| t.parent == list.path).collect();
    let said: Vec<_> = names.iter().map(|t| t.name.as_str()).collect();
    let want = [
        "Start, 0 seconds",
        "End, 1 second",
        "Slice 2, 0.25 seconds",
        "Slice 3, 0.5 seconds",
    ];
    assert_eq!(said, want);
    let n = steps(&s.a);
    s.act(&names[2], "increment");
    s.settle();
    assert_eq!(steps(&s.a), n + 1);
    // A hundredth of what is in view.
    assert_eq!(zone(&s).marks, [12_480, 24_000]);
    for _ in 0..2 {
        s.a.midi_tool(0, 1).unwrap();
    }
    s.settle();
    let t = s.find("table", "Slices of Hits");
    assert_eq!(s.size(&t), [4, 4]);
    let value = s.cell(&t, 2, 1);
    assert_eq!((value.name.as_str(), s.head(&value, false).as_str()), ("0%", "Value 1"));
    assert_eq!(s.head(&value, true), "Slice 2, 0.26 seconds to 0.5 seconds");
    s.act(&value, "increment");
    s.settle();
    assert_eq!(zone(&s).worth(1)[0], 0.05);
    assert_eq!(steps(&s.a), n + 2);
}
