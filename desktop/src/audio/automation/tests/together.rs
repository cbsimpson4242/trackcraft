// SPDX-License-Identifier: GPL-3.0-or-later
//! A setting that everything moves at once: its own curve with an automation
//! clip in it, curves that move and scale that, curves of a clip, and a curve
//! that an event carries. An event's curve is modulation: it is added to what
//! all the others come to, once that is within the range.
use super::{
    blocks::{looped, over, round, WHOLE},
    *,
};
use crate::{
    audio::pool::Pool,
    session::{
        bounce::{Order, Point as Stage, Spot, Tail, What},
        carried::{Carry, Change, Trace},
        events::{Op, LEAD},
        notefx::Operators,
        stretch::Progress,
        takes,
    },
};

const WHERE: takes::Place = takes::Place::Clip(0);
const END: u64 = 24_000;

fn event(s: &mut Session, k: usize, op: Op) -> Result<()> {
    s.edit_events(0, WHERE, &[k], &op, &Progress::default())?;
    Ok(())
}
/// As exported, so live and on any number of threads.
#[track_caller]
fn everywhere(s: &Session, mix: &[f32]) -> Result<()> {
    for threads in [1, 2, 3, 4, 8] {
        let mut g = Graph::new(s, 0, false)?;
        g.pool = Pool::offline(threads);
        let mut out = [[0.; 2]; BLOCK];
        let mut all = vec![];
        while all.len() < mix.len() {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        assert!(all == mix, "{threads} threads");
    }
    let (mut p, mut speaker) = Playback::prepare(s, 0, false, RATE, 0)?;
    let live = listen(&p, &mut speaker, usize::MAX);
    p.stop()?;
    same(live.as_flattened(), mix);
    Ok(())
}
/// Events from 0 to 8,000, to 16,000 and to the end. The second one carries a
/// curve that takes this much from the volume, or adds it.
fn stage(by: f32) -> Result<Session> {
    let mut s = steady(END)?;
    event(
        &mut s,
        0,
        Op::Split(vec![LEAD + 8_000, LEAD + 16_000], None),
    )?;
    let one = Trace {
        amount: by,
        len: 480,
        points: pts(&[(0, 1., LINE)]),
        ..Trace::new(Param::Volume, String::new())
    };
    event(
        &mut s,
        1,
        Op::Carry(Change::All(Carry::new(vec![one], false)?)),
    )?;
    Ok(s)
}

#[test]
fn curves_clips_and_an_event_move_one_setting_together() -> Result<()> {
    let own = pts(&[(0, 0.3, LINE), (END - 1, 0.95, LINE)]);
    let more = pts(&[(0, 0.5, LINE), (END - 1, 0.8, LINE)]);
    let less = pts(&[(0, 1., LINE), (END - 1, 0.9, LINE)]);
    for by in [0., -0.35, 0.2] {
        let mut s = stage(by)?;
        store(&mut s, TRACK, &over(None), own.clone())?;
        store(&mut s, TRACK, &over(Some(Layer::Add)), more.clone())?;
        store(&mut s, TRACK, &over(Some(Layer::Scale)), less.clone())?;
        // Four rounds of an automation clip in the lane of the value itself.
        looped(&mut s, &over(None), (0.2, 0.7))?;
        assert_eq!(s.blocks(TRACK, &Param::Volume).len(), 1);
        let mix = render(&s)?;
        let mut full = 0;
        for (f, y) in left(&mix).into_iter().enumerate() {
            let f = f as u64;
            // Jumps of the clip are crossed within some frames, and the curve
            // of the event comes and goes within a tick.
            let since = f.checked_sub(600).filter(|x| *x < 5 * WHOLE);
            let edge = [8_000, 16_000]
                .iter()
                .any(|e| (*e..e + 2 * TICK).contains(&f));
            if edge || since.is_some_and(|x| x % WHOLE < SOFT) {
                continue;
            }
            let at = |p: &[Point]| value(p, f).unwrap();
            let base = round(f, (0.2, 0.7)).unwrap_or(at(&own));
            let all = (base * at(&less) + 2. * at(&more) - 1.).clamp(0., 1.);
            full += usize::from(all == 1. && (8_000..16_000).contains(&f));
            let event = if (8_000..16_000).contains(&f) { by } else { 0. };
            let want = (all + event).clamp(0., 1.);
            assert!((y - want).abs() < 4e-4, "{by} at {f}: {y} for {want}");
        }
        // The event took from the end of the range, not from beyond it.
        assert!(full > 500, "{full}");
        everywhere(&s, &mix)?;
    }
    Ok(())
}

/// Relative curves of a clip lie over those of the track, and the event's own
/// curve comes after all of them. Writing repeats out keeps them all as curves.
/// A bounce has in its sound what comes before the place that it is taken at,
/// and leaves all other curves as they are, each of its own kind.
#[test]
fn kinds_of_curves_in_a_clip_meet_a_curve_of_its_event() -> Result<()> {
    let mut s = stage(-0.25)?;
    let of = Param::Gain;
    let line = |v| pts(&[(0, v, LINE)]);
    store(&mut s, TRACK, &over(None), line(0.9))?;
    store(&mut s, TRACK, &over(Some(Layer::Add)), line(0.55))?;
    let clip = Owner::Clip(0, 0);
    store(&mut s, clip, &of.kind(Some(Layer::Add)), line(0.4))?;
    store(
        &mut s,
        clip,
        &of.kind(Some(Layer::Scale)),
        pts(&[(0, 1., LINE), (END - 1, 0.5, LINE)]),
    )?;
    let lanes = |s: &Session| s.tracks[0].lane.curves.clone();
    let own = |s: &Session| -> Vec<Vec<Curve>> {
        let clips = &s.tracks[0].lane.clips;
        clips.iter().map(|c| c.curves.clone()).collect()
    };
    assert_eq!(own(&s)[0].len(), 2);
    let mix = render(&s)?;
    for f in [4_000, 12_000, 20_000] {
        // The level of a clip goes from nothing to twice as loud.
        let gain = 1. - 0.5 * f as f32 / (END - 1) as f32 - 2. * 0.2;
        let level = if f == 12_000 { 0.75 } else { 1. };
        let (is, want) = (left(&mix)[f], gain * level);
        assert!((is - want).abs() < 1e-4, "{f}: {is} for {want}");
    }
    everywhere(&s, &mix)?;
    let mut twice = s.clone();
    let act = Operators {
        repeats: 2,
        ..Default::default()
    };
    event(&mut twice, 1, Op::Act(act))?;
    let acting = render(&twice)?;
    let mut wrote = twice.clone();
    wrote.write_out(0, WHERE, None)?;
    assert!(!wrote.tracks[0].lane.clips.iter().any(Clip::acting));
    assert_eq!((lanes(&wrote), own(&wrote)), (lanes(&twice), own(&twice)));
    assert!(apart(&render(&wrote)?, &acting) < 1e-6);
    everywhere(&wrote, &render(&wrote)?)?;
    let order = |point| Order {
        what: What::Spots(vec![Spot::Track(0)], None),
        point,
        tail: Tail::Silent,
        returns: false,
    };
    let dir = tempdir()?;
    let print = |s: &Session, point| s.print(&order(point), true, dir.path(), &Default::default());
    // The event moves the fader as well. Without it that would be lost.
    let e = print(&twice, Stage::Raw).err().context("it was printed")?;
    assert!(e.to_string().contains("Event curves of Source move"), "{e}");
    let mut new = twice.clone();
    new.in_place(&print(&twice, Stage::Strip)?)?;
    new.check_whole()?;
    assert!(own(&new).iter().all(Vec::is_empty) && lanes(&new).is_empty());
    assert!(apart(&render(&new)?, &acting) < 1e-5);
    // What comes after the place of the bounce goes on over the new sound: the
    // lanes, and the curves of the clip, each of its own kind.
    event(&mut twice, 1, Op::Carry(Change::All(Carry::default())))?;
    let plain = render(&twice)?;
    let mut new = twice.clone();
    new.in_place(&print(&twice, Stage::Raw)?)?;
    new.check_whole()?;
    let kinds = |s: &Session| -> Vec<Param> {
        let curves = &s.tracks[0].lane.clips[0].curves;
        curves.iter().map(|c| c.param.clone()).collect()
    };
    assert_eq!((lanes(&new), kinds(&new)), (lanes(&twice), kinds(&twice)));
    assert!(new.tracks[0]
        .lane
        .clips
        .iter()
        .all(|c| c.events().is_none()));
    assert!(apart(&render(&new)?, &plain) < 1e-5);
    Ok(())
}

/// What a note or an event moves is the setting, on top of all its curves. The
/// curves that are laid over it are nothing that could be moved.
#[test]
fn an_event_curve_is_for_the_setting_and_not_for_a_curve_over_it() -> Result<()> {
    use crate::audio::modulation::carried;
    let s = stage(-0.25)?;
    assert_eq!(carried::refusal(&s, TRACK, &over(None)), None);
    for layer in Layer::ALL {
        let to = over(Some(layer));
        let why = carried::refusal(&s, TRACK, &to).context("it was offered")?;
        assert!(why.contains("on top of all of its curves"), "{why}");
        let one = Trace::new(to, "Volume".into());
        assert!(!one.valid() && Carry::new(vec![one], false).is_err());
    }
    assert!(Trace::new(over(None), "Volume".into()).valid());
    Ok(())
}
