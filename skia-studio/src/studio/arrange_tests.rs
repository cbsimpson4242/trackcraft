// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips, marked time, markers, tracks and folders, as they are used.
use super::super::{
    arrange::{On, Part},
    shell_tests::*,
    *,
};
use crate::audio::automation::{self as auto, Owner, Param, Point, Shape};
use crate::audio::{pace::Watch, routing::Output};
use session::folders::Row;

const BAR: u64 = 96_000;

fn clips(a: &Studio, i: usize) -> Vec<(u64, u64)> {
    let l = &a.now.session.tracks[i].lane.clips;
    let mut all: Vec<_> = l
        .iter()
        .filter(|c| !c.is_blank())
        .map(|c| (c.start, c.end()))
        .collect();
    all.sort_unstable();
    all
}
fn names(a: &Studio) -> Vec<String> {
    let t = a.now.session.tracks.iter();
    t.map(|t| t.lane.name.clone()).collect()
}
fn row(a: &Studio, r: usize) -> String {
    match a.arrange.rows[r].row {
        Row::Track(i) => a.now.session.tracks[i].lane.name.clone(),
        Row::Folder(k) => a.now.session.folders[k].name.clone(),
    }
}
fn rows(a: &Studio) -> String {
    let line = |r: usize| "-".repeat(a.arrange.rows[r].depth as usize) + &row(a, r);
    (0..a.arrange.rows.len())
        .map(line)
        .collect::<Vec<_>>()
        .join(", ")
}
/// Two audio tracks and one of notes, four bars each.
fn small() -> Result<Studio> {
    let mut a = Studio::new(None)?;
    let keep = [1, 2, 0];
    let t = keep.map(|i| a.now.session.tracks[i].clone());
    a.now.session.tracks = t.into();
    for t in &mut a.now.session.tracks {
        let c = t.lane.clips[0].clone();
        t.lane.clips = (0..4)
            .map(|b| session::Clip {
                start: b * 2 * BAR,
                offset: 0,
                len: BAR,
                ..c.clone()
            })
            .collect();
    }
    let s = a.now.session.clone();
    let mut a = Studio::from_session(s, "Small".into());
    see(&mut a);
    Ok(a)
}

#[test]
fn clips_are_framed_clicked_moved_and_copied_together() -> Result<()> {
    let mut a = small()?;
    // A frame around two bars of two tracks.
    let (from, to) = (at(&a, BAR + BAR / 2, 0), at(&a, 5 * BAR, 1));
    a.press(from.0, from.1)?;
    a.motion(to.0, to.1);
    see(&mut a);
    assert!(a.arrange.band().is_some());
    a.release()?;
    assert_eq!(a.picked(), [(0, 1), (0, 2), (1, 1), (1, 2)]);
    assert!(a.arrange.focus && steps(&a) == 0);
    // Shift adds what another frame catches, a plain click keeps one.
    hold(&mut a, "Shift");
    let (from, to) = (at(&a, 5 * BAR + BAR / 2, 0), at(&a, 6 * BAR + BAR / 2, 2));
    drag(&mut a, (from.0 - 1., from.1), to)?;
    assert_eq!(a.picked().len(), 7);
    hold(&mut a, "");
    // Held by any of them, all move. The grid holds the one that is held.
    let start = at(&a, 2 * BAR + BAR / 2, 0);
    let end = at(&a, 3 * BAR + BAR / 2 + 900, 0);
    drag(&mut a, start, end)?;
    assert_eq!(
        clips(&a, 0),
        [
            (0, BAR),
            (3 * BAR, 4 * BAR),
            (5 * BAR, 6 * BAR),
            (7 * BAR, 8 * BAR)
        ]
    );
    assert_eq!(clips(&a, 2)[3], (7 * BAR, 8 * BAR));
    assert_eq!((steps(&a), a.picked().len()), (1, 7));
    a.action(Undo)?;
    assert_eq!(clips(&a, 0)[1], (2 * BAR, 3 * BAR));

    // Ctrl+click adds and takes away without moving the playhead.
    see(&mut a);
    a.pick_none();
    click(&mut a, Clip(0, 0))?;
    let cursor = a.cursor;
    hold(&mut a, "Ctrl");
    click(&mut a, Clip(1, 1))?;
    click(&mut a, Clip(1, 2))?;
    assert_eq!(a.picked(), [(0, 0), (1, 1), (1, 2)]);
    click(&mut a, Clip(1, 1))?;
    assert_eq!((a.picked(), a.cursor), (vec![(0, 0), (1, 2)], cursor));
    // Shift+click takes everything between.
    hold(&mut a, "Shift");
    a.pick_none();
    a.now.track = 0;
    a.now.clip = 0;
    click(&mut a, Clip(1, 1))?;
    assert_eq!(a.picked(), [(0, 0), (0, 1), (1, 0), (1, 1)]);
    hold(&mut a, "");

    // A clip that only happens to be selected does not join in.
    a.pick_none();
    a.show_track(2)?;
    a.arrange.focus = false;
    hold(&mut a, "Ctrl");
    click(&mut a, Clip(0, 1))?;
    assert_eq!(a.picked(), [(0, 1)]);
    // Names and knobs of tracks both take Ctrl for more tracks.
    click(&mut a, Select(0))?;
    click(&mut a, Volume(1))?;
    assert_eq!(
        (a.arrange.tracks.clone(), a.tab),
        (vec![0, 1], Tab::Devices)
    );
    hold(&mut a, "");
    // With Ctrl held a drag leaves copies, also on another track.
    a.pick_clips(vec![(0, 0), (0, 1)]);
    see(&mut a);
    hold(&mut a, "Ctrl");
    let start = at(&a, BAR / 2, 0);
    let end = at(&a, BAR + BAR / 2, 1);
    a.press(start.0, start.1)?;
    a.motion(end.0, end.1);
    let ghost = a.arrange.ghost.clone().expect("copies on their way");
    assert!(ghost.copy && ghost.dt == BAR as i64);
    see(&mut a);
    assert_eq!(clips(&a, 0).len(), 4);
    a.release()?;
    hold(&mut a, "");
    assert_eq!((clips(&a, 0).len(), clips(&a, 1).len()), (4, 6));
    assert_eq!(a.picked(), [(1, 4), (1, 5)]);
    let s = &a.now.session;
    let (old, new) = (&s.tracks[0], &s.tracks[1]);
    let c = &new.lane.clips[4];
    assert_eq!(
        new.media.samples(c.offset, c.len)?,
        old.media.samples(0, BAR)?
    );
    let id = a.now.id;
    a.action(Undo)?;
    assert_eq!(clips(&a, 1).len(), 4);
    assert!(a.now.id != id);
    // Audio goes on a track of notes as well, and stays audio.
    see(&mut a);
    let end = at(&a, BAR / 2, 2);
    let moved = a.picked().len();
    drag(&mut a, start, end)?;
    assert_eq!((clips(&a, 0).len(), clips(&a, 2).len()), (4 - moved, 4 + moved));
    let t = &a.now.session.tracks[2];
    assert_eq!(t.lane.clips.iter().filter(|c| c.audio).count(), moved);
    a.action(Undo)?;
    assert_eq!((clips(&a, 0).len(), clips(&a, 2).len()), (4, 4));
    // Escape drops a drag.
    see(&mut a);
    a.press(start.0, start.1)?;
    a.motion(start.0 + 200., start.1);
    key(&mut a, "Esc")?;
    a.release()?;
    assert_eq!(clips(&a, 0)[0], (0, BAR));
    Ok(())
}

#[test]
fn every_pointer_edit_has_keys() -> Result<()> {
    let mut a = small()?;
    // The arrangement takes the keys, and gives them back.
    key(&mut a, "`")?;
    assert_eq!(a.layers()[0], commands::Context::Arrange);
    keys(&mut a, "Tab N")?;
    assert_eq!(a.picked(), [(0, 1), (0, 2)]);
    keys(&mut a, "Ctrl+Right")?;
    assert_eq!(clips(&a, 0)[1], (2 * BAR + 6000, 3 * BAR + 6000));
    keys(&mut a, "Ctrl+Shift+Left")?;
    assert_eq!(clips(&a, 0)[1].0, 2 * BAR + 6000 - 48);
    // Off the grid, a step goes to the next line first.
    keys(&mut a, "Ctrl+Right")?;
    assert_eq!(clips(&a, 0)[1].0, 2 * BAR + 6000);
    keys(&mut a, "Ctrl+Left Ctrl+Down")?;
    assert_eq!((clips(&a, 0).len(), clips(&a, 1).len()), (2, 6));
    assert_eq!((steps(&a), a.now.track), (5, 1));
    keys(&mut a, "Ctrl+C Ctrl+D")?;
    assert_eq!((clips(&a, 1).len(), a.picked().len()), (8, 2));
    keys(&mut a, "Delete")?;
    assert_eq!(clips(&a, 1).len(), 6);
    a.cursor = 9 * BAR;
    a.now.track = 2;
    keys(&mut a, "Ctrl+V")?;
    // Beside the notes of that track.
    assert_eq!((a.now.session.tracks.len(), a.now.track), (3, 2));
    assert_eq!(clips(&a, 2)[4..], [(9 * BAR, 10 * BAR), (11 * BAR, 12 * BAR)]);
    a.action(Undo)?;
    assert_eq!(clips(&a, 2).len(), 4);
    keys(&mut a, "Ctrl+A")?;
    assert_eq!(a.picked().len(), 12);
    a.cursor = BAR / 2;
    keys(&mut a, "S")?;
    assert_eq!(
        (clips(&a, 0)[1], clips(&a, 2)[1]),
        ((BAR / 2, BAR), (BAR / 2, BAR))
    );
    keys(&mut a, "Ctrl+Z M")?;
    let silent = |a: &Studio| {
        let l = a.now.session.tracks.iter().flat_map(|t| &t.lane.clips);
        l.filter(|c| c.silent).count()
    };
    assert_eq!(silent(&a), 12);
    keys(&mut a, "M Esc")?;
    assert!(silent(&a) == 0 && a.arrange.clips.is_empty());
    // Names and colours, with one step for each.
    a.show_track(2)?;
    a.arrange.focus = true;
    keys(&mut a, "Tab N C Alt+Enter")?;
    a.type_text("Verse")?;
    key(&mut a, "Enter")?;
    let i = a.now.track;
    let l = &a.now.session.tracks[i].lane.clips;
    let done = l
        .iter()
        .filter(|c| c.cue().name == "Verse" && c.cue().color == 1);
    assert_eq!(done.count(), 2);
    // The last clip may go too, and the track stays.
    keys(&mut a, "Ctrl+A Delete")?;
    assert_eq!(a.now.session.tracks.len(), 3);
    assert!(a.now.session.tracks.iter().all(|t| t.lane.is_blank()));
    see(&mut a);
    a.start_check()?;
    keys(&mut a, "Ctrl+Z")?;
    assert_eq!(a.picked().len(), 1);
    // A click in the panel below gives its keys back.
    a.action(Action::Tab(Tab::Tools(0)))?;
    assert!(!a.arrange.focus && a.layers()[0] != commands::Context::Arrange);
    Ok(())
}
impl Studio {
    /// Nothing on an empty song may divide by zero or point nowhere.
    fn start_check(&mut self) -> Result<()> {
        for a in [Fit, ZoomIn, ZoomOut, Next, Previous] {
            self.action(a)?;
        }
        assert!(self.span > 1000);
        Ok(())
    }
}

fn ramp(a: &mut Studio) -> Result<()> {
    let points = vec![
        Point::new(0, 0., Shape::Linear),
        Point::new(8 * BAR, 1., Shape::Linear),
    ];
    auto::store(&mut a.now.session, Owner::Track(0), &Param::Gain, points)
}
fn gain(a: &Studio, at: u64) -> f32 {
    let p = auto::points(&a.now.session, Owner::Track(0), &Param::Gain);
    auto::value(&p.unwrap(), at).unwrap()
}

#[test]
fn marked_time_is_cut_pasted_rippled_and_looped() -> Result<()> {
    let mut a = small()?;
    ramp(&mut a)?;
    a.flag_name_at(3 * BAR, "Bridge")?;
    let song = render(&a.now.session)?;
    // The time strip marks every track.
    see(&mut a);
    let strip = find(&a, Action::Arrange(Part::Time));
    let y = strip.y + strip.h / 2.;
    let x = |a: &Studio, f: u64| at(a, f, 0).0;
    let (l, r) = (x(&a, 2 * BAR), x(&a, 4 * BAR));
    drag(&mut a, (l, y), (r, y))?;
    assert_eq!(
        (a.arrange.range, a.arrange.lanes.clone()),
        (Some((2 * BAR, 4 * BAR)), None)
    );
    assert_eq!(a.cursor, 2 * BAR);
    // Its ends can be dragged, and Shift+click stretches it.
    see(&mut a);
    let edge = middle(find(&a, Action::Arrange(Part::Edge(true))));
    let to = x(&a, 5 * BAR);
    drag(&mut a, edge, (to, edge.1))?;
    assert_eq!(a.arrange.range, Some((2 * BAR, 5 * BAR)));
    see(&mut a);
    hold(&mut a, "Shift");
    let to = x(&a, 4 * BAR);
    a.press(to, y)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!(a.arrange.range, Some((2 * BAR, 4 * BAR)));

    keys(&mut a, "Shift+Delete")?;
    assert_eq!(steps(&a), 3);
    assert_eq!(
        clips(&a, 1),
        [(0, BAR), (2 * BAR, 3 * BAR), (4 * BAR, 5 * BAR)]
    );
    assert!(a.now.session.cues.is_empty());
    // The curve closed up with the time.
    assert!((gain(&a, 2 * BAR + 10) - 0.5).abs() < 0.001);
    let cut = render(&a.now.session)?;
    let n = 2 * BAR as usize;
    near(&cut[..n - 200], &song[..n - 200], 2e-3);
    near(&cut[n + 200..], &song[2 * n + 200..], 2e-3);
    a.action(Undo)?;
    assert_eq!(a.arrange.range, None);

    // Silence goes in and the rest moves back, on one track if so marked.
    see(&mut a);
    // On the very edge of a clip Alt would stretch it, so this begins beside it.
    hold(&mut a, "Alt");
    let (from, to) = (at(&a, 2 * BAR, 0), at(&a, 3 * BAR, 1));
    drag(&mut a, (from.0 - 2., from.1), to)?;
    hold(&mut a, "");
    assert_eq!(a.arrange.lanes, Some(vec![0, 1]));
    keys(&mut a, "Insert")?;
    assert_eq!(clips(&a, 0)[1].0, 3 * BAR);
    assert_eq!(clips(&a, 1)[1].0, 3 * BAR);
    assert_eq!(clips(&a, 2)[1].0, 2 * BAR);
    assert_eq!(a.now.session.cues[0].frame, 3 * BAR);
    assert!((gain(&a, 3 * BAR) - 0.25).abs() < 1e-3);
    a.action(Undo)?;

    // Marking by keys, copying with curves, pasting over and between.
    a.pick_none();
    a.cursor = 2 * BAR;
    for _ in 0..16 {
        key(&mut a, "Shift+Right")?;
    }
    assert_eq!(a.arrange.range, Some((2 * BAR, 3 * BAR)));
    keys(&mut a, "Shift+Left Shift+Right Q")?;
    assert_eq!(a.picked().len(), 3);
    a.arrange.on = On::Time;
    keys(&mut a, "Ctrl+C")?;
    a.cursor = 4 * BAR;
    keys(&mut a, "Ctrl+V")?;
    assert!((gain(&a, 4 * BAR + 10) - 0.25).abs() < 1e-3);
    let now = render(&a.now.session)?;
    let part = |v: &[f32], bar: usize| {
        v[bar * BAR as usize + 200..(bar + 1) * BAR as usize - 200].to_vec()
    };
    near(&part(&now, 4), &part(&song, 2), 2e-3);
    a.action(Undo)?;
    a.cursor = BAR;
    keys(&mut a, "Ctrl+Shift+V")?;
    assert_eq!(
        clips(&a, 0),
        [
            (0, BAR),
            (BAR, 2 * BAR),
            (3 * BAR, 4 * BAR),
            (5 * BAR, 6 * BAR),
            (7 * BAR, 8 * BAR)
        ]
    );
    a.action(Undo)?;
    a.arrange.range = Some((0, BAR));
    a.arrange.on = On::Time;
    keys(&mut a, "Ctrl+Shift+D")?;
    assert_eq!(
        clips(&a, 0)[..3],
        [(0, BAR), (BAR, 2 * BAR), (3 * BAR, 4 * BAR)]
    );
    assert_eq!(a.now.session.cues[0].frame, 4 * BAR);
    a.action(Undo)?;
    // Without rippling, a delete leaves a hole. Split cuts at both ends.
    a.arrange.range = Some((BAR / 2, 2 * BAR + BAR / 2));
    a.arrange.on = On::Time;
    keys(&mut a, "S")?;
    assert_eq!(clips(&a, 0).len(), 6);
    keys(&mut a, "Ctrl+Z")?;
    a.arrange.range = Some((BAR / 2, 2 * BAR + BAR / 2));
    a.arrange.on = On::Time;
    keys(&mut a, "Delete")?;
    assert_eq!(
        clips(&a, 0)[..2],
        [(0, BAR / 2), (2 * BAR + BAR / 2, 3 * BAR)]
    );
    assert!((gain(&a, 4 * BAR) - 0.5).abs() < 1e-3);
    keys(&mut a, "Ctrl+Z")?;

    // The loop follows the marked time and lets go of it again.
    a.arrange.range = Some((BAR, 3 * BAR));
    keys(&mut a, "P")?;
    assert_eq!(a.now.session.cycle_range(), (BAR, 3 * BAR));
    keys(&mut a, "P")?;
    assert_eq!(a.now.session.cycle_range(), (0, 7 * BAR));
    // A click below clears the mark and moves the playhead.
    see(&mut a);
    let to = at(&a, 3 * BAR + BAR / 2, 1);
    a.press(to.0, to.1)?;
    a.release()?;
    assert!(a.arrange.range.is_none() && a.cursor.abs_diff(3 * BAR + BAR / 2) < 6001);
    assert_eq!(a.now.track, 1);
    Ok(())
}
impl Studio {
    fn flag_name_at(&mut self, at: u64, name: &str) -> Result<()> {
        self.cursor = at;
        self.flag_add()?;
        self.flag_rename()?;
        self.type_text(name)?;
        self.entry_key("\n")
    }
}

#[test]
fn markers_are_named_moved_listed_and_jumped_to() -> Result<()> {
    let mut a = small()?;
    a.flag_name_at(BAR, "Verse")?;
    a.flag_name_at(4 * BAR, "Chorus")?;
    assert_eq!(steps(&a), 4);
    assert!(a.flag_add().is_err());
    a.cursor = 0;
    keys(&mut a, "Ctrl+.")?;
    assert_eq!(a.cursor, BAR);
    keys(&mut a, "Ctrl+.")?;
    assert_eq!(a.cursor, 4 * BAR);
    assert!(key(&mut a, "Ctrl+.").is_err());
    keys(&mut a, "Ctrl+,")?;
    assert_eq!(a.cursor, BAR);
    // Dragged on the ruler, as one step.
    see(&mut a);
    let h = find(&a, Action::Arrange(Part::Flag(0)));
    let by = at(&a, 2 * BAR, 0).0 - at(&a, BAR, 0).0;
    drag(&mut a, (h.x + 3., h.y + 5.), (h.x + 3. + by, h.y + 5.))?;
    assert_eq!((a.now.session.cues[0].frame, steps(&a)), (2 * BAR, 5));
    a.cursor = 3 * BAR;
    keys(&mut a, "Alt+Shift+M")?;
    assert_eq!(a.now.session.cues[0].frame, 3 * BAR);
    // By name from the palette, and from a list of their own.
    keys(&mut a, "Ctrl+K")?;
    a.type_text("chorus")?;
    assert_eq!(a.desk.palette.as_ref().unwrap().rows[0].name, "Chorus");
    keys(&mut a, "Enter")?;
    assert_eq!(a.cursor, 4 * BAR);
    keys(&mut a, "Ctrl+J Home Enter")?;
    assert_eq!(a.cursor, 3 * BAR);
    // A double click adds one, a right click takes it away.
    see(&mut a);
    let h = find(&a, Action::Arrange(Part::Flags));
    a.wave_clicks(2);
    a.press(at(&a, 6 * BAR, 0).0, h.y + 6.)?;
    a.release()?;
    a.wave_clicks(1);
    assert_eq!(a.now.session.cues.len(), 3);
    see(&mut a);
    let h = find(&a, Action::Arrange(Part::Flag(2)));
    a.secondary(h.x + 3., h.y + 5.)?;
    assert_eq!(a.now.session.cues.len(), 2);
    keys(&mut a, "Alt+Shift+N")?;
    assert_eq!(a.now.session.cues.len(), 1);
    Ok(())
}

#[test]
fn folders_route_fold_nest_and_move() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    let song = render(&a.now.session)?;
    // Three tracks by Ctrl+click on their names, then into a folder.
    click(&mut a, Select(1))?;
    hold(&mut a, "Ctrl");
    click(&mut a, Select(2))?;
    click(&mut a, Select(4))?;
    hold(&mut a, "");
    assert_eq!(a.arrange.tracks, [1, 2, 4]);
    keys(&mut a, "Ctrl+G")?;
    let want = "Prism Arp, Folder 1, -Deep Kick, -Sub Bass, -Closed Hats, Glass Chords, Bell Echo";
    assert_eq!(rows(&a), want);
    let id = a.now.session.folders[0].id;
    assert_eq!((a.arrange.folder, steps(&a)), (Some(id), 1));
    let bus = a.now.session.folders[0].bus;
    assert_eq!(
        a.now.session.tracks[1].lane.routing.output,
        Output::Bus(bus)
    );
    near(&render(&a.now.session)?, &song, 1e-5);
    // Its name goes to the bus too.
    keys(&mut a, "Ctrl+F2")?;
    a.type_text("Rhythm")?;
    keys(&mut a, "Enter")?;
    assert_eq!(a.now.session.routing.buses[0].name, "Rhythm");
    // Folding hides the tracks and is not an edit.
    let before = steps(&a);
    click(&mut a, Action::Arrange(Part::Fold(1)))?;
    assert_eq!(rows(&a), "Prism Arp, Rhythm, Glass Chords, Bell Echo");
    assert_eq!(steps(&a), before);
    see(&mut a);
    assert!(!a.hits.iter().any(|h| h.action == Select(1)));
    keys(&mut a, "Ctrl+Z Ctrl+Shift+Z")?;
    assert!(a.now.session.folders[0].folded, "undo leaves folding alone");
    keys(&mut a, "Alt+O")?;
    assert_eq!(a.arrange.rows.len(), 7);

    // A track is dragged into it by its name, and out again by keys.
    a.first = 1;
    see(&mut a);
    let from = find(&a, Select(5));
    let to = find(&a, Select(1));
    a.press(from.x + 20., from.y + 9.)?;
    a.motion(from.x + 20., from.y - 30.);
    a.motion(to.x + 20., to.y + to.h - 4.);
    see(&mut a);
    assert_eq!(a.arrange.drop.unwrap().depth, 1);
    a.release()?;
    let want = "Prism Arp, Rhythm, -Deep Kick, -Bell Echo, -Sub Bass, -Closed Hats, Glass Chords";
    assert_eq!(rows(&a), want);
    let t = &a.now.session.tracks[2];
    assert_eq!(
        (t.lane.name.as_str(), t.lane.routing.output),
        ("Bell Echo", Output::Bus(bus))
    );
    near(&render(&a.now.session)?, &song, 1e-5);
    let order = [
        "Prism Arp, Rhythm, -Deep Kick, -Sub Bass, -Bell Echo, -Closed Hats, Glass Chords",
        "Prism Arp, Rhythm, -Deep Kick, -Sub Bass, -Closed Hats, -Bell Echo, Glass Chords",
        "Prism Arp, Rhythm, -Deep Kick, -Sub Bass, -Closed Hats, Bell Echo, Glass Chords",
        "Prism Arp, Rhythm, -Deep Kick, -Sub Bass, -Closed Hats, Glass Chords, Bell Echo",
    ];
    for want in order {
        keys(&mut a, "Alt+Shift+.")?;
        assert_eq!(rows(&a), want);
    }
    assert!(key(&mut a, "Alt+Shift+.").is_err());
    for want in order.iter().rev().skip(1) {
        keys(&mut a, "Alt+Shift+,")?;
        assert_eq!(rows(&a), *want);
    }
    keys(&mut a, "Alt+Shift+, Alt+Shift+,")?;
    assert_eq!(
        rows(&a),
        "Prism Arp, Rhythm, -Bell Echo, -Deep Kick, -Sub Bass, -Closed Hats, Glass Chords"
    );
    keys(&mut a, "Alt+Shift+,")?;
    assert_eq!(
        rows(&a),
        "Prism Arp, Bell Echo, Rhythm, -Deep Kick, -Sub Bass, -Closed Hats, Glass Chords"
    );
    assert_eq!(a.now.session.tracks[1].lane.routing.output, Output::Master);
    // Armed tracks stay armed wherever they go, and the selection follows.
    a.arm(1)?;
    keys(&mut a, "Alt+Shift+,")?;
    assert!(a.live.armed(0) && a.now.track == 0);
    a.action(Undo)?;
    assert!(a.live.armed(1) && !a.live.armed(0));

    // A folder goes into another one, and everything with it.
    a.pick_folder(id);
    keys(&mut a, "Ctrl+G")?;
    assert_eq!(rows(&a).matches("--").count(), 3);
    let outer = a.now.session.folders[1].clone();
    assert_eq!(
        a.now.session.routing.bus(bus).unwrap().output,
        Output::Bus(outer.bus)
    );
    near(&render(&a.now.session)?, &song, 1e-5);
    keys(&mut a, "Alt+D")?;
    assert_eq!(
        (a.now.session.tracks.len(), a.now.session.folders.len()),
        (9, 4)
    );
    keys(&mut a, "Ctrl+Delete Ctrl+Shift+Z")?;
    assert_eq!(
        (a.now.session.tracks.len(), a.now.session.folders.len()),
        (6, 2)
    );
    a.pick_folder(outer.id);
    keys(&mut a, "Ctrl+Shift+G")?;
    assert_eq!(rows(&a).matches("--").count(), 0);
    // Added next to a track inside, a bounce belongs to the folder too.
    a.show_track(3)?;
    let base = a.now.clone();
    let mut extra = a.now.session.tracks[0].clone();
    extra.lane.name = "Print".into();
    extra.lane.folder = 0;
    a.now.session.tracks.insert(4, extra);
    a.commit(base);
    assert_eq!(a.now.session.tracks[4].lane.folder, id);
    Ok(())
}

#[test]
fn tracks_are_copied_coloured_sized_and_found() -> Result<()> {
    let mut a = Studio::new(None)?;
    see(&mut a);
    a.action(Select(1))?;
    let points = vec![
        Point::new(0, 0.3, Shape::Linear),
        Point::new(BAR, 0.6, Shape::Linear),
    ];
    auto::store(&mut a.now.session, Owner::Track(1), &Param::Volume, points)?;
    keys(&mut a, "Alt+H Alt+H Alt+Shift+H")?;
    assert_eq!(a.now.session.tracks[1].lane.look.color, 1);
    keys(&mut a, "Alt+D")?;
    let (old, new) = (&a.now.session.tracks[1].lane, &a.now.session.tracks[2].lane);
    assert_eq!(new.name, "Deep Kick 2");
    let plain = session::Lane {
        name: old.name.clone(),
        ..new.clone()
    };
    assert_eq!(&plain, old);
    assert_eq!((a.now.track, steps(&a)), (2, 4));
    keys(&mut a, "Ctrl+Delete")?;
    assert_eq!(names(&a).len(), 6);
    keys(&mut a, "Ctrl+Z")?;
    assert_eq!(names(&a)[2], "Deep Kick 2");
    // Copied to somewhere else in the same project.
    a.show_track(0)?;
    keys(&mut a, "Ctrl+Alt+C")?;
    a.show_track(6)?;
    keys(&mut a, "Ctrl+Alt+V")?;
    assert_eq!(names(&a)[7], "Prism Arp 2");

    // Heights by dragging the lower edge, by keys, and for all together.
    see(&mut a);
    a.first = 0;
    see(&mut a);
    let usual = a.arrange.heights[1];
    let edge = find(&a, Action::Arrange(Part::Height(1)));
    drag(
        &mut a,
        (edge.x + 30., edge.y + 2.),
        (edge.x + 30., edge.y + 2. + usual),
    )?;
    assert_eq!(a.now.session.tracks[1].lane.look.percent(), 200);
    assert!((a.arrange.heights[1] - 2. * usual).abs() < 1.);
    let n = steps(&a);
    a.show_track(1)?;
    keys(&mut a, "Ctrl+Shift+[ Ctrl+Shift+[")?;
    assert_eq!(
        (a.now.session.tracks[1].lane.look.percent(), steps(&a)),
        (100, n + 2)
    );
    keys(&mut a, "Ctrl+]")?;
    assert!((a.arrange.heights[1] - 1.25 * usual).abs() < 1.);
    keys(&mut a, "Ctrl+[ Ctrl+[ Ctrl+[ Ctrl+[ Ctrl+[ Ctrl+[")?;
    assert!(a.arrange.heights[0] >= 22. && a.arrange.zoom < 0.6);
    assert_eq!(steps(&a), n + 2);

    // A filter shows what fits while it is typed, and Esc brings the rest back.
    keys(&mut a, "Ctrl+Shift+F")?;
    a.type_text("kick")?;
    assert_eq!(rows(&a), "Deep Kick, Deep Kick 2");
    see(&mut a);
    keys(&mut a, "Enter")?;
    click(&mut a, Action::Arrange(Part::Clear))?;
    assert_eq!(a.arrange.rows.len(), 8);
    keys(&mut a, "Ctrl+F")?;
    a.type_text("glass")?;
    keys(&mut a, "Enter")?;
    assert_eq!(names(&a)[a.now.track], "Glass Chords");
    Ok(())
}

#[test]
fn selecting_scrolls_through_hundreds_of_tracks() -> Result<()> {
    let mut a = wide(256)?;
    see(&mut a);
    assert_eq!((a.first, a.arrange.shown(0)), (0, 6));
    for _ in 0..40 {
        key(&mut a, "Alt+.")?;
        see(&mut a);
        assert!(a.hits.iter().any(|h| h.action == Select(a.now.track)));
    }
    assert_eq!((a.now.track, a.first), (40, 35));
    keys(&mut a, "` Up Up")?;
    assert_eq!((a.now.track, a.first), (38, 35));
    // The wheel over the names scrolls, and stops at the end.
    let h = find(&a, Select(38));
    assert!(a.shell_wheel(h.x + 10., h.y + 5., 0., -2.));
    assert_eq!(a.first, 39);
    for _ in 0..200 {
        a.shell_wheel(h.x + 10., h.y + 5., 0., -2.);
    }
    see(&mut a);
    assert_eq!(a.first, 250);
    let last = find(&a, Select(255));
    assert!(last.y + last.h < a.desk.height);
    // Dragged against the lower edge, a track scrolls the view along.
    a.first = 0;
    see(&mut a);
    let h = find(&a, Select(0));
    a.press(h.x + 20., h.y + 5.)?;
    let bottom = find(&a, Action::Arrange(Part::Field));
    a.motion(h.x + 20., h.y + 40.);
    a.motion(h.x + 20., bottom.y + bottom.h - 2.);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while a.first < 4 {
        assert!(std::time::Instant::now() < end, "{}", a.first);
        std::thread::sleep(std::time::Duration::from_millis(5));
        see(&mut a);
    }
    a.release()?;
    assert!(a.now.track >= 9 && a.now.session.tracks[a.now.track].lane.name == "Track 1");
    Ok(())
}

#[test]
fn drawing_hundreds_of_tracks_and_strips_stays_quick() -> Result<()> {
    let mut a = wide(256)?;
    a.pick_tracks((100..180).collect());
    a.group_tracks()?;
    a.fold_here()?;
    for kind in [layout::Kind::Arrange, layout::Kind::Mix] {
        a.layout_show(kind)?;
        a.first = 98;
        look(&mut a, (1920, 1080));
        let mut best = f64::MAX;
        for _ in 0..8 {
            let t = Watch::start();
            look(&mut a, (1920, 1080));
            best = best.min(t.elapsed().as_secs_f64() * 1000.);
        }
        // Raster drawing on the CPU, reading the pixels back and loading the
        // fonts are included. The window draws on the GPU.
        let limit = if cfg!(debug_assertions) { 400. } else { 60. };
        println!("{kind:?}: {best:.1} ms with pixels");
        assert!(best < limit, "{kind:?} took {best:.1} ms");
        // What the CPU does for a frame that the GPU then draws.
        let fonts = fonts();
        let mut least = f64::MAX;
        for _ in 0..12 {
            let mut recorder = skia_safe::PictureRecorder::new();
            let canvas = recorder.begin_recording(skia_safe::Rect::from_wh(1920., 1080.), false);
            let t = Watch::start();
            a.tick()?;
            a.refresh_tools(1080.);
            let mut hits = vec![];
            let mut d = crate::paint::Draw {
                canvas,
                fonts: &fonts,
                hits: &mut hits,
                sx: 1.,
                sy: 1.,
            };
            crate::workspace::draw(&mut d, &a.view(), 1920., 1080.);
            a.hits = hits;
            least = least.min(t.elapsed().as_secs_f64() * 1000.);
        }
        println!("{kind:?}: {least:.1} ms of commands");
        let limit = if cfg!(debug_assertions) { 160. } else { 16. };
        assert!(least < limit, "{kind:?} took {least:.1} ms");
    }
    Ok(())
}

/// Choosing a clip, to edit it, leaves a song that plays where it is. While
/// nothing plays, the playhead goes there.
#[test]
fn a_song_plays_on_while_clips_are_chosen() -> Result<()> {
    let mut a = small()?;
    click(&mut a, Clip(0, 2))?;
    assert!(a.cursor > 4 * BAR && a.cursor < 5 * BAR);
    a.cursor = 0;
    let (play, mut out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.live.base = Some(a.now.session.clone());
    a.play = Some(play);
    out.settle();
    out.frames(4000);
    let at = a.play.as_ref().map(Playback::position);
    click(&mut a, Clip(1, 3))?;
    assert_eq!(a.play.as_ref().map(Playback::position), at);
    assert_eq!((a.now.track, a.now.clip), (1, 3));
    Ok(())
}
