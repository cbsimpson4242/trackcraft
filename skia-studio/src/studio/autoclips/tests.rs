// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips as they are used, by pointer and by key. What becomes of
//! the curves is tested in `session/autoclips`.
use super::super::blocks::Deed;
use super::*;
use session::autoclips::Block;

const BEAT: u64 = BAR_LEN / 4;
/// From one line of the grid to the next.
const STEP: u64 = BEAT / 4;

/// The volume of the first track moves, and its lane is about clips. One lies
/// over the second bar.
fn stage() -> Result<Studio> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    a.strand_give(Place::new(FIRST, VOLUME));
    key(&mut a, "P")?;
    a.arrange.strands.mark = Some((BAR_LEN, 2 * BAR_LEN));
    key(&mut a, "G")?;
    // Room for what is written in the lane.
    a.now.session.with_shelf(FIRST, |f| {
        f.rows.iter_mut().for_each(|r| r.height = 90);
    });
    a.undo.clear();
    see(&mut a);
    Ok(a)
}
fn at_place(at: u64) -> session::autoclips::Place {
    session::autoclips::Place {
        owner: FIRST,
        param: VOLUME,
        at,
    }
}
fn all(a: &Studio) -> &[Block] {
    a.now.session.blocks(FIRST, &VOLUME)
}
fn spans(a: &Studio) -> Vec<(u64, u64)> {
    all(a).iter().map(|b| (b.at, b.end())).collect()
}
fn heard(a: &Studio, at: u64) -> f32 {
    auto::value(&curve(a, FIRST, &VOLUME), at).unwrap()
}
#[track_caller]
fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 2e-3, "{a} for {b}");
}
/// From one frame of the volume lane to another.
fn pull(a: &mut Studio, from: u64, to: u64, mods: &str) -> Result<()> {
    let n = lane_of(a, FIRST, &VOLUME);
    let (p, q) = (spot(a, n, from, 0.4), spot(a, n, to, 0.4));
    hold(a, mods);
    a.wave_clicks(1);
    let done = drag(a, p, q);
    hold(a, "");
    done
}

#[test]
fn clips_are_made_and_dissolved_without_a_change() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    let before = curve(&a, FIRST, &VOLUME);
    a.strand_give(Place::new(FIRST, VOLUME));
    exact(&mut a, |a| key(a, "P"))?;
    a.strand_give(Place::new(FIRST, VOLUME));
    assert!(a.blocks_ready());
    // By drawing over time.
    exact(&mut a, |a| pull(a, BAR_LEN / 2, BAR_LEN, ""))?;
    assert_eq!(spans(&a), [(BAR_LEN / 2, BAR_LEN)]);
    assert_eq!(curve(&a, FIRST, &VOLUME), before);
    // By key, for the bar at the playhead.
    a.cursor = 2 * BAR_LEN + 5;
    exact(&mut a, |a| key(a, "N"))?;
    assert_eq!(spans(&a)[1], (2 * BAR_LEN, 3 * BAR_LEN));
    assert_eq!(curve(&a, FIRST, &VOLUME), before);
    key(&mut a, "Esc")?;
    exact(&mut a, |a| key(a, "Shift+G"))?;
    assert!(all(&a).is_empty());
    assert_eq!(curve(&a, FIRST, &VOLUME), before);
    // In a lane that is about points, marked time becomes one as well.
    key(&mut a, "P")?;
    assert!(!a.blocks_ready());
    key(&mut a, "M")?;
    exact(&mut a, |a| key(a, "G"))?;
    assert_eq!(curve(&a, FIRST, &VOLUME), before);
    assert_eq!(all(&a).len(), 1);
    // The tempo has none.
    a.strand_show(Owner::PROJECT, Param::Tempo)?;
    assert!(a.strand_refusal(Key::Block(Deed::Make)).is_some());
    Ok(())
}
#[test]
fn the_pointer_moves_copies_links_and_changes_clips() -> Result<()> {
    let mut a = stage()?;
    let start = a.now.clone();
    let mid = 3 * BAR_LEN / 2;
    let v = heard(&a, mid);
    exact(&mut a, |a| pull(a, mid, mid + BAR_LEN, ""))?;
    assert_eq!(spans(&a), [(2 * BAR_LEN, 3 * BAR_LEN)]);
    near(heard(&a, mid + BAR_LEN), v);
    for (linked, mods) in [(false, "Ctrl"), (true, "Ctrl+Alt")] {
        a.now = start.clone();
        exact(&mut a, |a| pull(a, mid, mid + BAR_LEN, mods))?;
        assert_eq!(spans(&a).len(), 2);
        near(heard(&a, mid + BAR_LEN), v);
        let n = a.now.session.links_of(&all(&a)[0]);
        assert_eq!(n, if linked { 2 } else { 1 });
    }
    a.now = start.clone();
    // The left edge, the right one, a loop, the pace and the content.
    exact(&mut a, |a| pull(a, BAR_LEN + 200, BAR_LEN + BEAT, ""))?;
    assert_eq!(spans(&a), [(BAR_LEN + BEAT, 2 * BAR_LEN)]);
    a.now = start.clone();
    exact(&mut a, |a| {
        pull(a, 2 * BAR_LEN - 200, 2 * BAR_LEN - BEAT, "")
    })?;
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN - BEAT)]);
    a.now = start.clone();
    exact(&mut a, |a| {
        pull(a, 2 * BAR_LEN - 200, 4 * BAR_LEN - BEAT, "Ctrl")
    })?;
    assert_eq!(spans(&a), [(BAR_LEN, 4 * BAR_LEN - BEAT)]);
    assert!(all(&a)[0].cycle.is_some());
    near(heard(&a, 3 * BAR_LEN), 0.6);
    near(heard(&a, mid + BAR_LEN), v);
    a.now = start.clone();
    exact(&mut a, |a| pull(a, 2 * BAR_LEN - 200, 3 * BAR_LEN, "Alt"))?;
    assert_eq!(spans(&a), [(BAR_LEN, 3 * BAR_LEN)]);
    near(heard(&a, 2 * BAR_LEN), v);
    a.now = start.clone();
    exact(&mut a, |a| pull(a, mid, mid + BEAT, "Alt"))?;
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN)]);
    near(heard(&a, mid + BEAT), v);
    // Into another lane of the track.
    a.now = start.clone();
    see(&mut a);
    let (n, m) = (lane_of(&a, FIRST, &VOLUME), lane_of(&a, FIRST, &PAN));
    let (p, q) = (spot(&a, n, mid, 0.4), spot(&a, m, mid, 0.4));
    exact(&mut a, |a| {
        a.wave_clicks(1);
        a.press(p.0, p.1)?;
        a.motion(q.0, q.1);
        a.release()
    })?;
    assert!(all(&a).is_empty());
    assert_eq!(a.now.session.blocks(FIRST, &PAN).len(), 1);
    // Esc puts everything back while something is held.
    a.now = start.clone();
    see(&mut a);
    let before = bytes(&a);
    let p = spot(&a, lane_of(&a, FIRST, &VOLUME), mid, 0.4);
    a.wave_clicks(1);
    a.press(p.0, p.1)?;
    a.motion(p.0 + 90., p.1);
    assert!(bytes(&a) != before);
    assert!(a.strand_cancel());
    assert!(bytes(&a) == before);
    // Of several, a click leaves one, and one with Ctrl takes it out.
    let there = || at_place(BAR_LEN);
    let more = [there(), at_place(4 * BAR_LEN)];
    a.now
        .session
        .place_blocks(&more[..1], Some(false), |_| Some(more[1].clone()))?;
    see(&mut a);
    for (mods, left) in [("", &more[..1]), ("Ctrl", &more[1..])] {
        a.arrange.strands.blocks.picked = more.to_vec();
        hold(&mut a, mods);
        tap(&mut a, p)?;
        hold(&mut a, "");
        assert_eq!(a.arrange.strands.blocks.picked, left);
    }
    a.now = start.clone();
    see(&mut a);
    // The right button mutes it. A double-click asks for its name.
    exact(&mut a, |a| a.secondary(p.0, p.1))?;
    assert!(all(&a)[0].muted);
    a.now = start;
    see(&mut a);
    a.wave_clicks(2);
    a.press(p.0, p.1)?;
    assert!(a.entering());
    Ok(())
}
#[test]
fn everything_about_clips_has_a_key() -> Result<()> {
    let mut a = stage()?;
    a.now.session.with_shelf(FIRST, |f| {
        f.open(&VOLUME.kind(Some(auto::Layer::Add)));
    });
    a.undo.clear();
    a.cursor = 3 * BAR_LEN / 2;
    // Each on its own, from the same state.
    let start = a.now.clone();
    for (k, want) in [
        ("Ctrl+Right", vec![(BAR_LEN + STEP, 2 * BAR_LEN + STEP)]),
        ("Ctrl+Left", vec![(BAR_LEN - STEP, 2 * BAR_LEN - STEP)]),
        ("Ctrl+Shift+Right", vec![(BAR_LEN + 48, 2 * BAR_LEN + 48)]),
        ("Ctrl+Shift+Left", vec![(BAR_LEN - 48, 2 * BAR_LEN - 48)]),
        ("Alt+Right", vec![(BAR_LEN, 2 * BAR_LEN + STEP)]),
        ("Alt+Left", vec![(BAR_LEN, 2 * BAR_LEN - STEP)]),
        ("Alt+Shift+Right", vec![(BAR_LEN + STEP, 2 * BAR_LEN)]),
        ("Alt+Shift+Left", vec![(BAR_LEN - STEP, 2 * BAR_LEN)]),
        (".", vec![(BAR_LEN, 2 * BAR_LEN)]),
        (",", vec![(BAR_LEN, 2 * BAR_LEN)]),
        ("R", vec![(BAR_LEN, 2 * BAR_LEN)]),
        ("]", vec![(BAR_LEN, 3 * BAR_LEN)]),
        ("Shift+]", vec![(BAR_LEN, 2 * BAR_LEN + STEP)]),
        ("Shift+[", vec![(BAR_LEN, 2 * BAR_LEN - STEP)]),
        ("X", vec![(BAR_LEN, 2 * BAR_LEN)]),
        (
            "S",
            vec![(BAR_LEN, 3 * BAR_LEN / 2), (3 * BAR_LEN / 2, 2 * BAR_LEN)],
        ),
        ("M", vec![(BAR_LEN, 2 * BAR_LEN)]),
        ("Delete", vec![]),
        ("Ctrl+X", vec![]),
        (
            "Ctrl+D",
            vec![(BAR_LEN, 2 * BAR_LEN), (2 * BAR_LEN, 3 * BAR_LEN)],
        ),
        (
            "L",
            vec![(BAR_LEN, 2 * BAR_LEN), (2 * BAR_LEN, 3 * BAR_LEN)],
        ),
        ("C", vec![(BAR_LEN, 2 * BAR_LEN)]),
        ("Shift+C", vec![(BAR_LEN, 2 * BAR_LEN)]),
        ("Shift+G", vec![]),
        ("K", vec![]),
        ("Ctrl+Down", vec![]),
    ] {
        a.now = start.clone();
        a.strand_give(Place::new(FIRST, VOLUME));
        key(&mut a, "Esc").or_else(|_| key(&mut a, "Right"))?;
        a.strand_give(Place::new(FIRST, VOLUME));
        key(&mut a, "Right")?;
        exact(&mut a, |a| key(a, k)).with_context(|| k.to_string())?;
        assert_eq!(spans(&a), want, "{k}");
    }
    // Those that need others before them.
    a.now = start.clone();
    a.strand_give(Place::new(FIRST, VOLUME));
    key(&mut a, "Right")?;
    key(&mut a, "S")?;
    key(&mut a, "Ctrl+A")?;
    assert_eq!(a.arrange.strands.blocks.picked.len(), 2);
    exact(&mut a, |a| key(a, "J"))?;
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN)]);
    a.strand_give(Place::new(FIRST, VOLUME));
    key(&mut a, "Right")?;
    key(&mut a, "]")?;
    exact(&mut a, |a| key(a, "["))?;
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN)]);
    key(&mut a, "Right")?;
    key(&mut a, "L")?;
    exact(&mut a, |a| key(a, "U"))?;
    assert_eq!(a.now.session.links_of(&all(&a)[0]), 1);
    key(&mut a, "Right")?;
    key(&mut a, "Shift+Left")?;
    assert_eq!(a.arrange.strands.blocks.picked.len(), 2);
    // Copied ones go to the playhead, and into the lane with the keys.
    key(&mut a, "Ctrl+C")?;
    a.cursor = 0;
    exact(&mut a, |a| key(a, "Shift+V"))?;
    a.strand_give(Place::new(FIRST, PAN));
    key(&mut a, "P")?;
    exact(&mut a, |a| key(a, "Ctrl+V"))?;
    assert_eq!(a.now.session.blocks(FIRST, &PAN).len(), 2);
    // A name is typed.
    key(&mut a, "E")?;
    a.entry_type("Swell")?;
    key(&mut a, "Enter")?;
    let named = a.now.session.blocks(FIRST, &PAN).iter();
    assert!(named.clone().all(|b| b.name == "Swell"));
    // Enter goes on with the points of one.
    key(&mut a, "Right")?;
    key(&mut a, "Enter")?;
    assert!(!a.blocks_ready() && a.arrange.strands.mark.is_some());
    // Only selected ones are deleted, and Esc leaves in two steps.
    a.strand_give(Place::new(FIRST, PAN));
    key(&mut a, "P")?;
    key(&mut a, "Right")?;
    key(&mut a, "Esc")?;
    assert!(a.strands_ready());
    key(&mut a, "Esc")?;
    assert!(!a.strands_ready());
    Ok(())
}
#[test]
fn drawing_over_clips_goes_into_all_that_are_linked() -> Result<()> {
    let mut a = stage()?;
    key(&mut a, "Right")?;
    key(&mut a, "L")?;
    key(&mut a, "P")?;
    see(&mut a);
    let n = lane_of(&a, FIRST, &VOLUME);
    let top = a.strand_title(&a.arrange.strands.seen[n]);
    assert!(top > 0.);
    a.strand_tool(Tool::Line);
    let at = |a: &Studio, f: u64| {
        let (x, _) = spot(a, n, f, 0.);
        let (_, y, _, h) = a.strand_rect(n).unwrap();
        (x, y + top + ROOM + (h - top - 2. * ROOM) * 0.1)
    };
    let (p, q) = (at(&a, BAR_LEN + BEAT), at(&a, BAR_LEN + 3 * BEAT));
    exact(&mut a, |a| {
        a.wave_clicks(1);
        drag(a, p, q)
    })?;
    near(heard(&a, 3 * BAR_LEN / 2), heard(&a, 5 * BAR_LEN / 2));
    assert!((heard(&a, 5 * BAR_LEN / 2) - 0.9).abs() < 0.03);
    near(heard(&a, 0), 0.2);
    Ok(())
}
#[test]
fn what_is_played_into_a_loop_is_in_all_of_its_rounds() -> Result<()> {
    let (mut a, mut l) = playing()?;
    set(&mut a, FIRST, &VOLUME, &[(0, 0.6, Shape::Linear)]);
    a.strand_show(FIRST, VOLUME)?;
    a.now.session.make_block(FIRST, &VOLUME, (0, 12_000))?;
    a.now.session.edit_blocks(FIRST, &VOLUME, |h, g| {
        h.again(0, 1, &g.map)?;
        h.again(0, 1, &g.map)
    })?;
    a.rebuild()?;
    let before = bytes(&a);
    a.strand_set_mode(FIRST, 1);
    run(&mut a, &mut l, 14_000)?;
    a.take_hold(FIRST, VOLUME, 0.3, super::super::envelope::Hold::Drag);
    run(&mut a, &mut l, 6_000)?;
    a.finish_write();
    a.action(Stop)?;
    assert_eq!(all(&a).len(), 1);
    let there = (12_000..24_000).find(|f| (heard(&a, *f) - 0.3).abs() < 1e-3);
    let there = there.expect("it was written") + 200;
    for k in 0..3 {
        near(heard(&a, there % 12_000 + k * 12_000), 0.3);
    }
    a.action(Undo)?;
    assert!(bytes(&a) == before);
    Ok(())
}
#[test]
fn the_library_gives_clips_to_other_projects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("Automation");
    let mut a = stage()?;
    a.arrange.strands.blocks.folder = Some(folder.clone());
    key(&mut a, "Right")?;
    assert!(key(&mut a, "B").is_err() || !a.overlay());
    key(&mut a, "A")?;
    a.entry_type("Rise")?;
    key(&mut a, "Enter")?;
    assert!(folder.join("Rise.json").is_file(), "{}", a.status);
    let mut b = open()?;
    b.arrange.strands.blocks.folder = Some(folder);
    b.strand_give(Place::new(FIRST, PAN));
    key(&mut b, "P")?;
    b.cursor = 2 * BAR_LEN;
    key(&mut b, "B")?;
    assert!(b.overlay());
    key(&mut b, "Enter")?;
    let got = b.now.session.blocks(FIRST, &PAN);
    assert_eq!((got[0].at, got[0].name.as_str()), (2 * BAR_LEN, "Rise"));
    assert_eq!(got[0].points, all(&a)[0].points);
    Ok(())
}
#[test]
fn every_button_of_a_lane_with_clips_works() -> Result<()> {
    let mut a = stage()?;
    a.arrange.strands.blocks.folder = Some(tempfile::tempdir()?.path().into());
    let n = lane_of(&a, FIRST, &VOLUME) as u16;
    click(&mut a, action(Part::Blocks(n)))?;
    assert!(!a.blocks_ready());
    click(&mut a, action(Part::Blocks(n)))?;
    assert!(a.blocks_ready());
    let start = a.now.clone();
    for deed in [
        Deed::Duplicate { linked: false },
        Deed::Duplicate { linked: true },
        Deed::Reverse,
        Deed::Mute,
        Deed::Repeat,
    ] {
        a.now = start.clone();
        a.strand_give(Place::new(FIRST, VOLUME));
        key(&mut a, "Right")?;
        exact(&mut a, |a| click(a, action(Part::Do(Do::Block(deed)))))?;
    }
    Ok(())
}

#[path = "tools_tests.rs"]
mod tools;
