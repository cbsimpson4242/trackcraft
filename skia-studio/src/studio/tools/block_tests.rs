// SPDX-License-Identifier: GPL-3.0-or-later
//! The row of a folder: its blocks stand for the clips of all its tracks,
//! whatever is done to them.
use super::super::{arrange::Part as Lanes, shell_tests::*, *};
use super::tests::*;
use super::Tool;
use crate::session::{clips::Looping, folders::Place as Home};

/// The song with both tracks of notes in a folder that is folded.
fn stage() -> Result<Studio> {
    let mut s = song()?;
    let id = s.add_folder(
        "Band",
        Home {
            folder: 0,
            index: 0,
        },
    )?;
    let home = Home {
        folder: id,
        index: 0,
    };
    s.move_tracks(&[KEYS, BASS], home)?;
    s.folders[0].folded = true;
    let mut a = Studio::from_session(s, "Blocks".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    see(&mut a);
    assert_eq!(blocks(&a), [(0, BAR), (2 * BAR, 3 * BAR)]);
    Ok(a)
}
fn blocks(a: &Studio) -> Vec<(u64, u64)> {
    a.now.session.folder_blocks(a.now.session.folders[0].id)
}
fn block(n: usize) -> Action {
    Action::Arrange(Lanes::Block(0, n))
}
/// Drag a block by so many frames.
fn pull(a: &mut Studio, n: usize, by: u64, held: &str) -> Result<()> {
    see(a);
    let p = middle(find(a, block(n)));
    let q = at(a, by, 0).0 - at(a, 0, 0).0;
    hold(a, held);
    // Up or down makes no difference.
    drag(a, p, (p.0 + q, p.1 + 90.))
}

#[test]
fn a_press_on_a_block_selects_what_is_in_it() -> Result<()> {
    let mut a = stage()?;
    let id = a.now.session.folders[0].id;
    nothing(&mut a, "click", |a| click(a, block(0)))?;
    assert_eq!(a.picked(), [(KEYS, 0), (BASS, 0)]);
    assert!(a.block_picked(id, (0, BAR)) && !a.block_picked(id, (2 * BAR, 3 * BAR)));
    // One clip alone is a block as well.
    nothing(&mut a, "the other", |a| click(a, block(1)))?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    assert!(a.block_picked(id, (2 * BAR, 3 * BAR)) && !a.block_picked(id, (0, BAR)));
    // Ctrl adds and takes out, Shift takes all up to there.
    hold(&mut a, "Ctrl");
    click(&mut a, block(0))?;
    assert_eq!(a.picked().len(), 3);
    click(&mut a, block(1))?;
    assert_eq!(a.picked(), [(KEYS, 0), (BASS, 0)]);
    hold(&mut a, "Shift");
    click(&mut a, block(1))?;
    assert_eq!(a.picked().len(), 3);
    hold(&mut a, "");
    // The keys go from one to the next.
    nothing(&mut a, "keys", |a| {
        click(a, block(0))?;
        key(a, "Tab")
    })?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    assert!(key(&mut a, "Tab").is_err());
    key(&mut a, "Shift+Tab")?;
    assert_eq!(a.picked(), [(KEYS, 0), (BASS, 0)]);
    key(&mut a, "N")?;
    assert_eq!(a.picked().len(), 3);
    // They also begin at the name of the folder.
    a.pick_folder(id);
    a.cursor = BAR;
    key(&mut a, "Tab")?;
    assert_eq!(a.picked(), [(KEYS, 1)]);
    // A double click opens it. Its row still shows them.
    a.wave_clicks(2);
    click(&mut a, block(0))?;
    a.wave_clicks(1);
    assert!(!a.now.session.folders[0].folded);
    click(&mut a, block(0))?;
    assert_eq!(a.picked(), [(KEYS, 0), (BASS, 0)]);
    Ok(())
}

#[test]
fn a_block_moves_and_copies_as_one() -> Result<()> {
    let mut a = stage()?;
    let was = [heard(&a, KEYS), heard(&a, BASS)];
    let sound = a.now.session.tracks[SOUND].clone();
    once(&mut a, "move", |a| pull(a, 0, 4 * BAR, ""))?;
    assert_eq!(blocks(&a), [(2 * BAR, 3 * BAR), (4 * BAR, 5 * BAR)]);
    assert_eq!(spans(&a, BASS), [(4 * BAR, 5 * BAR)]);
    let late: Vec<_> = was[1].iter().map(|n| (n.0 + 16., n.1)).collect();
    assert_eq!(heard(&a, BASS), late);
    assert_eq!(a.picked().len(), 2);
    // The keys do the same.
    once(&mut a, "nudge", |a| key(a, "Ctrl+Left"))?;
    assert!(blocks(&a)[1].0 < 4 * BAR);
    a.action(Undo)?;
    a.action(Undo)?;
    assert_eq!([heard(&a, KEYS), heard(&a, BASS)], was);
    // Copies, and copies that stay linked.
    once(&mut a, "copy", |a| pull(a, 0, 4 * BAR, "Ctrl"))?;
    assert_eq!(blocks(&a).len(), 3);
    assert_eq!(heard(&a, BASS).len(), 6);
    let clips = &a.now.session.tracks[BASS].lane.clips;
    assert!(clips.iter().all(|c| !c.linked()));
    // Ctrl would add the block to the copies, which are selected now.
    click(&mut a, block(0))?;
    once(&mut a, "link", |a| pull(a, 0, 6 * BAR, "Ctrl+Shift"))?;
    assert_eq!(blocks(&a).len(), 4);
    let clips = &a.now.session.tracks[BASS].lane.clips;
    assert!(clips[0].linked_to(clips.last().unwrap()));
    assert!(a.now.session.tracks[SOUND].lane == sound.lane);
    // One that comes to lie over an older one stands for both.
    let (id, n) = (a.now.session.folders[0].id, blocks(&a).len());
    click(&mut a, block(0))?;
    pull(&mut a, 0, 4 * BAR, "Ctrl")?;
    hold(&mut a, "");
    assert_eq!(blocks(&a).len(), n);
    assert!(a.block_picked(id, (4 * BAR, 5 * BAR)) && !a.block_picked(id, (0, BAR)));
    key(&mut a, "Tab")?;
    assert!(a.block_picked(id, (6 * BAR, 7 * BAR)));
    // Copy and paste goes to the same tracks.
    click(&mut a, block(1))?;
    key(&mut a, "Ctrl+C")?;
    a.cursor = 10 * BAR;
    once(&mut a, "paste", |a| key(a, "Ctrl+V"))?;
    assert_eq!(blocks(&a).len(), 5);
    Ok(())
}

#[test]
fn a_block_is_cut_and_deleted_as_one() -> Result<()> {
    let mut a = stage()?;
    let tone = render(&a.now.session)?;
    click(&mut a, block(0))?;
    a.cursor = 2 * BEAT;
    once(&mut a, "split", |a| key(a, "S"))?;
    let halves = [(0, 2 * BEAT), (2 * BEAT, BAR), (2 * BAR, 3 * BAR)];
    assert_eq!(blocks(&a), halves);
    assert_eq!(spans(&a, BASS), halves[..2]);
    a.action(Undo)?;
    // With the knife, and with the pointer and both modifiers.
    a.tool_choose(Tool::Knife)?;
    once(&mut a, "knife", |a| tap(a, "", BEAT, 0))?;
    assert_eq!(blocks(&a)[0], (0, BEAT));
    near(&render(&a.now.session)?, &tone, 0.2);
    a.action(Undo)?;
    a.tool_choose(Tool::Pointer)?;
    once(&mut a, "click", |a| tap(a, "Ctrl+Alt", BEAT, 0))?;
    assert_eq!(spans(&a, BASS), [(0, BEAT), (BEAT, BAR)]);
    // One half goes away, on both tracks.
    click(&mut a, block(1))?;
    once(&mut a, "delete", |a| key(a, "Delete"))?;
    assert_eq!(blocks(&a), [(0, BEAT), (2 * BAR, 3 * BAR)]);
    assert_eq!(heard(&a, KEYS), [(0., 60), (8., 72), (9., 74)]);
    assert_eq!(heard(&a, BASS), [(0., 36)]);
    a.tool_choose(Tool::Eraser)?;
    once(&mut a, "erase", |a| tap(a, "", 1000, 0))?;
    assert_eq!(blocks(&a), [(2 * BAR, 3 * BAR)]);
    // Time on the row of a folder is time on its tracks, open or not.
    a.tool_choose(Tool::Time)?;
    drawn(&mut a, "", (0, 0), (BAR, 0))?;
    assert_eq!(a.arrange.lanes, Some(vec![KEYS, BASS]));
    a.now.session.folders[0].folded = false;
    see(&mut a);
    drawn(&mut a, "", (0, 0), (BAR, 0))?;
    assert_eq!(a.arrange.lanes, Some(vec![KEYS, BASS]));
    Ok(())
}

#[test]
fn loops_and_links_are_blocks_like_others() -> Result<()> {
    let mut a = stage()?;
    a.arrange_change("test", |s| {
        s.loop_clips(&[(KEYS, 0)], Looping::Shown)?;
        s.resize_clips(&[(KEYS, 0)], false, (BAR / 2) as i64)?;
        s.duplicate_clips(&[(BASS, 0)], true).map(|_| ())
    })?;
    see(&mut a);
    // The copy of the bass begins while the loop goes on.
    assert_eq!(blocks(&a), [(0, 2 * BAR), (2 * BAR, 3 * BAR)]);
    let count = heard(&a, KEYS).len();
    once(&mut a, "move", |a| pull(a, 0, 4 * BAR, ""))?;
    assert_eq!(blocks(&a), [(2 * BAR, 3 * BAR), (4 * BAR, 6 * BAR)]);
    let clips = &a.now.session.tracks[BASS].lane.clips;
    assert!(clips[0].linked_to(&clips[1]));
    assert_eq!(heard(&a, KEYS).len(), count);
    for size in SIZES {
        look(&mut a, size);
        find(&a, block(0));
    }
    Ok(())
}
