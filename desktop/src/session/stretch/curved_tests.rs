// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings of the modes over time, measured against clips that have one
//! setting throughout.
use super::*;
use crate::audio::automation::Shape;

/// A setting at two values, as an edit.
fn fixed(what: Curved, high: bool) -> Edit {
    let pick = |a: u16, b: u16| if high { b } else { a };
    match what {
        Curved::Formants => Edit::Formants(high),
        Curved::Gaps => Edit::Tail(if high { Tail::Loop } else { Tail::Silent }),
        Curved::Cycle => Edit::Knob(Knob::Length(pick(300, 137))),
        Curved::Note => Edit::Knob(Knob::Note(Some(pick(31, 43) as u8))),
        Curved::Blend => Edit::Knob(Knob::Blend(pick(20, 80) as u8)),
        Curved::Follow => Edit::Knob(Knob::Follow(high)),
        Curved::Tail => Edit::Knob(Knob::After(if high { After::Loop } else { After::Fade })),
        Curved::Kept => Edit::Knob(Knob::Keep(pick(30, 85) as u8)),
        Curved::Fade => Edit::Fade(pick(3, 120)),
        Curved::Sense => Edit::Sense(pick(10, 90) as u8),
    }
}
fn value(what: Curved, high: bool) -> Result<f32> {
    let mut s = session(|_| 0.)?;
    s.elastic(0, 0, fixed(what, high))?;
    let w = Warp::of(&s.tracks[0].lane.clips[0])?;
    Ok(what.now(&w.style()))
}
/// Hits of several strengths over a voice.
fn source() -> Result<Session> {
    let voice = vowel(|t| 140. + 8. * (t * 30.).xsin(), &[600., 1700.]);
    session(move |i| {
        let soft = (i + 9_000) % 192_000;
        clicks(i) * 0.5 + clicks(soft) * 0.06 + voice[i as usize]
    })
}
fn pairs() -> Vec<(Mode, Curved)> {
    let all = Mode::ALL.into_iter();
    let all = all.flat_map(|m| Curved::of(m).iter().map(move |w| (m, *w)));
    let all: Vec<_> = all.collect();
    match SLOW {
        true => all.into_iter().step_by(4).collect(),
        false => all,
    }
}
const EDITS: [Edit; 2] = [Edit::Length(250_000), Edit::Pitch(300)];

#[test]
fn a_level_curve_is_the_setting_to_the_bit() -> Result<()> {
    let source = source()?;
    for (mode, what) in pairs() {
        for high in [false, true] {
            let v = value(what, high)?;
            let curve = Edit::Curve(what, vec![Point::new(50_000, v, Shape::Linear)]);
            let other = fixed(what, !high);
            let want = made(&source, mode, &[&EDITS[..], &[fixed(what, high)]].concat())?;
            let got = made(&source, mode, &[&EDITS[..], &[other, curve]].concat())?;
            assert!(both(&got)? == both(&want)?, "{mode:?} {what:?} {high}");
        }
    }
    Ok(())
}

/// The curve jumps in the middle of the clip. Away from there either side is the
/// sound of a clip with that setting, and how near that begins is the error.
/// Which hits count decides where parts end, and a part is made as a whole: with
/// that setting the change is heard from the hit before the jump on.
#[test]
fn a_curve_that_jumps_is_two_clips_with_a_setting_each() -> Result<()> {
    let source = source()?;
    // Between two hits.
    let turn = 105_000u64;
    for (mode, what) in pairs() {
        let (a, b) = (value(what, false)?, value(what, true)?);
        let point = |at, v| Point::new(at, v, Shape::Hold);
        let curve = Edit::Curve(what, vec![point(0, a), point(turn, b)]);
        let sound = |edit: Edit| -> Result<Vec<f32>> {
            heard(&made(&source, mode, &[&EDITS[..], &[edit]].concat())?)
        };
        let (before, after) = (sound(fixed(what, false))?, sound(fixed(what, true))?);
        let got = sound(curve)?;
        let at = (turn as f64 * 250_000. / FRAMES as f64) as usize;
        // A part with both is made as one that holds formants throughout, where
        // holding them by nothing only rounds.
        let near = |(x, y): &(&f32, &f32)| (*x - *y).abs() < 1e-4;
        // The last frame before the jump that is not as before, and the first
        // behind it from which on all is as after.
        let same = got.iter().zip(&before).take_while(near).count();
        let back = got.iter().zip(&after).rev().take_while(near);
        let back = got.len() - back.count();
        let ms = |n: usize| n as f64 * 1000. / RATE as f64;
        let (early, late) = (ms(at.saturating_sub(same)), ms(back.saturating_sub(at)));
        println!("{mode:?} {what:?}: from {early:.1} ms before to {late:.1} ms after");
        let steep = steepest(&got);
        let most = steepest(&before).max(steepest(&after));
        assert!(
            steep <= most * 1.1,
            "{mode:?} {what:?} clicks: {steep} {most}"
        );
        if what != Curved::Sense {
            assert!(early < 1000., "{mode:?} {what:?}: {early} ms too early");
        }
        if mode == Mode::Cycle && what != Curved::Sense {
            // Its rounds begin elsewhere, so it is the hum that is compared.
            continue;
        }
        // And to the end of what is made in one go there, which is long in
        // these two.
        let most = match (mode, what) {
            (Mode::Mix, Curved::Sense) => 2500.,
            (Mode::Voice, Curved::Sense) => 1500.,
            _ => 1000.,
        };
        assert!(late < most, "{mode:?} {what:?}: {late} ms too late");
    }
    Ok(())
}

/// The hum of a cycle follows the curve of its note, also between two keys.
#[test]
fn a_cycle_glides_with_the_curve_of_its_note() -> Result<()> {
    let source = session(|i| noise(i) * 0.3)?;
    let norm = |key: f64| Curved::Note.norm(key);
    let line = vec![
        Point::new(0, norm(45.), Shape::Hold),
        Point::new(64_000, norm(45.5), Shape::Hold),
        Point::new(128_000, norm(57.), Shape::Linear),
    ];
    let edits = [Edit::Length(768_000), Edit::Curve(Curved::Note, line)];
    let x = heard(&made(&source, Mode::Cycle, &edits)?)?;
    for (k, key) in [(0usize, 45.), (1, 45.5), (2, 57.)] {
        let hz = 440. * 2f64.xpowf((key - 69.) / 12.);
        let part = &x[k * 256_000 + 40_000..][..160_000];
        // At a quarter of the speed every round goes back by three quarters of
        // its length, and there the same sound comes again.
        let like = |lag: f64| {
            let n = lag.round() as usize;
            similarity(&part[..96_000], &part[n..n + 96_000])
        };
        let want = RATE as f64 / hz * 0.75;
        let near = (-6..=6).map(|d| want.round() + f64::from(d));
        let best = near.max_by(|a, b| like(*a).total_cmp(&like(*b)));
        let off = best.context("nothing")? - want;
        assert!(off.abs() <= 1., "key {key}: {off} frames off {want}");
    }
    Ok(())
}

#[test]
fn curves_of_settings_are_saved_cut_and_turned_around_with_the_sound() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = source()?;
    let line = |at: u64| {
        vec![
            Point::new(at, 0.9, Shape::Linear),
            Point::new(at + 90_000, 0.1, Shape::Linear),
        ]
    };
    let edits = [
        Edit::Length(250_000),
        Edit::Curve(Curved::Kept, line(20_000)),
        Edit::Curve(Curved::Fade, line(30_000)),
    ];
    let s = made(&source, Mode::Hits, &edits)?;
    let path = dir.path().join("curves.tcs");
    s.save(&path, false)?;
    assert_eq!(&std::fs::read(&path)?[..8], b"TCSTUD05");
    let again = Session::open(&path)?;
    assert_eq!(again.tracks[0].lane, s.tracks[0].lane);
    assert!(both(&again)? == both(&s)?);
    // Without them nothing is said about them.
    let plain = made(&source, Mode::Hits, &edits[..1])?;
    let text = serde_json::to_string(&plain.tracks[0].lane.clips[0])?;
    assert!(!text.contains("curves\":[[\"Kept"), "{text}");
    let bare = plain.tracks[0].lane.clips[0].elastic.as_ref();
    let bare = serde_json::to_string(&bare.context("no map")?)?;
    assert!(!bare.contains("curves"), "{bare}");
    // Taken away again, it is as it was.
    let gone = [
        Edit::Curve(Curved::Kept, vec![]),
        Edit::Curve(Curved::Fade, vec![]),
    ];
    let back = made(&s, Mode::Hits, &gone)?;
    assert!(both(&back)? == both(&plain)?);
    // Turned around twice it is the same.
    let turned = made(&s, Mode::Hits, &[Edit::Reverse])?;
    assert!(both(&turned)? != both(&s)?);
    let twice = made(&turned, Mode::Hits, &[Edit::Reverse])?;
    assert!(both(&twice)? == both(&s)?);
    // Either half of a cut clip keeps its part of the curve.
    let mut cut = s.clone();
    assert!(cut.tracks[0].split(0, 125_000));
    cut.elastic(0, 1, Edit::Pitch(0))?;
    let w = cut.tracks[0].lane.clips[1].elastic.as_ref();
    assert_eq!(w.context("no map")?.curve(Curved::Kept), line(20_000));
    // A mode without the setting leaves the curve alone, and takes no new one.
    let light = made(&s, Mode::Light, &[])?;
    let want = made(&source, Mode::Light, &edits[..1])?;
    assert!(both(&light)? == both(&want)?);
    let other = Edit::Curve(Curved::Cycle, line(0));
    assert!(s.warped(0, 0, &[other], &Progress::default()).is_err());
    // The length of a cycle and its note are one setting.
    let mut c = source.clone();
    c.elastic(0, 0, Edit::Mode(Mode::Cycle))?;
    c.elastic(0, 0, Edit::Curve(Curved::Cycle, line(0)))?;
    c.elastic(0, 0, Edit::Curve(Curved::Note, line(0)))?;
    let w = c.tracks[0].lane.clips[0]
        .elastic
        .as_ref()
        .context("no map")?;
    assert!(w.curve(Curved::Cycle).is_empty() && !w.curve(Curved::Note).is_empty());
    Ok(())
}

#[test]
fn places_and_values_of_settings_agree() {
    for what in Curved::ALL {
        for k in 0..=100 {
            let v = k as f32 / 100.;
            let x = what.plain(v);
            let back = what.plain(what.norm(x));
            assert!((x - back).abs() < 0.0101, "{what:?} {v}: {x} {back}");
        }
        assert!(Style::fresh().valid());
        let v = what.now(&Style::fresh());
        assert!((0. ..=1.).contains(&v));
    }
    assert_eq!(Curved::Cycle.plain(0.), 10.);
    assert_eq!(Curved::Cycle.plain(1.), 5000.);
    assert_eq!(Curved::Fade.plain(1.), 2000.);
    assert_eq!(
        (Curved::Note.plain(0.), Curved::Note.plain(1.)),
        (12., 108.)
    );
    assert_eq!((Curved::Kept.plain(0.), Curved::Kept.plain(1.)), (5., 100.));
}
