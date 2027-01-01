// SPDX-License-Identifier: GPL-3.0-or-later
//! What else scripts and messages reach: remote pages of every level, notes as
//! steps, markers, the key, automation curves, modulators, clips, user knobs
//! and the message on the screen.
use super::{
    place_tests::Hand,
    remote::Level,
    script::{
        run::{Index, World},
        Value,
    },
    station_tests::own,
    tests::Rig,
    *,
};
use crate::{
    paint::audit,
    session::control::{Page, Slot},
    studio::{commands::index, shell_tests::*},
};

const BAR_LEN: u64 = 96_000;

fn args(all: &[Value]) -> Vec<Value> {
    all.to_vec()
}
fn txt(t: &str) -> Value {
    t.into()
}
fn num(n: f64) -> Value {
    n.into()
}
/// What a place says no to.
fn no(h: &mut Hand, path: &str, all: &[Value]) -> String {
    h.on(path, |r, p, at| r.act(p, at, all)).unwrap_err()
}
/// One change is one step, and undo brings back every byte.
fn one(h: &mut Hand, edit: impl FnOnce(&mut Hand)) {
    let (before, n) = (h.stored(), h.a.undo.len());
    h.a.arrange.strands.step = None;
    edit(h);
    assert!(h.stored() != before, "nothing happened: {}", h.a.status);
    assert_eq!(h.a.undo.len(), n + 1, "{}", h.a.status);
    let after = h.stored();
    h.act("history.undo", &[]);
    assert!(h.stored() == before, "undo left something");
    h.act("history.redo", &[]);
    assert!(h.stored() == after, "redo left something");
}
/// The same, and none of it is a step.
fn none(h: &mut Hand, edit: impl FnOnce(&mut Hand)) {
    let (before, n) = (h.stored(), h.a.undo.len());
    edit(h);
    assert!(h.stored() == before && h.a.undo.len() == n);
}
fn page(name: &str, tags: &[&str], params: &[Param]) -> Page {
    let mut p = Page {
        name: name.into(),
        tags: tags.iter().map(|t| t.to_string()).collect(),
        ..Default::default()
    };
    for (slot, x) in p.slots.iter_mut().zip(params) {
        *slot = Some(Slot::new(x.clone()));
    }
    p
}
/// A track of notes whose only clip is two bars long, and the note editor on
/// it.
fn melody() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    a.now.session.use_phrases_everywhere()?;
    let found = a
        .now
        .session
        .tracks
        .iter()
        .position(|t| t.lane.sequence.is_some());
    let i = found.context("no track of notes")?;
    a.now.track = i;
    a.now.clip = 0;
    a.tidy();
    Ok(a)
}

#[test]
fn a_script_steps_through_the_pages_and_asks_for_a_tag() -> Result<()> {
    let mut a = Studio::new(None)?;
    let volume = [Param::Volume, Param::Balance];
    let pages = vec![
        page("Blend", &["mix"], &volume),
        page("Moves", &["perform"], &volume[1..]),
    ];
    a.now.session.tracks[0].lane.strands.remotes.0 = pages;
    a.now.session.routing.master.remotes.0 = vec![
        page("Song", &[], &[Param::Tempo]),
        page("Show", &["perform"], &[Param::Tempo]),
    ];
    a.tidy();
    let mut h = Hand::new(a);
    let before = h.stored();
    // Where they begin: the pages of the device in focus.
    assert_eq!(h.text("remote.level_name"), "Device");
    let devices = h.num("remote.pages") as usize;
    for _ in 1..devices {
        h.act("remote.next_page", &[]);
    }
    let mut seen = vec![];
    for _ in 0..4 {
        h.act("remote.next_page", &[]);
        seen.push((
            h.text("remote.level_name"),
            h.num("remote.page"),
            h.text("remote.page_name"),
        ));
    }
    let want = [
        ("Track", 1., "Blend"),
        ("Track", 2., "Moves"),
        ("Project", 1., "Song"),
        ("Project", 2., "Show"),
    ];
    assert_eq!(seen, want.map(|w| (w.0.to_string(), w.1, w.2.to_string())));
    h.act("remote.next_page", &[]);
    assert_eq!(
        (h.text("remote.level_name"), h.num("remote.page")),
        ("Device".into(), 1.)
    );
    h.act("remote.previous_level", &[]);
    assert_eq!(h.text("remote.level_name"), "Project");
    h.act("remote.previous_level", &[]);
    assert_eq!(
        (h.text("remote.level_name"), h.num("remote.pages")),
        ("Track".into(), 2.)
    );
    // Its knobs are the settings themselves.
    h.put("remote.page", 1.);
    h.put("remote.knob.1", 0.25);
    assert!((h.num("tracks.1.level") - 0.25).abs() < 1e-6);
    assert_eq!(h.get("remote.knob.3"), Value::None);
    // The first page with a tag, in the same order from here on.
    h.act("remote.find", &[txt("Perform")]);
    assert_eq!(h.text("remote.page_name"), "Moves");
    assert_eq!(h.text("remote.tags"), "perform");
    h.act("remote.find", &[txt("perform")]);
    assert_eq!(h.text("remote.page_name"), "Show");
    h.act("track.find_page", &[txt("mix")]);
    assert_eq!(h.text("remote.page_name"), "Blend");
    // Nothing of that name leaves the knobs where they are.
    h.act("track.find_page", &[txt("nowhere")]);
    assert_eq!(h.text("remote.page_name"), "Blend");
    h.act("history.undo", &[]);
    assert!(h.stored() == before);
    Ok(())
}

#[test]
fn a_script_of_its_own_track_keeps_its_own_pages() -> Result<()> {
    // Pages are asked for by a script that runs, not only by the places.
    let mut a = Studio::new(None)?;
    a.now.session.tracks[0].lane.strands.remotes.0 = vec![
        page("Blend", &["mix"], &[Param::Volume]),
        page("Side", &[], &[Param::Balance]),
    ];
    a.tidy();
    let mut r = own(
        a,
        "button a note 1\nbutton b note 2\nknob k cc 5 takeover jump\nlight l note 9\nbind k to remote.knob[1]\n\
         bind b to remote.next_page\non a pressed(v)\nremote.find(\"mix\")\nend\n\
         show l = choose(remote.page_name == \"Blend\", 100, choose(remote.page_name == \"Side\", 50, 1))",
    )?;
    r.send(&[0x90, 1, 1, 0x80, 1, 0, 0xb0, 5, 127])?;
    assert_eq!(r.now.session.tracks[0].lane.volume, 2.);
    assert!(r.back().windows(3).any(|w| w == [0x90, 9, 100]));
    r.send(&[0x90, 2, 1, 0x80, 2, 0, 0xb0, 5, 0])?;
    assert_eq!(r.now.session.tracks[0].lane.pan, -1.);
    assert!(r.back().windows(3).any(|w| w == [0x90, 9, 50]));
    Ok(())
}

#[test]
fn pages_for_a_kind_are_not_made_from_the_network() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.perform(index("go.remotes"))?;
    let mut h = Hand::new(a);
    h.a.view_show(Level::Kind)?;
    assert_eq!(h.a.view_level(), Level::Kind);
    let take = |h: &mut Hand| {
        let place = places::find(&[Some("command"), None]).expect("commands");
        let mut notes = vec![];
        let far = h.far;
        let mut reach = reach::Reach::new(&mut h.a, &mut h.c, Instant::now(), &mut notes);
        reach.far = far;
        reach.act(place, &[Index::Text("remote.take".into())], &[])
    };
    h.far = true;
    assert!(take(&mut h).unwrap_err().contains("at the computer"));
    h.far = false;
    assert!(take(&mut h).is_ok());
    Ok(())
}

#[test]
fn pads_step_notes_into_a_clip_and_read_them_back() -> Result<()> {
    let mut h = Hand::new(melody()?);
    assert!(h.yes("steps.ready") && h.num("steps.size") == 0.25);
    let count = h.num("steps.count") as usize;
    assert!(count >= 16 && count.is_multiple_of(16), "{count}");
    // A clean window.
    h.put("steps.key", 24.);
    h.act("steps.clear", &[]);
    for x in 1..=8 {
        for y in 1..=8 {
            let state = h.text(&format!("steps.cell.{x}.{y}.state"));
            assert!(state == "empty", "{x} {y} {state}");
        }
    }
    assert_eq!(h.num("steps.row.3.key"), 26.);
    one(&mut h, |h| h.put("steps.cell.3.1.velocity", 0.5));
    one(&mut h, |h| h.put("steps.cell.5.4.press", 1.));
    // The way up of a pad does nothing.
    none(&mut h, |h| h.put("steps.cell.5.4.press", 0.));
    let notes = |h: &mut Hand| h.a.steps_shown().unwrap();
    let shown = notes(&mut h);
    let mine: Vec<_> = shown
        .notes
        .iter()
        .filter(|n| (24..32).contains(&n.key))
        .collect();
    let mine: Vec<_> = mine
        .iter()
        .map(|n| (n.tick - shown.from, n.key, n.len, n.velocity))
        .collect();
    let step = session::sequence::PPQ / 4;
    assert_eq!(mine, [(2 * step, 24, step, 64), (4 * step, 27, step, 127)]);
    // Longer, it is held by the steps after it.
    one(&mut h, |h| h.put("steps.cell.3.1.length", 3.));
    assert_eq!(h.num("steps.cell.3.1.length"), 3.);
    let row = |h: &mut Hand| -> Vec<String> {
        (1..=7)
            .map(|x| h.text(&format!("steps.cell.{x}.1.state")))
            .collect()
    };
    assert_eq!(
        row(&mut h),
        ["empty", "empty", "start", "held", "held", "empty", "empty"]
    );
    // One put on top ends it there.
    one(&mut h, |h| h.put("steps.cell.4.1.on", true));
    assert_eq!(
        row(&mut h),
        ["empty", "empty", "start", "start", "empty", "empty", "empty"]
    );
    assert_eq!(h.num("steps.cell.3.1.length"), 1.);
    none(&mut h, |h| h.put("steps.cell.4.1.on", true));
    one(&mut h, |h| h.put("steps.cell.4.1.velocity", 0.25));
    assert!((h.num("steps.cell.4.1.velocity") - 0.25).abs() < 0.01);
    one(&mut h, |h| h.put("steps.cell.4.1.velocity", 0.));
    one(&mut h, |h| h.put("steps.cell.3.1.press", 1.));
    assert_eq!(row(&mut h), ["empty"; 7]);
    // No longer than the clip.
    h.put("steps.first", count as f64);
    assert_eq!(h.num("steps.first"), (count - 7) as f64);
    h.put("steps.cell.8.1.on", true);
    h.put("steps.cell.8.1.length", 99.);
    assert_eq!(h.num("steps.cell.8.1.length"), 1.);
    h.put("steps.width", 9.);
    h.act("steps.move", &args(&[num(500.), num(-3.)]));
    assert_eq!(
        (h.num("steps.first"), h.num("steps.key")),
        ((count - 8) as f64, 21.)
    );
    // Rows of the scale only.
    h.put("key.root", 2.);
    h.put("key.scale", "Major");
    h.put("steps.key", 26.);
    h.put("steps.scale", true);
    let keys: Vec<f64> = (1..=8)
        .map(|y| h.num(&format!("steps.row.{y}.key")))
        .collect();
    assert_eq!(keys, [26., 28., 30., 31., 33., 35., 37., 38.]);
    // A track of sound has none, and says so.
    let sound =
        h.a.now
            .session
            .tracks
            .iter()
            .position(|t| t.lane.sequence.is_none());
    if let Some(i) = sound.filter(|&i| !h.a.now.session.tracks[i].lane.clips.is_empty()) {
        h.a.show_track(i)?;
        if !h.yes("steps.ready") {
            none(&mut h, |h| h.put("steps.cell.1.1.press", 1.));
            assert_eq!(h.get("steps.cell.1.1.state"), Value::None);
        }
    }
    Ok(())
}

#[test]
fn a_grid_of_pads_is_a_step_sequencer() -> Result<()> {
    let mut r = Rig::new(melody()?, &[("dev", "Device")])?;
    r.station_add(":grid", Some("dev".into()), true)?;
    r.tick()?;
    // Down to where nothing is written.
    let notes = |r: &mut Rig| -> Vec<(u32, u8, u8)> {
        let s = r.a.steps_shown().unwrap();
        s.notes
            .iter()
            .map(|n| (n.tick - s.from, n.key, n.velocity))
            .collect()
    };
    let to_notes = [0xb0, 96, 127, 0xb0, 96, 0];
    r.send(&to_notes)?;
    r.send(&to_notes)?;
    r.tick()?;
    assert!(r
        .notice()
        .is_some_and(|n| n.starts_with("Pads are steps of")));
    for _ in 0..3 {
        r.send(&[0xb0, 92, 127, 0xb0, 92, 0])?;
    }
    r.tick()?;
    let before = notes(&mut r);
    let first = r.back();
    let lit = |all: &[u8], pad: u8| {
        all.windows(3)
            .rfind(|w| w[0] == 0x90 && w[1] == pad)
            .map(|w| w[2])
    };
    // The key of the project or C is another color, and the rest is dim.
    assert!(lit(&first, 11).is_some_and(|c| c > 0), "{first:x?}");
    r.send(&[0x90, 13, 100, 0x80, 13, 0])?;
    r.tick()?;
    assert_eq!(lit(&r.back(), 13), Some(21));
    let mut after = notes(&mut r);
    let new = after.iter().position(|n| !before.contains(n)).unwrap();
    let step = session::sequence::PPQ / 4;
    assert_eq!(after.remove(new), (2 * step, 0, 100));
    assert_eq!(after, before);
    r.send(&[0x90, 13, 90, 0x80, 13, 0])?;
    r.tick()?;
    assert_ne!(lit(&r.back(), 13), Some(21));
    assert_eq!(notes(&mut r), before);
    assert_eq!(r.control.stations.list[0].faults, vec![]);
    Ok(())
}

#[test]
fn markers_and_the_key_of_the_project() -> Result<()> {
    let mut h = Hand::new(Studio::new(None)?);
    let n = h.num("markers.count");
    assert_eq!(n, h.a.now.session.cues.len() as f64);
    h.a.cursor = 5 * BAR_LEN;
    let at = h.a.beat_of(5 * BAR_LEN);
    one(&mut h, |h| h.act("markers.add", &[txt("Chorus")]));
    let i = h.num("markers.number") as usize;
    let of = |f: &str| format!("markers.{i}.{f}");
    assert_eq!(
        (h.text(&of("name")), h.num("markers.count")),
        ("Chorus".into(), n + 1.)
    );
    assert!((h.num(&of("position")) - at).abs() < 1e-6);
    one(&mut h, |h| h.put(&of("name"), "Bridge"));
    none(&mut h, |h| h.put(&of("name"), "Bridge"));
    h.a.cursor = 0;
    none(&mut h, |h| h.act(&of("jump"), &[]));
    assert_eq!(h.a.cursor, 5 * BAR_LEN);
    assert_eq!(h.get("markers.99.name"), Value::None);

    h.a.cursor = 0;
    if h.a.key_here().is_some() {
        h.put("key.scale", "");
    }
    assert_eq!(
        (h.get("key.root"), h.get("key.scale")),
        (Value::None, Value::None)
    );
    one(&mut h, |h| h.put("key.scale", "dorian"));
    assert_eq!(
        (h.num("key.root"), h.text("key.scale")),
        (0., "Dorian".into())
    );
    one(&mut h, |h| h.put("key.root", 7.));
    assert_eq!(
        (h.num("key.root"), h.text("key.scale")),
        (7., "Dorian".into())
    );
    none(&mut h, |h| h.put("key.root", 7.));
    let bad = h.on("key.scale", |r, p, at| {
        r.write(p, at, Default::default(), &txt("Purple"))
    });
    assert_eq!(bad.unwrap_err(), "There is no scale called Purple");
    one(&mut h, |h| h.put("key.scale", ""));
    assert_eq!(h.get("key.scale"), Value::None);
    Ok(())
}

#[test]
fn points_from_a_script_are_points_made_by_hand() -> Result<()> {
    let start = || -> Result<Studio> {
        let mut a = wide(2)?;
        a.rebuild()?;
        (a.start, a.span) = (0, 4 * BAR_LEN);
        a.strand_show(Owner::Track(0), Param::Volume)?;
        a.undo.clear();
        see(&mut a);
        Ok(a)
    };
    // By hand: two points at the playhead, one higher, one an exact place, and
    // the first one gone.
    let mut a = start()?;
    let song = |a: &Studio| {
        let all = auto::points(&a.now.session, Owner::Track(0), &Param::Volume);
        all.unwrap_or_default()
    };
    let hand = |a: &mut Studio, k: &str| {
        a.arrange.strands.step = None;
        key(a, k).unwrap();
    };
    hand(&mut a, "N");
    a.cursor = BAR_LEN;
    hand(&mut a, "N");
    let rest = song(&a)[1].value;
    hand(&mut a, "Up");
    let up = song(&a)[1].value;
    hand(&mut a, "Ctrl+Right");
    let to = song(&a)[1].at;
    keys(&mut a, "Left")?;
    hand(&mut a, "Delete");
    let by_hand = a.undo.len();
    assert_eq!(by_hand, 5);

    let mut h = Hand::new(start()?);
    let beat = |h: &Hand, at: u64| h.a.beat_of(at);
    assert_eq!(
        (h.get("automation.setting"), h.num("automation.count")),
        (Value::None, 0.)
    );
    assert!(no(&mut h, "automation.add", &[num(0.), num(0.)]).contains("Choose a setting first"));
    let bad = h.on("automation.setting", |r, p, at| {
        r.write(p, at, Default::default(), &txt("track/1/nothing"))
    });
    assert_eq!(bad.unwrap_err(), "There is no setting at track/1/nothing");
    h.put("automation.setting", "track/1/mixer/volume");
    assert!(h.text("automation.name").contains("Volume"));
    let (b, c) = (beat(&h, BAR_LEN), beat(&h, to));
    one(&mut h, |h| {
        h.act("automation.add", &[num(0.), num(rest as f64)])
    });
    one(&mut h, |h| {
        h.act("automation.add", &[num(b), num(rest as f64)])
    });
    assert_eq!(h.num("automation.count"), 2.);
    assert!((h.num("automation.point.2.position") - b).abs() < 1e-6);
    one(&mut h, |h| h.put("automation.point.2.value", up as f64));
    one(&mut h, |h| h.put("automation.point.2.position", c));
    one(&mut h, |h| h.act("automation.point.1.remove", &[]));
    assert_eq!(h.a.undo.len(), by_hand);
    assert_eq!(song(&h.a), song(&a));
    assert_eq!(h.stored(), Hand::new(a).stored());
    // A point stays between those beside it, and a value in its range.
    h.act("automation.add", &[num(b * 3.), num(2.)]);
    assert_eq!(h.num("automation.point.2.value"), 1.);
    h.put("automation.point.1.position", 1e6);
    let all = song(&h.a);
    assert_eq!(all[0].at + 1, all[1].at);
    // There again, it only gets the value.
    h.act("automation.add", &[num(b * 3.), num(0.5)]);
    assert_eq!(h.num("automation.count"), 2.);
    assert!(!h.text("automation.point.2.text").is_empty());
    assert_eq!(h.get("automation.point.7.value"), Value::None);
    // The tempo has one as well.
    let tempo =
        h.a.address_of(Owner::PROJECT, &Param::Tempo)
            .context("tempo")?;
    h.put("automation.setting", tempo.as_str());
    let n = h.num("automation.count");
    one(&mut h, |h| {
        h.act("automation.add", &[num(b * 2.), num(0.5)])
    });
    assert!(h.num("automation.count") > n);
    Ok(())
}

#[test]
fn modulators_come_move_things_and_go() -> Result<()> {
    let mut h = Hand::new(Studio::new(None)?);
    h.a.now.track = 0;
    assert_eq!(h.num("modulators.count"), 0.);
    let n = h.num("device.count") as usize;
    let mut taken = 0;
    for i in 1..=n {
        h.put("device.number", i as f64);
        let before = h.a.undo.len();
        h.act("modulators.add", &[txt("lfo")]);
        if h.num("modulators.count") == 0. {
            // It takes none, and says so.
            assert_eq!(h.a.undo.len(), before, "{}", h.text("device.name"));
            continue;
        }
        taken += 1;
        assert_eq!(h.num("modulators.count"), 1.);
        assert_eq!(
            (h.text("modulators.1.kind"), h.text("modulators.1.name")),
            ("LFO".into(), "LFO 1".into())
        );
        h.act("history.undo", &[]);
        assert_eq!(h.num("modulators.count"), 0., "{}", h.text("device.name"));
        one(&mut h, |h| h.act("modulators.add", &[txt("Random")]));
        one(&mut h, |h| {
            h.act("modulators.1.assign", &[txt("mixer/volume"), num(-0.25)])
        });
        assert_eq!(h.num("modulators.1.goals"), 1.);
        assert!(h.text("modulators.1.goal.1.name").contains("Volume"));
        let amount = h.num("modulators.1.goal.1.amount");
        assert!((amount - 0.375).abs() < 1e-3, "{amount}");
        h.put("modulators.1.goal.1.amount", 1.);
        assert_eq!(h.num("modulators.1.goal.1.amount"), 1.);
        h.a.release()?;
        one(&mut h, |h| h.put("modulators.1.on", false));
        none(&mut h, |h| h.put("modulators.1.on", false));
        assert!(!h.yes("modulators.1.on"));
        one(&mut h, |h| h.act("modulators.1.goal.1.remove", &[]));
        assert_eq!(h.num("modulators.1.goals"), 0.);
        one(&mut h, |h| h.act("modulators.1.remove", &[]));
        assert_eq!(h.num("modulators.count"), 0.);
    }
    assert!(taken > 0);
    assert!(no(&mut h, "modulators.add", &[txt("Wizard")]).contains("no modulator called"));
    Ok(())
}

#[test]
fn clips_are_picked_moved_split_copied_and_deleted() -> Result<()> {
    let mut a = wide(2)?;
    a.rebuild()?;
    a.now.track = 0;
    a.now.clip = 2;
    let mut h = Hand::new(a);
    let n = h.num("clips.count");
    assert!(n >= 8.);
    let bar = h.a.beat_of(BAR_LEN);
    assert_eq!(
        h.num("clips.2.start"),
        h.a.beat_of(h.a.now.session.tracks[0].lane.clips[1].start)
    );
    none(&mut h, |h| h.act("clips.8.select", &[]));
    assert!(h.yes("clips.8.selected") && !h.yes("clips.2.selected"));
    let last = h.num("clips.8.start");
    one(&mut h, |h| h.act("clips.8.move", &[num(bar)]));
    assert!((h.num("clips.8.start") - last - bar).abs() < 1e-6 && h.yes("clips.8.selected"));
    let len = h.num("clips.8.length");
    one(&mut h, |h| {
        h.act("clips.8.split", &[num(last + bar + len / 2.)])
    });
    assert_eq!(h.num("clips.count"), n + 1.);
    assert!((h.num("clips.8.length") - len / 2.).abs() < 1e-3);
    // Nothing to cut there.
    none(&mut h, |h| h.act("clips.8.split", &[num(0.)]));
    one(&mut h, |h| h.act("clips.9.duplicate", &[]));
    assert_eq!(h.num("clips.count"), n + 2.);
    let end = h.num("clips.9.start") + h.num("clips.9.length");
    assert!((h.num("clips.10.start") - end).abs() < 1e-3);
    // The selected one stays selected while another goes.
    h.act("clips.3.select", &[]);
    let start = h.num("clips.3.start");
    one(&mut h, |h| h.act("clips.10.delete", &[]));
    one(&mut h, |h| h.act("clips.1.delete", &[]));
    assert_eq!(h.num("clips.count"), n);
    let now = &h.a.now;
    let c = &now.session.tracks[0].lane.clips[now.clip];
    assert!((h.a.beat_of(c.start) - start).abs() < 1e-6);
    assert!(no(&mut h, "clips.1.move", &[]).contains("missing"));
    // Another track of a cursor of its own.
    none(&mut h, |h| h.act("clips.77.delete", &[]));
    Ok(())
}

#[test]
fn user_knobs_learn_and_move_settings() -> Result<()> {
    let mut h = Hand::new(Studio::new(None)?);
    let before = h.stored();
    h.put("user.knob.3", 0.4);
    assert!((h.num("user.knob.3") - 0.4).abs() < 1e-6 && h.stored() == before);
    assert_eq!(
        (h.text("user.name.3"), h.text("user.text.3")),
        ("Knob 3".into(), "40%".into())
    );
    h.put("user.text.3", "a lot");
    assert_eq!(h.text("user.text.3"), "a lot");
    // Far away nobody can be learned.
    h.a.control_learn_target(Goal::Track(0, Param::Balance), "Pan", 1.);
    h.far = true;
    h.put("user.knob.3", 0.5);
    assert!(h.a.control.learn.is_some());
    h.far = false;
    h.put("user.knob.3", 0.6);
    assert!(h.a.control.learn.is_none(), "{}", h.a.status);
    let m =
        h.a.now
            .session
            .mappings
            .last()
            .or(h.a.control.global.last())
            .unwrap();
    assert_eq!(
        (m.from.port.as_str(), &m.to),
        (user::PORT, &Goal::Track(0, Param::Balance))
    );
    h.put("user.knob.3", 0.25);
    assert_eq!(h.a.now.session.tracks[0].lane.pan, -0.5);
    // It is where the setting is, whoever moved that.
    h.put("tracks.1.pan", 0.75);
    assert!((h.num("user.knob.3") - 0.75).abs() < 1e-6);
    assert!(
        h.text("user.name.3").contains("Pan"),
        "{}",
        h.text("user.name.3")
    );
    assert_ne!(h.text("user.text.3"), "a lot");
    h.put("user.name.3", "Side");
    assert_eq!(h.text("user.name.3"), "Side");
    assert_eq!(h.get("user.name.65"), Value::None);
    // Commands that are not for the network stay out of its reach.
    let mut own = |id: &str, n: u8| {
        let from = Source {
            port: user::PORT.into(),
            channel: None,
            signal: session::control::Signal::Cc(n),
        };
        let mut m = Mapping::new(from, Goal::Command(id.into()));
        m.takeover = Takeover::Jump;
        h.a.now.session.mappings.push(m);
    };
    own("file.new", 10);
    own("transport.loop", 11);
    h.far = true;
    let undo = h.a.undo.len();
    let looping = h.a.looping;
    h.put("user.knob.10", 1.);
    assert_eq!(h.a.undo.len(), undo);
    assert!(!h.a.now.session.mappings.is_empty(), "a new project came");
    h.put("user.knob.11", 1.);
    assert_ne!(h.a.looping, looping);
    Ok(())
}

#[test]
fn a_message_is_seen_and_leaves_the_keys_alone() -> Result<()> {
    let mut a = melody()?;
    see(&mut a);
    a.perform(index("go.remotes"))?;
    let look = |a: &mut Studio, size| {
        audit::begin();
        look(a, size);
        audit::end().into_iter().map(|w| w.0).collect::<Vec<_>>()
    };
    let mut h = Hand::new(a);
    let state = |a: &Studio| (a.typing(), a.entering(), a.status.clone(), a.now.track);
    let was = state(&h.a);
    none(&mut h, |h| h.put("program.message", "Pads play\nthe steps"));
    assert_eq!(h.text("program.message"), "Pads play the steps");
    assert_eq!(state(&h.a), was);
    // It lies over the page, and nothing about what can be pointed at changes.
    see(&mut h.a);
    let hits = h.a.hits.clone();
    assert!(look(&mut h.a, (1160, 740))
        .iter()
        .any(|w| w == "Pads play the steps"));
    h.a.control.notice = Default::default();
    see(&mut h.a);
    assert_eq!(format!("{hits:?}"), format!("{:?}", h.a.hits));
    // Somebody who types goes on typing.
    h.a.perform(index("help.palette"))?;
    h.a.type_text("mu")?;
    h.put("program.message", "Hello");
    h.a.type_text("te")?;
    assert!(look(&mut h.a, (1160, 740)).iter().any(|w| w == "Hello"));
    let text = h.a.desk.palette.as_ref().map(|p| p.query.clone());
    assert_eq!(text.as_deref(), Some("mute"));
    Ok(())
}

#[test]
fn a_script_that_has_a_name_of_its_own_like_this_goes_on() -> Result<()> {
    // These were written before places began with such words.
    let mut r = own(
        Studio::new(None)?,
        "let steps = 3\nbutton user note 1\nlight l note 9\nfunction clips(x)\nlet markers = x * 2\nreturn markers\nend\n\
         on user pressed(v)\nsteps = steps + clips(2)\nend\nshow l = choose(user.down, steps, 1)",
    )?;
    assert!(r.back().windows(3).any(|w| w == [0x90, 9, 1]));
    r.send(&[0x90, 1, 1])?;
    assert!(r.back().windows(3).any(|w| w == [0x90, 9, 7]));
    Ok(())
}

#[test]
fn displays_say_which_page_the_knobs_have_come_to() -> Result<()> {
    let song = || -> Result<Studio> {
        let mut a = wide(3)?;
        a.now.session.tracks[0].lane.strands.remotes.0 = vec![
            page("Blend", &[], &[Param::Volume]),
            page("Moves", &[], &[Param::Balance]),
        ];
        a.rebuild()?;
        Ok(a)
    };
    let has = |all: &[u8], t: &str| all.windows(t.len()).any(|w| w == t.as_bytes());
    // The support that is built in, and the script that does the same.
    for built_in in [true, false] {
        let mut r = Rig::new(song()?, &[("dev", "Device")])?;
        if built_in {
            let s = r.control.ports.setup_mut("dev");
            (s.roles.surface, s.profile) = (true, Some("Mackie Control".into()));
        } else {
            r.station_add(":faders", Some("dev".into()), true)?;
        }
        r.tick()?;
        r.send(&[0x90, 43, 127, 0x90, 43, 0])?;
        r.tick()?;
        r.back();
        let mut seen = vec![];
        for _ in 0..12 {
            r.remote_turn(1)?;
            r.tick()?;
            r.tick()?;
            let back = r.back();
            // Only letters that are others than before are sent.
            let all = ["Blend", "Moves"];
            seen.extend(all.into_iter().filter(|t| has(&back, t)));
        }
        assert!(seen.starts_with(&["Blend", "Moves"]), "{built_in} {seen:?}");
        // A moment later the values are there again.
        while r.remote_page().is_none_or(|p| p.0.name != "Blend") {
            r.remote_turn(1)?;
        }
        let knob = r.remote(0).context("a knob")?;
        assert_eq!(knob.value, at_volume(&r));
        // A cell has room for the number, and not always for what it counts.
        let number: String = knob.text.chars().take(4).collect();
        r.tick()?;
        r.tick()?;
        let back = r.back();
        assert!(has(&back, "Blend") && !has(&back, &number), "{built_in} {back:x?}");
        let (end, mut back) = (Instant::now() + Duration::from_secs(20), vec![]);
        while !has(&back, &number) {
            assert!(Instant::now() < end, "{built_in} {number:?} {back:x?}");
            std::thread::sleep(Duration::from_millis(5));
            r.tick()?;
            back.extend(r.back());
        }
    }
    Ok(())
}
fn at_volume(a: &Studio) -> f32 {
    auto::read(&a.now.session, Owner::Track(0), &Param::Volume).unwrap()
}
