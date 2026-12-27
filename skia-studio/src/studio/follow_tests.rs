// SPDX-License-Identifier: GPL-3.0-or-later
//! Following another device's clock, on simulated time. Its ticks arrive up to
//! 2 ms late, as they do when they are read from a port.
use super::*;
use crate::session::{Beat, MidiInput};
use std::time::Duration;

/// A song of a few minutes with one short tone in it.
fn studio(bpm: f64) -> Result<Studio> {
    let mut s = Session {
        bpm: bpm.into(),
        ..Session::default()
    };
    let mut t = session::create("Tone".into(), |w| {
        for n in 0..48_000 {
            let x = (n as f32 * 0.05).sin() * 0.25;
            w.write_sample(x)?;
            w.write_sample(x)?;
        }
        Ok(())
    })?;
    let mut late = t.lane.clips[0].clone();
    late.start = 48_000 * 240;
    t.lane.clips.push(late);
    s.tracks.push(t);
    let mut app = Studio::from_session(s, "Test".into());
    app.looping = false;
    app.live.desk = Some(vec![]);
    app.set_midi_input(MidiInput::start("Test".into(), std::io::empty())?);
    app.follow_toggle()?;
    Ok(app)
}
struct Heard {
    /// Seconds, beats of the other device, and milliseconds this one is ahead.
    playing: Vec<(f64, f64, f64)>,
    /// When playback began, each time.
    starts: Vec<f64>,
}
impl Heard {
    fn worst(&self, from: f64, to: f64) -> f64 {
        let part = self.playing.iter().filter(|p| (from..to).contains(&p.0));
        part.map(|p| p.2.abs()).fold(0., f64::max)
    }
}
/// Let another device play. `beat` tells how many beats it is in at a second.
/// It starts at second `begin` and stops at `end`.
fn follow(app: &mut Studio, beat: impl Fn(f64) -> f64, begin: f64, end: f64) -> Result<Heard> {
    let base = Instant::now();
    let time = |s: f64| base + Duration::from_secs_f64(s);
    let mut heard = Heard {
        playing: vec![],
        starts: vec![],
    };
    // The tick that is on or after the start is its first beat.
    let first = (beat(begin) * 24.).ceil();
    let (mut k, mut started, mut stopped) = (0., false, false);
    for step in 0..((end + 0.5) * 100.) as u64 {
        let t = step as f64 * 0.01;
        app.live.moment = Some(time(t));
        let mut beats = vec![];
        while beat(t) * 24. >= k {
            let (mut a, mut b) = (0., t);
            for _ in 0..50 {
                let m = (a + b) / 2.;
                *(if beat(m) * 24. < k { &mut a } else { &mut b }) = m;
            }
            let at = time(b + (k * 7. % 11.) * 0.0002);
            if k == first {
                beats.push((time(b - 0.001), Beat::Start));
                started = true;
            }
            if b >= end && !stopped {
                beats.push((time(b), Beat::Stop));
                stopped = true;
            }
            beats.push((at, Beat::Tick));
            k += 1.;
        }
        let desks = app.live.desk.as_ref().unwrap().len();
        app.follow_beats(beats)?;
        if app.live.desk.as_ref().unwrap().len() > desks {
            heard.starts.push(t);
        }
        if app.play.is_some() {
            if let Some(out) = app.live.desk.as_mut().unwrap().last_mut() {
                out.play(480, time(t));
            }
        }
        app.tick()?;
        if let (Some(p), true) = (&app.play, started && !stopped) {
            let clock = p.clock();
            let ours = clock.frame_at(time(t)).unwrap();
            let theirs = beat(t) - first / 24.;
            let place = session::tempo::place(&clock.sections, theirs);
            heard.playing.push((t, theirs, (ours - place) / 48.));
        }
    }
    assert!(app.play.is_none() && stopped);
    assert_eq!(app.status, "Stopped by the external clock");
    Ok(heard)
}

#[test]
fn a_decimal_tempo_is_taken_over_and_held_without_starting_again() -> Result<()> {
    let mut app = studio(120.)?;
    let bpm = 127.35;
    let heard = follow(&mut app, |t| t * bpm / 60., 3., 60.)?;
    let took = app.now.session.bpm;
    assert!((took.f64() - bpm).abs() < 0.03, "{took}");
    assert_eq!(took, Bpm::neat(took.f64()));
    let shown = app.follow_text();
    assert!(
        shown.starts_with("127.3") && shown.ends_with("BPM"),
        "{shown}"
    );
    // It starts, perhaps once more when it knows how long that takes.
    assert!((1..=2).contains(&heard.starts.len()), "{:?}", heard.starts);
    assert!(heard.starts.iter().all(|t| *t < 3.6));
    assert!(heard.worst(8., 60.) < 3., "{} ms", heard.worst(8., 60.));
    // The map has one tempo, which can be taken back.
    assert!(app.now.session.one_tempo());
    app.action(Action::Undo)?;
    assert_eq!(app.now.session.bpm, 120);
    Ok(())
}

#[test]
fn a_clock_that_drifts_is_followed_by_speed_and_not_by_jumps() -> Result<()> {
    let mut app = studio(120.)?;
    // A crystal that is off, and a tempo that is moved by a hair in the middle.
    let beat = |t: f64| t * 120.01 / 60. + (t - 30.).max(0.) * 0.2 / 60.;
    let heard = follow(&mut app, beat, 3., 60.)?;
    assert!(heard.starts.iter().all(|t| *t < 3.6), "{:?}", heard.starts);
    assert!(heard.worst(8., 30.) < 3., "{} ms", heard.worst(8., 30.));
    assert!(heard.worst(30., 60.) < 5., "{} ms", heard.worst(30., 60.));
    Ok(())
}

#[test]
fn a_new_tempo_in_the_middle_is_taken_over_once() -> Result<()> {
    let mut app = studio(120.)?;
    let beat = |t: f64| t * 120. / 60. + (t - 20.).max(0.) * 13.75 / 60.;
    let heard = follow(&mut app, beat, 3., 50.)?;
    let took = app.now.session.bpm;
    assert!((took.f64() - 133.75).abs() < 0.03, "{took}");
    assert!(heard.worst(8., 20.) < 3., "{} ms", heard.worst(8., 20.));
    // Known within two beats. Then it starts at the right place, perhaps
    // again to correct that, and stays.
    let late: Vec<_> = heard.starts.iter().filter(|t| **t > 20.).collect();
    assert!((1..=2).contains(&late.len()), "{late:?}");
    assert!(*late[0] < 21.5 && *late[late.len() - 1] < 22., "{late:?}");
    assert!(heard.worst(26., 50.) < 4., "{} ms", heard.worst(26., 50.));
    Ok(())
}

#[test]
fn a_song_with_a_tempo_curve_is_kept_and_followed_through_it() -> Result<()> {
    let mut app = studio(120.)?;
    let s = &mut app.now.session;
    let at = s.ahead(0, 64.);
    s.add_point(at)?;
    s.set_bpm(at, 90.into())?;
    let map = s.sections();
    // The other device plays the same song.
    let lead = 3.;
    let beat = |t: f64| {
        let song = (t - lead) * 48_000.;
        6. + if song < 0. {
            (t - lead) * 2.
        } else {
            session::tempo::beat(&map, song)
        }
    };
    let before = app.now.session.points();
    let heard = follow(&mut app, beat, lead, 60.)?;
    assert_eq!(app.now.session.points(), before);
    assert!(heard.starts.iter().all(|t| *t < 3.6), "{:?}", heard.starts);
    assert!(heard.worst(8., 34.) < 3.);
    // Both change at the same beat, so they stay together.
    assert!(heard.worst(36., 60.) < 6., "{} ms", heard.worst(36., 60.));
    Ok(())
}
