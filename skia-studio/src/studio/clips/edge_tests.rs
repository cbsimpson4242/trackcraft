// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips that are stretched by an edge, beside the same on the Clip page.
use super::super::super::{
    commands,
    shell_tests::*,
    tools::tests::{bytes, heard, once, settle, song, spans, studio, BAR, BASS, BEAT, HITS, KEYS, SOUND},
};
use super::*;
use crate::audio::automation::{points, store, Curve, Dice, Owner, Param, Point, Shape};
use crate::studio::keymap::Chord;
use sdl2::keyboard::{Keycode, Mod};
use session::stretch::Mode;

/// Drag an edge of a clip from one frame to another.
fn pull(a: &mut Studio, held: &str, track: usize, (from, to): (u64, u64)) -> Result<()> {
    see(a);
    let clip = a.now.session.tracks[track].lane.clips.iter().position(|c| c.start == from || c.end() == from);
    let clip = clip.context("no edge there")?;
    let c = &a.now.session.tracks[track].lane.clips[clip];
    let left = c.start == from;
    let edge = if left { Left(track, clip) } else { Right(track, clip) };
    let (x, y) = middle(find(a, edge));
    let by = at(a, to, track).0 - at(a, from, track).0;
    hold(a, held);
    a.press(x, y)?;
    for part in [0.3, 0.7, 1.] {
        a.motion(x + by * part, y);
        a.tick()?;
    }
    a.release()?;
    settle(a);
    Ok(())
}
/// The same with Shift from the middle of the way on.
fn late(a: &mut Studio, track: usize, (from, to): (u64, u64)) -> Result<()> {
    see(a);
    let (x, y) = middle(find(a, Right(track, 0)));
    let by = at(a, to, track).0 - at(a, from, track).0;
    hold(a, "Alt");
    a.press(x, y)?;
    a.motion(x + by / 2., y);
    hold(a, "Alt Shift");
    a.motion(x + by, y);
    a.release()?;
    settle(a);
    Ok(())
}
fn alone(track: usize) -> Result<Studio> {
    let mut a = studio()?;
    a.pick_clips(vec![(track, 0)]);
    (a.now.track, a.now.clip) = (track, 0);
    Ok(a)
}

#[test]
fn an_edge_does_what_the_clip_page_does_in_every_mode() -> Result<()> {
    for mode in Mode::ALL {
        for (to, len) in [(3 * BAR, 3 * BAR), (BAR + 2 * BEAT, BAR + 2 * BEAT)] {
            let mut a = alone(SOUND)?;
            a.stretch_mode(mode)?;
            settle(&mut a);
            let mut b = alone(SOUND)?;
            b.stretch_mode(mode)?;
            settle(&mut b);
            once(&mut a, "an edge", |a| pull(a, "Alt", SOUND, (2 * BAR, to)))?;
            b.wave_warp(Edit::Length(len), "Stretching", "Page")?;
            settle(&mut b);
            let clip = |a: &Studio| a.now.session.tracks[SOUND].lane.clips[0].clone();
            assert_eq!(clip(&a).len, len, "{mode:?}");
            assert_eq!(clip(&a), clip(&b), "{mode:?}");
            assert_eq!(clip(&a).elastic.as_ref().map(|w| w.style().mode), Some(mode));
            assert!(render(&a.now.session)? == render(&b.now.session)?, "{mode:?}");
        }
    }
    Ok(())
}

#[test]
fn notes_and_their_curves_go_along_as_with_half_and_double_speed() -> Result<()> {
    for (to, fast) in [(2 * BAR, false), (2 * BEAT, true)] {
        let made = || -> Result<Studio> {
            let mut a = alone(BASS)?;
            let c = &mut a.now.session.tracks[BASS].lane.clips[0];
            let at = |k: u64, value: f32| Point::new(k * BEAT, value, Shape::Linear);
            c.curves = vec![Curve {
                param: Param::Pan,
                label: String::new(),
                points: vec![at(0, 0.2), at(2, 0.9)],
            }];
            Ok(a)
        };
        let (mut a, mut b) = (made()?, made()?);
        once(&mut a, "an edge", |a| pull(a, "Alt", BASS, (BAR, to)))?;
        b.clip_do(Key::Speed(fast))?;
        settle(&mut b);
        assert!(bytes(&a.now.session)? == bytes(&b.now.session)?, "{to}");
        let k = to as f64 / BAR as f64;
        assert_eq!(heard(&a, BASS), [(0., 36), (k, 38), (2. * k, 40)]);
        let own = &a.now.session.tracks[BASS].lane.clips[0].curves[0].points;
        let last = own.last().unwrap().at as f64;
        assert!((last - 2. * k * BEAT as f64).abs() < 60., "{last}");
    }
    Ok(())
}

#[test]
fn the_left_edge_leaves_the_end_where_it_is() -> Result<()> {
    let mut a = alone(KEYS)?;
    a.pick_clips(vec![(KEYS, 1)]);
    once(&mut a, "notes", |a| pull(a, "Alt", KEYS, (2 * BAR, BAR + 2 * BEAT)))?;
    assert_eq!(spans(&a, KEYS), [(0, BAR), (BAR + 2 * BEAT, 3 * BAR)]);
    let late: Vec<_> = heard(&a, KEYS).into_iter().filter(|n| n.0 >= 5.).collect();
    assert_eq!(late, [(6., 72), (7.5, 74)]);
    // Sound: first shorter, then back out again.
    a.pick_clips(vec![(SOUND, 0)]);
    once(&mut a, "sound", |a| pull(a, "Alt", SOUND, (0, BAR)))?;
    assert_eq!(spans(&a, SOUND), [(BAR, 2 * BAR)]);
    once(&mut a, "sound", |a| pull(a, "Alt", SOUND, (BAR, 2 * BEAT)))?;
    assert_eq!(spans(&a, SOUND), [(2 * BEAT, 2 * BAR)]);
    // Without the key the same drag only trims.
    let len = |a: &Studio| {
        let c = &a.now.session.tracks[SOUND].lane.clips[0];
        c.elastic.as_ref().map(|w| w.len())
    };
    let was = len(&a);
    once(&mut a, "a trim", |a| pull(a, "", SOUND, (2 * BAR, BAR)))?;
    assert_eq!((spans(&a, SOUND), len(&a)), (vec![(2 * BEAT, BAR)], was));
    Ok(())
}

#[test]
fn several_clips_of_every_kind_get_one_factor_and_one_step() -> Result<()> {
    let mut a = alone(KEYS)?;
    let all = vec![(KEYS, 0), (KEYS, 1), (BASS, 0), (SOUND, 0), (HITS, 0)];
    a.pick_clips(all);
    see(&mut a);
    let events = |a: &Studio| {
        let c = &a.now.session.tracks[HITS].lane.clips[0];
        let all = c.pieces().iter().map(|e| (e.start - c.offset, e.len));
        all.collect::<Vec<_>>()
    };
    let before = events(&a);
    // What is seen on the way: the factor, and where sound will be.
    let (x, y) = middle(find(&a, Right(KEYS, 0)));
    let by = at(&a, BAR, KEYS).0 - at(&a, 2 * BEAT, KEYS).0;
    hold(&mut a, "Alt");
    a.press(x, y)?;
    a.motion(x + by, y);
    let s = a.clips_stretching().context("nothing is stretched")?;
    assert_eq!((s.label.as_ref(), s.edge), ("\u{d7}1.5", (KEYS, BAR + 2 * BEAT)));
    assert_eq!(s.later, [(SOUND, 0, 3 * BAR), (HITS, 0, 3 * BAR)]);
    assert!(a.status.contains("1.5"));
    assert_eq!(spans(&a, BASS), [(0, BAR + 2 * BEAT)], "notes are there at once");
    see(&mut a);
    key(&mut a, "Esc")?;
    a.release()?;
    hold(&mut a, "");
    assert!(a.clips_stretching().is_none() && steps(&a) == 0);
    assert_eq!(bytes(&a.now.session)?, bytes(&song()?)?);

    once(&mut a, "all of them", |a| pull(a, "Alt", KEYS, (BAR, BAR + 2 * BEAT)))?;
    assert_eq!(spans(&a, KEYS), [(0, BAR + 2 * BEAT), (2 * BAR, 3 * BAR + 2 * BEAT)]);
    assert_eq!(spans(&a, BASS), [(0, BAR + 2 * BEAT)]);
    assert_eq!(spans(&a, SOUND), [(0, 3 * BAR)]);
    assert_eq!(spans(&a, HITS), [(0, 3 * BAR)]);
    let now = events(&a);
    assert_eq!(now.len(), before.len());
    for (a, b) in now.iter().zip(&before) {
        let far = (a.0.abs_diff(b.0 * 3 / 2), a.1.abs_diff(b.1 * 3 / 2));
        assert!(far.0 < 2 && far.1 < 2, "{a:?} from {b:?}");
    }
    Ok(())
}

/// The keys with a clip of audio of their own behind their first notes.
fn both() -> Result<Studio> {
    let mut a = alone(KEYS)?;
    let s = &mut a.now.session;
    s.move_clips_along(&[(SOUND, 0)], 4 * BAR as i64, |_| Some(KEYS), false)?;
    let t = &s.tracks[KEYS];
    assert!(t.lane.mixed());
    assert_eq!(t.lane.clips.iter().filter(|c| !t.keys(c)).count(), 1);
    a.now.id += 1;
    Ok(a)
}
/// Where the clips of a kind lie on the keys.
fn kind(a: &Studio, keys: bool) -> Vec<(u64, u64)> {
    let t = &a.now.session.tracks[KEYS];
    let all = t.lane.clips.iter().filter(|c| !c.is_blank() && t.keys(c) == keys);
    let mut all: Vec<_> = all.map(|c| (c.start, c.end())).collect();
    all.sort_unstable();
    all
}
fn sound_of(a: &Studio) -> usize {
    let t = &a.now.session.tracks[KEYS];
    t.lane.clips.iter().position(|c| !t.keys(c)).unwrap()
}

#[test]
fn both_kinds_on_one_track_are_stretched_each_in_its_own_way() -> Result<()> {
    let notes = [(0, BAR), (2 * BAR, 3 * BAR)];
    // Audio alone, by its end and by its start, as on a track of its own.
    let mut b = alone(SOUND)?;
    pull(&mut b, "Alt", SOUND, (2 * BAR, 3 * BAR))?;
    // The sound may begin a frame later in the tape of another track.
    let bend = |c: &session::Clip| {
        let w = c.elastic.clone().unwrap();
        let first = w.anchors()[0].0;
        let places: Vec<_> = w.anchors().iter().map(|a| (a.0 - first, a.1)).collect();
        (c.len, places, w.style(), w.cents())
    };
    let own = bend(&b.now.session.tracks[SOUND].lane.clips[0]);
    for (from, to, now) in [(6 * BAR, 7 * BAR, (4 * BAR, 7 * BAR)), (4 * BAR, 3 * BAR, (3 * BAR, 6 * BAR))] {
        let mut a = both()?;
        let j = sound_of(&a);
        a.pick_clips(vec![(KEYS, j)]);
        once(&mut a, "audio beside notes", |a| pull(a, "Alt", KEYS, (from, to)))?;
        assert_eq!((kind(&a, true), kind(&a, false)), (notes.to_vec(), vec![now]));
        let c = &a.now.session.tracks[KEYS].lane.clips[sound_of(&a)];
        assert_eq!(bend(c), own);
    }
    // Notes alone, and then one of each with one factor.
    let mut a = both()?;
    let audio = a.now.session.tracks[KEYS].lane.clips[sound_of(&a)].clone();
    a.pick_clips(vec![(KEYS, 1)]);
    once(&mut a, "notes beside audio", |a| pull(a, "Alt", KEYS, (3 * BAR, 4 * BAR)))?;
    assert_eq!(kind(&a, true), [(0, BAR), (2 * BAR, 4 * BAR)]);
    assert_eq!(a.now.session.tracks[KEYS].lane.clips[sound_of(&a)], audio);
    let mut a = both()?;
    let j = sound_of(&a);
    a.pick_clips(vec![(KEYS, 1), (KEYS, j)]);
    once(&mut a, "one of each", |a| pull(a, "Alt", KEYS, (3 * BAR, 3 * BAR + 2 * BEAT)))?;
    assert_eq!(kind(&a, true), [(0, BAR), (2 * BAR, 3 * BAR + 2 * BEAT)]);
    assert_eq!(kind(&a, false), [(4 * BAR, 7 * BAR)]);
    Ok(())
}

/// The rule of a lane decides about its curve, whatever kind of clip the edge
/// belongs to, and with the curve go the random ranges of its points.
#[test]
fn an_edge_keeps_to_the_rule_of_each_lane() -> Result<()> {
    use session::lanes::rules::Rule;
    let rules = [Rule::Follows, Rule::Stays, Rule::Locked];
    let params = [Param::Volume, Param::Pan, Param::Balance];
    for audio in [false, true] {
        for follow in [false, true] {
            let mut a = both()?;
            let j = if audio { sound_of(&a) } else { 1 };
            let c = a.now.session.tracks[KEYS].lane.clips[j].clone();
            let s = &mut a.now.session;
            s.strands.follow = follow;
            for (param, rule) in params.iter().zip(rules) {
                let mut all = vec![
                    Point::new(c.start + BEAT, 0.2, Shape::Linear),
                    Point::new(c.start + 2 * BEAT, 0.6, Shape::Linear),
                ];
                all[1].dice = Dice::Own(0.1, 7);
                store(s, Owner::Track(KEYS), param, all)?;
                s.with_shelf(Owner::Track(KEYS), |f| f.set_rule(param, Some(rule)));
            }
            a.now.id += 1;
            let curves = |a: &Studio| {
                let s = &a.now.session;
                let own = |p: &Param| points(s, Owner::Track(KEYS), p).unwrap_or_default();
                params.iter().map(own).collect::<Vec<_>>()
            };
            let was = curves(&a);
            a.pick_clips(vec![(KEYS, j)]);
            let end = c.end();
            once(&mut a, "an edge", |a| pull(a, "Alt", KEYS, (end, end + c.len)))?;
            let now = curves(&a);
            assert_eq!(now[1..], was[1..], "{audio} {follow}: stays, and locked");
            let at: Vec<_> = now[0].iter().map(|p| p.at - c.start).collect();
            assert!(at.contains(&(4 * BEAT)), "{audio} {follow}: {at:?}");
            assert!(now[0].iter().any(|p| p.dice == Dice::Own(0.1, 7)));
        }
    }
    Ok(())
}

#[test]
fn an_edge_lands_on_the_grid_or_without_it_under_the_pointer() -> Result<()> {
    let near = BAR + BEAT + 700;
    for (track, from) in [(BASS, BAR), (SOUND, 2 * BAR)] {
        let mut a = alone(track)?;
        a.snap = true;
        pull(&mut a, "Alt", track, (from, from + near - BAR))?;
        assert_eq!(spans(&a, track)[0].1, from + BEAT);
        let mut a = alone(track)?;
        late(&mut a, track, (from, from + near - BAR))?;
        let end = spans(&a, track)[0].1;
        let there = end.abs_diff(from + near - BAR) < 900;
        assert!(end != from + BEAT && there, "Shift leaves the grid: {end}");
    }
    Ok(())
}

#[test]
fn automation_goes_along_where_it_is_told_to() -> Result<()> {
    let made = |follow: bool| -> Result<Studio> {
        let mut a = alone(SOUND)?;
        a.now.session.strands.follow = follow;
        let t = &mut a.now.session.tracks[SOUND].lane;
        t.automation = vec![(BEAT, 0.2), (BAR, 0.9)];
        t.pan_curve = t.automation.clone();
        Ok(a)
    };
    let own = |a: &Studio| {
        let t = &a.now.session.tracks[SOUND].lane;
        let all = t.curves.iter().map(|c| c.points.iter().map(|p| p.at).collect());
        let all: Vec<Vec<u64>> = all.collect();
        (t.automation.clone(), t.pan_curve.clone(), all)
    };
    for follow in [false, true] {
        let (mut a, mut b) = (made(follow)?, made(follow)?);
        let before = own(&a);
        once(&mut a, "an edge", |a| pull(a, "Alt", SOUND, (2 * BAR, 4 * BAR)))?;
        b.wave_warp(Edit::Length(4 * BAR), "Stretching", "Page")?;
        settle(&mut b);
        assert_eq!(own(&a), own(&b), "as on the Clip page");
        assert_eq!(own(&a) != before, follow, "{follow}: {:?}", own(&a));
    }
    Ok(())
}

#[test]
fn commands_move_an_edge_by_a_grid_step() -> Result<()> {
    let r = commands::registry();
    for track in [BASS, SOUND] {
        let mut a = alone(track)?;
        a.pick_clips(vec![(track, 0)]);
        let first = spans(&a, track)[0];
        for (id, left, later) in [
            ("clips.stretch-end-later", false, true),
            ("clips.stretch-end-earlier", false, false),
            ("clips.stretch-start-later", true, true),
            ("clips.stretch-start-earlier", true, false),
        ] {
            let was = spans(&a, track)[0];
            let i = r.find(id).context(id)?;
            once(&mut a, id, |a| a.perform(i))?;
            let now = spans(&a, track)[0];
            let (moved, kept) = match left {
                true => ((was.0, now.0), was.1 == now.1),
                false => ((was.1, now.1), was.0 == now.0),
            };
            assert!(kept && moved.0 != moved.1 && (moved.1 > moved.0) == later, "{id}");
        }
        assert_eq!(spans(&a, track)[0], first);
        // At the start of the song there is no room.
        assert!(a.clip_refusal(Key::Stretch(true, -1)).is_some());
    }
    Ok(())
}

#[test]
fn both_kinds_on_one_track_are_stretched_as_on_their_own() -> Result<()> {
    for mode in Mode::ALL {
        let mut a = alone(SOUND)?;
        a.now.session.stretching = Some(mode);
        // Its clip also goes on a track of notes, behind those.
        let there = |s: &mut Session| s.copy_clips_along(&[(SOUND, 0)], 4 * BAR as i64, |_| Some(BASS), false);
        a.arrange_change("Copy", |s| there(s).map(|_| ()))?;
        let j = (0..9).find(|j| a.now.session.tracks[BASS].sound_at(*j)).context("no sound there")?;
        let notes = heard(&a, BASS);
        for (track, clip, by) in [(SOUND, 0, 0), (BASS, j, 4 * BAR)] {
            a.pick_clips(vec![(track, clip)]);
            once(&mut a, "sound", |a| pull(a, "Alt", track, (2 * BAR + by, 3 * BAR + by)))?;
        }
        assert_eq!(heard(&a, BASS), notes, "the notes stay");
        let sound = |a: &Studio, i: usize| {
            let t = &a.now.session.tracks[i];
            let c = t.lane.clips.iter().find(|c| !t.keys(c) && !c.is_blank()).unwrap();
            let mut r = t.media_of(c).reader().unwrap();
            let mut all = vec![0f32; 2 * c.len as usize];
            r.read(c.offset, &mut all).unwrap();
            (c.len, all)
        };
        assert_eq!(sound(&a, BASS).0, 3 * BAR);
        assert!(sound(&a, BASS) == sound(&a, SOUND), "{mode:?}");
        // And the notes beside it, which leave the sound alone.
        let before = sound(&a, BASS);
        a.pick_clips(vec![(BASS, 0)]);
        once(&mut a, "notes", |a| pull(a, "Alt", BASS, (BAR, 2 * BAR)))?;
        assert!(sound(&a, BASS) == before);
        let keys: Vec<_> = notes.iter().map(|n| (n.0 * 2., n.1)).collect();
        assert_eq!(heard(&a, BASS), keys);
    }
    Ok(())
}
#[test]
fn with_alt_the_handle_of_a_fade_at_the_edge_is_the_edge() -> Result<()> {
    for left in [false, true] {
        let mut a = alone(SOUND)?;
        a.arrange_change("Move", |s| back(s, (SOUND, 0), BAR as i64))?;
        let c = &a.now.session.tracks[SOUND].lane.clips[0];
        let (start, end) = (c.start, c.end());
        let (fade, edge) = match left {
            true => (FadeIn(SOUND, 0), Left(SOUND, 0)),
            false => (FadeOut(SOUND, 0), Right(SOUND, 0)),
        };
        see(&mut a);
        let handle = find(&a, fade);
        // Also where the handle is wider than the edge.
        for x in [handle.x + 1., middle(handle).0, handle.x + handle.w - 1.] {
            let y = middle(handle).1;
            a.motion(x, y);
            assert_eq!(a.hover, Some(fade));
            hold(&mut a, "Alt");
            assert_eq!(a.hover, Some(edge));
            hold(&mut a, "");
            assert_eq!(a.hover, Some(fade));
            hold(&mut a, "Alt");
            let was = bytes(&a.now.session)?;
            a.press(x, y)?;
            let from = if left { start } else { end };
            let goal = if left { from - BEAT } else { from + BEAT };
            a.motion(x + at(&a, goal, SOUND).0 - at(&a, from, SOUND).0, y);
            assert!(a.clips_stretching().is_some());
            assert!(a.arrange.range.is_none());
            // Alt is still down when Escape is pressed.
            a.key(Chord::of(Keycode::Escape, Mod::LALTMOD), false)?;
            assert!(a.clips_stretching().is_none());
            a.release()?;
            hold(&mut a, "");
            settle(&mut a);
            assert_eq!((bytes(&a.now.session)?, steps(&a)), (was, 1));
        }
        // Without Alt it sets the fade as before.
        let (x, y) = middle(find(&a, fade));
        a.press(x, y)?;
        a.motion(if left { x + 40. } else { x - 40. }, y);
        a.release()?;
        let c = &a.now.session.tracks[SOUND].lane.clips[0];
        assert!(if left { c.fade_in.is_some() } else { c.fade_out.is_some() });
        assert_eq!((c.start, c.end()), (start, end));
    }
    Ok(())
}
#[test]
fn a_factor_counts_exactly() {
    let k = Factor::new(3 * BAR, 2 * BAR);
    assert_eq!((k, k.label().as_str()), (Factor::new(3, 2), "\u{d7}1.5"));
    assert_eq!((k.of(7), k.short()), (11, (3, 2)));
    assert_eq!(Factor::new(1, u64::MAX).value(), 1. / MOST as f64);
    let long = Factor::new(MAX_FRAMES * 7 + 1, MAX_FRAMES * 3);
    let (a, b) = long.short();
    assert!((f64::from(a) / f64::from(b) / long.value() - 1.).abs() < 1e-6);
}
