// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips with notes of their own on tracks that have everything else as well:
//! containers, receivers, the crossfader, the cue, parts that are deactivated,
//! and curves that reach into all of it.
use super::{
    super::graph_tests::union::{export_and_return, heard_live, quiet},
    readers::{alone, clips, near, plain},
    *,
};
use crate::audio::{
    automation::{self as auto, Owner, Param, Point as At, Shape},
    bounce::{Point as Tap, Spot},
    routing::{self, Side},
    sound::{Kind as Sound, Module},
};
use session::{
    bounce::{Order, Source, Tail, What},
    launcher::Cue,
    notefx::{self, Kind as Note_},
    rig::Kind as Rig,
};

/// Clips of one instrument in every kind of container.
fn held(s: &mut Session, track: usize, kind: Rig) -> Result<()> {
    let t = &mut s.tracks[track];
    t.enclose(kind)?;
    let r = t.lane.rig.as_mut().context("no container")?;
    // Every one of its chains plays the same.
    if let Some(first) = r.cells.first().map(|c| c.lane.clone()) {
        r.cells.iter_mut().for_each(|c| c.lane = first.clone());
    }
    Ok(())
}
/// Every curve that a track can have, one for each of the first settings that
/// the dice find.
fn bend(s: &mut Session, d: &mut Dice, track: usize) -> Result<()> {
    let owner = Owner::Track(track);
    let all = auto::list(s, owner);
    let deep: Vec<Param> = (all.iter())
        .filter(|p| matches!(p, Param::Within { .. } | Param::Rig(_) | Param::Edge { .. }))
        .cloned()
        .collect();
    for list in [&all, &deep] {
        for _ in 0..3.min(list.len()) {
            let p = list[d.of(list.len() as u64) as usize].clone();
            if p == Param::Tempo || auto::fixed(s, owner, &p).is_some() {
                continue;
            }
            let some = |d: &mut Dice| d.of(100) as f32 / 100.;
            let shapes = [Shape::Hold, Shape::Linear, Shape::smooth(0.5)];
            let line: Vec<At> = (0..4)
                .map(|k| At::new(k * FULL * 3 / 4, some(d), shapes[d.of(3) as usize]))
                .collect();
            auto::store(s, owner, &p, line)?;
            s.with_shelf(owner, |f| f.open(&p));
        }
    }
    Ok(())
}
/// A song of clips, on tracks that have what the clips never knew.
pub(crate) fn joined(seed: u64) -> Result<Session> {
    let d = &mut Dice::new(seed * 31 + 5);
    let mut s = made(seed, 30, &mut [0; EDITS as usize])?;
    let count = s.tracks.len();
    let kinds = [Rig::Chain, Rig::Layers, Rig::Selector, Rig::Corners];
    for i in 1..count {
        if d.of(3) > 0 {
            held(&mut s, i, kinds[d.of(4) as usize])?;
        }
        let l = &mut s.tracks[i].lane;
        l.sound.insert(None, Module::new(Sound::DelayPlus))?;
        l.sound.insert(None, Module::new(Sound::Gain))?;
        l.sound.enabled = true;
        l.sound.modules[0].off = d.of(3) == 0;
        l.routing.side = [None, Some(Side::A), Some(Side::B)][d.of(3) as usize];
    }
    // The last one also plays what the first one has.
    let routing::Key::Track(id) = routing::track_key(&mut s, 0)? else {
        bail!("no identity")
    };
    let mut ear = notefx::Device::new(Note_::Receiver);
    (ear.values[0], ear.values[1]) = (id as i16, d.of(2) as i16);
    let q = s.tracks[count - 1].lane.sequence.as_mut();
    q.context("no notes")?.fx.0.push(ear);
    s.tracks[0].lane.routing.cue = true;
    auto::store(
        &mut s,
        Owner::Bus(0),
        &Param::Crossfade,
        vec![At::new(0, 0.2, Shape::smooth(0.5)), At::new(FULL * 4, 0.9, Shape::Hold)],
    )?;
    for i in 0..count {
        for c in s.tracks[i].lane.all_clips_mut() {
            c.off = d.of(6) == 0;
        }
        bend(&mut s, d, i)?;
    }
    if seed.is_multiple_of(2) {
        winding(&mut s)?;
    }
    s.tidy_phrases()?;
    s.check_whole()?;
    Ok(s)
}

#[test]
fn clips_on_tracks_with_everything_are_the_same_on_any_number_of_threads() -> Result<()> {
    let mut heard = 0;
    for seed in 101..=if SLOW { 102 } else { 116 } {
        let s = joined(seed)?;
        heard += usize::from(assert_same(&s, seed, if SLOW { 9_000 } else { 60_000 }, 1)?);
    }
    assert!(heard > 0);
    Ok(())
}
#[test]
fn clips_on_tracks_with_everything_play_as_they_are_exported() -> Result<()> {
    for seed in 121..=if SLOW { 121 } else { 128 } {
        let s = export_and_return(&joined(seed)?, seed as usize)?;
        if !SLOW {
            heard_live(&s, seed as usize)?;
        }
    }
    Ok(())
}
#[test]
fn clips_on_tracks_with_everything_take_nothing_from_the_heap() -> Result<()> {
    for seed in 131..=if SLOW { 131 } else { 136 } {
        quiet(&joined(seed)?, seed as usize)?;
    }
    Ok(())
}

/// A clip that is deactivated leaves its place to the one below, as a muted one
/// does, in the arrangement and in the launcher, linked or not.
#[test]
fn deactivated_clips_are_silent_wherever_they_are() -> Result<()> {
    for seed in 141..=if SLOW { 142 } else { 156 } {
        let mut off = made(seed, 30, &mut [0; EDITS as usize])?;
        let d = &mut Dice::new(seed);
        let mut mute = off.clone();
        let links = |s: &Session| -> Vec<u32> {
            let all = s.tracks.iter().flat_map(|t| t.lane.all_clips());
            all.map(|c| c.link()).collect()
        };
        let was = links(&off);
        for (a, b) in off.tracks.iter_mut().zip(&mut mute.tracks) {
            for (a, b) in a.lane.all_clips_mut().zip(b.lane.all_clips_mut()) {
                if d.of(3) == 0 {
                    (a.off, b.silent) = (true, true);
                }
            }
        }
        for (a, b) in off.tracks.iter().zip(&mute.tracks) {
            assert_eq!(told(a), told(b), "seed {seed}");
            assert_eq!(told(&a.awake()), told(b), "seed {seed}");
        }
        // Their curves are in no print either.
        for i in 0..off.tracks.len() {
            let all = |s: &Session| auto::gathered(s, i, (0, 8 * FULL), 0);
            assert!(all(&off) == all(&mute), "seed {seed}");
        }
        assert!(tests::render(&off)? == tests::render(&mute)?, "seed {seed}");
        off.tidy_phrases()?;
        assert_eq!(links(&off), was, "seed {seed}");
        // Reactivated, everything is there again.
        let all = off.tracks.iter_mut().flat_map(|t| t.lane.all_clips_mut());
        all.for_each(|c| c.off = false);
        let whole = made(seed, 30, &mut [0; EDITS as usize])?;
        assert!(tests::render(&off)? == tests::render(&whole)?, "seed {seed}");
    }
    Ok(())
}

/// Whoever goes by the notes of a track hears its clips as it would hear the
/// same music written out.
#[test]
fn receivers_and_containers_hear_the_rounds_of_clips() -> Result<()> {
    let written = |live: bool| -> Result<[Session; 2]> { Ok([clips(live)?, plain(live)?]) };
    for kind in Rig::ALL {
        if matches!(kind, Rig::Replacer | Rig::Pads) {
            continue;
        }
        let mut both = written(true)?;
        for s in &mut both {
            held(s, 0, kind)?;
            s.check_whole()?;
        }
        let what = format!("{kind:?}");
        near(&tests::render(&both[0])?, &tests::render(&both[1])?, 2e-2, &what);
    }
    // A layer of note effects around another one.
    let mut both = written(true)?;
    for s in &mut both {
        let mut outer = notefx::Device::new(Note_::Gate);
        outer.chains = vec![notefx::Chain(vec![notefx::Device::new(Note_::Chord)])];
        let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
        q.fx.0.push(outer);
        s.check_whole()?;
    }
    near(&tests::render(&both[0])?, &tests::render(&both[1])?, 2e-2, "note effects");
    // Another track that follows this one, as it plays and as it is written.
    for way in [0, 1] {
        let mut both = written(true)?;
        for s in &mut both {
            let routing::Key::Track(id) = routing::track_key(s, 0)? else {
                bail!("no identity")
            };
            let mut t = plain(true)?.tracks.remove(0);
            let q = t.lane.sequence.as_mut().context("no notes")?;
            q.notes.clear();
            let mut ear = notefx::Device::new(Note_::Receiver);
            (ear.values[0], ear.values[1]) = (id as i16, way);
            q.fx = notefx::Chain(vec![ear]);
            s.tracks[0].lane.mute = true;
            s.tracks.push(t);
            s.check_whole()?;
        }
        near(&tests::render(&both[0])?, &tests::render(&both[1])?, 2e-2, "a receiver");
    }
    Ok(())
}

fn printed(s: &Session, o: &Order, inside: bool) -> Result<Session> {
    let dir = tempfile::tempdir()?;
    let takes = s.print(o, inside, dir.path(), &mastering::Progress::default())?;
    let mut new = s.clone();
    match inside {
        true => new.in_place(&takes)?,
        false => {
            new.onto_tracks(&takes, Source::Mute)?;
        }
    }
    // As the program does it after an edit.
    new.conform()?;
    new.check_whole()?;
    new.tidy_phrases()?;
    new.check_whole()?;
    Ok(new)
}
fn order(what: What, point: Tap, tail: Tail) -> Order {
    Order {
        what,
        point,
        tail,
        returns: false,
    }
}
/// A bounce of a track with notes takes each clip as it is heard: with all its
/// rounds, what rings on behind it, and its own curves.
#[test]
fn a_track_of_clips_is_bounced_clip_by_clip() -> Result<()> {
    let mut s = clips(true)?;
    let l = &mut s.tracks[0].lane;
    l.sound.insert(None, Module::new(Sound::Gain))?;
    l.sound.enabled = true;
    l.sequence.as_mut().context("no notes")?.fx = Default::default();
    let gain = Param::Module {
        module: l.sound.modules[0].id,
        kind: Sound::Gain,
        param: 0,
    };
    // The clip that repeats has a curve of one round and a comment.
    let line = vec![
        At::new(0, 0.2, Shape::Linear),
        At::new(BEAT * 2, 0.8, Shape::Hold),
    ];
    auto::store(&mut s, Owner::Clip(0, 0), &gain, line)?;
    let l = &mut s.tracks[0].lane;
    assert_eq!(l.clips[0].start, 0);
    l.clips[0].comment = "Louder".into();
    l.clips[0].set_cue(|q| q.name = "Verse".into());
    // A slot goes on into another one.
    s.slot_clip((0, 0), 0, 1)?;
    let mut c = s.tracks[0].lane.slot(1).context("no slot")?.clone();
    c.set_cue(|q: &mut Cue| {
        q.next = Some(After::Next);
        q.plays = 2;
    });
    s.put_slot(0, 1, Some(c))?;
    s.tidy_phrases()?;
    s.check_whole()?;
    let was = tests::render(&s)?;
    let whole = || What::Spots(vec![Spot::Track(0)], None);
    let heard = |s: &Session| s.tracks[0].lane.clips.iter().filter(|c| c.heard()).count();
    let parts = s.tracks[0].lane.clips.iter().filter(|c| c.heard());
    let count = parts.clone().count();
    assert!(count > 2, "{count}");
    for point in [Tap::Raw, Tap::Devices, Tap::Strip] {
        let new = printed(&s, &order(whole(), point, Tail::Silent), true)?;
        let t = &new.tracks[0];
        assert!(!t.takes_notes() && !t.lane.phrased());
        assert!(t.lane.all_clips().all(|c| c.notes.is_none()));
        near(&tests::render(&new)?, &was, 1e-5, &format!("{point:?}"));
        let first = &t.lane.clips[0];
        assert_eq!((&*first.comment, &*first.cue().name), ("Louder", "Verse"));
        // Ahead of the devices the curve is still needed, and written out.
        assert_eq!(!first.curves.is_empty(), point == Tap::Raw, "{point:?}");
        let slot = t.lane.slot(1).context("no slot")?;
        assert_eq!((slot.cue().next, slot.cue().plays), (Some(After::Next), 2));
        let own = s.tracks[0].lane.slot(1).context("no slot")?;
        assert_eq!(slot.loop_range().1 - slot.loop_range().0, own.loop_range().1 - own.loop_range().0);
        assert!(slot.cue().looped && heard(&new) >= 2);

        let new = printed(&s, &order(whole(), point, Tail::Silent), false)?;
        assert!(new.tracks[0].takes_notes() && new.tracks[0].lane.mute);
        // What is printed ahead of the devices has none on a new track.
        let mut bare = s.clone();
        bare.tracks[0].lane.sound.enabled &= point != Tap::Raw;
        let want = tests::render(&bare)?;
        near(&tests::render(&new)?, &want, 1e-5, &format!("{point:?} beside"));
        // One clip by itself leaves the notes of all others where they are.
        let one = order(What::Clips(vec![(0, 0)]), point, Tail::None);
        let new = printed(&s, &one, false)?;
        assert_eq!(heard(&new), heard(&s) - 1);
        assert!(new.tracks[0].lane.phrased() && !new.tracks[1].takes_notes());
    }
    Ok(())
}
/// What is muted or deactivated is not printed. It stays on the track as audio,
/// and is right when somebody wants to hear it again.
#[test]
fn silent_clips_are_still_right_after_a_bounce_in_place() -> Result<()> {
    for off in [false, true] {
        let mut s = clips(false)?;
        s.tracks[0].lane.clips.retain(|c| c.heard());
        // Notes of the last clip ring on.
        let all = s.tracks[0].lane.clips.iter().enumerate();
        let last = all.max_by_key(|c| c.1.end()).map_or(0, |c| c.0);
        assert!(last > 0);
        s.each_clip(&[(0, last)], |c| {
            if let Some(v) = &mut c.notes {
                v.ring = true;
            }
        })?;
        s.each_clip(&[(0, 0)], |c| {
            (c.silent, c.off) = (!off, off);
            c.comment = "Later".into();
        })?;
        s.tidy_phrases()?;
        let whole = What::Spots(vec![Spot::Track(0)], None);
        for tail in [Tail::None, Tail::Silent] {
            let mut new = printed(&s, &order(whole.clone(), Tap::Raw, tail), true)?;
            near(&tests::render(&new)?, &tests::render(&s)?, 1e-5, "as it was");
            let l = &mut new.tracks[0].lane;
            let quiet: Vec<_> = l.clips.iter().filter(|c| !c.heard()).cloned().collect();
            assert_eq!(quiet.len(), 3, "every round is there");
            let notes = quiet.iter().filter(|c| !c.comment.is_empty());
            assert_eq!(notes.count(), 1);
            // Alone, it is what its notes were.
            assert!(quiet.iter().all(|c| c.off == off && c.silent != off));
            l.clips = quiet;
            l.clips.iter_mut().for_each(|c| (c.silent, c.off) = (false, false));
            let mut old = s.clone();
            let first = old.tracks[0].lane.clips[0].clone();
            old.tracks[0].lane.clips = vec![Clip { silent: false, off: false, ..first }];
            let (a, b) = (tests::render(&new)?, tests::render(&old)?);
            near(&a, &b, 1e-4, "heard again");
        }
    }
    Ok(())
}
/// A song for the launcher: the same clip repeats in a slot as it does in the
/// arrangement, through a container and across the crossfader.
#[test]
fn launched_rounds_are_those_of_the_arrangement_in_a_container() -> Result<()> {
    let mut s = alone(clips(true)?.tracks.remove(0));
    held(&mut s, 0, Rig::Layers)?;
    s.tracks[0].lane.routing.side = Some(Side::B);
    auto::write(&mut s, Owner::Bus(0), &Param::Crossfade, 0.75)?;
    let first = s.tracks[0].lane.clips[0].clone();
    s.tracks[0].lane.clips = vec![first.clone()];
    s.slot_clip((0, 0), 0, 0)?;
    s.tidy_phrases()?;
    s.check_whole()?;
    let slot = s.tracks[0].lane.slot(0).context("no slot")?;
    assert!(slot.cue().looped);
    let mut back = s.clone();
    back.tracks[0].lane.clips = vec![Clip::blank()];
    back.arrange_scene(0, 0)?;
    back.tidy_phrases()?;
    let (a, b) = (tests::render(&s)?, tests::render(&back)?);
    let one = (FULL * 2) as usize;
    assert!(a.iter().any(|x| x.abs() > 1e-2));
    let apart = a[..one].iter().zip(&b[..one]).position(|(a, b)| a != b);
    assert_eq!(apart, None);
    assert!(assert_same(&s, 7, if SLOW { 9_000 } else { 60_000 }, 1)?);
    Ok(())
}

/// Notes that only sound in some rounds count the rounds of their clip, as it
/// lies in the arrangement, in a slot and in what is printed of it.
#[test]
fn conditions_of_notes_count_the_rounds_of_a_clip() -> Result<()> {
    let rounds = 6;
    let mut s = alone(clips(true)?.tracks.remove(0));
    s.tracks[0].lane.clips.truncate(1);
    s.loop_out(&[(0, 0)], FULL as i64 * 3)?;
    assert_eq!(s.tracks[0].lane.clips[0].len, FULL * rounds);
    s.edit_notes_of(&[(0, 0)], |q, _| {
        for n in &mut q.notes {
            match n.tick / PPQ {
                0 => (n.ops.cycles, n.ops.mask) = (2, 0b10),
                1 => (n.ops.cycles, n.ops.mask) = (3, 0b001),
                _ => {}
            }
        }
        Ok(())
    })?;
    s.tidy_phrases()?;
    s.check_whole()?;
    // The same by hand, each round with the notes that it has.
    let mut own = plain(true)?;
    let q = own.tracks[0].lane.sequence.as_mut().context("no notes")?;
    q.notes = (0..rounds as u32 * 4)
        .filter(|k| match k % 4 {
            0 => k / 4 % 2 == 1,
            1 => k / 4 % 3 == 0,
            _ => true,
        })
        .map(|k| note(k * PPQ, 48 + k as u8 % 4, 200))
        .collect();
    let frames = (FULL * rounds) as usize * 2;
    let cut = |s: &Session| -> Result<Vec<f32>> {
        let mut all = tests::render(s)?;
        all.truncate(frames);
        Ok(all)
    };
    let (a, b) = (cut(&s)?, cut(&own)?);
    near(&a, &b, 2e-2, "in the arrangement");
    let whole = What::Spots(vec![Spot::Track(0)], None);
    let new = printed(&s, &order(whole, Tap::Raw, Tail::Silent), true)?;
    near(&cut(&new)?, &a, 1e-5, "printed");
    s.slot_clip((0, 0), 0, 0)?;
    s.tracks[0].lane.clips = vec![Clip::blank()];
    s.arrange_scene(0, 0)?;
    let long = s.tracks[0].lane.clips.iter().map(Clip::end).max().unwrap_or(0);
    assert!(long >= FULL);
    let c = cut(&s)?;
    near(&c[..a.len().min(c.len())], &a[..a.len().min(c.len())], 2e-2, "from a slot");
    assert!(assert_same(&s, 5, if SLOW { 9_000 } else { 60_000 }, 1)?);
    Ok(())
}
