// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips, events, lanes and the shared session in one window with the letters
//! that play notes and with the key reference.
use super::{shell_tests::*, *};
use crate::audio::{
    automation::{self as auto, Owner, Param, Point, Shape},
    sound::{Kind, Module},
};
use commands::Context;
use crate::session::LiveMidi;
use anyhow::Context as _;
use keymap::Chord;
use sdl2::keyboard::Scancode as Code;

const FIRST: Owner = Owner::Track(0);

/// Audio with events, a track of notes, and a lane for each.
fn app() -> Result<Studio> {
    let mut s = session::events::sample::busy()?;
    let mut seq = session::Sequence::new(120, 1);
    seq.notes = vec![session::Note {
        tick: 0,
        key: 60,
        len: 400,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }];
    let voice = session::Voice::Saw;
    let keys = session::sequence_track("Keys".into(), seq, voice, 0, &[])?;
    s.tracks.insert(1, keys);
    let line = vec![Point::new(0, 0.2, Shape::Linear), Point::new(96_000, 0.8, Shape::Linear)];
    auto::store(&mut s, FIRST, &Param::Pan, line)?;
    let mut a = Studio::from_session(s, "Both".into());
    a.strand_show(FIRST, Param::Pan)?;
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
/// Everywhere that the letters of the new contexts have a meaning.
type Visit = fn(&mut Studio) -> Result<()>;
const PLACES: [(&str, Context, Visit); 5] = [
    ("clips", Context::Arrange, |a| {
        a.arrange.focus = true;
        a.arrange.strands.focus = false;
        a.pick_clips(vec![(0, 0)]);
        Ok(())
    }),
    ("a lane", Context::Strands, |a| {
        a.arrange.focus = true;
        a.arrange.strands.focus = false;
        a.now.track = 0;
        see(a);
        key(a, "Alt+1")
    }),
    ("events in the arrangement", Context::Events, |a| {
        a.arrange.focus = true;
        a.arrange.strands.focus = false;
        a.pick_clips(vec![(0, 0)]);
        key(a, "Alt+I")
    }),
    ("events in the editor", Context::Events, |a| {
        (a.arrange.focus, a.arrange.strands.focus) = (false, false);
        a.action(Tab(Tab::Notes))
    }),
    ("the clock", Context::Global, |a| {
        a.arrange.focus = false;
        a.perform(commands::index("go.sync"))
    }),
];

#[test]
fn letters_are_notes_wherever_clips_events_and_lanes_have_the_keys() -> Result<()> {
    let mut letters: Vec<Code> = (Code::A as i32..=Code::Z as i32)
        .map(|k| Code::from_i32(k).expect("a letter"))
        .collect();
    letters.extend([Code::Semicolon, Code::Apostrophe]);
    for (what, context, go) in PLACES {
        let mut a = app()?;
        go(&mut a)?;
        see(&mut a);
        let first = a.layers()[0];
        assert!(first == context || context == Context::Global, "{what}: {first:?}");
        // They are keys of this place until the piano is on.
        assert!(!a.piano_key(Some(Code::S), true, false, false), "{what}");
        a.piano_toggle()?;
        let was = (a.now.id, a.undo.len());
        for code in &letters {
            assert!(a.piano_key(Some(*code), true, false, false), "{what}: {code:?}");
            a.piano_key(Some(*code), false, false, false);
        }
        assert_eq!((a.now.id, a.undo.len()), was, "{what}");
        assert_eq!(a.layers()[0], first, "{what}");
        // Digits, arrows and whatever has Ctrl or Alt stay with the page.
        for code in [Code::Num1, Code::Left, Code::Delete, Code::Return] {
            assert!(!a.piano_key(Some(code), true, false, false), "{what}: {code:?}");
        }
        assert!(!a.piano_key(Some(Code::I), true, false, true), "{what}");
        // A field that takes text goes first: the search for a lane.
        a.now.track = 0;
        a.perform(commands::index("lanes.choose"))?;
        assert!(a.typing(), "{what}: {}", a.status);
        assert!(!a.piano_key(Some(Code::S), true, false, false), "{what}");
    }
    Ok(())
}

#[test]
fn the_key_reference_has_the_keys_of_events_and_of_a_lane() -> Result<()> {
    let list = &commands::registry().list;
    for (what, context, go) in PLACES.into_iter().take(4) {
        let mut a = app()?;
        go(&mut a)?;
        let below = a.layers_below();
        assert_eq!(below[0], context, "{what}");
        keys(&mut a, "Alt+Shift+Q")?;
        keys(&mut a, "Ctrl+F")?;
        see(&mut a);
        let book = help::use_tests::rows(&a);
        let mut own = 0;
        for (i, c) in list.iter().enumerate() {
            let works = |k: &Chord| a.desk.map.find(&below, *k) == Some(i);
            let here = a.desk.map.keys(i).iter().any(works);
            assert_eq!(book.contains(&i), here, "{what}: {}", c.id);
            own += usize::from(here && c.context == context);
        }
        assert!(own > 8, "{what}: {own}");
    }
    Ok(())
}

/// The clip that is selected does not hide what has the keys. The pointer still
/// goes first, on whatever it is.
#[test]
fn help_is_about_the_lane_or_the_events_that_have_the_keys() -> Result<()> {
    let topics = ["page.clips", "page.lanes", "page.events", "page.events", "page.sync"];
    for ((what, _, go), topic) in PLACES.into_iter().zip(topics) {
        let mut a = app()?;
        go(&mut a)?;
        see(&mut a);
        a.hover = None;
        assert_eq!(a.help_place().topic, topic, "{what}");
        // By name, from the palette, it is the same.
        a.desk.help.keyed = true;
        a.hover = Some(Play);
        assert_eq!(a.help_place().topic, topic, "{what}");
        a.desk.help.keyed = false;
        assert_eq!(a.help_place().topic, "page.transport", "{what}");
    }
    Ok(())
}

/// Songs with every device, and some of their tracks in containers.
fn everything(n: usize) -> Result<Session> {
    use session::rig::Kind as Rig;
    let mut s = crate::audio::graph_tests::union::whole(n)?;
    let kinds = [Rig::Chain, Rig::Layers, Rig::Selector, Rig::Corners];
    // Only an instrument goes into one of these.
    let of_notes = (0..s.tracks.len()).filter(|i| s.tracks[*i].takes_notes());
    let of_notes: Vec<usize> = of_notes.collect();
    for (i, kind) in of_notes.into_iter().zip(kinds) {
        s.tracks[i].enclose(kind)?;
    }
    // Curves of the project's own knobs are kept with the knobs. The song puts
    // some with the master, where the program never does.
    let master = &mut s.routing.master.curves;
    master.retain(|c| !matches!(c.param, Param::Global(_)));
    // Chance does not give every song a device outside of the computer.
    let sounds = s.tracks.iter_mut().map(|t| &mut t.lane.sound);
    let sound = sounds.min_by_key(|p| p.modules.len()).context("no track")?;
    sound.insert(None, Module::new(Kind::HardwareFx))?;
    s.settle_plugins();
    s.check_whole()?;
    Ok(s)
}
fn owners(s: &Session) -> Vec<Owner> {
    let mut all = vec![Owner::PROJECT];
    all.extend((0..s.tracks.len()).map(Owner::Track));
    all.extend(s.routing.buses.iter().map(|b| Owner::Bus(b.id)));
    all
}
/// What sort of setting it is: where it is, and of which device.
fn sort(p: &Param) -> String {
    let deep = matches!(p, Param::Within { .. });
    let inner = p.split().1;
    let name = format!("{inner:?}");
    let word = name.split([' ', '(', '{']).next().unwrap_or("").to_string();
    let kind = match inner {
        Param::Module { kind, .. } => format!("{kind:?}"),
        Param::Notes { kind, .. } => format!("{kind:?}"),
        Param::Patch { id, .. } if id.starts_with("stack") => "stack".into(),
        Param::Patch { kind, .. } => format!("{kind:?}"),
        Param::Modulator { kind, .. } => format!("{kind:?}"),
        _ => String::new(),
    };
    format!("{} {word} {kind}", if deep { "in" } else { "on" })
}

/// No setting of any device, at any depth, nor of the mixer, the crossfader,
/// the cue, hardware or the project is without a lane, a curve and a name.
#[test]
fn every_setting_there_is_has_a_lane_that_is_kept() -> Result<()> {
    let dir = crate::audio::plugins::tests::setup();
    let mut found = std::collections::BTreeSet::new();
    for n in 0..if cfg!(debug_assertions) { 1 } else { 3 } {
        let whole = everything(n)?;
        for owner in owners(&whole) {
            let mut s = whole.clone();
            let mut all = auto::list(&s, owner);
            all.retain(|p| auto::fixed(&s, owner, p).is_none());
            for p in &all {
                let info = auto::info(&s, owner, p).with_context(|| format!("{p:?}"))?;
                assert!(!info.label().trim().is_empty(), "{p:?}");
                found.insert(sort(p));
            }
            // One of each sort is enough to be drawn and written to a file.
            let mut sorts = std::collections::BTreeSet::new();
            all.retain(|p| sorts.insert(sort(p)) && *p != Param::Tempo);
            for p in &all {
                auto::settle(&mut s, owner, p);
                let line = vec![Point::new(0, 0.25, Shape::Hold), Point::new(9_600, 0.75, Shape::Hold)];
                auto::store(&mut s, owner, p, line)?;
                assert!(s.with_shelf(owner, |f| f.open(p)).is_some(), "{p:?}");
                let kept = auto::points(&s, owner, p).with_context(|| format!("{p:?}"))?;
                assert!((auto::value(&kept, 5_000).unwrap_or(9.) - 0.25).abs() < 0.13, "{p:?} {kept:?}");
                assert!(s.setting_rests(owner, p) == whole.setting_rests(owner, p), "{p:?}");
            }
            s.check_whole()?;
            let rows = s.shelf(owner).rows.clone();
            assert_eq!(rows.len(), all.len(), "{owner:?}");
            let path = dir.path().join("lanes.tcs");
            s.save(&path, true)?;
            let back = Session::open(&path)?;
            assert!(back.shelf(owner).rows == rows, "{owner:?}");
            for p in &all {
                assert!(auto::points(&back, owner, p) == auto::points(&s, owner, p), "{p:?}");
            }
        }
    }
    for sort in [
        "on Tempo ", "on Crossfade ", "on CueLevel ", "on CueMix ", "on Global ",
        "on Volume ", "on Rig ", "on Edge ", "in Rig ", "in Volume ", "on Room ",
        "on Module HardwareFx", "in Module HardwareSynth", "on Patch stack", "in Patch stack",
    ] {
        assert!(found.contains(sort), "{sort} is not in {found:?}");
    }
    assert!(found.iter().any(|f| f.starts_with("in Module ")));
    assert!(found.iter().any(|f| f.starts_with("in Patch ")));
    Ok(())
}

/// The command that shows the lane of a setting leads to each sort of them, and
/// each lies over the clips when asked.
#[test]
fn any_sort_of_setting_is_shown_in_a_lane_and_over_the_clips() -> Result<()> {
    let _dir = crate::audio::plugins::tests::setup();
    let whole = everything(0)?;
    let mut sorts = std::collections::BTreeSet::new();
    let mut a = Studio::from_session(whole.clone(), "All".into());
    let mut deep = 0;
    for owner in owners(&whole) {
        for p in auto::list(&whole, owner) {
            if auto::fixed(&whole, owner, &p).is_some() || !sorts.insert(sort(&p)) {
                continue;
            }
            // A few of those in containers, which are many.
            deep += usize::from(matches!(p, Param::Within { .. }));
            if deep > 25 && matches!(p, Param::Within { .. }) {
                continue;
            }
            a.now.session = whole.clone();
            a.tidy();
            a.arrange.strands.touched = Some((owner, p.clone()));
            a.arrange.focus = true;
            a.perform(commands::index("lanes.show-setting"))
                .with_context(|| format!("{owner:?} {p:?}"))?;
            see(&mut a);
            let at = a.arrange.strands.at.clone().context("no lane has the keys")?;
            assert_eq!((at.owner, &at.param), (owner, &p), "{}", a.status);
            if owner != Owner::PROJECT {
                a.strand_cover()?;
                see(&mut a);
                assert_eq!(a.now.session.shelf(owner).cover.as_ref(), Some(&p));
            }
        }
    }
    assert!(sorts.len() > 60 && deep > 5, "{} {deep}", sorts.len());
    Ok(())
}

/// Step input and the tools of the piano roll change the clip that is open and
/// those linked to it, and leave every other clip of the track alone.
#[test]
fn steps_and_tools_stay_in_one_clip_and_its_links() -> Result<()> {
    const BAR: u64 = 96_000;
    let mut a = app()?;
    a.now.session.use_phrases(1)?;
    // A linked copy, and one with notes of its own.
    let s = &mut a.now.session;
    s.copy_clips(&[(1, 0)], BAR as i64 * 2, Some, true)?;
    s.copy_clips(&[(1, 0)], BAR as i64 * 4, Some, false)?;
    s.tidy_phrases()?;
    s.check_whole()?;
    a.tidy();
    let keys = |a: &Studio| -> Vec<Vec<(u64, u8)>> {
        let t = &a.now.session.tracks[1];
        let of = |c| -> Vec<(u64, u8)> {
            let all = t.notes_of(c, u64::MAX);
            all.iter().map(|x| (x.start - c.start, x.note.key)).collect()
        };
        t.lane.clips.iter().map(of).collect()
    };
    let before = keys(&a);
    assert_eq!((before.len(), before[0].len()), (3, 1));
    (a.now.track, a.now.clip, a.arrange.focus) = (1, 0, false);
    a.pick_clips(vec![(1, 0)]);
    a.arrange.focus = false;
    a.action(Tab(Tab::Notes))?;
    see(&mut a);
    a.midi.roll.cursor = (960, 60);
    a.perform(commands::index("tools.steps"))?;
    assert!(a.stepping(), "{}", a.status);
    a.live_note(LiveMidi::On { channel: 0, key: 72, velocity: 100 })?;
    a.live_note(LiveMidi::Off { channel: 0, key: 72 })?;
    let after = keys(&a);
    assert_eq!(after[0].len(), 2, "{}", a.status);
    assert!(after[0].contains(&(BAR / 2, 72)), "{after:?}");
    assert!(after[1] == after[0] && after[2] == before[2], "{after:?}");
    a.perform(commands::index("tools.steps"))?;
    // A tool of the roll over all notes that it shows.
    key(&mut a, "Ctrl+A")?;
    a.perform(commands::index("notes.transpose-octave-up"))?;
    let up = keys(&a);
    assert!(up[0].iter().zip(&after[0]).all(|(x, y)| x.1 == y.1 + 12), "{up:?}");
    assert!(up[1] == up[0] && up[2] == before[2], "{up:?}");
    a.now.session.check_whole()?;
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!(keys(&a), before);
    Ok(())
}
