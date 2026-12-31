// SPDX-License-Identifier: GPL-3.0-or-later
//! Tall meters against signals that are known, and where they are drawn.
use super::super::{shell_tests::*, *};
use super::View;
use crate::audio::{
    automation::Owner,
    ears::At,
    simulated::Output,
    sound::{Kind, Module},
};
use crate::studio::mixer::Part;
use layout::Kind as Layout;
use settings::Law;

fn db(x: f32) -> f32 {
    20. * x.log10()
}
/// A steady tone on both sides, `turn` turns into its wave at the first frame.
fn tone(hz: f64, turn: f64, level: f32) -> Result<session::Track> {
    let mut t = session::create("Tone".into(), |w| {
        for k in 0..8 * RATE {
            let x = ((k as f64 * hz / RATE as f64 + turn) * std::f64::consts::TAU).sin();
            w.write_sample(x as f32 * level)?;
            w.write_sample(x as f32 * level)?;
        }
        Ok(())
    })?;
    t.lane.volume = 1.;
    Ok(t)
}
/// Three tones that play, the last one through a compressor.
fn playing() -> Result<(Studio, Output)> {
    let mut s = Session {
        tracks: vec![
            tone(997., 0., 0.2)?,
            tone(12_000., 0.125, 0.9)?,
            tone(997., 0., 0.2)?,
        ],
        master: 1.,
        ..Session::default()
    };
    let mut m = Module::new(Kind::CompPlus);
    let specs = Kind::CompPlus.specs();
    let mut set = |name: &str, v: f32| {
        let k = specs.iter().position(|s| s.name == name);
        m.params[k.unwrap_or_else(|| panic!("no {name}"))] = v;
    };
    set("Threshold", -30.);
    set("Ratio", 4.);
    s.tracks[2].lane.sound.enabled = true;
    s.tracks[2].lane.sound.insert(None, m)?;
    let mut a = Studio::from_session(s, "Tones".into());
    a.rebuild()?;
    a.layout_show(Layout::Mix)?;
    a.arrange.focus = false;
    see(&mut a);
    key(&mut a, "L")?;
    see(&mut a);
    let (p, out) = Playback::simulated(&a.now.session, 0, false, RATE)?;
    a.play = Some(p);
    out.settle();
    Ok((a, out))
}
fn play(a: &mut Studio, out: &mut Output, seconds: f32) -> Result<()> {
    for _ in 0..(seconds * RATE as f32 / 2048.) as usize {
        out.play(2048, Instant::now());
        a.tick()?;
    }
    Ok(())
}

#[test]
fn tall_meters_tell_what_is_there() -> Result<()> {
    let (mut a, mut out) = playing()?;
    assert!(a.layout.strips.tall);
    play(&mut a, &mut out, 0.5)?;
    see(&mut a);
    // Nothing is said of the loudness before three seconds were heard.
    assert_eq!(a.mixer.tracks[0].short, Some(f32::NEG_INFINITY));
    play(&mut a, &mut out, 3.5)?;
    see(&mut a);
    let l = |i: usize| a.mixer.tracks[i];
    let close = |a: f32, b: f32, by: f32, what: &str| {
        assert!((a - b).abs() < by, "{what}: {a} and not {b}");
    };
    // A tone at 997 Hz: peak and true peak are its level, the average is 3 dB
    // below, and both sides together have the loudness of its peak.
    close(db(l(0).hold), db(0.2), 0.05, "peak");
    close(db(l(0).top.unwrap()), db(0.2), 0.05, "true peak");
    close(db(l(0).rms), db(0.2) - 3.01, 0.1, "average");
    close(l(0).short.unwrap(), db(0.2), 0.1, "loudness");
    // The worst case: no sample is higher than 3 dB below the true peak.
    close(db(l(1).hold), db(0.9) - 3.01, 0.05, "peak between samples");
    close(
        db(l(1).top.unwrap()),
        db(0.9),
        0.2,
        "true peak between samples",
    );
    // What the compressor says is what the level lost.
    let cut = l(2).cut.context("no gain reduction")?;
    assert!(cut > 5., "{cut}");
    close(db(l(0).rms) - db(l(2).rms), cut, 0.3, "gain reduction");
    assert!(l(0).cut.is_none() && l(1).cut.is_none());
    // The master has those of the mix.
    assert_eq!(a.mixer.master.short, Some(a.mixer.loud.short));
    Ok(())
}

#[test]
fn a_click_or_a_key_clears_every_mark() -> Result<()> {
    let (mut a, mut out) = playing()?;
    play(&mut a, &mut out, 0.5)?;
    for by_key in [false, true] {
        for l in &mut a.mixer.tracks {
            (l.clip, l.top) = (true, Some(1.9));
        }
        a.mixer.master.clip = true;
        match by_key {
            true => keys(&mut a, "Backspace")?,
            false => click(&mut a, Strip(Part::Clip(1)))?,
        }
        assert!(a.mixer.tracks.iter().all(|l| !l.clip && l.top.is_none()));
        assert!(!a.mixer.master.clip);
        // What plays now is found again.
        play(&mut a, &mut out, 0.3)?;
        let top = a.mixer.tracks[1].top.unwrap();
        assert!((db(top) - db(0.9)).abs() < 0.2, "{top}");
    }
    Ok(())
}

/// Every law puts a level at its place, which is looked up in the picture.
#[test]
fn levels_are_drawn_where_the_law_puts_them() -> Result<()> {
    let (mut a, mut out) = playing()?;
    for law in Law::ALL.iter().copied() {
        a.prefer(|s| s.law = law);
        play(&mut a, &mut out, 0.3)?;
        let mut peaks = vec![];
        // No time goes by for the meters until the picture is made, or they
        // fall away from the marks of what was highest.
        a.meter_time = Instant::now() + std::time::Duration::from_secs(60);
        let picture = look(&mut a, SIZES[0]);
        for n in 0..2u16 {
            let level = a.mixer.tracks[usize::from(n)].peak;
            let h = find(&a, Strip(Part::Clip(n)));
            // As `workspace/strips/tall.rs` lays it out.
            let (x, top, tall) = (h.x + 24. + 9., h.y + 2., h.h - 14.);
            let at = |y: f32| picture.get_color((x as i32, y as i32));
            let empty = at(top + 2.);
            let want = top + tall * (1. - law.at(db(level)));
            assert!(at(want + 3.) != empty, "{law:?}, strip {n}: too low");
            assert!(at(want - 4.) == empty, "{law:?}, strip {n}: too high");
            peaks.push(want);
        }
        assert!(peaks[1] < peaks[0], "{law:?}");
    }
    Ok(())
}

/// Drawn, and followed by what depends on how it was drawn.
fn settled(a: &mut Studio) -> Result<()> {
    for _ in 0..2 {
        see(a);
        a.tick()?;
    }
    Ok(())
}
/// Only strips in view are measured closely, and only with tall meters.
#[test]
fn what_nobody_sees_is_not_measured() -> Result<()> {
    let mut a = wide(200)?;
    a.layout_show(Layout::Mix)?;
    a.arrange.focus = false;
    settled(&mut a)?;
    assert!(a.mixer.own.ears.is_empty());
    keys(&mut a, "L")?;
    settled(&mut a)?;
    let drawn = |h: &&Hit| matches!(h.action, Strip(Part::Select(n)) if n < 200);
    let shown = a.hits.iter().filter(drawn).count();
    assert!((4..30).contains(&shown), "{shown}");
    let first: Vec<At> = (0..shown).map(At::Track).collect();
    assert_eq!(a.mixer.own.ears, first);
    keys(&mut a, "Ctrl+End Left")?;
    settled(&mut a)?;
    assert_eq!(a.mixer.own.ears.last(), Some(&At::Track(199)));
    assert!(!a.mixer.own.ears.contains(&At::Track(0)));
    // The wheel goes along as well.
    a.mixer_wheel(0., 9000.);
    settled(&mut a)?;
    assert_eq!(a.mixer.own.ears, first);
    // The same by the list of what is on show. Escape closes it.
    click(&mut a, Strip(Part::View(View::Menu)))?;
    keys(&mut a, "Esc")?;
    assert!(!a.mixer.own.menu);
    click(&mut a, Strip(Part::View(View::Menu)))?;
    click(&mut a, Strip(Part::View(View::Tall)))?;
    settled(&mut a)?;
    assert!(!a.layout.strips.tall && a.mixer.own.ears.is_empty());
    Ok(())
}

/// Two windows that show the same device: the engine writes to one tap.
#[test]
fn a_device_page_and_a_meter_hear_the_same_device() -> Result<()> {
    let (mut a, mut out) = playing()?;
    a.now.track = 2;
    a.layout_show(Layout::Arrange)?;
    a.open_device(0)?;
    see(&mut a);
    let id = a.now.session.tracks[2].lane.sound.module(0).unwrap().id;
    let which = (
        audio::routing::Place::Track(2),
        session::rig::Way::default(),
        id,
    );
    for _ in 0..40 {
        a.pool_tick(&[which]);
        a.device_tick();
        out.play(2048, Instant::now());
    }
    let mine = a.mixer.pool.find(which).unwrap().cut();
    let page = -a.viewer.shown[0].levels[0];
    assert!(mine > 5. && page > 5., "{mine} {page}");
    // A strip has the place of its device, wherever it is.
    assert_eq!(a.strip_owner(2), Some(Owner::Track(2)));
    Ok(())
}
