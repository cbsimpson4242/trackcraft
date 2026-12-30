// SPDX-License-Identifier: GPL-3.0-or-later
//! The tools in lanes that show automation clips, by pointer and by key, and
//! edits of marked time that these clips go along with.
use super::*;
use crate::studio::{arrange, tools::Tool as Hand};

const MID: u64 = 3 * BAR_LEN / 2;

fn volumes(a: &Studio) -> Vec<f32> {
    let line = curve(a, FIRST, &VOLUME);
    let at = |k: u64| auto::value(&line, k * STEP + STEP / 2).unwrap();
    (0..6 * 16).map(at).collect()
}
#[track_caller]
fn alike(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    let far = a.iter().zip(b).position(|(a, b)| (a - b).abs() > 3e-3);
    if let Some(k) = far {
        panic!("sixteenth {k}: {} for {}", a[k], b[k]);
    }
}
/// The stage with a tool in hand.
fn with(tool: &str) -> Result<Studio> {
    let mut a = stage()?;
    key(&mut a, "Esc")?;
    a.strand_give(Place::new(FIRST, VOLUME));
    key(&mut a, tool)?;
    a.arrange.strands.blocks.picked.clear();
    (a.arrange.strands.mark, a.arrange.strands.marked) = (None, vec![]);
    see(&mut a);
    Ok(a)
}
fn nothing(a: &mut Studio, edit: impl FnOnce(&mut Studio) -> Result<()>) -> Result<()> {
    see(a);
    let (before, n) = (bytes(a), steps(a));
    edit(a)?;
    assert_eq!(steps(a), n, "{}", a.status);
    assert!(bytes(a) == before, "{}", a.status);
    see(a);
    Ok(())
}
/// From the volume lane down to the one of panning.
fn down(a: &mut Studio, from: u64, to: u64) -> Result<()> {
    see(a);
    let p = spot(a, lane_of(a, FIRST, &VOLUME), from, 0.4);
    let q = spot(a, lane_of(a, FIRST, &PAN), to, 0.4);
    a.wave_clicks(1);
    drag(a, p, q)
}

#[test]
fn the_knife_splits_automation_clips_and_changes_no_sound() -> Result<()> {
    let mut a = with("7")?;
    let was = volumes(&a);
    exact(&mut a, |a| pull(a, MID, MID, ""))?;
    assert_eq!(spans(&a), [(BAR_LEN, MID), (MID, 2 * BAR_LEN)]);
    alike(&volumes(&a), &was);
    // With Alt at every line of the grid that it passes.
    let mut a = with("7")?;
    exact(&mut a, |a| pull(a, MID, MID + 2 * STEP, "Alt"))?;
    assert_eq!(all(&a).len(), 4);
    alike(&volumes(&a), &was);
    // Down over a lane of points: a clip is split here, and there is a point.
    let mut a = with("7")?;
    set(&mut a, FIRST, &PAN, &RISE);
    let lefts = curve(&a, FIRST, &PAN);
    exact(&mut a, |a| down(a, MID, MID))?;
    assert_eq!(spans(&a), [(BAR_LEN, MID), (MID, 2 * BAR_LEN)]);
    let pans = curve(&a, FIRST, &PAN);
    assert_eq!(pans.len(), lefts.len() + 1);
    assert!(pans.iter().any(|p| p.at == MID));
    // Beside every clip it says so, and makes no step.
    nothing(&mut a, |a| pull(a, 3 * BAR_LEN, 3 * BAR_LEN, ""))?;
    // From the keys at the playhead, and at each line within the clip there.
    let mut a = with("7")?;
    a.cursor = MID;
    exact(&mut a, |a| key(a, "9"))?;
    assert_eq!(spans(&a), [(BAR_LEN, MID), (MID, 2 * BAR_LEN)]);
    let mut a = with("7")?;
    a.cursor = MID;
    exact(&mut a, |a| key(a, "Shift+9"))?;
    assert!(all(&a).len() >= 4, "{:?}", spans(&a));
    alike(&volumes(&a), &was);
    Ok(())
}

#[test]
fn the_eraser_deletes_automation_clips_or_a_part_of_them() -> Result<()> {
    let mut a = with("8")?;
    let was = volumes(&a);
    exact(&mut a, |a| pull(a, MID, MID, ""))?;
    assert!(all(&a).is_empty());
    // A fast stroke catches what is between two places of the pointer.
    let mut a = with("8")?;
    let one = [at_place(BAR_LEN)];
    a.now
        .session
        .place_blocks(&one, Some(false), |_| Some(at_place(3 * BAR_LEN)))?;
    see(&mut a);
    assert_eq!(all(&a).len(), 2);
    exact(&mut a, |a| pull(a, BAR_LEN / 2, 7 * BAR_LEN / 2, ""))?;
    assert!(all(&a).is_empty());
    // With Alt only what it goes over, and the rest is heard as before.
    let mut a = with("8")?;
    let part = (BAR_LEN + BEAT, BAR_LEN + 2 * BEAT);
    exact(&mut a, |a| pull(a, part.0, part.1, "Alt"))?;
    assert_eq!(spans(&a), [(BAR_LEN, part.0), (part.1, 2 * BAR_LEN)]);
    let now = volumes(&a);
    let (from, to) = ((part.0 / STEP) as usize, (part.1 / STEP) as usize);
    alike(&now[..from], &was[..from]);
    alike(&now[to..], &was[to..]);
    // Esc while it is held brings all of it back.
    let mut a = with("8")?;
    let before = bytes(&a);
    let p = spot(&a, lane_of(&a, FIRST, &VOLUME), MID, 0.4);
    a.wave_clicks(1);
    a.press(p.0, p.1)?;
    a.motion(p.0 + 4., p.1);
    assert!(all(&a).is_empty());
    assert!(a.strand_cancel());
    assert!(bytes(&a) == before);
    // From the keys: the clip at the playhead, or one step of the grid.
    let mut a = with("8")?;
    a.cursor = MID;
    exact(&mut a, |a| key(a, "9"))?;
    assert!(all(&a).is_empty());
    let mut a = with("8")?;
    a.cursor = MID;
    exact(&mut a, |a| key(a, "Shift+9"))?;
    let all = spans(&a);
    assert_eq!((all.len(), all[0].0, all[1].1), (2, BAR_LEN, 2 * BAR_LEN));
    assert!(all[0].1 <= MID && MID < all[1].0, "{all:?}");
    Ok(())
}

#[test]
fn the_pencil_makes_automation_clips_that_sound_as_before() -> Result<()> {
    let mut a = with("6")?;
    let was = volumes(&a);
    exact(&mut a, |a| pull(a, 3 * BAR_LEN, 4 * BAR_LEN - BEAT, ""))?;
    let new = (3 * BAR_LEN, 4 * BAR_LEN - BEAT);
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN), new]);
    alike(&volumes(&a), &was);
    // A click on one selects it, and where there is none it makes a bar.
    nothing(&mut a, |a| pull(a, MID, MID, ""))?;
    assert_eq!(a.arrange.strands.blocks.picked, [at_place(BAR_LEN)]);
    exact(&mut a, |a| pull(a, 0, 0, ""))?;
    assert_eq!(spans(&a)[0], (0, BAR_LEN));
    alike(&volumes(&a), &was);
    // At the playhead from the keys.
    let mut a = with("6")?;
    a.cursor = 2 * BAR_LEN + 7;
    exact(&mut a, |a| key(a, "9"))?;
    assert_eq!(spans(&a)[1], (2 * BAR_LEN, 3 * BAR_LEN));
    Ok(())
}

#[test]
fn the_time_tool_marks_over_automation_clips() -> Result<()> {
    let mut a = with("5")?;
    let part = (BAR_LEN + BEAT, 3 * BAR_LEN);
    nothing(&mut a, |a| pull(a, part.0, part.1, ""))?;
    assert_eq!(a.arrange.strands.mark, Some(part));
    assert_eq!(a.arrange.strands.marked, [(FIRST, VOLUME)]);
    assert!(a.arrange.strands.blocks.picked.is_empty());
    // Over lanes of points as well, and with the keys.
    nothing(&mut a, |a| down(a, part.0, part.1))?;
    assert_eq!(a.arrange.strands.marked.len(), 2);
    key(&mut a, "Esc")?;
    a.strand_give(Place::new(FIRST, VOLUME));
    a.cursor = part.0;
    nothing(&mut a, |a| key(a, "9"))?;
    a.cursor = part.1;
    nothing(&mut a, |a| key(a, "9"))?;
    assert_eq!(a.arrange.strands.mark, Some(part));
    // Ctrl lends out the pointer, which moves the clip and not the time.
    exact(&mut a, |a| pull(a, MID, MID + BAR_LEN, "Ctrl"))?;
    assert_eq!(spans(&a), [(2 * BAR_LEN, 3 * BAR_LEN)]);
    assert_eq!(a.tool_of(tools::Editor::Lane), Some(Hand::Time));
    Ok(())
}

/// Time in the middle of the clip, and the same in sixteenths.
const PART: (u64, u64) = (BAR_LEN + BEAT, BAR_LEN + 3 * BEAT);
const LONG: u64 = PART.1 - PART.0;
const FROM: usize = (PART.0 / STEP) as usize;
const TO: usize = (PART.1 / STEP) as usize;
const CUT: [(u64, u64); 3] = [(BAR_LEN, PART.0), PART, (PART.1, 2 * BAR_LEN)];

/// The time tool has marked it. Also where the clips of the track are.
fn marked() -> Result<(Studio, Vec<(u64, u64)>)> {
    let mut a = with("5")?;
    nothing(&mut a, |a| pull(a, PART.0, PART.1, ""))?;
    let below = below(&a);
    Ok((a, below))
}

/// The keys of clips are about the marked time while no clip is selected.
#[test]
fn keys_of_clips_change_marked_time() -> Result<()> {
    let (mut a, clips) = marked()?;
    let was = volumes(&a);
    let start = a.now.clone();
    exact(&mut a, |a| key(a, "Delete"))?;
    assert_eq!(spans(&a), [CUT[0], CUT[2]]);
    assert_eq!(below(&a), clips);
    let again = |a: &mut Studio| {
        a.now = start.clone();
        let l = &mut a.arrange.strands;
        (l.mark, l.marked) = (Some(PART), vec![(FIRST, VOLUME)]);
        l.blocks.picked.clear();
    };
    again(&mut a);
    exact(&mut a, |a| key(a, "S"))?;
    assert_eq!(spans(&a), CUT);
    alike(&volumes(&a), &was);
    // Turned around, where the clip is cut at both ends of the time.
    again(&mut a);
    exact(&mut a, |a| key(a, "X"))?;
    assert_eq!(spans(&a), CUT);
    let mut back = was.clone();
    back[FROM..TO].reverse();
    alike(&volumes(&a), &back);
    // With one selected the same keys are about clips again.
    again(&mut a);
    a.arrange.strands.blocks.picked = vec![at_place(BAR_LEN)];
    exact(&mut a, |a| key(a, "Delete"))?;
    assert!(all(&a).is_empty());
    again(&mut a);
    a.arrange.strands.blocks.picked = vec![at_place(BAR_LEN)];
    exact(&mut a, |a| key(a, "X"))?;
    assert_eq!(spans(&a), [(BAR_LEN, 2 * BAR_LEN)]);
    Ok(())
}
#[test]
fn marked_time_takes_automation_clips_along() -> Result<()> {
    let (mut a, clips) = marked()?;
    let was = volumes(&a);
    exact(&mut a, |a| a.marked_repeat("2"))?;
    let now = volumes(&a);
    for k in 1..3 {
        let on = k * (TO - FROM);
        alike(&now[FROM + on..TO + on], &was[FROM..TO]);
    }
    let end = (PART.1 + 2 * LONG, 2 * BAR_LEN + 2 * LONG);
    assert_eq!(spans(&a).last(), Some(&end));
    assert_eq!(below(&a), clips);

    let (mut a, _) = marked()?;
    exact(&mut a, |a| a.arrange_do(arrange::Key::InsertTime))?;
    assert_eq!(spans(&a), [CUT[0], (PART.1, 2 * BAR_LEN + LONG)]);

    let (mut a, _) = marked()?;
    exact(&mut a, |a| a.arrange_do(arrange::Key::DeleteTime))?;
    assert_eq!(spans(&a), [CUT[0], (PART.0, 2 * BAR_LEN - LONG)]);
    let mut gone = was.clone();
    gone.drain(FROM..TO);
    alike(&volumes(&a)[..gone.len()], &gone);
    Ok(())
}
/// Where the clips of the first track are.
fn below(a: &Studio) -> Vec<(u64, u64)> {
    let clips = &a.now.session.tracks[0].lane.clips;
    clips.iter().map(|c| (c.start, c.end())).collect()
}

/// Not marked themselves, they go where the clips of their track go if curves
/// go with clips. Time that is put into a track moves everything on it.
#[test]
fn automation_clips_go_with_the_clips_of_their_track() -> Result<()> {
    for follow in [true, false] {
        let mut a = with("5")?;
        a.now.session.strands.follow = follow;
        a.strand_key(Key::Escape)?;
        a.arrange.strands.focus = false;
        (a.arrange.range, a.arrange.lanes) = (Some((0, BAR_LEN)), Some(vec![0]));
        a.arrange.curves.clear();
        a.arrange.on = arrange::On::Time;
        a.undo.clear();
        let start = a.now.clone();
        exact(&mut a, |a| a.arrange_do(arrange::Key::InsertTime))?;
        assert_eq!(spans(&a), [(2 * BAR_LEN, 3 * BAR_LEN)], "{follow}");
        // Turned around with them: from the second bar into the first.
        a.now = start;
        (a.arrange.range, a.arrange.lanes) = (Some((0, 2 * BAR_LEN)), Some(vec![0]));
        exact(&mut a, |a| a.marked_turn())?;
        let on = u64::from(!follow) * BAR_LEN;
        assert_eq!(spans(&a), [(on, BAR_LEN + on)], "{follow}");
    }
    Ok(())
}

/// The tool in hand says whose a press is.
#[test]
fn the_frame_of_points_is_only_there_for_the_pointer() -> Result<()> {
    let mut a = open()?;
    set(&mut a, FIRST, &VOLUME, &RISE);
    a.strand_give(Place::new(FIRST, VOLUME));
    see(&mut a);
    key(&mut a, "Ctrl+A")?;
    see(&mut a);
    let n = lane_of(&a, FIRST, &VOLUME);
    let frame = a.strand_frame(n).context("a frame")?;
    let (_, x, y) = frame.pulls()[1];
    key(&mut a, "5")?;
    see(&mut a);
    assert!(a.strand_frame(n).is_none());
    // The same place is a press of the time tool now, which changes nothing.
    nothing(&mut a, |a| {
        a.wave_clicks(1);
        drag(a, (x, y), (x + 60., y))
    })?;
    assert!(a.arrange.strands.mark.is_some());
    // The marked time has handles for it, and the points no frame. With the
    // pointer in hand again it is the other way around.
    key(&mut a, "4")?;
    a.strand_give(Place::new(FIRST, VOLUME));
    (a.arrange.strands.mark, a.arrange.strands.marked) = (None, vec![]);
    key(&mut a, "Ctrl+A")?;
    see(&mut a);
    exact(&mut a, |a| {
        a.wave_clicks(1);
        drag(a, (x, y), (x, y + 20.))
    })?;
    assert_eq!(curve(&a, FIRST, &VOLUME).len(), RISE.len());
    Ok(())
}
/// The help says what a tool does to clips, and in a lane of points to those.
#[test]
fn help_is_about_automation_clips_where_they_are() -> Result<()> {
    let mut a = with("7")?;
    assert!(a.status.contains("splits an automation clip"), "{}", a.status);
    let graph = |n: usize| Action::Arrange(arrange::Part::Strand(Part::Graph(n as u16)));
    let (clips, points) = (lane_of(&a, FIRST, &VOLUME), lane_of(&a, FIRST, &PAN));
    for (k, word) in [("7", "splits"), ("8", "erase"), ("6", "make"), ("5", "marks time")] {
        key(&mut a, k)?;
        let about = a.lane_about(graph(clips)).context("no help")?;
        assert!(about.contains(word), "{k}: {about}");
        assert_eq!(a.lane_about(graph(points)), None);
    }
    Ok(())
}
