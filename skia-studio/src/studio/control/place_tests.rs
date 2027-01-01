// SPDX-License-Identifier: GPL-3.0-or-later
//! What scripts and messages reach beyond the strips and knobs: chains in
//! containers, the browser, windows, the cue and the crossfader, deactivation
//! and the tempo map. Every place is used the way that a script uses it.
use super::{
    places::Place as Row,
    reach::{Cursor, Reach},
    script::{
        run::{Index, World},
        Value,
    },
    *,
};
use crate::{
    audio::{
        routing::{Bus, Side},
        sound::{Kind as Sound, Module},
    },
    session::tempo::{Bpm, Point, QUARTER},
    studio::browser::tests::{begin, settle},
};

/// A program, and somebody who moves it: a script, or a client far away.
pub(super) struct Hand {
    pub(super) a: Studio,
    pub(super) c: Cursor,
    pub(super) far: bool,
}
/// What a script reads at a place of a running program.
pub(in crate::studio) fn read_at(a: &mut Studio, path: &str) -> String {
    let empty = Studio::from_session(Default::default(), "Test".into());
    let mut hand = Hand::new(std::mem::replace(a, empty));
    let text = hand.text(path);
    *a = hand.a;
    text
}
impl Hand {
    pub(super) fn new(a: Studio) -> Self {
        Self {
            a,
            c: Cursor::default(),
            far: false,
        }
    }
    /// The song as a file would hold it.
    pub(super) fn stored(&self) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.tcs");
        self.a.now.session.save(&file, false).unwrap();
        std::fs::read(file).unwrap()
    }
    pub(super) fn on<T>(
        &mut self,
        path: &str,
        f: impl FnOnce(&mut Reach<'_>, &'static Row, &[Index]) -> T,
    ) -> T {
        // Numbers in the path stand for themselves.
        let part = |p: &str| p.parse::<i64>().map_or(p.to_string(), |_| "#".into());
        let general: Vec<String> = path.split('.').map(part).collect();
        let general = general.join(".");
        let place = places::all().iter().find(|p| p.path == general);
        let place = place.unwrap_or_else(|| panic!("no place {general}"));
        let at: Vec<Index> = path
            .split('.')
            .filter_map(|p| p.parse().ok().map(Index::Num))
            .collect();
        let mut notes = vec![];
        let mut reach = Reach::new(&mut self.a, &mut self.c, Instant::now(), &mut notes);
        reach.far = self.far;
        f(&mut reach, place, &at)
    }
    pub(super) fn get(&mut self, path: &str) -> Value {
        self.on(path, |r, p, at| r.read(p, at, Default::default()))
            .unwrap_or_else(|e| panic!("{path}: {e}"))
    }
    pub(super) fn num(&mut self, path: &str) -> f64 {
        match self.get(path) {
            Value::Num(n) => n,
            v => panic!("{path} is {}", v.show()),
        }
    }
    pub(super) fn yes(&mut self, path: &str) -> bool {
        self.get(path).yes()
    }
    pub(super) fn text(&mut self, path: &str) -> String {
        self.get(path).show()
    }
    pub(super) fn put(&mut self, path: &str, v: impl Into<Value>) {
        let v = v.into();
        self.on(path, |r, p, at| r.write(p, at, Default::default(), &v))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    pub(super) fn act(&mut self, path: &str, args: &[Value]) {
        self.on(path, |r, p, at| r.act(p, at, args))
            .unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    pub(super) fn command(&mut self, id: &str) {
        let place = places::find(&[Some("command"), None]).expect("commands");
        let mut notes = vec![];
        let mut reach = Reach::new(&mut self.a, &mut self.c, Instant::now(), &mut notes);
        reach
            .act(place, &[Index::Text(id.into())], &[])
            .expect("a command");
    }
}

#[test]
fn strips_go_on_the_cue_to_a_side_and_to_rest() -> Result<()> {
    let mut a = Studio::new(None)?;
    let bus = Bus {
        id: 4,
        name: "Hall".into(),
        ..Default::default()
    };
    a.now.session.routing.buses.push(bus);
    a.tidy();
    let mut h = Hand::new(a);
    let before = h.stored();
    let steps = h.a.undo.len();
    for strip in ["tracks.2", "bus.1"] {
        let of = |f: &str| format!("{strip}.{f}");
        assert!(!h.yes(&of("cue")) && h.yes(&of("active")) && h.num(&of("side")) == 0.);
        h.put(&of("cue"), true);
        // The same again changes nothing, and is no step.
        h.put(&of("cue"), true);
        h.put(&of("side"), 2.);
        h.put(&of("side"), 2.);
        h.put(&of("active"), false);
        h.put(&of("active"), false);
        assert!(h.yes(&of("cue")) && !h.yes(&of("active")) && h.num(&of("side")) == 2.);
    }
    let s = &h.a.now.session;
    let (l, b) = (&s.tracks[1].lane, &s.routing.buses[0]);
    assert!(l.routing.cue && l.routing.side == Some(Side::B) && l.rest.track);
    assert!(b.cue && b.side == Some(Side::B) && b.off);
    assert_eq!(h.a.undo.len(), steps + 6);
    for _ in 0..6 {
        h.act("history.undo", &[]);
    }
    assert!(h.stored() == before);
    // What the master has for them.
    for (path, v) in [
        ("master.crossfader", 0.25),
        ("master.cue_level", 0.3),
        ("master.cue_mix", 0.75),
    ] {
        h.put(path, v);
        assert!((h.num(path) - v).abs() < 1e-3, "{path}");
    }
    let m = &h.a.now.session.routing.master;
    assert!((m.fade - 0.25).abs() < 1e-3 && (m.blend - 0.75).abs() < 1e-3);
    Ok(())
}

#[test]
fn the_tempo_goes_by_the_map_and_its_rule_for_controls() -> Result<()> {
    let mut a = Studio::new(None)?;
    let point = |beat: u64, bpm, ramp| Point {
        at: beat * QUARTER,
        bpm: Bpm::near(bpm),
        ramp,
    };
    let meters = a.now.session.meters();
    let map = [point(0, 90., true), point(16, 180., false)];
    a.now.session.retime(&map, &meters)?;
    a.tidy();
    let mut h = Hand::new(a);
    // Places on a ramp are where the map has them.
    for beat in [0., 3., 8., 20.] {
        h.put("transport.position", beat);
        let map = h.a.now.session.sections();
        let there = session::tempo::frame(&map, beat);
        assert_eq!(h.a.cursor, there.min(h.a.now.session.end()));
        assert!((h.num("transport.position") - beat).abs() < 1e-3, "{beat}");
    }
    let steps = h.a.undo.len();
    for bpm in [100., 111.1, 97.3] {
        h.put("transport.tempo", bpm);
    }
    // It is told at once, and the project goes along when the control rests.
    assert!((h.num("transport.tempo") - 97.3).abs() < 0.01);
    assert_eq!(h.a.undo.len(), steps);
    h.a.tempo_settled(Instant::now() + Duration::from_secs(5))?;
    assert_eq!(h.a.undo.len(), steps + 1);
    assert!((h.num("transport.tempo") - 97.3).abs() < 0.01);
    let points = h.a.now.session.points();
    assert_eq!(points.len(), 2);
    assert!((points[1].bpm.f64() - 97.3).abs() < 0.01 && points[0].ramp);
    // Beyond the ends is the end.
    h.put("transport.tempo", 1e9);
    assert_eq!(h.num("transport.tempo"), 666.);
    Ok(())
}

#[test]
fn a_device_in_a_chain_is_gone_to_turned_and_deactivated() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut split = Module::new(Sound::BandSplit);
    split.chains[1] = vec![Module::new(Sound::Eq), Module::new(Sound::DelayPlus)];
    let l = &mut a.now.session.tracks[0].lane;
    l.sound = Default::default();
    l.sound.enabled = true;
    l.sound.insert(None, split)?;
    a.tidy();
    let split = a.now.session.tracks[0].lane.sound.modules[0].id;
    let at = remote::places(&a.now.session.tracks[0].lane)
        .iter()
        .position(|p| p.0 == remote::Place::Module(split))
        .context("the split")?;
    a.now.track = 0;
    let mut h = Hand::new(a);
    h.put("device.number", at + 1);
    assert!(h.yes("device.holds") && h.num("device.depth") == 0.);
    h.act("device.into", &[]);
    assert!(!h.yes("device.holds") && h.num("device.depth") == 1.);
    h.act("device.next_beside", &[]);
    let name = h.text("device.name");
    // The knobs are those of the device in there.
    let old = h.num("device.knob.1");
    h.put("device.knob.1", if old < 0.5 { 1. } else { 0. });
    assert!((h.num("device.knob.1") - old).abs() > 0.3);
    assert!(h.yes("device.active"));
    h.put("device.active", false);
    assert!(!h.yes("device.active"));
    let m = &h.a.now.session.tracks[0].lane.sound.modules[0].chains[1];
    assert!(m[1].off && !m[0].off);
    h.act("history.undo", &[]);
    assert!(h.yes("device.active"));
    // The last of its chain stays where it is and says so.
    h.act("device.next_beside", &[]);
    assert_eq!(h.text("device.name"), name);
    assert!(h.a.status.contains("last"), "{}", h.a.status);
    h.act("device.out", &[]);
    // An edit gives older notes clips of their own, and with them their
    // instrument a place ahead of all devices. The cursor went along.
    let l = &h.a.now.session.tracks[0].lane;
    let now = remote::places(l);
    let new = now.iter().filter(|p| p.0 == remote::Place::Instrument).count();
    let at = at + new;
    assert_eq!(now[at].0, remote::Place::Module(split));
    assert_eq!(h.num("device.number"), at as f64 + 1.);
    // What is no device is neither on nor off.
    let last = h.num("device.count");
    h.put("device.number", last);
    assert!(matches!(h.get("device.active"), Value::None));
    h.put("device.active", false);
    h.act("device.next_preset", &[]);
    assert!(
        h.a.status.contains("Presets are for devices"),
        "{}",
        h.a.status
    );
    Ok(())
}

#[test]
fn the_browser_finds_tries_and_puts_presets_in_place() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let more = dir.path().join("more");
    std::fs::create_dir_all(&more)?;
    let mut a = Studio::new(None)?;
    a.now.session.save(&more.join("Whole song.tcs"), false)?;
    let l = &mut a.now.session.tracks[0].lane;
    l.sound = Default::default();
    l.sound.enabled = true;
    l.sound.insert(None, Module::new(Sound::ReverbPlus))?;
    a.tidy();
    a.now.track = 0;
    a.prefs.set.browser.folders = vec![more];
    begin(&mut a, dir.path());
    let id = a.now.session.tracks[0].lane.sound.modules[0].id;
    let at = remote::places(&a.now.session.tracks[0].lane)
        .iter()
        .position(|p| p.0 == remote::Place::Module(id));
    let mut h = Hand::new(a);
    h.put("device.number", at.context("the reverb")? + 1);
    let settings = |h: &Hand| {
        h.a.now.session.tracks[0].lane.sound.modules[0]
            .params
            .clone()
    };
    let before = h.stored();
    for far in [false, true] {
        h.far = far;
        let steps = h.a.undo.len();
        // Over the device: what is chosen is tried, and goes again.
        h.act("device.replace", &[]);
        settle(&mut h.a)?;
        assert!(h.yes("browser.open") && h.num("browser.count") > 2.);
        h.put("browser.number", 3);
        settle(&mut h.a)?;
        assert_eq!(h.num("browser.number"), 3.);
        assert!(h.a.trial_on(), "{}", h.a.status);
        h.act("browser.cancel", &[]);
        settle(&mut h.a)?;
        assert!(!h.yes("browser.open") && h.stored() == before);
        // And stays once it is wanted, as one step.
        h.act("device.replace", &[]);
        settle(&mut h.a)?;
        h.act("browser.next", &[]);
        h.act("browser.next", &[]);
        h.act("browser.previous", &[]);
        settle(&mut h.a)?;
        let name = h.text("browser.name");
        h.act("browser.commit", &[]);
        settle(&mut h.a)?;
        assert!(h.a.status.contains(&name), "{name}: {}", h.a.status);
        assert!(!h.a.trial_on() && h.stored() != before);
        assert_eq!(h.a.undo.len(), steps + 1);
        h.act("history.undo", &[]);
        assert!(h.stored() == before);
        // One preset after the other, without the browser.
        h.act("device.next_preset", &[]);
        settle(&mut h.a)?;
        let first = settings(&h);
        // The first one gave the notes of this old track an instrument, ahead
        // of the device that is stepped through.
        assert!(h.text("device.name").contains("Reverb"));
        h.act("device.next_preset", &[]);
        settle(&mut h.a)?;
        assert_ne!(settings(&h), first, "{}", h.a.status);
        h.act("device.previous_preset", &[]);
        settle(&mut h.a)?;
        assert_eq!(settings(&h), first);
        for _ in 0..3 {
            h.act("history.undo", &[]);
        }
        assert!(h.stored() == before);
        h.put("device.number", at.unwrap() + 1);
    }
    // Beside the arrangement it leaves the keys alone, and finds by a text.
    h.put("browser.open", true);
    assert!(h.yes("browser.open") && !h.a.browsing());
    h.put("browser.search", "Whole song");
    settle(&mut h.a)?;
    assert_eq!(h.text("browser.search"), "Whole song");
    assert_eq!(
        (h.num("browser.count"), h.text("browser.name")),
        (1., "Whole song".into())
    );
    // A project is a file, and opened by nobody who is far away.
    let tabs = h.a.tab_count();
    h.act("browser.commit", &[]);
    assert!(
        h.a.status.contains("at the computer itself"),
        "{}",
        h.a.status
    );
    h.act("browser.try", &[]);
    assert!(
        h.a.status.contains("at the computer itself"),
        "{}",
        h.a.status
    );
    settle(&mut h.a)?;
    assert!(h.a.tab_count() == tabs && h.a.job.is_none());
    h.put("browser.open", false);
    assert!(!h.yes("browser.open"));
    // Nothing opens only to be closed.
    h.act("browser.cancel", &[]);
    assert!(!h.yes("browser.open"));
    Ok(())
}

#[test]
fn pages_open_in_the_window_that_a_script_asks_for() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.refresh_tools(740.);
    a.window_open(2)?;
    let mut h = Hand::new(a);
    assert_eq!((h.num("window.count"), h.num("window.number")), (2., 2.));
    h.put("window.number", 1);
    assert_eq!(h.num("window.number"), 1.);
    // The program decides at first: where the keys are.
    h.command("go.time");
    assert_eq!(h.num("window.number"), 1.);
    h.put("window.pages", 2);
    h.command("go.sound");
    assert_eq!(h.num("window.number"), 2.);
    assert_eq!(h.a.tab, Tab::Tools(6));
    h.put("window.pages", 1);
    h.command("go.midi");
    assert_eq!((h.num("window.number"), h.a.tab), (1., Tab::Tools(3)));
    // One that is not open is refused, and the page stays where it was.
    h.put("window.pages", 3);
    h.command("go.sound");
    assert!(h.a.status.contains("not open"), "{}", h.a.status);
    assert_eq!(h.a.tab, Tab::Tools(3));
    h.act("window.next", &[]);
    assert_eq!(h.num("window.number"), 2.);
    h.act("window.send", &[3.0.into()]);
    assert_eq!((h.num("window.count"), h.num("window.number")), (3., 3.));
    // Other commands do not ask for a window.
    h.put("window.pages", 1);
    h.command("transport.click");
    assert_eq!(h.num("window.number"), 3.);
    // Another project comes, and what was asked for stays.
    h.c.moved_on();
    assert_eq!(h.num("window.pages"), 1.);
    Ok(())
}

/// Comments are between people. No place has them.
#[test]
fn comments_are_out_of_reach() {
    for p in places::all() {
        let says = format!("{} {}", p.path, p.about).to_lowercase();
        assert!(!says.contains("comment"), "{}", p.path);
    }
}
/// Devices come and go ahead of the one in focus, which stays there. Where it
/// goes itself, its number is what is left.
#[test]
fn the_cursor_stays_on_its_device_while_others_come_and_go() -> Result<()> {
    for own in [false, true] {
        let mut a = Studio::new(None)?;
        a.now.track = 0;
        let l = &mut a.now.session.tracks[0].lane;
        l.sound = Default::default();
        l.sound.enabled = true;
        for kind in [Sound::Chorus, Sound::ReverbPlus, Sound::Clipper] {
            l.sound
                .insert(l.sound.len().checked_sub(1), Module::new(kind))?;
        }
        // Older notes get their instrument among the devices with the first
        // edit. Here only the edits below change the list.
        a.now.session.use_phrases_everywhere()?;
        a.tidy();
        let mut h = Hand::new(a);
        if own {
            h.c = Cursor::own(0);
        }
        let count = h.num("device.count") as usize;
        let at = (1..=count).find(|n| {
            h.put("device.number", *n);
            h.text("device.name").contains("Reverb")
        });
        let at = at.context("no reverb")?;
        let edit = |h: &mut Hand, f: &dyn Fn(&mut Session) -> Result<()>| {
            h.a.arrange_mark("Devices", |s| f(s))
        };
        edit(&mut h, &|s| {
            let l = &mut s.tracks[0].lane;
            l.sound.insert(None, Module::new(Sound::Clipper))?;
            l.sound.modules.rotate_right(1);
            Ok(())
        })?;
        assert_eq!(h.num("device.number") as usize, at + 1);
        assert!(h.text("device.name").contains("Reverb"));
        h.act("history.undo", &[]);
        assert_eq!(h.num("device.number") as usize, at);
        assert!(h.text("device.name").contains("Reverb"));
        edit(&mut h, &|s| {
            let modules = &mut s.tracks[0].lane.sound.modules;
            modules.retain(|m| m.kind != Sound::ReverbPlus);
            Ok(())
        })?;
        assert_eq!(h.num("device.number") as usize, at);
        assert!(!h.text("device.name").contains("Reverb"));
    }
    Ok(())
}

/// Clips, lanes and the shared session, as a script finds them.
#[test]
fn clips_lanes_and_the_session_are_within_reach() -> Result<()> {
    use crate::audio::automation::{self as auto, Param, Point, Shape};
    let mut a = Studio::new(None)?;
    a.now.session.use_phrases_everywhere()?;
    let found = a.now.session.tracks.iter().enumerate().find_map(|(i, t)| {
        let plain = |c: &session::Clip| !(c.is_blank() || c.loops() || c.linked());
        Some((i, t.lane.clips.iter().position(plain)?))
    });
    let (i, k) = found.context("no clip")?;
    (a.now.track, a.now.clip) = (i, k);
    let curve = vec![Point::new(0, 0.2, Shape::Linear), Point::new(96_000, 0.8, Shape::Linear)];
    auto::store(&mut a.now.session, Owner::Track(i), &Param::Volume, curve)?;
    a.tidy();
    let mut h = Hand::new(a);
    let before = h.stored();
    let steps = h.a.undo.len();
    // The clip that is selected.
    assert!(h.yes("clip.exists") && !h.yes("clip.loop") && !h.yes("clip.linked"));
    assert!(h.num("clip.length") > 0.);
    h.put("clip.loop", true);
    h.put("clip.loop", true);
    assert!(h.yes("clip.loop"), "{}", h.a.status);
    assert_eq!(h.a.undo.len(), steps + 1);
    h.put("clip.loop", false);
    assert!(!h.yes("clip.loop"));
    // A track that listens, or not, and its own way of writing.
    let of = |f: &str| format!("tracks.{}.{f}", i + 1);
    assert!(h.yes(&of("reading")) && h.num(&of("writing")) == 0.);
    h.put(&of("reading"), false);
    assert!(!h.yes(&of("reading")) && h.a.now.session.tracks[i].lane.strands.deaf);
    h.put(&of("reading"), true);
    h.put(&of("writing"), 2.);
    assert_eq!((h.num(&of("writing")), h.num("transport.writing")), (2., 0.));
    h.put(&of("writing"), 0.);
    // Moved by hand, and handed back.
    for back in [of("hand_back"), "transport.hand_back".into()] {
        assert!(!h.yes(&of("strays")) && !h.yes("transport.strays"));
        // With nothing to hand back nothing happens.
        let steps = h.a.undo.len();
        h.act(&back, &[]);
        assert_eq!(h.a.undo.len(), steps);
        h.a.strand_hand(Owner::Track(i), Param::Volume);
        assert!(h.yes(&of("strays")) && h.yes("transport.strays"));
        h.act(&back, &[]);
    }
    assert!(!h.yes("transport.strays"));
    while h.a.undo.len() > steps {
        h.act("history.undo", &[]);
    }
    assert!(h.stored() == before);
    // Nobody is in a session by itself, and no one far away can begin one.
    assert!(!h.yes("sync.on") && h.num("sync.members") == 0.);
    h.far = true;
    let sent = h.on("sync.on", |r, p, at| {
        r.write(p, at, Default::default(), &true.into())
    });
    assert!(sent.is_err() && !h.yes("sync.on"));
    assert!(!h.a.sync.prefs.session);
    Ok(())
}

/// What a clip holds, and which clips a recording makes.
#[test]
fn kinds_of_clips_are_within_reach() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.tracks = vec![session::create("Voice".into(), |w| {
        (0..96_000).try_for_each(|_| Ok(w.write_sample(0.1)?))
    })?];
    (a.now.track, a.now.clip) = (0, 0);
    a.now.session.use_phrases_everywhere()?;
    a.tidy();
    let mut h = Hand::new(a);
    assert!(h.yes("clip.audio") && h.yes("clip.devices"));
    let steps = h.a.undo.len();
    h.put("clip.devices", false);
    h.put("clip.devices", false);
    assert!(!h.yes("clip.devices") && h.a.now.session.tracks[0].lane.clips[0].past);
    assert_eq!(h.a.undo.len(), steps + 1);
    // Nobody turns audio into notes from outside.
    let sent = h.on("clip.audio", |r, p, at| r.write(p, at, Default::default(), &false.into()));
    assert!(sent.is_err() && h.yes("clip.audio") && h.a.undo.len() == steps + 1);
    assert_eq!(h.num("tracks.1.records"), 0.);
    h.put("tracks.1.records", 3.);
    let wanted = h.a.now.session.tracks[0].lane.record.takes;
    assert_eq!(wanted, session::takes::Wanted::Both);
    assert_eq!(h.num("tracks.1.records"), 3.);
    Ok(())
}
/// Layers and pads are counted from left to right with all of them unfolded.
#[test]
fn layers_and_pads_of_the_track_are_reached() -> Result<()> {
    use crate::session::{rig::Kind as Rig, Lane};
    let mut a = Studio::new(None)?;
    let (top, own) = (crate::session::rig::Way::default(), 0);
    let seq = a.now.session.tracks[own].sequence()?;
    a.now.session.reinstrument(own, seq, vec![])?;
    let t = &mut a.now.session.tracks[own];
    t.add_rig(top, Rig::Layers, 0)?;
    for name in ["Low", "High"] {
        t.add_cell(top, None, Lane::cell(name.into()))?;
    }
    a.now.track = own;
    a.rebuild()?;
    let mut h = Hand::new(a);
    let before = h.stored();
    let steps = h.a.undo.len();
    assert_eq!(h.num("layers.count"), 3.);
    assert!(h.yes("layer.3.exists") && !h.yes("layer.4.exists"));
    assert_eq!(h.text("layer.2.name"), "Low");
    assert!(matches!(h.get("layer.4.mute"), Value::None));
    assert!((h.num("layer.2.level") - 0.5).abs() < 1e-3);
    // The same again changes nothing, and is no step.
    for _ in 0..2 {
        h.put("layer.2.mute", true);
        h.put("layer.3.solo", true);
        h.put("layer.1.active", false);
    }
    let cell = |h: &Hand, i: usize| h.a.now.session.tracks[0].lane.rig.as_ref().unwrap().cells[i].clone();
    assert!(cell(&h, 1).lane.mute && cell(&h, 2).lane.solo && cell(&h, 0).off);
    assert!(!h.a.now.session.tracks[0].lane.solo);
    assert_eq!(h.a.undo.len(), steps + 3);
    h.put("layer.2.level", 0.25);
    h.put("layer.2.pan", 0.75);
    let l = cell(&h, 1).lane;
    assert!((l.volume - 0.5).abs() < 1e-3 && (l.pan - 0.5).abs() < 1e-3);
    while h.a.undo.len() > steps {
        h.act("history.undo", &[]);
    }
    assert!(h.stored() == before);
    Ok(())
}

/// Pads of controllers show the bank that the window shows, until they ask for
/// a place of their own.
#[test]
fn pads_of_controllers_follow_the_bank() -> Result<()> {
    let a = crate::studio::strips::unfold::tests::every_pad()?;
    let mut h = Hand::new(a);
    let before = h.stored();
    let name = |h: &mut Hand, i: usize| h.text(&format!("drums.pad.{i}.name"));
    assert!(h.yes("drums.ready") && h.num("drums.first") == 1.);
    assert_eq!(name(&mut h, 2), "Sound 2");
    for bank in 1..8 {
        h.command("keys.bank-next");
        assert_eq!(h.num("drums.first") as usize, bank * 16 + 1);
        assert_eq!(name(&mut h, 2), format!("Sound {}", bank * 16 + 2));
    }
    // The last bank goes over the highest note, and on with the lowest.
    let key = |h: &mut Hand, i: usize| h.num(&format!("drums.pad.{i}.key"));
    assert_eq!((key(&mut h, 1), key(&mut h, 16)), (20., 35.));
    h.put("drums.pad.16.hit", 1.);
    h.put("drums.pad.16.hit", 0.);
    h.put("drums.first", 100.);
    assert_eq!(name(&mut h, 1), "Sound 100");
    assert_eq!(key(&mut h, 1), ((36 + 99) % 128) as f64);
    assert_eq!(name(&mut h, 30), Value::None.show());
    // The window goes on to another bank, and the pads go with it.
    h.command("keys.bank-next");
    assert_eq!((h.num("drums.first"), name(&mut h, 3)), (1., "Sound 3".into()));
    assert!(h.stored() == before);
    Ok(())
}
