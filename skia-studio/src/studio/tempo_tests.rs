// SPDX-License-Identifier: GPL-3.0-or-later
//! Tempo and meter by pointer, keys and typing.
use super::*;
use crate::{session::tempo::QUARTER, studio::shell_tests::*};

fn points(a: &Studio) -> Vec<(f64, f64, bool)> {
    let all = a.now.session.points();
    let one = |p: &tempo::Point| (tempo::beat_of(p.at), p.bpm.f64(), p.ramp);
    all.iter().map(one).collect()
}
fn meters(a: &Studio) -> Vec<(u64, u8, u8)> {
    let all = a.now.session.meters();
    all.iter()
        .map(|m| (m.at / QUARTER, m.over, m.under))
        .collect()
}
fn write(a: &mut Studio, text: &str) -> Result<()> {
    a.entry_type(text)?;
    a.entry_key("\n")
}

#[test]
fn a_signature_is_read_as_people_write_it() {
    assert_eq!(signature("7/8", 4), Some((7, 8)));
    assert_eq!(signature(" 12 / 16 ", 4), Some((12, 16)));
    assert_eq!(signature("5", 8), Some((5, 8)));
    for bad in ["", "0/4", "33/4", "4/3", "4/64", "3/4/4", "x"] {
        assert_eq!(signature(bad, 4), None, "{bad}");
    }
}

#[test]
fn tempo_is_typed_nudged_and_dragged_with_decimals() -> Result<()> {
    let mut a = Studio::new(None)?;
    let starts = |a: &Studio| -> Vec<u64> {
        let all = a.now.session.tracks.iter().flat_map(|t| &t.lane.clips);
        all.map(|c| c.start).collect()
    };
    let before = starts(&a);
    a.cursor = 96_000;
    keys(&mut a, "Ctrl+Alt+Shift+T")?;
    write(&mut a, "124.57")?;
    assert_eq!(a.now.session.bpm, 124.57);
    // The playhead and all clips keep their beats.
    assert_eq!(a.cursor, (96_000f64 * 120. / 124.57).round() as u64);
    for (now, was) in starts(&a).into_iter().zip(before) {
        assert!((now as f64 - was as f64 * 120. / 124.57).abs() <= 1.);
    }
    // What makes no sense is refused, and the text stays for another try.
    keys(&mut a, "Ctrl+Alt+Shift+T")?;
    assert!(write(&mut a, "19.9").is_err() && a.entering());
    a.entry_key("\u{1b}")?;
    assert_eq!((a.now.session.bpm, steps(&a)), (124.57.into(), 1));
    // Quick steps by key are one to undo.
    a.saved = u64::MAX;
    keys(&mut a, "Alt+' Alt+' Alt+;")?;
    keys(&mut a, "Alt+Shift+' Alt+Shift+'")?;
    assert_eq!((a.now.session.bpm, steps(&a)), (125.59.into(), 2));
    a.action(Undo)?;
    assert_eq!(a.now.session.bpm, 124.57);
    // By pointer in the transport: whole steps, and hundredths with Ctrl.
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Tempo(Part::Speed)));
    drag(&mut a, (x, y), (x, y - 20.))?;
    assert_eq!(a.now.session.bpm, 134.57);
    hold(&mut a, "Ctrl");
    drag(&mut a, (x, y), (x, y + 20.))?;
    assert_eq!(a.now.session.bpm, 134.07);
    a.wheel(x, y, 0., 1.)?;
    hold(&mut a, "");
    a.wheel(x, y, 0., -1.)?;
    assert_eq!(a.now.session.bpm, 133.08);
    // The limits hold.
    a.tempo_nudge(5_000.)?;
    assert_eq!(a.now.session.bpm, 666);
    a.tempo_nudge(-5_000.)?;
    assert_eq!(a.now.session.bpm, 20);
    // The older controls mean the same.
    a.tempo_nudge(0.25)?;
    let i = a.now.id;
    a.tab = Tab::Tools(8);
    a.timeline_tool(1, 1)?;
    assert!(a.now.session.bpm == 21.25 && a.now.id != i);
    Ok(())
}

#[test]
fn the_lane_is_drawn_and_edited_by_pointer() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    let has = |a: &Studio, p| a.hits.iter().any(|h| h.action == Action::Tempo(p));
    assert!(!has(&a, Part::Graph) && has(&a, Part::Speed));
    let room = a.arrange.room;
    keys(&mut a, "Ctrl+Alt+Shift+L")?;
    see(&mut a);
    assert!(has(&a, Part::Graph) && a.arrange.room == room - LANE);
    let h = find(&a, Action::Tempo(Part::Graph));
    let x = |a: &Studio, f: u64| h.x + h.w * ((f - a.start) as f64 / a.span as f64) as f32;
    let y = |a: &Studio, bpm: f64| {
        let (low, high) = a.tempo.range;
        h.y + h.h * (1. - (song::norm(bpm) - low) / (high - low))
    };
    // A click adds a point, and the tempo jumps there.
    let at = (x(&a, 192_000), y(&a, 140.));
    a.press(at.0, at.1)?;
    a.release()?;
    let all = points(&a);
    assert_eq!((all.len(), all[0]), (2, (0., 120., false)));
    assert!(all[1].0 == 8. && (all[1].1 - 140.).abs() <= 2., "{all:?}");
    assert_eq!(all[1].1.fract(), 0.);
    assert_eq!(a.envelope.selected, [192_000]);
    // Drag it, as one step, to another beat and tempo.
    see(&mut a);
    let from = (x(&a, 192_000), y(&a, all[1].1));
    let ten = tempo::frame(&a.now.session.sections(), 10.);
    let to = (x(&a, ten), y(&a, 110.));
    let before = steps(&a);
    drag(&mut a, from, to)?;
    let all = points(&a);
    assert_eq!((all.len(), all[1].0, steps(&a)), (2, 10., before + 1));
    assert!((all[1].1 - 110.).abs() <= 2., "{all:?}");
    // The start moves up and down only.
    see(&mut a);
    let from = (x(&a, 0) + 1., y(&a, 120.));
    drag(&mut a, from, (from.0 + 60., from.1))?;
    assert_eq!(points(&a), all);
    // On the way the project stays as it is, and undo takes back all of it.
    a.action(Undo)?;
    assert_eq!(points(&a)[1].0, 8.);
    a.action(Redo)?;
    see(&mut a);
    let there = a.now.session.sections()[1].frame;
    let point = (x(&a, there), y(&a, all[1].1));
    a.adjust_at(point.0, point.1, -1)?;
    assert_eq!(points(&a), [(0., 120., false)]);
    // A right click on its name hides it again.
    see(&mut a);
    let (hx, hy) = middle(find(&a, Action::Tempo(Part::Head)));
    a.adjust_at(hx, hy, -1)?;
    see(&mut a);
    assert!(!has(&a, Part::Graph));
    Ok(())
}

#[test]
fn the_curve_is_edited_by_keys_like_any_other() -> Result<()> {
    let mut a = Studio::new(None)?;
    keys(&mut a, "Ctrl+Alt+Shift+C")?;
    assert_eq!(a.tab, Tab::Tools(10));
    see(&mut a);
    let page = a.curve_page();
    assert_eq!(
        (page.owner.as_str(), page.name.as_str()),
        ("Song", "Song • Tempo")
    );
    a.cursor = 192_000;
    keys(&mut a, "N Up Up Up Shift+Down")?;
    assert_eq!(points(&a), [(0., 120., false), (8., 122.99, false)]);
    // The first point goes there in a line.
    keys(&mut a, "Left")?;
    a.curve_part(envelope::Part::Do(envelope::Control::Shape), 1)?;
    assert!(points(&a)[0].2);
    // Halfway in beats it is halfway in tempo.
    let map = a.now.session.sections();
    let middle = tempo::frame(&map, 4.);
    assert!((a.now.session.bpm_at(middle).f64() - 121.495).abs() < 0.001);
    // Move a sixteenth later, and copy and paste.
    keys(&mut a, "Right Ctrl+Right")?;
    assert_eq!(points(&a)[1].0, 8.25);
    assert_eq!(a.envelope.selected.len(), 1);
    keys(&mut a, "Ctrl+C")?;
    a.cursor = tempo::frame(&a.now.session.sections(), 16.);
    keys(&mut a, "Ctrl+V")?;
    assert_eq!(points(&a).len(), 3);
    keys(&mut a, "Delete")?;
    assert_eq!(points(&a).len(), 2);
    // Lines cannot bend, and no controller writes them.
    assert!(key(&mut a, "Alt+Up").is_err() || points(&a).len() == 2);
    assert!(a
        .curve_part(envelope::Part::Do(envelope::Control::Bend), 1)
        .is_err());
    assert!(a
        .curve_part(envelope::Part::Do(envelope::Control::Mode), 1)
        .is_err());
    // Removing the curve leaves the first tempo.
    a.curve_part(envelope::Part::Do(envelope::Control::Remove), 1)?;
    assert_eq!(points(&a), [(0., 120., false)]);
    // The owner before the song is the clip, and then the track.
    for _ in 0..2 {
        a.curve_part(envelope::Part::Do(envelope::Control::Owner), -1)?;
    }
    see(&mut a);
    assert_ne!(a.curve_page().owner, "Song");
    a.curve_part(envelope::Part::Do(envelope::Control::Owner), 1)?;
    a.curve_part(envelope::Part::Do(envelope::Control::Owner), 1)?;
    see(&mut a);
    assert_eq!(a.curve_page().owner, "Song");
    Ok(())
}

#[test]
fn points_and_ramps_have_keys_of_their_own() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.cursor = 192_000;
    keys(&mut a, "Alt+Shift+I Alt+'")?;
    assert_eq!(points(&a), [(0., 120., false), (8., 121., false)]);
    keys(&mut a, "Ctrl+Alt+; Ctrl+Alt+Shift+G")?;
    assert_eq!((a.cursor, points(&a)[0].2), (0, true));
    // A point in the middle of a ramp changes nothing.
    let map = a.now.session.sections();
    a.cursor = tempo::frame(&map, 4.);
    let (at, end) = (a.cursor, a.now.session.end());
    keys(&mut a, "Alt+Shift+I")?;
    assert_eq!((points(&a)[1], points(&a).len()), ((4., 120.5, true), 3));
    assert_eq!((a.cursor, a.now.session.end()), (at, end));
    keys(&mut a, "Ctrl+Alt+'")?;
    assert_eq!(a.cursor, tempo::frame(&map, 8.));
    keys(&mut a, "Ctrl+Alt+Shift+U")?;
    assert_eq!(points(&a).len(), 2);
    a.cursor = 0;
    assert!(key(&mut a, "Ctrl+Alt+Shift+U").is_err());
    Ok(())
}

#[test]
fn meters_are_typed_stepped_and_placed_at_bars() -> Result<()> {
    let mut a = Studio::new(None)?;
    // Beat three of bar three: the change comes with the bar.
    a.cursor = 2 * 96_000 + 50_000;
    keys(&mut a, "Alt+M")?;
    write(&mut a, "7/8")?;
    assert_eq!(meters(&a), [(0, 4, 4), (8, 7, 8)]);
    let map = a.now.session.sections();
    // Bars of three and a half quarter notes from there on.
    assert_eq!(tempo::bar(&map, 4), 192_000 + 84_000);
    assert_eq!(map[1].spell(192_000 + 84_000), (4, 1, 1));
    // Nothing has moved, as the tempo is the same.
    assert_eq!(a.cursor, 2 * 96_000 + 50_000);
    keys(&mut a, "Ctrl+Alt+Shift+M")?;
    write(&mut a, "5")?;
    assert_eq!(meters(&a)[1], (8, 5, 8));
    // The lane is there by itself now, with a meter that takes the wheel.
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Tempo(Part::Meter(1))));
    a.wheel(x, y, 0., 1.)?;
    a.meter_unit(a.cursor, 1)?;
    assert_eq!(meters(&a)[1], (8, 6, 16));
    // Double-click in the strip asks for one more.
    let h = find(&a, Action::Tempo(Part::Strip));
    let at = h.x + h.w * (96_000. / a.span as f32) + 3.;
    a.wave_clicks(2);
    a.press(at, h.y + 3.)?;
    a.release()?;
    write(&mut a, "3/4")?;
    // The change that was there keeps its place, and cuts a bar short.
    assert_eq!(meters(&a), [(0, 4, 4), (4, 3, 4), (8, 6, 16)]);
    assert_eq!(a.now.session.section(192_000).bar, 4);
    // A right click takes it away again.
    see(&mut a);
    let (x, y) = middle(find(&a, Action::Tempo(Part::Meter(1))));
    a.adjust_at(x, y, -1)?;
    assert_eq!(meters(&a).len(), 2);
    assert!(a.meter_typed(0, false, "4/5").is_err());
    Ok(())
}

#[test]
fn what_is_on_show_keeps_its_beats() -> Result<()> {
    let mut a = Studio::new(None)?;
    (a.start, a.span) = (96_000, 192_000);
    (a.panel.punch_in, a.panel.punch_out) = (Some(96_000), Some(192_000));
    a.arrange.cycle = Some((48_000, 144_000));
    a.arrange.range = Some((24_000, 48_000));
    a.now.session.add_flag(96_000, "Here")?;
    a.tempo_nudge(120.)?;
    assert_eq!(a.now.session.bpm, 240);
    assert_eq!((a.start, a.span), (48_000, 96_000));
    assert_eq!(
        (a.panel.punch_in, a.panel.punch_out),
        (Some(48_000), Some(96_000))
    );
    assert_eq!(a.arrange.cycle, Some((24_000, 72_000)));
    assert_eq!(a.arrange.range, Some((12_000, 24_000)));
    assert_eq!(a.now.session.cues[0].frame, 48_000);
    a.action(Undo)?;
    assert_eq!((a.start, a.span), (96_000, 192_000));
    assert_eq!(a.panel.punch_in, Some(96_000));
    Ok(())
}

/// A meter change goes from bar line to bar line, by pointer and by command,
/// and nothing that plays moves.
#[test]
fn meters_are_dragged_from_bar_to_bar() -> Result<()> {
    let mut a = Studio::new(None)?;
    a.now.session.add_meter(4 * 96_000, 7, 8)?;
    a.now.session.add_meter(4 * 96_000 + 3 * 84_000, 3, 4)?;
    // The first edit gives the notes to clips and does nothing else to them.
    let own = a.now.session.phrased()?;
    let (clips, steps) = (own.tracks[0].lane.clips.clone(), a.undo.len());
    see(&mut a);
    let from = middle(find(&a, Action::Tempo(Part::Meter(1))));
    let bar = find(&a, Action::Tempo(Part::Strip)).w * (96_000. / a.span as f32);
    drag(&mut a, from, (from.0 - 2.2 * bar, from.1))?;
    assert_eq!(meters(&a)[..2], [(0, 4, 4), (8, 7, 8)]);
    assert_eq!((meters(&a).len(), a.undo.len()), (3, steps + 1));
    assert!(a.now.session.tracks[0].lane.clips == clips);
    // A click without a move asks for another meter, as it did.
    see(&mut a);
    let at = middle(find(&a, Action::Tempo(Part::Meter(1))));
    a.press(at.0, at.1)?;
    a.release()?;
    write(&mut a, "5/4")?;
    assert_eq!(meters(&a)[1], (8, 5, 4));
    // It never passes the one before or the next.
    see(&mut a);
    let from = middle(find(&a, Action::Tempo(Part::Meter(1))));
    drag(&mut a, from, (from.0 - 9. * bar, from.1))?;
    assert_eq!(meters(&a)[1], (4, 5, 4));
    see(&mut a);
    let from = middle(find(&a, Action::Tempo(Part::Meter(1))));
    drag(&mut a, from, (from.0 + 40. * bar, from.1))?;
    let all = meters(&a);
    assert!(all[1].0 > 16 && all[1].0 < all[2].0, "{all:?}");
    // By command, and the one at the start stays.
    a.cursor = tempo::frame(&a.now.session.sections(), all[1].0 as f64) + 9;
    a.perform(commands::index("meter.earlier"))?;
    assert_eq!(meters(&a)[1].0, all[1].0 - 4);
    a.perform(commands::index("meter.later"))?;
    assert_eq!(meters(&a), all);
    a.cursor = 0;
    assert!(a.meter_move(0, 1).is_err());
    Ok(())
}
#[test]
fn tempo_points_go_by_hundredths_with_ctrl() -> Result<()> {
    let mut a = Studio::new(None)?;
    keys(&mut a, "Ctrl+Alt+Shift+L")?;
    see(&mut a);
    let h = find(&a, Action::Tempo(Part::Graph));
    let (x, y) = (h.x + h.w / 2., h.y + h.h / 2.);
    a.press(x, y)?;
    a.release()?;
    let speed = |a: &Studio| a.now.session.points()[1].bpm.f64();
    let old = speed(&a);
    assert_eq!(old.fract(), 0.);
    // The same way of the hand, in whole numbers and with the key held.
    let mut ends = vec![];
    for held in ["", "Ctrl"] {
        see(&mut a);
        a.press(x, y)?;
        hold(&mut a, held);
        a.motion(x, y - 3.);
        a.motion(x, y - 7.);
        a.release()?;
        hold(&mut a, "");
        ends.push(speed(&a) - old);
        a.action(Undo)?;
    }
    assert!(ends[0] >= 1. && ends[0].fract() == 0., "{ends:?}");
    let small = ends[1] * 100.;
    assert!(small > 0.5 && (small - small.round()).abs() < 1e-6 && ends[1] < ends[0], "{ends:?}");
    Ok(())
}
