// SPDX-License-Identifier: GPL-3.0-or-later
//! One clip becomes audio where it is, and nobody else notices.
use super::*;

const BEAT: u64 = 24_000;

/// Three clips of the same bar, the middle one over the end of the first, with
/// clips of audio among them, and devices behind it all.
fn three() -> Result<Session> {
    let mut s = song()?;
    let mut t = keys("Keys")?;
    t.adopt()?;
    let c = t.lane.clips[0].clone();
    t.lane.clips = [0, BEAT * 3, BEAT * 8]
        .map(|start| Clip {
            start,
            ..c.clone()
        })
        .to_vec();
    let mut a = tone("Tone", 0.05)?;
    a.lane.clips = vec![clip(5_000, 200, 30_000), clip(BEAT * 6, 0, 50_000)];
    t.join_kinds(a, 120.into())?;
    t.lane.sound.insert(None, Module::new(Kind::DelayPlus))?;
    t.lane.sound.enabled = true;
    t.lane.routing.dynamics.threshold_db = -30.;
    t.lane.routing.dynamics.key = crate::audio::routing::Key::Track(1);
    (t.lane.volume, t.lane.pan) = (0.6, 0.25);
    s.tracks[1] = t;
    Ok(s)
}
fn notes(t: &Track) -> Vec<usize> {
    let clips = t.lane.clips.iter().enumerate();
    clips.filter(|c| t.lane.keys(c.1)).map(|c| c.0).collect()
}
fn put(s: &Session, o: &Order, keep: bool) -> Result<(Session, Vec<(usize, Place)>)> {
    let mut new = s.clone();
    let made = new.take_place(&print(s, o, true)?, keep)?;
    new.check_whole()?;
    // It is stored like any other project.
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("alone.tcs");
    new.save(&path, false)?;
    assert_eq!(Session::open(&path)?.tracks[1].lane, new.tracks[1].lane);
    Ok((new, made))
}

#[test]
fn a_clip_of_notes_becomes_audio_among_the_others() -> Result<()> {
    let s = three()?;
    let was = render(&s)?;
    let one = notes(&s.tracks[1])[1];
    for (point, tail) in [
        (Point::Raw, Tail::Silent),
        (Point::Devices, Tail::Silent),
    ] {
        for keep in [false, true] {
            let what = format!("{point:?}, {keep}");
            let o = order(What::Clips(vec![(1, one)]), point, tail);
            let (new, made) = put(&s, &o, keep)?;
            near(&render(&new)?, &was, 1e-5, &what);
            let (old, l) = (&s.tracks[1].lane, &new.tracks[1].lane);
            let [(1, Place::Clip(at))] = made[..] else {
                panic!("{what}: {made:?}")
            };
            let c = &l.clips[at];
            assert!(c.audio && c.past == (point == Point::Devices), "{what}");
            assert_eq!(c.start, old.clips[one].start, "{what}");
            // Nothing else has changed, and neither has what plays the rest.
            assert_eq!((&l.sound, &l.sequence.is_some()), (&old.sound, &true));
            let rest = |l: &Lane, own: &[usize]| -> Vec<(u64, u64, bool)> {
                let all = l.clips.iter().enumerate().filter(|c| !own.contains(&c.0));
                all.map(|c| (c.1.start, c.1.offset, c.1.audio)).collect()
            };
            let mut own = vec![at];
            if keep {
                own.push(at + 1);
                let notes = &l.clips[at + 1];
                assert!(notes.off && l.keys(notes), "{what}");
                assert_eq!(notes.start, old.clips[one].start, "{what}");
            }
            assert_eq!(rest(l, &own), rest(old, &[one]), "{what}");
            // Switched on again in its place, the notes sound as they did.
            if keep {
                let mut back = new.clone();
                back.tracks[1].lane.clips[at].off = true;
                back.tracks[1].lane.clips[at + 1].off = false;
                near(&render(&back)?, &was, 1e-5, &what);
            }
        }
    }
    Ok(())
}
/// What the first of two clips has left below the second one is not heard, and
/// is not heard once the second one is audio.
#[test]
fn what_a_clip_covered_stays_covered() -> Result<()> {
    let s = three()?;
    let was = render(&s)?;
    let all = notes(&s.tracks[1]);
    for own in [vec![all[0]], vec![all[1]], vec![all[0], all[1]], all.clone()] {
        let picks = own.iter().map(|j| (1, *j)).collect();
        let o = order(What::Clips(picks), Point::Raw, Tail::Silent);
        let (new, _) = put(&s, &o, false)?;
        near(&render(&new)?, &was, 1e-5, &format!("{own:?}"));
        assert_eq!(notes(&new.tracks[1]).len(), 3 - own.len());
    }
    Ok(())
}
#[test]
fn clips_of_audio_are_bounced_the_same_way() -> Result<()> {
    let s = three()?;
    let was = render(&s)?;
    let t = &s.tracks[1];
    let one = (0..t.lane.clips.len()).find(|j| t.sound_at(*j)).unwrap();
    for point in [Point::Raw, Point::Devices] {
        let o = order(What::Clips(vec![(1, one)]), point, Tail::Silent);
        let (mut new, made) = put(&s, &o, false)?;
        near(&render(&new)?, &was, 1e-5, &format!("{point:?}"));
        // Once more from there. It has been through the devices by then.
        let [(1, Place::Clip(at))] = made[..] else {
            panic!("{made:?}")
        };
        let again = order(What::Clips(vec![(1, at)]), Point::Raw, Tail::Silent);
        let made = new.clone().take_place(&print(&new, &again, true)?, false)?;
        new = put(&new, &again, false)?.0;
        near(&render(&new)?, &was, 1e-5, &format!("{point:?} again"));
        let (1, Place::Clip(at)) = made[0] else { panic!("{made:?}") };
        assert_eq!(new.tracks[1].lane.clips[at].past, point == Point::Devices);
    }
    Ok(())
}
#[test]
fn clips_of_both_kinds_go_together_and_stay_apart() -> Result<()> {
    let s = three()?;
    let was = render(&s)?;
    let all: Vec<_> = (0..s.tracks[1].lane.clips.len()).map(|j| (1, j)).collect();
    let o = order(What::Clips(all.clone()), Point::Devices, Tail::Silent);
    let (new, _) = put(&s, &o, false)?;
    near(&render(&new)?, &was, 2e-5, "all of them");
    assert!(new.tracks[1].lane.clips.iter().all(|c| c.audio && c.past));
    Ok(())
}
#[test]
fn notes_of_a_slot_stay_in_the_next_free_one() -> Result<()> {
    let mut s = three()?;
    let j = notes(&s.tracks[1])[2];
    let mut c = s.tracks[1].lane.clips[j].clone();
    c.set_cue(|q| (q.name, q.looped) = ("Riff".into(), true));
    let from = s.tracks[1].clone();
    s.paste_slot(&from, &c, 1, 0)?;
    s.paste_slot(&from, &c, 1, 1)?;
    let was = render(&s)?;
    let count = s.scene_count();
    // The clips of the arrangement stood for slots until then.
    for slot in 2..count {
        s.put_slot(1, slot, None)?;
    }
    for point in [Point::Raw, Point::Devices] {
        let o = order(What::Slots(vec![(1, 0)]), point, Tail::None);
        let (new, made) = put(&s, &o, true)?;
        assert_eq!(made, [(1, Place::Slot(0))]);
        let l = &new.tracks[1].lane;
        let (c, old) = (l.slot(0).unwrap(), l.slot(2).unwrap());
        assert!(c.audio && c.past == (point == Point::Devices) && c.heard());
        assert_eq!((&*c.cue().name, c.cue().looped), ("Riff", true));
        assert!(old.off && l.keys(old));
        near(&render(&new)?, &was, 1e-5, "the arrangement");
        let (new, _) = put(&s, &o, false)?;
        assert!(new.tracks[1].lane.slot(2).is_none());
    }
    // Without a free one a scene is added.
    for slot in 2..count {
        s.paste_slot(&from, &c, 1, slot)?;
    }
    let o = order(What::Slots(vec![(1, 0)]), Point::Raw, Tail::None);
    let (new, _) = put(&s, &o, true)?;
    assert_eq!(new.scene_count(), count + 1);
    assert!(new.tracks[1].lane.slot(count).unwrap().off);
    Ok(())
}
/// The track as a whole: both kinds become one.
#[test]
fn a_whole_track_with_both_kinds_is_bounced() -> Result<()> {
    let s = three()?;
    let was = render(&s)?;
    for point in Point::ALL {
        let what = format!("{point:?}");
        let o = order(What::Spots(vec![Spot::Track(1)], None), point, Tail::Silent);
        let new = inside(&s, &o)?;
        near(&render(&new)?, &was, 2e-5, &what);
        let t = &new.tracks[1];
        assert!(!t.takes_notes() && t.tape.is_none(), "{what}");
        // Ahead of the devices a track beside it goes on without them.
        if point != Point::Raw {
            near(&render(&beside(&s, &o)?)?, &was, 2e-5, &format!("{what} beside"));
        }
    }
    // One that skips the devices already does not go through them again.
    let j = notes(&s.tracks[1])[1];
    let o = order(What::Clips(vec![(1, j)]), Point::Devices, Tail::Silent);
    let (s, _) = put(&s, &o, false)?;
    for point in Point::ALL {
        let o = order(What::Spots(vec![Spot::Track(1)], None), point, Tail::Silent);
        near(&render(&inside(&s, &o)?)?, &was, 2e-5, &format!("{point:?} with one past"));
    }
    Ok(())
}
/// Only what is needed for a clip has to be there.
#[test]
fn a_clip_is_bounced_only_if_it_is_heard() -> Result<()> {
    let mut s = three()?;
    let t = &s.tracks[1];
    let sound = (0..t.lane.clips.len()).find(|j| t.sound_at(*j)).unwrap();
    let keys = notes(t)[0];
    s.tracks[1].lane.rest.instrument = true;
    let raw = |j| order(What::Clips(vec![(1, j)]), Point::Raw, Tail::None);
    assert!(print(&s, &raw(keys), true).is_err());
    put(&s, &raw(sound), false)?;
    s.tracks[1].lane.rest.instrument = false;
    s.tracks[1].lane.clips[keys].off = true;
    assert!(print(&s, &raw(keys), true).is_err());
    Ok(())
}
