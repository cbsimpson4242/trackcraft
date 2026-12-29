// SPDX-License-Identifier: GPL-3.0-or-later
//! Views: to the selection, to marked time and back in every editor, the pull
//! on a ruler, the strip with the whole song, and following the playhead.
use super::super::{arrange::On, settings::Follow, shell_tests::*, *};
use super::tests::*;
use super::{Editor, Part};

fn view(a: &Studio) -> (u64, u64) {
    (a.start, a.span)
}
fn mark(a: &mut Studio, from: u64, to: u64) {
    a.arrange.range = Some((from, to));
    a.arrange.lanes = None;
    a.arrange.on = On::Time;
}
fn refused(a: &mut Studio, k: &str) -> Result<()> {
    let before = view(a);
    let said = key(a, k).err().map(|e| format!("{e:#}"));
    ensure!(said.is_some() || !a.status.is_empty(), "{k} says nothing");
    ensure!(view(a) == before, "{k} went somewhere");
    Ok(())
}
/// The same change with nothing left to undo.
fn unchanged(a: &mut Studio, f: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    nothing(a, "a view", f)
}

#[test]
fn the_arrangement_zooms_to_time_and_goes_back() -> Result<()> {
    let mut a = studio()?;
    a.span = a.song();
    refused(&mut a, "Alt+0")?;
    refused(&mut a, "Ctrl+Shift+0")?;
    a.arrange.range = None;
    refused(&mut a, "Ctrl+Shift+9")?;
    let first = view(&a);
    unchanged(&mut a, |a| {
        mark(a, BAR, 2 * BAR);
        key(a, "Ctrl+Shift+9")
    })?;
    let near = view(&a);
    assert!(near.0 < BAR && near.0 + near.1 > 2 * BAR && near.1 < BAR + BAR / 10);
    // Several steps closer are one way back.
    for _ in 0..3 {
        key(&mut a, "+")?;
    }
    let close = view(&a);
    assert!(close.1 < near.1 / 4);
    key(&mut a, "F")?;
    let all = view(&a);
    assert_eq!(all, (0, a.now.session.end()));
    for want in [close, near, first] {
        key(&mut a, "Alt+0")?;
        assert_eq!(view(&a), want);
    }
    refused(&mut a, "Alt+0")?;
    for want in [near, close, all] {
        key(&mut a, "Ctrl+Shift+0")?;
        assert_eq!(view(&a), want);
    }
    refused(&mut a, "Ctrl+Shift+0")?;
    // A new zoom has nothing ahead of it, and a scroll is no zoom.
    key(&mut a, "Alt+0")?;
    key(&mut a, "Ctrl+Alt+F")?;
    refused(&mut a, "Ctrl+Shift+0")?;
    key(&mut a, "Alt+0")?;
    assert_eq!(view(&a), close);
    Ok(())
}

#[test]
fn every_editor_goes_back_by_itself() -> Result<()> {
    let mut a = studio()?;
    a.now.track = KEYS;
    a.now.clip = 0;
    a.action(Tab(Tab::Notes))?;
    a.arrange.focus = false;
    see(&mut a);
    assert_eq!(a.tool_editor(), Editor::Notes);
    let (song, from) = (view(&a), a.midi.roll.look_now());
    mark(&mut a, BEAT, 3 * BEAT);
    see(&mut a);
    key(&mut a, "Ctrl+Shift+9")?;
    let near = a.midi.roll.look_now();
    assert!(near.start <= 480. && near.start + near.span >= 1440. && near.span < 1100.);
    key(&mut a, "F")?;
    assert_ne!(a.midi.roll.look_now(), near);
    key(&mut a, "Alt+0")?;
    assert_eq!(a.midi.roll.look_now(), near);
    key(&mut a, "Alt+0")?;
    assert_eq!(a.midi.roll.look_now(), from);
    assert_eq!(view(&a), song, "the arrangement stays");
    // Time that the clip does not have is shown by the arrangement.
    mark(&mut a, 2 * BAR, 3 * BAR);
    see(&mut a);
    key(&mut a, "Ctrl+Shift+9")?;
    assert_eq!(a.midi.roll.look_now(), from);
    assert!(a.start > BAR && a.span < 2 * BAR);

    // Views of one clip do not fit another.
    key(&mut a, "+")?;
    let k = a.now.session.tracks[KEYS].lane.clips.len() - 1;
    a.now.clip = k;
    a.pick_clips(vec![(KEYS, k)]);
    a.arrange.focus = false;
    see(&mut a);
    assert!(a.view_refusal(false).is_some());

    for track in [SOUND, HITS] {
        (a.now.track, a.now.clip) = (track, 0);
        a.pick_clips(vec![(track, 0)]);
        a.action(Tab(Tab::Notes))?;
        a.arrange.focus = false;
        see(&mut a);
        assert_eq!(a.tool_editor(), Editor::Audio);
        assert!(a.wave.whole);
        let whole = a.wave.span;
        mark(&mut a, BEAT, 2 * BEAT);
        key(&mut a, "Ctrl+Shift+9")?;
        see(&mut a);
        assert!(!a.wave.whole && a.wave.start < BEAT as f64);
        assert!(a.wave.span < 1.1 * BEAT as f64);
        for _ in 0..2 {
            key(&mut a, "+")?;
        }
        key(&mut a, "Alt+0")?;
        assert!((a.wave.span - 1.08 * BEAT as f64).abs() < 1.);
        key(&mut a, "Alt+0")?;
        see(&mut a);
        assert!(a.wave.whole && a.wave.span == whole);
        key(&mut a, "Ctrl+Shift+0")?;
        assert!((a.wave.span - 1.08 * BEAT as f64).abs() < 1.);
    }
    Ok(())
}

#[test]
fn a_pull_on_a_ruler_zooms_and_leaves_the_playhead() -> Result<()> {
    let mut a = studio()?;
    a.cursor = BEAT;
    (a.start, a.span) = (0, a.song());
    see(&mut a);
    let bar = find(&a, Seek);
    let (x, y) = (bar.x + bar.w * 0.5, bar.y + 8.);
    let at = |a: &Studio, x: f32| a.start as f64 + ((x - bar.x) / bar.w) as f64 * a.span as f64;
    let song = view(&a);
    let mid = at(&a, x);
    unchanged(&mut a, |a| {
        a.press(x, y)?;
        a.motion(x + 1., y + 10.);
        a.motion(x, y + 48.);
        assert_eq!(a.any_pointer(), Some(roll::Pointer::Hand));
        a.release()
    })?;
    assert_eq!(a.cursor, BEAT, "the playhead stays");
    assert!((a.span as f64 / song.1 as f64 - 0.5).abs() < 0.01);
    assert!((at(&a, x) - mid).abs() < 200., "what was pointed at stays");
    // The other way, and sideways along with the pointer.
    a.press(x, y)?;
    a.motion(x, y + 60.);
    a.motion(x - 100., y + 48.);
    assert!((at(&a, x - 100.) - mid).abs() < 300.);
    key(&mut a, "Esc")?;
    a.release()?;
    assert!((a.span as f64 / song.1 as f64 - 0.5).abs() < 0.01);
    a.press(x, y)?;
    a.motion(x, y - 200.);
    a.release()?;
    assert_eq!(view(&a), song);
    key(&mut a, "Alt+0")?;
    assert_ne!(view(&a), song);
    // Sideways it still moves the playhead, also if it strays later.
    a.press(x, y)?;
    a.motion(x + 40., y + 2.);
    a.motion(x + 60., y + 90.);
    let here = view(&a);
    a.release()?;
    assert!(a.cursor > BEAT && view(&a) == here);

    // The same in the other editors.
    (a.now.track, a.now.clip) = (KEYS, 0);
    a.action(Tab(Tab::Notes))?;
    a.cursor = 0;
    see(&mut a);
    let bar = middle(find(&a, Roll(roll::Part::Ruler)));
    let before = (a.midi.roll.look_now(), a.midi.roll.cursor);
    drag(&mut a, bar, (bar.0, bar.1 + 48.))?;
    let now = a.midi.roll.look_now();
    assert!((now.span / before.0.span - 0.5).abs() < 0.01);
    assert_eq!((a.cursor, a.midi.roll.cursor), (0, before.1));
    a.arrange.focus = false;
    key(&mut a, "Alt+0")?;
    assert_eq!(a.midi.roll.look_now(), before.0);
    for (track, ruler) in [
        (SOUND, Wave(clip::Part::Ruler)),
        (HITS, Action::Event(events::Part::Ruler)),
    ] {
        (a.now.track, a.now.clip) = (track, 0);
        a.pick_clips(vec![(track, 0)]);
        a.arrange.focus = false;
        see(&mut a);
        let bar = middle(find(&a, ruler));
        let before = (a.wave.span, a.wave.cursor, a.cursor);
        drag(&mut a, bar, (bar.0, bar.1 + 48.))?;
        assert!((a.wave.span / before.0 - 0.5).abs() < 0.01, "{ruler:?}");
        assert_eq!((a.wave.cursor, a.cursor), (before.1, before.2));
        see(&mut a);
    }
    Ok(())
}

#[test]
fn the_strip_shows_and_moves_the_part_in_view() -> Result<()> {
    let mut a = studio()?;
    let song = a.song();
    (a.start, a.span) = (0, song / 4);
    see(&mut a);
    let strip = Action::Hand(Part::Strip);
    let h = find(&a, strip);
    assert!(h.y < find(&a, Seek).y, "it is above the arrangement");
    let x = |f: u64| h.x + (f as f64 / song as f64) as f32 * h.w;
    let y = h.y + h.h / 2.;
    let close = |a: u64, b: u64| assert!(a.abs_diff(b) < song / 300, "{a} is not {b}");
    // Drag it to the middle.
    unchanged(&mut a, |a| drag(a, (x(song / 8), y), (x(song / 2), y)))?;
    close(a.start, song * 3 / 8);
    assert_eq!(a.span, song / 4);
    // Its ends zoom, and the other one stays.
    let from = x(a.start + a.span);
    drag(&mut a, (from, y), (x(song * 7 / 8), y))?;
    close(a.start, song * 3 / 8);
    close(a.span, song / 2);
    see(&mut a);
    let end = a.start + a.span;
    let from = x(a.start) + 1.;
    drag(&mut a, (from, y), (x(song * 3 / 4), y))?;
    close(a.start, song * 3 / 4);
    close(a.start + a.span, end);
    // One end never passes the other, and nothing leaves the song.
    see(&mut a);
    let (first, last) = (a.start, x(a.start + a.span));
    drag(&mut a, (last, y), (h.x, y))?;
    assert!(a.start == first && a.span == 480);
    see(&mut a);
    // Beside it, it comes over.
    let p = (x(song / 5), y);
    a.press(p.0, p.1)?;
    a.release()?;
    close(a.start, song / 5);
    let here = view(&a);
    a.press(p.0, p.1)?;
    a.motion(h.x + h.w + 500., y);
    assert_eq!(a.start + a.span, song);
    key(&mut a, "Esc")?;
    a.release()?;
    assert_eq!(view(&a), here);
    // Two clicks show everything, and the button goes back.
    a.wave_clicks(2);
    a.press(p.0, p.1)?;
    a.release()?;
    assert_eq!(view(&a), (0, song));
    click(&mut a, Action::Hand(Part::Back))?;
    assert_eq!(view(&a), here);
    // The wheel zooms around the time below it.
    key(&mut a, "F")?;
    see(&mut a);
    a.wheel(x(song / 2), y, 0., 1.)?;
    assert!(a.span < song);
    close(a.start + a.span / 2, song / 2);
    Ok(())
}

#[test]
fn the_playhead_is_kept_in_view_or_not() -> Result<()> {
    let mut a = studio()?;
    assert!(a.keeping_up());
    (a.start, a.span) = (0, BAR);
    key(&mut a, "Ctrl+Shift+8")?;
    assert_eq!(a.prefs.set.follow, Follow::Off);
    a.cursor = 2 * BAR;
    a.follow_playhead();
    assert_eq!(a.start, 0);
    key(&mut a, "Ctrl+Shift+8")?;
    a.follow_playhead();
    assert_eq!(a.start, 2 * BAR);
    // The way it follows comes back.
    a.prefs.set.follow = Follow::Smooth;
    see(&mut a);
    click(
        &mut a,
        Action::Command(commands::index("view.follow") as u16),
    )?;
    assert_eq!(a.prefs.set.follow, Follow::Off);
    click(
        &mut a,
        Action::Command(commands::index("view.follow") as u16),
    )?;
    assert_eq!(a.prefs.set.follow, Follow::Smooth);
    // A view that was taken elsewhere waits for the playhead.
    a.prefs.set.follow = Follow::Page;
    (a.start, a.span) = (0, BAR);
    a.cursor = 10_000;
    see(&mut a);
    let h = find(&a, Action::Hand(Part::Strip));
    let y = h.y + h.h / 2.;
    a.press(h.x + h.w - 2., y)?;
    a.release()?;
    let far = a.start;
    a.follow_playhead();
    assert_eq!(a.start, far);
    a.cursor = far + 100;
    a.follow_playhead();
    a.cursor = 0;
    a.follow_playhead();
    assert_eq!(a.start, 0);
    Ok(())
}

#[test]
fn the_strip_is_drawn_in_every_theme_and_scale() -> Result<()> {
    let mut a = studio()?;
    (a.start, a.span) = (BAR, BAR);
    mark(&mut a, BAR, 2 * BAR);
    key(&mut a, "Ctrl+Shift+9")?;
    assert_eq!(all_looks(&mut a, "the strip"), [""; 0]);
    // Close to a single point of a long song it can still be held.
    (a.start, a.span) = (0, 480);
    see(&mut a);
    let h = find(&a, Action::Hand(Part::Strip));
    drag(
        &mut a,
        (h.x + 2., h.y + 6.),
        (h.x + 2. + h.w / 2., h.y + 6.),
    )?;
    let half = a.song() / 2;
    assert!(a.start.abs_diff(half) < half / 50);
    assert_eq!(all_looks(&mut a, "a short view"), [""; 0]);
    Ok(())
}

#[test]
fn the_hint_is_that_of_the_tool_in_hand() -> Result<()> {
    use super::{hint, Tool};
    let mut a = studio()?;
    let said = |a: &mut Studio| {
        crate::paint::audit::begin();
        see(a);
        let all = crate::paint::audit::end();
        all.into_iter().map(|t| t.0).collect::<Vec<_>>().join("\n")
    };
    let p = at(&a, BAR / 2, 0);
    a.motion(p.0, p.1);
    for tool in [Tool::Knife, Tool::Eraser] {
        a.tool_pick(Editor::Arrange, tool)?;
        let start = &hint(Editor::Arrange, tool)[..20];
        assert!(said(&mut a).contains(start), "{tool:?}");
    }
    a.tool_pick(Editor::Arrange, Tool::Pointer)?;
    assert!(said(&mut a).contains("Drag to move"));
    Ok(())
}

#[test]
fn the_strip_and_the_lane_of_the_tempo_have_room_of_their_own() -> Result<()> {
    use crate::audio::automation::{Owner, Param};
    use crate::studio::strands::{self, Place};
    let mut a = studio()?;
    a.now.session.strands.tempo = Some(true);
    a.tempo_refresh();
    a.strand_show(Owner::PROJECT, Param::Crossfade)?;
    see(&mut a);
    let apart = |a: &Studio, what: &str| {
        // From top to bottom, and none reaches into the next one.
        let strip = find(a, Action::Hand(Part::Strip));
        let ruler = find(a, Seek);
        let graph = |h: &&Hit| {
            let lane = arrange::Part::Strand(strands::Part::Graph(1));
            h.action == Action::Tempo(pace::Part::Graph) || h.action == Action::Arrange(lane)
        };
        let mut all = vec![strip, ruler];
        all.extend(a.hits.iter().filter(graph).copied());
        all.push(find(a, Action::Arrange(arrange::Part::Field)));
        for pair in all.windows(2) {
            let end = pair[0].y + pair[0].h;
            assert!(end <= pair[1].y + 0.5, "{what}: {pair:?}");
        }
        all.len()
    };
    for rows in ["Ctrl+Alt+1", "Ctrl+Alt+2", "Ctrl+Alt+3", "Ctrl+Alt+4"] {
        a.arrange.strands.focus = false;
        key(&mut a, rows)?;
        a.strand_give(Place::new(Owner::PROJECT, Param::Tempo));
        for round in 0..4 {
            for size in SIZES {
                look(&mut a, size);
                apart(&a, &format!("{rows}, height {round}, {size:?}"));
            }
            see(&mut a);
            key(&mut a, "Z")?;
        }
        // Folded it is a strip of its own.
        key(&mut a, "V")?;
        see(&mut a);
        apart(&a, rows);
        key(&mut a, "V")?;
    }
    see(&mut a);
    assert!(apart(&a, "open") > 3, "the lane is on show");
    Ok(())
}
