// SPDX-License-Identifier: GPL-3.0-or-later
//! Lanes as they are used: a frame is drawn, and pointer and keys go to what
//! was drawn. What the tools make of a curve is tested in `session/lanes`.
use super::super::shell_tests::*;
use super::*;
use crate::{audio::automation::Shape, bridge::Tab as Page};

const BAR_LEN: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);
const SECOND: Owner = Owner::Track(1);
const VOLUME: Param = Param::Volume;
const PAN: Param = Param::Pan;

/// Two tracks with eight clips each, one bar apart, and nothing selected.
fn app() -> Result<Studio> {
    let mut a = wide(2)?;
    a.rebuild()?;
    (a.start, a.span) = (0, 4 * BAR_LEN);
    see(&mut a);
    Ok(a)
}
/// The same with lanes for volume and panning of the first track, and volume of
/// the second.
fn open() -> Result<Studio> {
    let mut a = app()?;
    a.strand_show(SECOND, VOLUME)?;
    a.strand_show(FIRST, VOLUME)?;
    a.strand_show(FIRST, PAN)?;
    a.strand_key(Key::Lane(-1))?;
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
/// The project as it is saved.
fn bytes(a: &Studio) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lanes.tcs");
    a.now.session.save(&path, false).unwrap();
    let mut out = std::fs::read(path).unwrap();
    // What a hand holds is not saved, but it comes back with undo as well.
    let s = &a.now.session;
    let held = s.owners().into_iter().map(|o| s.shelf(o).held.clone());
    out.extend(format!("{:?}", held.collect::<Vec<_>>()).into_bytes());
    out
}
fn curve(a: &Studio, owner: Owner, p: &Param) -> Vec<Point> {
    auto::points(&a.now.session, owner, p).unwrap_or_default()
}
fn pairs(a: &Studio, owner: Owner, p: &Param) -> Vec<(u64, f32)> {
    let round = |v: f32| (v * 1000.).round() / 1000.;
    let all = curve(a, owner, p);
    all.iter().map(|p| (p.at, round(p.value))).collect()
}
fn set(a: &mut Studio, owner: Owner, p: &Param, all: &[(u64, f32, Shape)]) {
    let points = all.iter().map(|x| Point::new(x.0, x.1, x.2)).collect();
    auto::store(&mut a.now.session, owner, p, points).unwrap();
    a.rebuild().unwrap();
}
const RISE: [(u64, f32, Shape); 3] = [
    (0, 0.2, Shape::Linear),
    (BAR_LEN, 0.6, Shape::Linear),
    (2 * BAR_LEN, 0.4, Shape::Linear),
];
fn lane_of(a: &Studio, owner: Owner, p: &Param) -> usize {
    let mut seen = a.arrange.strands.seen.iter();
    let own = |s: &Seen| s.place.is(owner, p);
    seen.position(own).expect("a lane")
}
/// The place of a frame and a value in a lane.
fn spot(a: &Studio, n: usize, at: u64, v: f32) -> (f32, f32) {
    let (x, y, w, h) = a.strand_rect(n).unwrap();
    let t = (at as f64 - a.start as f64) / a.span as f64;
    (x + w * t as f32, y + ROOM + (h - 2. * ROOM) * (1. - v))
}
/// What an edit does is one step, and undo and redo bring back every byte.
#[track_caller]
fn exact(a: &mut Studio, edit: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    see(a);
    let (before, n) = (bytes(a), steps(a));
    // Keys go on with a step of the same kind made just before.
    a.arrange.strands.step = None;
    edit(a)?;
    let after = bytes(a);
    let l = &a.arrange.strands;
    let (chosen, mark, marked) = (l.chosen.clone(), l.mark, l.marked.clone());
    let picked = l.blocks.picked.clone();
    assert!(before != after, "nothing happened: {}", a.status);
    assert_eq!(steps(a), n + 1, "{}", a.status);
    a.action(Undo)?;
    assert!(bytes(a) == before, "undo left something");
    a.action(Redo)?;
    assert!(bytes(a) == after, "redo left something");
    // Tests go on with what the edit had selected.
    let l = &mut a.arrange.strands;
    (l.chosen, l.mark, l.marked) = (chosen, mark, marked);
    l.blocks.picked = picked;
    see(a);
    Ok(())
}
fn tap(a: &mut Studio, (x, y): (f32, f32)) -> Result<()> {
    a.wave_clicks(1);
    a.press(x, y)?;
    a.release()
}

#[test]
fn lanes_open_from_the_list_and_are_kept_in_the_project() -> Result<()> {
    let mut a = app()?;
    a.arrange.focus = true;
    // The list opens for a track without any, takes text, and opens a lane.
    key(&mut a, "Alt+1")?;
    assert!(a.strand_choosing() && a.choosing());
    let all = a.strand_list().len();
    assert_eq!(all, auto::list(&a.now.session, FIRST).len());
    a.choose_text("vol")?;
    see(&mut a);
    let few = a.strand_list();
    assert!(!few.is_empty() && few.len() < all);
    let before = bytes(&a);
    key(&mut a, "Enter")?;
    assert!(!a.strand_choosing() && a.strands_ready());
    assert_eq!(steps(&a), 1);
    let at = a.arrange.strands.at.clone().unwrap();
    assert_eq!((at.owner, at.param), (FIRST, few[0].0.clone()));
    a.action(Undo)?;
    assert!(bytes(&a) == before);
    a.action(Redo)?;

    // A press beside the list puts it away, one on it opens a lane.
    click(&mut a, action(Part::Add(FIRST)))?;
    click(&mut a, Select(1))?;
    assert!(!a.strand_choosing());
    click(&mut a, action(Part::Add(FIRST)))?;
    a.choose_text("pan")?;
    click(&mut a, action(Part::Pick(0)))?;
    assert_eq!(a.now.session.shelf(FIRST).rows.len(), 2);
    // Opening it once more only finds it.
    let n = steps(&a);
    a.strand_show(FIRST, PAN)?;
    assert_eq!((steps(&a), a.now.session.shelf(FIRST).rows.len()), (n, 2));

    // Another order, a fold, three heights, and what is saved comes back.
    see(&mut a);
    exact(&mut a, |a| key(a, "Ctrl+Page Up"))?;
    assert_eq!(a.now.session.shelf(FIRST).rows[0].param, PAN);
    exact(&mut a, |a| key(a, "Z"))?;
    assert_eq!(a.now.session.shelf(FIRST).rows[0].height, HEIGHTS[2]);
    exact(&mut a, |a| key(a, "V"))?;
    assert!(a.now.session.shelf(FIRST).rows[0].folded);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("lanes.tcs");
    a.now.session.save(&path, false)?;
    let back = Session::open(&path)?;
    assert_eq!(back.shelf(FIRST), a.now.session.shelf(FIRST));

    // Hiding keeps them, and removing one keeps its curve.
    set(&mut a, FIRST, &PAN, &RISE);
    see(&mut a);
    click(&mut a, action(Part::Open(FIRST)))?;
    assert!(a.now.session.shelf(FIRST).shut && a.arrange.strands.seen.is_empty());
    assert_eq!(a.now.session.hidden(FIRST), 1);
    click(&mut a, action(Part::Open(FIRST)))?;
    let n = lane_of(&a, FIRST, &PAN) as u16;
    click(&mut a, action(Part::Fold(n)))?;
    assert!(!a.now.session.shelf(FIRST).rows[0].folded);
    exact(&mut a, |a| click(a, action(Part::Shut(n))))?;
    assert_eq!(pairs(&a, FIRST, &PAN).len(), 3);
    assert_eq!(a.now.session.shelf(FIRST).rows.len(), 1);
    // A lane for everything that has a curve.
    see(&mut a);
    exact(&mut a, |a| key(a, "Alt+3"))?;
    assert_eq!(a.now.session.shelf(FIRST).rows.len(), 2);
    Ok(())
}

#[test]
fn points_are_added_moved_bent_and_removed_by_the_pointer() -> Result<()> {
    let mut a = open()?;
    let n = lane_of(&a, FIRST, &VOLUME);
    let p = spot(&a, n, BAR_LEN + 900, 0.62);
    exact(&mut a, |a| tap(a, p))?;
    let [(at, v)] = pairs(&a, FIRST, &VOLUME)[..] else {
        panic!("one point")
    };
    // On the grid, and as high as the pointer.
    assert!(at == BAR_LEN && (v - 0.62).abs() < 0.02, "{at} {v}");
    // To another line of the grid, and to a round value that is close.
    let (from, to) = (spot(&a, n, at, v), spot(&a, n, 2 * BAR_LEN + 1000, 0.27));
    exact(&mut a, |a| drag(a, from, to))?;
    assert_eq!(pairs(&a, FIRST, &VOLUME), [(2 * BAR_LEN, 0.25)]);
    // With Shift it goes a tenth of the way, wherever that is.
    let from = spot(&a, n, 2 * BAR_LEN, 0.25);
    let to = spot(&a, n, 3 * BAR_LEN, 0.75);
    hold(&mut a, "Shift");
    exact(&mut a, |a| drag(a, from, to))?;
    hold(&mut a, "");
    let (at, v) = pairs(&a, FIRST, &VOLUME)[0];
    assert!(at.abs_diff(2 * BAR_LEN + BAR_LEN / 10) < 400, "{at}");
    assert!((v - 0.3).abs() < 0.01, "{v}");

    set(&mut a, FIRST, &VOLUME, &RISE);
    set(&mut a, SECOND, &VOLUME, &RISE);
    see(&mut a);
    // Alt and a click go through the shapes, Alt and a drag bend the line.
    let way = spot(&a, n, BAR_LEN / 2, 0.4);
    hold(&mut a, "Alt");
    let mut names = vec![];
    for _ in 0..5 {
        exact(&mut a, |a| tap(a, way))?;
        names.push(edit::shape_name(curve(&a, FIRST, &VOLUME)[0].shape));
    }
    assert_eq!(
        names,
        ["Hold", "Ease in", "Ease out", "S-shape", "Straight"]
    );
    exact(&mut a, |a| drag(a, way, (way.0, way.1 - 20.)))?;
    // Up lifts the middle of a line that rises: it comes in fast.
    assert!(curve(&a, FIRST, &VOLUME)[0].shape.amount() < -0.1);
    hold(&mut a, "");
    // Escape puts it all back while the button is down.
    let before = bytes(&a);
    let p = spot(&a, n, BAR_LEN, 0.6);
    a.press(p.0, p.1)?;
    a.motion(p.0 + 90., p.1 + 14.);
    assert!(bytes(&a) != before);
    assert!(a.arrange_cancel());
    a.release()?;
    assert!(bytes(&a) == before);

    // A frame takes points of several lanes, also of another track.
    let last = lane_of(&a, SECOND, &VOLUME);
    let (from, to) = (
        spot(&a, n, BAR_LEN / 2, 0.9),
        spot(&a, last, 3 * BAR_LEN, 0.1),
    );
    hold(&mut a, "Shift");
    drag(&mut a, from, to)?;
    hold(&mut a, "");
    let l = &a.arrange.strands;
    assert_eq!(l.times(FIRST, &VOLUME), [BAR_LEN, 2 * BAR_LEN]);
    assert_eq!(l.times(SECOND, &VOLUME), [BAR_LEN, 2 * BAR_LEN]);
    // They move together, by the one that is held.
    let (from, to) = (
        spot(&a, n, BAR_LEN, 0.6),
        spot(&a, n, BAR_LEN + 24_000, 0.6),
    );
    exact(&mut a, |a| drag(a, from, to))?;
    for o in [FIRST, SECOND] {
        let all: Vec<u64> = curve(&a, o, &VOLUME).iter().map(|p| p.at).collect();
        assert_eq!(all, [0, BAR_LEN + 24_000, 2 * BAR_LEN + 24_000]);
    }
    // Ctrl takes single ones in and out.
    hold(&mut a, "Ctrl");
    let p = spot(&a, n, BAR_LEN + 24_000, 0.6);
    tap(&mut a, p)?;
    hold(&mut a, "");
    assert_eq!(
        a.arrange.strands.times(FIRST, &VOLUME),
        [2 * BAR_LEN + 24_000]
    );
    exact(&mut a, |a| key(a, "Delete"))?;
    assert_eq!(
        pairs(&a, FIRST, &VOLUME),
        [(0, 0.2), (BAR_LEN + 24_000, 0.6)]
    );
    assert_eq!(pairs(&a, SECOND, &VOLUME).len(), 1);
    // The right button removes one.
    let p = spot(&a, n, 0, 0.2);
    exact(&mut a, |a| a.secondary(p.0, p.1))?;
    assert_eq!(pairs(&a, FIRST, &VOLUME), [(BAR_LEN + 24_000, 0.6)]);
    Ok(())
}

#[test]
fn everything_in_a_lane_has_a_key() -> Result<()> {
    let mut a = open()?;
    a.cursor = 0;
    exact(&mut a, |a| key(a, "N"))?;
    a.cursor = BAR_LEN;
    exact(&mut a, |a| key(a, "N"))?;
    let low = curve(&a, FIRST, &VOLUME)[1].value;
    exact(&mut a, |a| key(a, "Up"))?;
    assert!((curve(&a, FIRST, &VOLUME)[1].value - low - 0.01).abs() < 1e-4);
    exact(&mut a, |a| key(a, "Shift+Down"))?;
    exact(&mut a, |a| key(a, "Ctrl+Right"))?;
    assert_eq!(curve(&a, FIRST, &VOLUME)[1].at, BAR_LEN + 6000);
    exact(&mut a, |a| key(a, "Ctrl+Shift+Left"))?;
    assert_eq!(curve(&a, FIRST, &VOLUME)[1].at, BAR_LEN + 5952);
    // The cursor goes along the curve.
    keys(&mut a, "Left")?;
    assert_eq!(a.arrange.strands.times(FIRST, &VOLUME), [0]);
    exact(&mut a, |a| key(a, "Alt+Up"))?;
    exact(&mut a, |a| key(a, "S"))?;
    keys(&mut a, "Shift+Right")?;
    assert_eq!(a.arrange.strands.times(FIRST, &VOLUME).len(), 2);
    // Exact values and times are typed.
    keys(&mut a, "Esc Right")?;
    key(&mut a, "Alt+Enter")?;
    assert!(a.entering());
    a.desk.entry.as_mut().unwrap().text = "-6 dB @ 2.3.1".into();
    exact(&mut a, |a| a.entry_key("\r"))?;
    let p = *curve(&a, FIRST, &VOLUME).last().unwrap();
    assert_eq!(p.at, BAR_LEN + BAR_LEN / 2);
    let shown = a.strand_value(FIRST, &VOLUME, p.value);
    assert!(shown.starts_with("-6.0"), "{shown}");
    // From lane to lane, and out of them.
    see(&mut a);
    key(&mut a, "Page Down")?;
    assert_eq!(a.arrange.strands.at.as_ref().unwrap().param, PAN);
    key(&mut a, "Page Down")?;
    assert_eq!(
        (a.now.track, a.arrange.strands.at.as_ref().unwrap().owner),
        (1, SECOND)
    );
    keys(&mut a, "Esc Esc")?;
    assert!(!a.strands_ready() && a.arrange.focus);
    key(&mut a, "Alt+1")?;
    assert!(a.strands_ready());
    Ok(())
}

#[test]
fn every_tool_draws_by_pointer_and_by_key() -> Result<()> {
    let mut a = open()?;
    let n = lane_of(&a, FIRST, &VOLUME);
    let shape = |x: f32| 0.5 + 0.4 * (x * std::f32::consts::TAU).sin();
    // The pencil: close to what was drawn, with far fewer points.
    a.strand_tool(Tool::Pencil);
    see(&mut a);
    let place = |a: &Studio, k: u32| {
        let x = k as f32 / 200.;
        spot(a, n, (x * 2. * BAR_LEN as f32) as u64, shape(x))
    };
    exact(&mut a, |a| {
        let p = place(a, 0);
        a.press(p.0, p.1)?;
        for k in 1..=200 {
            let p = place(a, k);
            a.motion(p.0, p.1);
        }
        a.release()
    })?;
    let drawn = curve(&a, FIRST, &VOLUME);
    assert!(drawn.len() < 60, "{} points", drawn.len());
    for k in 0..=200 {
        let x = k as f32 / 200.;
        let v = auto::value(&drawn, (x * 2. * BAR_LEN as f32) as u64).unwrap();
        // The tolerance, and half a pixel of the pointer.
        let far = (v - shape(x)).abs();
        assert!(far < a.arrange.strands.close + 0.012, "{far} at {x}");
    }
    // A line from grid to grid.
    a.strand_tool(Tool::Line);
    let (from, to) = (spot(&a, n, 0, 0.1), spot(&a, n, 2 * BAR_LEN, 0.9));
    exact(&mut a, |a| drag(a, from, to))?;
    let line = curve(&a, FIRST, &VOLUME);
    let v = auto::value(&line, BAR_LEN).unwrap();
    assert!((v - 0.5).abs() < 0.03, "{v}");
    // Every shape on the grid.
    a.strand_tool(Tool::Shape);
    a.arrange.strands.wave = Wave::ALL[0];
    let mut all = vec![];
    for _ in Wave::ALL {
        see(&mut a);
        let (from, to) = (spot(&a, n, 0, 0.5), spot(&a, n, 2 * BAR_LEN, 0.5));
        exact(&mut a, |a| drag(a, from, to))?;
        all.push(curve(&a, FIRST, &VOLUME));
        key(&mut a, "Q")?;
    }
    for (i, c) in all.iter().enumerate() {
        assert!(!all[..i].contains(c), "{i} looks like another one");
        // A quarter note each, over two bars.
        assert!(c.len() >= 9, "{i}: {}", c.len());
    }
    // The eraser.
    a.strand_tool(Tool::Erase);
    let (from, to) = (spot(&a, n, 0, 0.5), spot(&a, n, 3 * BAR_LEN, 0.5));
    exact(&mut a, |a| drag(a, from, to))?;
    assert!(curve(&a, FIRST, &VOLUME).is_empty());

    // The same by keys: a bar is marked, and Enter uses the tool.
    a.cursor = 0;
    a.arrange.strands.wave = Wave::Triangle;
    a.strand_tool(Tool::Shape);
    key(&mut a, "M")?;
    exact(&mut a, |a| key(a, "Enter"))?;
    let v = |a: &Studio, at| auto::value(&curve(a, FIRST, &VOLUME), at).unwrap();
    assert!((v(&a, 12_000) - v(&a, 0)).abs() > 0.9);
    a.strand_tool(Tool::Line);
    exact(&mut a, |a| key(a, "Enter"))?;
    a.strand_tool(Tool::Erase);
    exact(&mut a, |a| key(a, "Enter"))?;
    assert!(curve(&a, FIRST, &VOLUME).is_empty());
    // The pen goes down, up and along.
    keys(&mut a, "Esc")?;
    a.strand_tool(Tool::Pencil);
    keys(&mut a, "Enter Up Up Up")?;
    exact(&mut a, |a| key(a, "Right"))?;
    keys(&mut a, "Enter")?;
    assert!(a.arrange.strands.pen.is_none() && !curve(&a, FIRST, &VOLUME).is_empty());
    Ok(())
}

#[test]
fn marked_time_is_changed_over_lanes_and_tracks() -> Result<()> {
    let mut a = open()?;
    for (o, p) in [(FIRST, &VOLUME), (FIRST, &PAN), (SECOND, &VOLUME)] {
        set(&mut a, o, p, &RISE);
    }
    a.strand_tool(Tool::Range);
    see(&mut a);
    let (n, last) = (lane_of(&a, FIRST, &VOLUME), lane_of(&a, SECOND, &VOLUME));
    let (from, to) = (spot(&a, n, 0, 0.5), spot(&a, last, 2 * BAR_LEN, 0.5));
    drag(&mut a, from, to)?;
    let l = &a.arrange.strands;
    assert_eq!((l.mark, l.marked.len()), (Some((0, 2 * BAR_LEN)), 3));
    // What is told is where the pointer is.
    assert_eq!(l.over.map(|o| (o.0, o.1)), Some((last, 2 * BAR_LEN)));
    let v = |a: &Studio, o, at| auto::value(&curve(a, o, &VOLUME), at).unwrap();
    // The body goes up and down.
    let p = spot(&a, n, BAR_LEN / 2, 0.4);
    exact(&mut a, |a| drag(a, p, (p.0, p.1 - 10.)))?;
    let up = 10. / (58. - 2. * ROOM);
    for o in [FIRST, SECOND] {
        assert!((v(&a, o, BAR_LEN) - 0.6 - up).abs() < 0.01);
    }
    // The end stretches, a corner tilts, and the top scales.
    let r = a.strand_rect(n).unwrap();
    let end = spot(&a, n, 2 * BAR_LEN, 0.3);
    let to = spot(&a, n, 3 * BAR_LEN, 0.3);
    exact(&mut a, |a| drag(a, end, to))?;
    assert_eq!(a.arrange.strands.mark, Some((0, 3 * BAR_LEN)));
    let peak = curve(&a, SECOND, &VOLUME);
    let peak = peak.iter().max_by(|a, b| a.value.total_cmp(&b.value));
    assert_eq!(peak.unwrap().at, BAR_LEN * 3 / 2);
    let corner = (spot(&a, n, 3 * BAR_LEN, 0.).0, r.1 + 3.);
    let before = v(&a, FIRST, 0);
    exact(&mut a, |a| drag(a, corner, (corner.0, corner.1 + 10.)))?;
    assert!((v(&a, FIRST, 0) - before).abs() < 1e-3);
    let top = (spot(&a, n, BAR_LEN / 2, 0.).0, r.1 + 3.);
    exact(&mut a, |a| drag(a, top, (top.0, top.1 + 10.)))?;
    // Every key of a range is a step of its own and comes undone.
    for k in [
        "Up",
        "Shift+Down",
        "Ctrl+Up",
        "Ctrl+Down",
        "Ctrl+Shift+Up",
        "Alt+Shift+Down",
        "Alt+Left",
        "Alt+Right",
        "Ctrl+Right",
        "Ctrl+Left",
        "I",
        "X",
        "Ctrl+D",
        "Alt+Up",
        "S",
    ] {
        exact(&mut a, |a| key(a, k))?;
    }
    // How often is typed.
    let before = a.arrange.strands.mark.unwrap();
    key(&mut a, "Ctrl+Shift+D")?;
    a.desk.entry.as_mut().unwrap().text = "3".into();
    exact(&mut a, |a| a.entry_key("\r"))?;
    let after = a.arrange.strands.mark.unwrap();
    assert_eq!(after.0 - before.0, 3 * (before.1 - before.0));
    // Copied in one lane, and pasted into another setting of another track.
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    see(&mut a);
    a.strand_key(Key::All)?;
    keys(&mut a, "M Ctrl+C")?;
    a.strand_give(Place::new(SECOND, VOLUME));
    a.cursor = 2 * BAR_LEN;
    exact(&mut a, |a| key(a, "Ctrl+V"))?;
    assert_eq!(v(&a, SECOND, 3 * BAR_LEN), 0.6);
    assert_eq!(a.arrange.strands.mark, Some((2 * BAR_LEN, 4 * BAR_LEN)));
    exact(&mut a, |a| key(a, "Ctrl+X"))?;
    Ok(())
}

#[test]
fn curves_go_along_with_clips_once_that_is_on() -> Result<()> {
    let mut a = open()?;
    set(
        &mut a,
        FIRST,
        &VOLUME,
        &[(48_000, 0.1, Shape::Linear), (72_000, 0.9, Shape::Linear)],
    );
    a.strand_leave()?;
    let clip = |a: &mut Studio| -> Result<()> {
        a.pick_none();
        click(a, Clip(0, 1))
    };
    clip(&mut a)?;
    let still = curve(&a, FIRST, &VOLUME);
    key(&mut a, "Ctrl+Right")?;
    assert_eq!(curve(&a, FIRST, &VOLUME), still);
    a.action(Undo)?;
    exact(&mut a, |a| key(a, "Alt+5"))?;
    assert!(a.now.session.strands.follow);
    clip(&mut a)?;
    let at = a.now.session.tracks[0].lane.clips[1].start;
    exact(&mut a, |a| key(a, "Ctrl+Right"))?;
    let by = a.now.session.tracks[0].lane.clips[1].start - at;
    assert!(by > 0);
    let now = curve(&a, FIRST, &VOLUME);
    let v = |at| auto::value(&now, at).unwrap();
    assert!((v(48_000 + by) - 0.1).abs() < 1e-3 && (v(71_990 + by) - 0.9).abs() < 1e-2);
    a.action(Undo)?;
    // By the pointer the same as by keys.
    see(&mut a);
    clip(&mut a)?;
    see(&mut a);
    let h = find(&a, Clip(0, 1));
    let from = (h.x + h.w / 2., h.y + 6.);
    let to = (from.0 + (h.w * 2.), from.1);
    exact(&mut a, |a| drag(a, from, to))?;
    let by = a.now.session.tracks[0].lane.clips.iter().map(|c| c.start);
    assert!(by.clone().any(|s| s > 48_000));
    assert_ne!(curve(&a, FIRST, &VOLUME), still);
    a.action(Undo)?;
    assert_eq!(curve(&a, FIRST, &VOLUME), still);
    // Duplicating copies it, deleting takes it away.
    clip(&mut a)?;
    exact(&mut a, |a| a.action(Duplicate))?;
    assert!(
        curve(&a, FIRST, &VOLUME).len() > still.len(),
        "{}",
        a.status
    );
    // A split leaves a point behind, and what is deleted takes its curve.
    a.action(Undo)?;
    clip(&mut a)?;
    a.cursor = 60_000;
    exact(&mut a, |a| a.action(Split))?;
    assert_eq!(pairs(&a, FIRST, &VOLUME)[1], (60_000, 0.5));
    a.action(Undo)?;
    clip(&mut a)?;
    exact(&mut a, |a| a.action(Delete))?;
    let now = curve(&a, FIRST, &VOLUME);
    for at in [48_000, 60_000, 71_999] {
        assert_eq!(auto::value(&now, at), Some(0.1), "{now:?}");
    }
    Ok(())
}

#[test]
fn one_curve_lies_over_the_clips() -> Result<()> {
    let mut a = app()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    a.arrange.focus = true;
    exact(&mut a, |a| key(a, "Alt+4"))?;
    assert_eq!(a.now.session.shelf(FIRST).cover, Some(VOLUME));
    let n = a
        .arrange
        .strands
        .seen
        .iter()
        .position(|s| s.place.cover)
        .unwrap();
    let r = a.strand_rect(n).unwrap();
    let h = find(&a, action(Part::Graph(n as u16)));
    assert_eq!((h.x, h.y, h.h), (r.0, r.1, r.3));
    // The same editing as in a lane, and the clips keep their titles.
    let p = spot(&a, n, 3 * BAR_LEN, 0.6);
    exact(&mut a, |a| tap(a, p))?;
    assert_eq!(curve(&a, FIRST, &VOLUME).len(), 4);
    exact(&mut a, |a| key(a, "Up"))?;
    let c = find(&a, Clip(0, 0));
    assert_eq!(a.hit(c.x + 9., c.y + 5.).unwrap().action, Clip(0, 0));
    exact(&mut a, |a| key(a, "Alt+4"))?;
    assert!(a.now.session.shelf(FIRST).cover.is_none());
    Ok(())
}

/// A session that plays without a device.
fn playing() -> Result<(Studio, audio::Listener)> {
    let mut a = open()?;
    a.looping = false;
    let (p, l) = Playback::silent(&a.now.session, 0, false)?;
    a.play = Some(p);
    Ok((a, l))
}
fn run(a: &mut Studio, l: &mut audio::Listener, frames: usize) -> Result<()> {
    for _ in 0..frames / 800 {
        l.hear(800);
        a.tick()?;
    }
    Ok(())
}

#[test]
fn a_hand_wins_over_a_curve_until_it_is_handed_back() -> Result<()> {
    let (mut a, mut l) = playing()?;
    set(
        &mut a,
        FIRST,
        &VOLUME,
        &[(0, 0.25, Shape::Linear), (4 * BAR_LEN, 0.75, Shape::Linear)],
    );
    see(&mut a);
    run(&mut a, &mut l, 8000)?;
    assert!(a.now.session.reads(FIRST, &VOLUME) && !a.strand_strays());
    // The knob beside the name is turned. Its curve lets go at once.
    let before = bytes(&a);
    let (x, y) = middle(find(&a, Volume(0)));
    let y = y.floor();
    let x = find(&a, Volume(0)).x + 8. + 0. * x;
    a.press(x, y)?;
    a.motion(x, y - 20.);
    a.tick()?;
    assert!(a.strand_strays(), "{}", a.status);
    a.release()?;
    assert_eq!(a.now.session.shelf(FIRST).held, [VOLUME]);
    assert_eq!(steps(&a), 1);
    let stands = auto::read(&a.now.session, FIRST, &VOLUME).unwrap();
    run(&mut a, &mut l, 8000)?;
    assert_eq!(a.strand_now(FIRST, &VOLUME), stands);
    // Its curve is as it was, and undo gives everything back.
    assert_eq!(pairs(&a, FIRST, &VOLUME).len(), 2);
    a.action(Undo)?;
    assert!(bytes(&a) == before);
    a.action(Redo)?;
    see(&mut a);
    // One setting, a track, and everything: by button and by key.
    let n = lane_of(&a, FIRST, &VOLUME) as u16;
    exact(&mut a, |a| click(a, action(Part::Power(n))))?;
    assert!(!a.strand_strays());
    a.action(Undo)?;
    exact(&mut a, |a| click(a, action(Part::Back(FIRST))))?;
    a.action(Undo)?;
    exact(&mut a, |a| key(a, "Alt+9"))?;
    assert!(a.now.session.reads(FIRST, &VOLUME));
    assert!(a.strand_now(FIRST, &VOLUME) < 0.3);
    drop(l);
    Ok(())
}

#[test]
fn a_curve_or_a_whole_track_is_switched_off_without_losing_anything() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    set(&mut a, FIRST, &PAN, &RISE);
    a.now
        .session
        .tracks
        .iter_mut()
        .for_each(|t| t.lane.clips.truncate(3));
    let loud = render(&a.now.session)?;
    let bare = {
        let mut s = a.now.session.clone();
        auto::store(&mut s, FIRST, &VOLUME, vec![])?;
        render(&s)?
    };
    exact(&mut a, |a| key(a, "C"))?;
    assert!(!a.now.session.reads(FIRST, &VOLUME));
    // As if there were no curve, and to the bit.
    assert_eq!(render(&a.now.session)?, bare);
    assert_ne!(loud, bare);
    exact(&mut a, |a| key(a, "C"))?;
    assert_eq!(render(&a.now.session)?, loud);
    exact(&mut a, |a| key(a, "Alt+6"))?;
    assert!(!a.now.session.reads(FIRST, &PAN));
    exact(&mut a, |a| click(a, action(Part::Reads(FIRST))))?;
    assert_eq!(render(&a.now.session)?, loud);
    Ok(())
}

#[test]
fn write_modes_of_one_track_leave_the_others_alone() -> Result<()> {
    let hold_at = |a: &mut Studio, l: &mut audio::Listener, i: usize| -> Result<()> {
        see(a);
        let h = find(a, Volume(i));
        let (x, y) = (h.x + 8., h.y + h.h / 2.);
        a.press(x, y)?;
        a.motion(x, y - 25.);
        run(a, l, 8000)?;
        a.release()?;
        run(a, l, 16_000)
    };
    for mode in 1..=3 {
        let (mut a, mut l) = playing()?;
        set(&mut a, FIRST, &VOLUME, &[(0, 0.25, Shape::Hold)]);
        set(&mut a, SECOND, &VOLUME, &[(0, 0.25, Shape::Hold)]);
        see(&mut a);
        for _ in 0..mode {
            click(&mut a, action(Part::Mode(FIRST)))?;
            go_on(&mut a)?;
        }
        assert_eq!((a.strand_mode(FIRST), a.strand_mode(SECOND)), (mode, 0));
        run(&mut a, &mut l, 8000)?;
        hold_at(&mut a, &mut l, 0)?;
        let c = curve(&a, FIRST, &VOLUME);
        assert!(c.len() > 1, "{mode}: {c:?}");
        let end = auto::value(&c, a.cursor.saturating_sub(1600)).unwrap();
        match mode {
            // Back on the curve after letting go, or staying where it was put.
            1 => assert!((end - 0.25).abs() < 1e-3, "{end}"),
            _ => assert!((end - 0.25).abs() > 0.02, "{mode}: {end}"),
        }
        assert!(!a.strand_strays());
        // The other track has no mode: a hand takes it from its curve.
        let other = curve(&a, SECOND, &VOLUME);
        hold_at(&mut a, &mut l, 1)?;
        assert_eq!(curve(&a, SECOND, &VOLUME), other);
        assert_eq!(a.now.session.shelf(SECOND).held, [VOLUME]);
        drop(l);
        a.pause()?;
    }
    Ok(())
}

#[test]
fn a_controller_moves_or_writes_by_the_mode_of_its_track() -> Result<()> {
    let (mut a, mut l) = playing()?;
    set(&mut a, FIRST, &VOLUME, &[(0, 0.25, Shape::Hold)]);
    set(&mut a, SECOND, &VOLUME, &[(0, 0.25, Shape::Hold)]);
    a.strand_set_mode(FIRST, 2);
    run(&mut a, &mut l, 8000)?;
    for (i, o) in [FIRST, SECOND].into_iter().enumerate() {
        let v = 0.6 + i as f32 * 0.1;
        if a.strand_writes(o) {
            a.controller(o, VOLUME, v, Duration::ZERO);
        } else {
            a.param_moved(o, VOLUME, v)?;
        }
        run(&mut a, &mut l, 1600)?;
    }
    run(&mut a, &mut l, 8000)?;
    let v = auto::value(&curve(&a, FIRST, &VOLUME), a.cursor - 1600).unwrap();
    assert!((v - 0.6).abs() < 1e-3, "{v}");
    assert_eq!(pairs(&a, SECOND, &VOLUME), [(0, 0.25)]);
    assert_eq!(a.now.session.shelf(SECOND).held, [VOLUME]);
    let v = auto::read(&a.now.session, SECOND, &VOLUME).unwrap();
    assert!((v - 0.7).abs() < 1e-3, "{v}");
    drop(l);
    Ok(())
}

#[test]
fn any_control_finds_its_lane_and_a_lane_its_device() -> Result<()> {
    let mut a = app()?;
    a.keyboard(Action::Tab(Page::Mixer))?;
    see(&mut a);
    hold(&mut a, "Ctrl+Alt");
    let h = find(&a, Pan(1));
    a.press(h.x + h.w / 2., h.y + h.h / 2.)?;
    a.release()?;
    hold(&mut a, "");
    let at = a.arrange.strands.at.clone().unwrap();
    assert_eq!(Some((at.owner, at.param)), a.parameter(Pan(1)));
    assert!(a.strands_ready());
    // Every setting that there is opens a lane with a name and a value, and
    // leads to a page that shows it.
    let demo = Studio::new(None)?.now.session;
    let mut a = Studio::from_session(demo, "Demo".into());
    see(&mut a);
    for owner in a.now.session.owners() {
        for p in auto::list(&a.now.session, owner) {
            if auto::fixed(&a.now.session, owner, &p).is_some() {
                continue;
            }
            a.strand_show(owner, p.clone())?;
            assert!(a.arrange.strands.here().is_some(), "{owner:?} {p:?}");
            let (_, name) = a.strand_name(owner, &p);
            assert!(!name.is_empty());
            a.strand_device(owner, &p)?;
        }
    }
    Ok(())
}

#[test]
fn the_tempo_lane_is_one_of_them() -> Result<()> {
    let mut a = app()?;
    a.arrange.focus = true;
    a.now.session.strands.tempo = Some(true);
    a.tempo_refresh();
    see(&mut a);
    assert!(a.arrange.focus);
    let n = a.strand_tempo_lane().expect("the tempo lane");
    assert_eq!(n, 0);
    a.strand_give(Place::new(Owner::PROJECT, Param::Tempo));
    a.cursor = 2 * BAR_LEN;
    exact(&mut a, |a| key(a, "N"))?;
    let was = a.now.session.section(2 * BAR_LEN).bpm.f64();
    exact(&mut a, |a| key(a, "Up"))?;
    let now = a
        .now
        .session
        .section(a.arrange.strands.times(Owner::PROJECT, &Param::Tempo)[0]);
    assert!(
        (now.bpm.f64() - was - 1.).abs() < 1e-6,
        "{} {was}",
        now.bpm.f64()
    );
    // Another height, a fold, and gone.
    exact(&mut a, |a| key(a, "Z"))?;
    assert!(a.tempo.height() > pace::LANE);
    exact(&mut a, |a| key(a, "V"))?;
    assert!(a.tempo.height() < pace::STRIP + 8.);
    key(&mut a, "V")?;
    a.cursor = 0;
    key(&mut a, "M")?;
    a.strand_tool(Tool::Line);
    let _ = key(&mut a, "Enter");
    exact(&mut a, |a| key(a, "Shift+Delete"))?;
    assert!(!a.tempo.shown);
    Ok(())
}

#[test]
fn nobody_changes_the_tempo_lane_while_another_device_sets_the_tempo() -> Result<()> {
    let mut a = app()?;
    a.arrange.focus = true;
    a.now.session.strands.tempo = Some(true);
    for (at, bpm) in [(BAR_LEN, 90), (2 * BAR_LEN, 140)] {
        a.now.session.add_point(at)?;
        a.now.session.set_bpm(at, bpm.into())?;
    }
    a.rebuild()?;
    a.tempo_refresh();
    see(&mut a);
    a.set_midi_input(session::MidiInput::start(std::io::empty())?);
    a.follow_toggle()?;
    assert!(a.tempo_led());
    let song = Place::new(Owner::PROJECT, Param::Tempo);
    let times: Vec<u64> = a.tempo_points().iter().map(|p| p.at).collect();
    assert_eq!(times.len(), 3);
    let (before, n) = (bytes(&a), steps(&a));
    let all = [
        Key::Raise(1),
        Key::RaiseFine(-1),
        Key::Shift(1),
        Key::ShiftFine(1),
        Key::Scale(1),
        Key::Stretch(1),
        Key::Tilt(1),
        Key::Lean(1),
        Key::Shape(1),
        Key::Insert,
        Key::Delete,
        Key::Cut,
        Key::Paste,
        Key::Duplicate,
        Key::Reverse,
        Key::Mirror,
        Key::Thin,
        Key::Use,
    ];
    for marked in [false, true] {
        a.strand_give(song.clone());
        // Looking at it, selecting, marking and copying go on.
        a.cursor = 0;
        a.strand_key(if marked { Key::Mark } else { Key::All })?;
        a.strand_key(Key::Copy)?;
        for k in all {
            assert_eq!(a.strand_refusal(k), Some(pace::FOLLOWING), "{k:?}");
        }
        for tool in Tool::ALL {
            a.strand_tool(tool);
            for k in all {
                // Also without the look at what can be done.
                let _ = a.strand_key(k);
                assert!(bytes(&a) == before && steps(&a) == n, "{tool:?} {k:?}");
            }
        }
        for k in [Key::Step(1), Key::All, Key::Mark, Key::Copy] {
            assert_ne!(a.strand_refusal(k), Some(pace::FOLLOWING), "{k:?}");
        }
    }
    let why = |r: Result<()>| assert_eq!(format!("{:#}", r.unwrap_err()), pace::FOLLOWING);
    a.strand_give(song.clone());
    a.strand_key(Key::All)?;
    why(a.strand_ask(Ask::Point));
    assert!(!a.typing());
    // Every tool of the pointer is refused as it goes down, not after a whole
    // stroke was drawn.
    see(&mut a);
    let lane = a.strand_tempo_lane().expect("the tempo lane");
    let (x, y, w, h) = a.strand_rect(lane).unwrap();
    let spot = |at: u64, y: f32| (x + w * (at as f32 / (4 * BAR_LEN) as f32), y);
    let empty = spot(3 * BAR_LEN, y + h * 0.3);
    for tool in Tool::ALL {
        a.strand_tool(tool);
        a.wave_clicks(1);
        if tool == Tool::Range {
            // Time can be marked, but what is in it cannot be taken along.
            drag(&mut a, spot(BAR_LEN / 2, empty.1), empty)?;
            assert!(a.arrange.strands.mark.is_some());
            why(a.press(spot(BAR_LEN, empty.1).0 + 60., empty.1));
        } else {
            why(a.press(empty.0, empty.1));
        }
        a.motion(empty.0 + 40., empty.1 + 20.);
        a.release()?;
        assert!(a.arrange.strands.held.is_none() && a.tempo_drafted().is_none());
        assert!(bytes(&a) == before && steps(&a) == n, "{tool:?}");
    }
    a.strand_tool(Tool::Point);
    hold(&mut a, "Shift");
    drag(&mut a, (x + 2., y + 2.), (x + w - 2., y + h - 2.))?;
    hold(&mut a, "");
    assert_eq!(a.envelope.selected.len(), 3, "a frame still selects");
    // Its own clock again, and the lane is as it was.
    a.follow_toggle()?;
    a.strand_give(song);
    a.strand_key(Key::All)?;
    assert_eq!(a.strand_refusal(Key::Raise(1)), None);
    exact(&mut a, |a| a.strand_key(Key::Raise(1)))?;
    Ok(())
}

#[test]
fn the_modes_that_write_leave_the_tempo_as_it_is_drawn() -> Result<()> {
    let (mut a, mut l) = playing()?;
    a.now.session.strands.tempo = Some(true);
    a.tempo_refresh();
    see(&mut a);
    let before = a.now.session.points();
    for mode in 1..envelope::MODES.len() {
        a.strand_set_mode(Owner::PROJECT, mode);
        assert!(a.status.ends_with("drawn, not written"), "{}", a.status);
        assert!(a.strand_writes(Owner::PROJECT));
        run(&mut a, &mut l, 8000)?;
        assert!(a.hand_on(Owner::PROJECT, &Param::Tempo).is_none());
        let written = a.strand_rewrites();
        assert!(written.iter().all(|w| w.1 != Param::Tempo));
        assert_eq!(a.now.session.points(), before);
    }
    // Without a lane of its own there is nothing to say about it.
    a.now.session.strands.tempo = Some(false);
    a.tempo_refresh();
    a.strand_set_mode(Owner::PROJECT, 1);
    assert!(!a.status.contains("drawn, not"), "{}", a.status);
    Ok(())
}

/// The fader of a stem type writes into the lane of the trim in every mode, and
/// never into a lane or a fader of a member.
#[test]
fn a_hand_on_a_trim_writes_into_the_lane_of_the_trim_alone() -> Result<()> {
    use session::{folders::Row, stemtypes::Type};
    let trim = Param::Trim(Type::Drums);
    // The mode of everything, and whether the trim is moved.
    let play = |mode: usize, moved: bool| -> Result<Studio> {
        let (mut a, mut l) = playing()?;
        for t in 0..2 {
            a.now.session.set_type(Row::Track(t), Some(Type::Drums));
        }
        set(&mut a, FIRST, &VOLUME, &RISE);
        set(&mut a, Owner::PROJECT, &trim, &[(0, 0.5, Shape::Hold)]);
        for owner in [FIRST, SECOND, Owner::PROJECT] {
            a.strand_set_mode(owner, mode);
        }
        run(&mut a, &mut l, 8000)?;
        for v in [0.3, 0.35] {
            if !moved {
            } else if a.strand_writes(Owner::PROJECT) {
                a.controller(Owner::PROJECT, trim.clone(), v, Duration::ZERO);
            } else {
                a.param_moved(Owner::PROJECT, trim.clone(), v)?;
            }
            run(&mut a, &mut l, 1600)?;
        }
        if moved {
            let now = a.strand_now(Owner::PROJECT, &trim);
            assert!((now - 0.35).abs() < 0.02, "{mode}: {now}");
        }
        run(&mut a, &mut l, 8000)?;
        drop(l);
        a.pause()?;
        Ok(a)
    };
    for mode in 0..=3 {
        let (a, still) = (play(mode, true)?, play(mode, false)?);
        // A member that writes all the time writes what it does by itself.
        let all = a.now.session.tracks.iter().zip(&still.now.session.tracks);
        for (one, two) in all {
            assert_eq!(one.lane.volume, two.lane.volume, "{mode}");
            assert_eq!(one.lane.curves, two.lane.curves, "{mode}");
        }
        assert_eq!(a.now.session.shelf(FIRST).held, still.now.session.shelf(FIRST).held);
        let written = pairs(&a, Owner::PROJECT, &trim).len() > 1;
        assert_eq!(written, mode > 0, "{mode}");
        let held = &a.now.session.shelf(Owner::PROJECT).held;
        assert_eq!(held.contains(&trim), mode == 0, "{mode}");
    }
    Ok(())
}

#[path = "../autoclips/tests.rs"]
mod blocks;
#[path = "frame_tests.rs"]
mod frames;
#[path = "dice_tests.rs"]
mod dice_tests;
#[path = "rules_tests.rs"]
mod rules_tests;
#[path = "kinds_tests.rs"]
mod kinds;
