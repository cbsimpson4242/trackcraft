// SPDX-License-Identifier: GPL-3.0-or-later
//! Several clips together on the piano roll: every note stays in its own clip
//! whatever is done to it, what is locked stays as it is, and one step takes
//! all of it back.
use super::super::{clips::Switch, shell_tests::*, *};
use super::tests::*;
use super::Part as Mark;
use crate::session::{clips::Looping, sequence_track, Instrument, Sequence};
use roll::Part as Roll;

/// A drum track behind the others of the song.
const KIT: usize = 4;

/// The song with a kit that plays in the first bar, and the piano roll open.
fn stage() -> Result<Studio> {
    let mut s = song()?;
    let mut q = Sequence::new(120, 1);
    q.instrument = Instrument::Drums;
    let mut t = sequence_track("Kit".into(), q, Voice::Saw, 0, &[])?;
    t.lane.clips = vec![session::Clip::blank()];
    s.tracks.push(t);
    let hits = [note(0, 36, 120), note(480, 38, 120), note(960, 36, 120)];
    s.lay_notes(KIT, 0, BAR, hits.to_vec())?;
    let mut a = Studio::from_session(s, "Layers".into());
    a.arrange.focus = true;
    (a.start, a.span) = (0, 8 * BAR);
    a.hands.snap.value = 4;
    see(&mut a);
    Ok(a)
}
/// Show some clips together, with the first one active.
fn together(a: &mut Studio, clips: &[(usize, usize)]) -> Result<()> {
    (a.now.track, a.now.clip) = clips[0];
    a.pick_clips(clips.to_vec());
    nothing(a, "together", |a| key(a, "Ctrl+4"))?;
    a.arrange.focus = false;
    see(a);
    ensure!(a.layered(), "{}", a.status);
    Ok(())
}
fn list(a: &Studio) -> Vec<(usize, usize, bool, bool)> {
    let all = a.layer_list().iter();
    all.map(|l| (l.track, l.clip, l.hidden, l.locked)).collect()
}
/// Rows of the notes on the roll by their clip.
fn rows(a: &Studio) -> Vec<(u32, u8, u16)> {
    let all = a.midi.roll.notes().iter();
    all.map(|n| (n.tick, n.key, n.ops.layer)).collect()
}
/// The middle of a cell of the roll.
fn cell(a: &Studio, tick: f64, key: i32) -> (f32, f32) {
    let r = find(a, Action::Roll(Roll::Grid));
    let f = a.midi.roll.frame(roll::Area {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    });
    (f.x(tick), f.y(key) + f.row / 2.)
}
/// Bring a key into view.
fn bring(a: &mut Studio, key: u8) {
    a.midi.roll.show_octave(key);
    see(a);
}
fn up(all: Vec<(f64, u8)>, by: i32) -> Vec<(f64, u8)> {
    let all = all.into_iter();
    all.map(|(at, k)| (at, (i32::from(k) + by) as u8)).collect()
}

#[test]
fn an_edit_over_three_clips_goes_to_each_of_them() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (KEYS, 1), (BASS, 0)])?;
    assert_eq!(rows(&a).len(), 4 + 2 + 3);
    let (keys, bass) = (heard(&a, KEYS), heard(&a, BASS));
    let quiet = bytes(&a.now.session)?;
    key(&mut a, "Ctrl+A")?;
    once(&mut a, "transpose", |a| {
        key(a, "Ctrl+Up")?;
        a.key_up(None)
    })?;
    assert_eq!(heard(&a, KEYS), up(keys.clone(), 1));
    assert_eq!(heard(&a, BASS), up(bass.clone(), 1));
    assert_eq!((spans(&a, KEYS).len(), spans(&a, BASS).len()), (2, 1));
    // The selection is still there, so it goes back the same way.
    assert_eq!(a.midi.roll.count(), 9);
    once(&mut a, "later", |a| {
        key(a, "Ctrl+Right")?;
        a.key_up(None)
    })?;
    let late =
        |all: &[(f64, u8)]| -> Vec<_> { all.iter().map(|n| (n.0 + 0.25, n.1 + 1)).collect() };
    assert_eq!(heard(&a, KEYS), late(&keys));
    // Nothing of a clip is out of sight afterwards.
    assert_eq!(heard(&a, BASS), late(&bass));
    once(&mut a, "quantize", |a| {
        a.midi.roll.grid = 480;
        a.midi.step = Some(480);
        key(a, "Q")
    })?;
    assert_eq!(heard(&a, BASS), up(bass.clone(), 1));
    once(&mut a, "delete", |a| key(a, "Delete"))?;
    assert!(heard(&a, KEYS).is_empty() && heard(&a, BASS).is_empty());
    for _ in 0..4 {
        a.action(Undo)?;
    }
    assert_eq!(bytes(&a.now.session)?, quiet);
    // Louder is for all of them, too, and what is not selected stays.
    see(&mut a);
    key(&mut a, "Esc")?;
    let n = |a: &Studio, at: u32, layer: u16| -> usize {
        let all = a.midi.roll.notes().iter();
        let found = all
            .clone()
            .position(|n| n.tick == at && n.ops.layer == layer);
        found.unwrap()
    };
    let (i, j) = (n(&a, 0, 1), n(&a, 480, 3));
    a.midi.roll.choose(i);
    hold(&mut a, "Shift");
    let bass = a.midi.roll.notes()[j];
    bring(&mut a, bass.key);
    let p = cell(&a, f64::from(bass.tick) + 60., bass.key.into());
    a.press(p.0, p.1)?;
    a.release()?;
    hold(&mut a, "");
    assert_eq!(a.midi.roll.count(), 2);
    let loud = |a: &Studio, i: usize| -> Vec<u8> {
        let all = a.now.session.tracks[i].notes_between((0, 3 * BAR));
        all.iter().map(|n| n.1.note.velocity).collect()
    };
    let was = [loud(&a, KEYS), loud(&a, BASS)];
    once(&mut a, "louder", |a| key(a, "Alt+Up").and(a.key_up(None)))?;
    for (i, was) in [KEYS, BASS].into_iter().zip(was) {
        let now = loud(&a, i);
        assert_eq!(now.iter().zip(&was).filter(|v| v.0 > v.1).count(), 1);
        assert_eq!(now.iter().zip(&was).filter(|v| v.0 < v.1).count(), 0);
    }
    Ok(())
}

#[test]
fn locked_and_hidden_layers_stay_as_they_are() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (KEYS, 1), (BASS, 0)])?;
    let bass = heard(&a, BASS);
    let track = a.now.session.tracks[BASS].clone();
    nothing(&mut a, "lock", |a| {
        click(a, Action::Hand(Mark::Layer(2, Switch::Lock)))
    })?;
    assert_eq!(list(&a)[2], (BASS, 0, false, true));
    // Its notes are only a shadow now.
    assert_eq!(rows(&a).len(), 6);
    let ghosts = a.midi.roll.around.iter().filter(|g| g.track == BASS);
    assert_eq!(ghosts.count(), 3);
    key(&mut a, "Ctrl+A")?;
    once(&mut a, "up", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    assert!(a.now.session.tracks[BASS].lane == track.lane);
    // One that is hidden is not even there.
    nothing(&mut a, "hide", |a| {
        click(a, Action::Hand(Mark::Layer(1, Switch::Eye)))
    })?;
    assert_eq!(rows(&a).len(), 4);
    assert!(
        a.midi.roll.count() == 4,
        "those that stay are still selected"
    );
    once(&mut a, "all of it", |a| key(a, "Delete"))?;
    assert_eq!(heard(&a, KEYS), [(8., 73), (9., 75)]);
    // Undo finds the switches as they are.
    a.action(Undo)?;
    see(&mut a);
    assert_eq!(
        list(&a)[1..],
        [(KEYS, 1, true, false), (BASS, 0, false, true)]
    );
    // The keys do the same for the active layer.
    nothing(&mut a, "keys", |a| keys(a, "Ctrl+6 Ctrl+6 Ctrl+7 Ctrl+7"))?;
    nothing(&mut a, "all others", |a| key(a, "Ctrl+8"))?;
    assert!(list(&a)[1].3 && list(&a)[2].3 && !list(&a)[0].3);
    nothing(&mut a, "free them", |a| key(a, "Ctrl+8"))?;
    assert!(list(&a).iter().all(|l| !l.3));
    // Nothing is drawn in a locked layer.
    nothing(&mut a, "lock own", |a| key(a, "Ctrl+7"))?;
    assert!(key(&mut a, "Insert").is_err() || steps(&a) == 1);
    assert_eq!(heard(&a, BASS), bass);
    Ok(())
}

#[test]
fn linked_clips_change_together_once() -> Result<()> {
    let mut a = stage()?;
    a.arrange_change("test", |s| {
        s.duplicate_clips(&[(BASS, 0)], true).map(|_| ())
    })?;
    together(&mut a, &[(BASS, 0), (BASS, 1)])?;
    let was = heard(&a, BASS);
    assert_eq!(rows(&a).len(), 6);
    key(&mut a, "Ctrl+A")?;
    once(&mut a, "up", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    assert_eq!(heard(&a, BASS), up(was.clone(), 1));
    // A note of one of them alone changes both, and not twice.
    key(&mut a, "Esc")?;
    a.midi.roll.choose(0);
    once(&mut a, "one", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    let mut want = up(was, 1);
    want[0].1 += 1;
    want[3].1 += 1;
    assert_eq!(heard(&a, BASS), want);
    let clips = &a.now.session.tracks[BASS].lane.clips;
    assert!(clips[0].linked_to(&clips[1]));
    Ok(())
}

#[test]
fn a_chosen_note_makes_its_layer_active() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (BASS, 0)])?;
    keys(&mut a, "4 F")?;
    see(&mut a);
    assert_eq!(a.layer_active(), Some(0));
    bring(&mut a, 36);
    let p = cell(&a, 100., 36);
    nothing(&mut a, "choose", |a| {
        a.press(p.0, p.1).and_then(|_| a.release())
    })?;
    assert_eq!((a.layer_active(), a.now.track), (Some(1), BASS));
    assert_eq!(a.midi.roll.count(), 1);
    // The next note is drawn there, and lands in that clip.
    a.midi.roll.cursor = (3 * 480, 41);
    once(&mut a, "draw", |a| key(a, "Enter"))?;
    assert_eq!(heard(&a, BASS).last(), Some(&(3., 41)));
    assert_eq!(heard(&a, KEYS).len(), 6);
    // Unless the active layer is to stay.
    key(&mut a, "Ctrl+9")?;
    bring(&mut a, 60);
    let p = cell(&a, 100., 60);
    a.press(p.0, p.1)?;
    a.release()?;
    assert_eq!(a.layer_active(), Some(1));
    key(&mut a, "Ctrl+9")?;
    // Keys and the list go from one to the next.
    key(&mut a, "Ctrl+5")?;
    assert_eq!(a.layer_active(), Some(0));
    key(&mut a, "Ctrl+Shift+5")?;
    assert_eq!(a.layer_active(), Some(1));
    click(&mut a, Action::Hand(Mark::Layer(0, Switch::Active)))?;
    assert_eq!(a.layer_active(), Some(0));
    // The same key shows one clip again.
    key(&mut a, "Ctrl+4")?;
    see(&mut a);
    assert!(!a.layered() && a.midi.roll.notes().iter().all(|n| n.ops.layer == 0));
    assert_eq!(a.midi.roll.notes().len(), 4);
    Ok(())
}

/// A layer far below the others comes into view with its keys, and one that is
/// in view already leaves the view as it is.
#[test]
fn the_next_layer_shows_its_notes() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (BASS, 0), (KIT, 0)])?;
    let shown = |a: &Studio| {
        let (roll, grid) = (&a.midi.roll, a.roll_grid());
        let f = roll.frame(grid);
        let own = a.layer_active().unwrap() as u16 + 1;
        let all = roll.notes().iter().filter(|n| n.ops.layer == own);
        all.filter(|n| {
            let y = f.y(n.key.into());
            y >= grid.y - 0.5 && y + f.row <= grid.y + grid.h + 0.5
        })
        .count()
    };
    bring(&mut a, 108);
    assert_eq!(shown(&a), 0);
    for _ in 0..3 {
        nothing(&mut a, "next", |a| key(a, "Ctrl+5"))?;
        see(&mut a);
        assert!(shown(&a) > 0, "{:?}", a.layer_active());
    }
    Ok(())
}

#[test]
fn drums_have_lanes_beside_the_keys() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (KIT, 0)])?;
    let deck = a.midi.roll.deck().clone();
    let kick = deck.laid(KIT, 36);
    let snare = deck.laid(KIT, 38);
    assert!(kick >= 128 && snare > kick, "{kick} {snare}");
    let own = |a: &Studio| rows(a).into_iter().filter(|n| n.2 == 2).collect::<Vec<_>>();
    assert_eq!(own(&a), [(0, kick, 2), (480, snare, 2), (960, kick, 2)]);
    // Together with the keys, up is for the keys.
    let (tones, hits) = (heard(&a, KEYS), heard(&a, KIT));
    key(&mut a, "Ctrl+A")?;
    once(&mut a, "both", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    assert_eq!(heard(&a, KIT), hits);
    assert_eq!(heard(&a, KEYS)[..4], up(tones, 1)[..4]);
    // Alone, hits go to the next pad.
    key(&mut a, "Esc")?;
    let i = a.midi.roll.notes().iter().position(|n| n.key == kick);
    a.midi.roll.choose(i.unwrap());
    once(&mut a, "a pad", |a| key(a, "Ctrl+Up").and(a.key_up(None)))?;
    let next = deck.lane(kick + 1).unwrap().key;
    assert_eq!(heard(&a, KIT)[0], (0., next));
    // A note that is drawn on a lane is a hit, whatever clip is active.
    see(&mut a);
    a.midi.roll.cursor = (1440, snare);
    once(&mut a, "a hit", |a| key(a, "Enter"))?;
    assert_eq!(heard(&a, KIT).last(), Some(&(3., 38)));
    assert_eq!(a.now.track, KIT);
    // Drums alone keep their pads as rows, without any keys.
    let lanes = a.midi.roll.deck().lanes.len();
    assert!(lanes > 8, "{lanes}");
    Ok(())
}

#[test]
fn rows_are_in_view_and_fold() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(BASS, 0), (KIT, 0)])?;
    // Drums lie above the highest key, far away from the active bass.
    let seen = |a: &Studio, key: u8| {
        let r = find(a, Action::Roll(Roll::Grid));
        let (_, y) = cell(a, 0., key.into());
        y > r.y && y < r.y + r.h
    };
    assert!(seen(&a, 36) && seen(&a, 40));
    let count = |a: &Studio| a.midi.roll.frame(a.roll_grid()).rows.count();
    // Rows with notes alone bring them together, and what is locked stays.
    a.midi.roll.tools.fold = roll::fold::Fold::Used;
    a.midi.roll.refold();
    see(&mut a);
    let lanes = a.midi.roll.deck().lanes.len() as i32;
    assert_eq!(count(&a), 3 + lanes);
    click(&mut a, Action::Hand(Mark::Layer(0, Switch::Lock)))?;
    see(&mut a);
    assert_eq!(count(&a), 3 + lanes);
    click(&mut a, Action::Hand(Mark::Layer(0, Switch::Eye)))?;
    see(&mut a);
    assert!(count(&a) != 3 + lanes);
    Ok(())
}

#[test]
fn a_clip_is_drawn_out_for_its_notes() -> Result<()> {
    let mut a = stage()?;
    a.arrange_change("test", |s| {
        s.move_clips(&[(BASS, 0)], 2 * BAR as i64, Some, false)
            .map(|_| ())
    })?;
    together(&mut a, &[(BASS, 0), (KEYS, 0)])?;
    let was = heard(&a, BASS);
    // Ahead of its clip, and behind it.
    a.midi.roll.cursor = (1920 + 480, 50);
    once(&mut a, "ahead", |a| key(a, "Enter"))?;
    assert_eq!(heard(&a, BASS)[0], (5., 50));
    assert_eq!(heard(&a, BASS)[1..], was);
    assert_eq!(spans(&a, BASS), [(BAR, 3 * BAR)]);
    a.midi.roll.cursor = (3 * 1920, 50);
    once(&mut a, "behind", |a| key(a, "Enter"))?;
    assert_eq!(spans(&a, BASS), [(BAR, 4 * BAR)]);
    // The clip beside it is in the way, and a loop has no such room.
    a.midi.roll.cursor = (1920, 50);
    click(&mut a, Action::Hand(Mark::Layer(0, Switch::Active)))?;
    let count = steps(&a);
    let before = bytes(&a.now.session)?;
    a.midi.roll.cursor = (5 * 1920, 81);
    let refused = key(&mut a, "Enter");
    ensure!(refused.is_err() || steps(&a) == count + 1);
    if refused.is_err() {
        assert_eq!(bytes(&a.now.session)?, before);
    }
    a.arrange_change("test", |s| s.loop_clips(&[(BASS, 0)], Looping::Shown))?;
    see(&mut a);
    click(&mut a, Action::Hand(Mark::Layer(1, Switch::Active)))?;
    a.midi.roll.cursor = (0, 50);
    let count = steps(&a);
    assert!(key(&mut a, "Enter").is_err(), "{}", a.status);
    assert_eq!(steps(&a), count);
    Ok(())
}

#[test]
fn copies_go_to_their_clips_or_to_the_active_one() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (BASS, 0), (KIT, 0)])?;
    key(&mut a, "Ctrl+A")?;
    key(&mut a, "Ctrl+C")?;
    a.midi.roll.cursor = (1920, 60);
    let (all, bass, kit) = (heard(&a, KEYS), heard(&a, BASS), heard(&a, KIT));
    a.arrange_change("test", |s| s.delete_clips(&[(KEYS, 1)]))?;
    see(&mut a);
    a.midi.roll.cursor = (1920, 60);
    once(&mut a, "paste", |a| key(a, "Ctrl+V"))?;
    let again = |all: &[(f64, u8)]| -> Vec<_> {
        let later = all.iter().map(|n| (n.0 + 4., n.1));
        all.iter().copied().chain(later).collect()
    };
    assert_eq!(heard(&a, KEYS), again(&all[..4]));
    assert_eq!(
        (heard(&a, BASS), heard(&a, KIT)),
        (again(&bass), again(&kit))
    );
    // In the view of one clip, they all go there. Two hits of the kit are at
    // the time and on the key of notes of the bass, and become one with them.
    a.action(Undo)?;
    key(&mut a, "Ctrl+4")?;
    see(&mut a);
    a.midi.roll.cursor = (1920, 60);
    once(&mut a, "in one", |a| key(a, "Ctrl+V"))?;
    assert_eq!(
        heard(&a, KEYS).iter().filter(|n| n.0 >= 4.).count(),
        4 + 3 + 3 - 2
    );
    Ok(())
}

#[test]
fn the_knife_and_the_eraser_go_over_all_layers() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (BASS, 0)])?;
    keys(&mut a, "F 8")?;
    see(&mut a);
    let (p, q) = (cell(&a, 700., 62), cell(&a, 700., 38));
    once(&mut a, "erase", |a| drag(a, p, q))?;
    assert_eq!(heard(&a, KEYS)[..3], [(0., 60), (2., 64), (3., 65)]);
    assert_eq!(heard(&a, BASS), [(0., 36), (2., 40)]);
    key(&mut a, "7")?;
    see(&mut a);
    let (p, q) = (cell(&a, 240., 61), cell(&a, 240., 35));
    once(&mut a, "cut", |a| drag(a, p, q))?;
    assert_eq!(heard(&a, KEYS)[..2], [(0., 60), (0.5, 60)]);
    assert_eq!(heard(&a, BASS)[..2], [(0., 36), (0.5, 36)]);
    Ok(())
}

#[test]
fn layers_fit_every_window() -> Result<()> {
    let mut a = stage()?;
    together(&mut a, &[(KEYS, 0), (BASS, 0), (SOUND, 0), (KIT, 0)])?;
    assert_eq!(a.layer_sounds(), [(SOUND, 0)]);
    for size in SIZES {
        look(&mut a, size);
        let grid = find(&a, Action::Roll(Roll::Grid));
        assert!(grid.h >= 20., "{size:?}");
        for i in 0..3 {
            for s in [Switch::Active, Switch::Eye] {
                let found = a
                    .hits
                    .iter()
                    .find(|h| h.action == Action::Hand(Mark::Layer(i, s)));
                if let Some(h) = found {
                    assert!(h.x + h.w <= size.0 as f32 && h.w >= 14. && h.h >= 14.);
                }
            }
        }
    }
    see(&mut a);
    let tall = find(&a, Action::Roll(Roll::Grid)).h;
    nothing(&mut a, "no sound", |a| key(a, "Ctrl+0"))?;
    assert!(find(&a, Action::Roll(Roll::Grid)).h > tall);
    Ok(())
}

#[test]
fn notes_of_many_layers_leave_curves_as_they_are() -> Result<()> {
    use crate::audio::automation::{self as auto, Curve as Line, Owner, Param, Point, Shape};
    let mut a = stage()?;
    let clips = [(KEYS, 0), (BASS, 0), (KIT, 0)];
    let s = &mut a.now.session;
    // Curves go along with clips here, and still not with notes.
    s.strands.follow = true;
    let line = |at, v| Point::new(at, v, Shape::Linear);
    for (n, &(i, j)) in clips.iter().enumerate() {
        s.tracks[i].lane.clips[j].curves = vec![Line {
            param: Param::Gain,
            label: "Gain".into(),
            points: vec![line(0, 0.2 + 0.1 * n as f32), line(BAR / 2, 0.5)],
        }];
        let all = vec![line(0, 0.3), line(BAR, 0.7)];
        auto::store(s, Owner::Track(i), &Param::Pan, all)?;
    }
    a.rebuild()?;
    a.now.session.check_whole()?;
    together(&mut a, &clips)?;
    let curves = |a: &Studio| {
        let s = &a.now.session;
        // Counted from where the clip begins, as its notes may be laid anew.
        let own = clips.map(|(i, j)| {
            let c = &s.tracks[i].lane.clips[j];
            let at = |p: &Point| p.at as i64 - c.offset as i64;
            let points = c.curves.iter().flat_map(|l| &l.points);
            let points = points.map(|p| (at(p), p.value, p.shape));
            (c.start, points.collect::<Vec<_>>())
        });
        let all = clips.map(|(i, _)| auto::points(s, Owner::Track(i), &Param::Pan));
        (own, all)
    };
    let was = curves(&a);
    let notes = rows(&a);
    for (what, k) in [("later", "Ctrl+Right"), ("up", "Ctrl+Up"), ("copies", "Ctrl+D")] {
        once(&mut a, what, |a| {
            key(a, "Ctrl+A")?;
            key(a, k)?;
            a.key_up(None)
        })?;
        assert_eq!(curves(&a), was, "{what}");
        assert_ne!(rows(&a), notes, "{what}");
        a.action(Undo)?;
    }
    once(&mut a, "delete", |a| {
        key(a, "Ctrl+A")?;
        key(a, "Delete")
    })?;
    assert_eq!(curves(&a), was);
    a.action(Undo)?;
    // The automation page has the curves of the active layer.
    a.envelope.clip = true;
    let first = a.curve_owner();
    assert_eq!(first, Owner::Clip(a.now.track, a.now.clip));
    a.layers_step(1)?;
    see(&mut a);
    assert_ne!(a.curve_owner(), first);
    assert_eq!(a.curve_owner(), Owner::Clip(a.now.track, a.now.clip));
    Ok(())
}
