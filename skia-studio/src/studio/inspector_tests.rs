// SPDX-License-Identifier: GPL-3.0-or-later
use super::super::{shell_tests::*, *};
use super::{gain, key as key_of, number, pan, Field, Part, Row};
use session::launcher::Quantum;

fn row(a: &Studio, f: Field) -> &Row {
    let r = a.inspector.rows.iter().find(|r| r.field == f);
    r.unwrap_or_else(|| panic!("no row for {f:?}"))
}
fn focus(a: &mut Studio, f: Field) {
    see(a);
    a.inspector.focus = true;
    a.arrange.focus = false;
    a.inspector.at = a.inspector.rows.iter().position(|r| r.field == f).unwrap();
}
fn typed(a: &mut Studio, f: Field, text: &str) -> Result<()> {
    focus(a, f);
    key(a, "T")?;
    a.type_text(text)?;
    let done = key(a, "Enter");
    if done.is_err() {
        key(a, "Esc")?;
    }
    see(a);
    done
}

#[test]
fn typed_values_read_as_people_write_them() -> Result<()> {
    assert_eq!(number(" -6,5 dB")?, (-6.5, "db".into()));
    assert!(number("loud").is_err());
    assert!((gain("-6", 2.)? - 0.501).abs() < 0.001 && gain("Off", 2.)? == 0.);
    assert_eq!((gain("90", 2.)?, gain("50%", 2.)?), (2., 0.5));
    assert_eq!(
        (pan("30 L")?, pan("30R")?, pan("c")?, pan("-250")?),
        (-0.3, 0.3, 0., -1.)
    );
    assert_eq!(
        (key_of("C4")?, key_of("f#-1")?, key_of("127")?),
        (60, 6, 127)
    );
    assert!(key_of("H2").is_err() && key_of("C12").is_err() && key_of("").is_err());
    let mut s = Session::default();
    s.timing(session::Marker {
        frame: 192_000,
        bpm: 60.into(),
        meter: 3,
    })?;
    // Two bars at 120, then bars of three seconds.
    for (text, frame) in [
        ("1", 0),
        ("2.3", 144_000),
        ("3", 192_000),
        ("4.2.3", 408_000),
        ("1.5 s", 72_000),
    ] {
        assert_eq!(s.frame_of(text)?, frame, "{text}");
    }
    for frame in [0, 6_000, 192_000, 408_000] {
        assert_eq!(s.frame_of(&s.position(frame))?, frame);
    }
    for bad in ["", "0", "1.0", "x", "1.2.3.4"] {
        assert!(s.frame_of(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn clips_are_edited_together_with_mixed_values() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.pick_clips(vec![(1, 0), (1, 1), (2, 0)]);
    see(&mut a);
    assert!(row(&a, Field::Start).mixed && !row(&a, Field::Length).mixed);
    assert_eq!(row(&a, Field::Length).value, "4.00 beats");
    let c = |a: &Studio, i: usize, j: usize| a.now.session.tracks[i].lane.clips[j].clone();
    // Typing makes them equal.
    typed(&mut a, Field::Gain, "-6")?;
    for (i, j) in [(1, 0), (1, 1), (2, 0)] {
        assert!((c(&a, i, j).level.gain - 0.501).abs() < 0.001);
    }
    assert_eq!((c(&a, 1, 2).level.gain, steps(&a)), (1., 1));
    // Stepping keeps their differences.
    a.now.session.tracks[1].lane.clips[0].level.gain = 1.;
    see(&mut a);
    assert!(row(&a, Field::Gain).mixed);
    focus(&mut a, Field::Gain);
    keys(&mut a, "Right Right Shift+Left")?;
    let db = |x: f32| 20. * x.log10();
    assert!((db(c(&a, 1, 0).level.gain) - 1.9).abs() < 0.01);
    assert!((db(c(&a, 2, 0).level.gain) + 4.1).abs() < 0.02);
    assert_eq!(steps(&a), 4);
    // Start moves the group, and everything keeps its distance.
    let gap = c(&a, 1, 1).start - c(&a, 1, 0).start;
    typed(&mut a, Field::Start, "9.1.1")?;
    let first = [(1, 0), (1, 1), (2, 0)].map(|(i, j)| c(&a, i, j).start);
    assert_eq!(first.iter().min(), Some(&(8 * 96_000)));
    assert_eq!(c(&a, 1, 1).start - c(&a, 1, 0).start, gap);
    typed(&mut a, Field::Length, "2 beats")?;
    typed(&mut a, Field::FadeIn, "100 ms")?;
    typed(&mut a, Field::FadeOut, "0.05 s")?;
    typed(&mut a, Field::ClipName, "Hit")?;
    typed(&mut a, Field::Silent, "on")?;
    typed(&mut a, Field::LoopOn, "off")?;
    focus(&mut a, Field::LaunchAt);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    keys(&mut a, "Right")?;
    focus(&mut a, Field::LaunchMode);
    keys(&mut a, "Shift+Enter")?;
    focus(&mut a, Field::ClipColor);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    for (i, j) in [(1, 0), (1, 1), (2, 0)] {
        let c = c(&a, i, j);
        assert_eq!((c.len, c.silent, c.cue().looped), (48_000, true, false));
        assert_eq!(c.fade_in, Some((c.offset, c.offset + 4800)));
        assert_eq!(c.fade_out, Some((c.offset + 45_600, c.offset + 48_000)));
        assert_eq!((c.cue().name.as_str(), c.cue().color), ("Hit", 1));
        assert_eq!(c.cue().quantum, Some(Quantum::Sixteenth));
        assert_eq!(c.cue().mode, session::launcher::Mode::Toggle);
    }
    typed(&mut a, Field::Offset, "500 ms")?;
    assert_eq!(c(&a, 1, 0).source_start(), 24_000);
    // What makes no sense is refused and stays open for another try.
    focus(&mut a, Field::Length);
    let n = steps(&a);
    key(&mut a, "T")?;
    a.type_text("long")?;
    assert!(key(&mut a, "Enter").is_err() && a.entering());
    a.type_text("er")?;
    key(&mut a, "Esc")?;
    assert_eq!(steps(&a), n);
    // The whole way back.
    a.history_jump(0)?;
    assert_eq!(c(&a, 1, 0).len, 96_000);
    Ok(())
}

#[test]
fn rows_are_dragged_as_one_step_and_the_panel_folds() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    click(&mut a, Select(0))?;
    see(&mut a);
    let at = |a: &Studio, f: Field| {
        let k = a.inspector.rows.iter().position(|r| r.field == f).unwrap();
        middle(find(a, Action::Inspect(Part::Row(k))))
    };
    let (x, y) = at(&a, Field::Volume);
    let before = a.now.session.tracks[0].lane.volume;
    a.press(x, y)?;
    a.motion(x, y - 10.);
    a.motion(x, y - 24.);
    see(&mut a);
    a.release()?;
    let now = a.now.session.tracks[0].lane.volume;
    assert!((20. * (now / before).log10() - 6.).abs() < 0.01, "{now}");
    assert_eq!(steps(&a), 1);
    // A drag back to where it began changes nothing.
    see(&mut a);
    a.press(x, y)?;
    a.motion(x, y - 12.);
    a.motion(x, y);
    a.release()?;
    assert_eq!(steps(&a), 1);
    // Right click lowers, a double click types.
    a.secondary(x, y)?;
    assert!(a.now.session.tracks[0].lane.volume < now);
    see(&mut a);
    a.wave_clicks(2);
    a.press(x, y)?;
    a.release()?;
    a.wave_clicks(1);
    assert!(a.entering());
    a.type_text("0")?;
    key(&mut a, "Enter")?;
    assert_eq!(a.now.session.tracks[0].lane.volume, 1.);

    // Its edge sets the width, and pulled far enough closes it.
    see(&mut a);
    let edge = middle(find(&a, Action::Inspect(Part::Edge)));
    drag(&mut a, edge, (edge.0 + 60., edge.1))?;
    assert_eq!(a.layout.side(), 244.);
    let field = |a: &Studio| find(a, Action::Arrange(arrange::Part::Field)).x;
    see(&mut a);
    let wide = field(&a);
    click(&mut a, Action::Inspect(Part::Fold))?;
    see(&mut a);
    assert!(field(&a) < wide - 200.);
    click(&mut a, Action::Inspect(Part::Fold))?;
    see(&mut a);
    assert_eq!(field(&a), wide);
    // Tab goes through every row, and Esc back to the arrangement.
    keys(&mut a, "Alt+J")?;
    let n = a.inspector.rows.len();
    for _ in 0..n {
        key(&mut a, "Tab")?;
        see(&mut a);
        let row = Action::Inspect(Part::Row(a.inspector.at));
        assert!(a.hits.iter().any(|h| h.action == row), "row out of view");
    }
    key(&mut a, "Esc")?;
    assert!(a.arrange.focus && !a.inspector.focus);
    Ok(())
}

#[test]
fn tracks_folders_and_devices_have_their_rows() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.pick_tracks(vec![1, 2, 3]);
    a.arrange.focus = true;
    see(&mut a);
    assert!(row(&a, Field::Volume).mixed && row(&a, Field::Name).mixed);
    typed(&mut a, Field::Pan, "20 L")?;
    typed(&mut a, Field::Height, "150")?;
    typed(&mut a, Field::Color, "5")?;
    let l = |a: &Studio, i: usize| a.now.session.tracks[i].lane.clone();
    for i in 1..4 {
        let l = l(&a, i);
        assert_eq!((l.pan, l.look.percent(), l.look.color), (-0.2, 150, 5));
    }
    assert_eq!(l(&a, 0).pan, -0.09);
    // Groups are there only where an older project has some.
    assert!(a.inspector.rows.iter().all(|r| r.label != "Older group"));
    typed(&mut a, Field::Arm, "on")?;
    assert!(a.live.armed(1) && a.live.armed(3) && !a.live.armed(0));
    let bus = a.now.session.routing.add("Parallel")?;
    focus(&mut a, Field::Output);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    use crate::audio::routing::Output;
    assert_eq!(l(&a, 2).routing.output, Output::Bus(bus));
    // Devices of the track with the focus.
    a.action(Select(0))?;
    typed(&mut a, Field::Amount, "2.5 khz")?;
    assert_eq!(l(&a, 0).chain[0].amount, 2500.);
    focus(&mut a, Field::Power);
    keys(&mut a, "Enter")?;
    assert!(!l(&a, 0).chain[0].enabled);
    focus(&mut a, Field::Device);
    let n = steps(&a);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    see(&mut a);
    assert_eq!(
        (row(&a, Field::Device).value.as_str(), steps(&a)),
        ("2 Drive", n)
    );
    // A folder shows its bus.
    a.group_tracks()?;
    see(&mut a);
    typed(&mut a, Field::Name, "Lead")?;
    typed(&mut a, Field::Volume, "-3")?;
    let f = a.now.session.folders[0].clone();
    let b = a.now.session.routing.bus(f.bus).unwrap();
    assert_eq!((f.name.as_str(), b.name.as_str()), ("Lead", "Lead"));
    assert!((b.gain - 0.708).abs() < 0.001);
    typed(&mut a, Field::Bus, "off")?;
    assert_eq!(a.now.session.folders[0].bus, 0);
    assert!(!a.inspector.rows.iter().any(|r| r.field == Field::Volume));
    // While something is recorded or launched, nothing changes.
    a.live.running = true;
    focus(&mut a, Field::Color);
    let n = steps(&a);
    assert!(key(&mut a, "Enter").is_err() && steps(&a) == n);
    Ok(())
}

#[test]
fn selected_notes_show_and_take_their_values() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.action(Action::Tab(Tab::Notes))?;
    see(&mut a);
    assert!(!a.inspector.rows.iter().any(|r| r.field == Field::Velocity));
    a.roll_key(roll::Key::All, false)?;
    see(&mut a);
    assert!(row(&a, Field::Velocity).mixed && !row(&a, Field::For).mixed);
    typed(&mut a, Field::Velocity, "90")?;
    let notes = |a: &Studio| a.midi.roll.notes().to_vec();
    assert!(notes(&a).iter().all(|n| n.velocity == 90) && steps(&a) == 1);
    let keys_before: Vec<u8> = notes(&a).iter().map(|n| n.key).collect();
    focus(&mut a, Field::Pitch);
    keys(&mut a, "Enter Enter")?;
    let now: Vec<u8> = notes(&a).iter().map(|n| n.key).collect();
    assert!(now.iter().zip(&keys_before).all(|(a, b)| *a == b + 2));
    typed(&mut a, Field::For, "2 beats")?;
    typed(&mut a, Field::Chance, "40")?;
    typed(&mut a, Field::Repeats, "3")?;
    typed(&mut a, Field::NoteMute, "on")?;
    typed(&mut a, Field::Sent, "15")?;
    focus(&mut a, Field::Sent);
    // Eight more are asked for, and sixteen is the last one.
    keys(&mut a, &["Enter"; 8].join(" "))?;
    assert_eq!(row(&a, Field::Sent).value, "16");
    a.perform(commands::index("notes.channel-down"))?;
    see(&mut a);
    assert_eq!(row(&a, Field::Sent).value, "15");
    for id in ["notes.channel-up", "notes.channel-down"] {
        assert!(control::net::host::allowed(id), "{id}");
    }
    focus(&mut a, Field::When);
    keys(&mut a, "Enter")?;
    go_on(&mut a)?;
    let all = notes(&a);
    assert_eq!(a.midi.roll.count(), all.len());
    for n in &all {
        assert_eq!((n.ops.chance, n.ops.repeats, n.ops.mute), (40, 3, true));
        assert_eq!(n.ops.channel, 14);
        assert_eq!(n.ops.occurrence, session::notefx::Occurrence::First);
        assert!(n.len <= 960);
    }
    assert_eq!(row(&a, Field::Chance).value, "40%");
    a.history_jump(0)?;
    see(&mut a);
    assert!(notes(&a).iter().any(|n| n.velocity != 90));
    Ok(())
}
/// A track of audio takes a clip of notes, and its rows say what it lacks and
/// what each clip goes through.
#[test]
fn rows_follow_the_kind_of_clip_that_is_chosen() -> Result<()> {
    let mut a = Studio::new(None)?;
    let mut t = session::create("Voice".into(), |w| {
        (0..96_000).try_for_each(|i| Ok(w.write_sample((i as f32 * 0.03).sin() * 0.3)?))
    })?;
    t.lane.clips[0].len = 48_000;
    a.now.session.tracks = vec![t];
    (a.now.track, a.now.clip) = (0, 0);
    a.arrange_refresh();
    see(&mut a);
    a.pick_clips(vec![(0, 0)]);
    typed(&mut a, Field::Through, "off")?;
    assert!(a.now.session.tracks[0].lane.clips[0].past);
    a.action(Undo)?;
    assert!(!a.now.session.tracks[0].lane.clips[0].past);
    // Notes behind it, drawn with the tool from the keys.
    a.cursor = 192_000;
    a.arrange.clips.clear();
    a.arrange_use(crate::studio::tools::Tool::Pencil, false)?;
    let t = &a.now.session.tracks[0];
    assert!(t.lane.mixed() && t.lane.mute_keys(), "{}", a.status);
    assert!(a.status.contains("No instrument"), "{}", a.status);
    let at = (a.now.track, a.now.clip);
    assert!(t.lane.keys(&t.lane.clips[at.1]));
    see(&mut a);
    assert!(a.inspector.rows.iter().all(|r| r.field != Field::Through));
    assert_eq!(row(&a, Field::Instrument).value, "No instrument");
    // One is chosen, and they are heard.
    a.nest_add(
        crate::studio::nest::edits::New::Instrument(None),
        crate::studio::nest::edits::Where::Instead,
    )?;
    let l = &a.now.session.tracks[0].lane;
    assert!(!l.mute_keys() && !l.rest.instrument && l.mixed());
    Ok(())
}
