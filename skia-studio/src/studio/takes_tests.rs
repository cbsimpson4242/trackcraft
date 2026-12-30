// SPDX-License-Identifier: GPL-3.0-or-later
//! Comping by keys and by pointer, as it is used.
use super::*;
use crate::studio::{keymap::Chord, takes::Part};
use session::{
    takes::{Pass, Take},
    Clip, Track,
};

/// Two seconds of one level for each take, on an audio track that lies below
/// another one.
fn studio(takes: usize) -> Result<Studio> {
    lasting(takes, 96_000)
}
fn lasting(takes: usize, len: u64) -> Result<Studio> {
    let level = |x: f32| {
        session::create("Level".into(), |w| {
            (0..96_000 * 2).try_for_each(|_| Ok(w.write_sample(x)?))
        })
    };
    let mut voice = level(0.)?;
    voice.lane.name = "Voice".into();
    voice.lane.volume = 1.;
    voice.lane.clips = vec![Clip::blank()];
    let mut s = Session {
        tracks: vec![level(0.)?, voice],
        master: 1.,
        ..Session::default()
    };
    for k in 0..takes {
        let from = s.tracks[1].append_audio(len, |_, out| {
            out.fill(0.1 * (k + 1) as f32);
            Ok(())
        })?;
        let take = Take {
            from: Some(from),
            file: "a.wav".into(),
            ..Take::default()
        };
        let pass = Pass {
            start: 0,
            len,
            take,
            over: false,
        };
        s.lay_passes(1, &[pass])?;
    }
    let mut a = Studio::from_session(s, "Test".into());
    a.now.track = 1;
    a.arrange.focus = true;
    a.refresh_tools(900.);
    Ok(a)
}
fn press(a: &mut Studio, keys: &str) -> Result<()> {
    for k in keys.split(' ') {
        a.key(Chord::parse(k).unwrap(), false)?;
    }
    Ok(())
}
fn plays(a: &Studio, at: &[u64]) -> Vec<f32> {
    let t: &Track = &a.now.session.tracks[1];
    let c = &t.lane.clips[0];
    let mut x = vec![0.; c.len as usize * 2];
    let mut scratch = x.clone();
    let mut media = t.media.reader().unwrap();
    c.mix(&mut media, c.offset, &mut x, &mut scratch).unwrap();
    at.iter().map(|at| x[*at as usize * 2]).collect()
}

#[test]
fn a_comp_is_made_with_the_keyboard_alone() -> Result<()> {
    let mut a = studio(3)?;
    let low = a.arrange.heights[1];
    press(&mut a, "V")?;
    assert_eq!(a.layers()[0], commands::Context::Takes);
    assert_eq!(a.arrange.heights[1], low + 3. * LANE);
    // Four beats of half a second. The last take plays throughout.
    a.cursor = 24_000;
    press(&mut a, "X")?;
    a.cursor = 48_000;
    press(&mut a, "X Right Up Up Enter")?;
    assert_eq!(plays(&a, &[10_000, 30_000, 60_000]), [0.3, 0.1, 0.3]);
    // The boundary goes along the grid, a sixteenth at a time.
    press(&mut a, "Ctrl+Left Ctrl+Left Ctrl+Shift+Right")?;
    let from = a.comp()?.1.comp[1].from;
    assert_eq!(from, 24_000 - 12_000 + 48);
    assert_eq!(plays(&a, &[13_000]), [0.1]);
    press(&mut a, "] ]")?;
    assert_eq!(a.comp()?.1.fade, 2_400);
    press(&mut a, "[")?;
    let steps = a.undo.len();
    // Every step can be taken back.
    for _ in 0..steps {
        a.action(Undo)?;
    }
    assert_eq!(plays(&a, &[10_000, 30_000, 60_000]), [0.3; 3]);
    for _ in 0..steps {
        a.action(Redo)?;
    }
    assert_eq!(plays(&a, &[10_000, 30_000, 60_000]), [0.3, 0.1, 0.3]);
    // Joined, the region before goes on.
    press(&mut a, "Right J")?;
    assert_eq!(plays(&a, &[30_000]), [0.3]);
    // Over the marked time, and over everything without any.
    a.arrange.range = Some((60_000, 72_000));
    press(&mut a, "Shift+Enter")?;
    assert_eq!(plays(&a, &[59_000, 66_000, 80_000]), [0.3, 0.1, 0.3]);
    a.arrange.range = None;
    press(&mut a, "Down Shift+Enter Shift+Delete")?;
    assert_eq!(plays(&a, &[10, 66_000, 90_000]), [0.; 3]);
    a.action(Undo)?;
    // Flattened it plays the same events, and its takes and lanes are gone.
    press(&mut a, "W")?;
    let c = &a.now.session.tracks[1].lane.clips[0];
    assert!(c.takes.is_none() && c.events().is_some_and(|e| !e.is_empty()));
    assert!(a.comp().is_err() && a.layers()[0] == commands::Context::Arrange);
    assert_eq!(plays(&a, &[10, 66_000]), [0.2; 2]);
    a.action(Undo)?;
    assert_eq!(a.comp()?.1.takes.len(), 3);
    press(&mut a, "V")?;
    assert!(!a.arrange.lanes_of.is_open(1) && a.arrange.heights[1] == low);
    Ok(())
}

#[test]
fn a_comp_is_made_with_the_pointer() -> Result<()> {
    let mut a = studio(2)?;
    a.lanes_toggle()?;
    // The ruler shows two seconds on 960 pixels.
    let hit = |action, y, h| Hit {
        action,
        x: 0.,
        y,
        w: 960.,
        h,
    };
    let take = |k| Action::Arrange(arrange::Part::Takes(Part::Take(1, 0, k)));
    a.hits = vec![
        hit(Seek, 0., 20.),
        hit(take(0), 100., 25.),
        hit(take(1), 126., 25.),
    ];
    a.span = 96_000;
    // Swiped backwards, off the grid, it snaps to sixteenths.
    a.press(482., 110.)?;
    a.motion(400., 110.);
    a.motion(243., 118.);
    assert_eq!(
        a.arrange.lanes_of.swipe(),
        Some(((1, 0), 0, 24_000, 48_000))
    );
    a.release()?;
    let regions: Vec<_> = a.comp()?.1.regions().collect();
    assert_eq!(
        regions,
        [
            (0, 24_000, Some(1)),
            (24_000, 48_000, Some(0)),
            (48_000, 96_000, Some(1))
        ]
    );
    assert_eq!(a.undo.len(), 1);
    // A boundary is dragged, in whichever lane.
    a.press(478., 130.)?;
    a.motion(600., 130.);
    assert!(a.arrange.lanes_of.seam().is_some());
    a.release()?;
    assert_eq!(a.comp()?.1.comp[2].from, 60_000);
    // A click gives one region to another take.
    a.press(300., 130.)?;
    a.release()?;
    assert_eq!(plays(&a, &[30_000]), [0.2]);
    assert_eq!(a.undo.len(), 3);
    // Esc drops a drag.
    a.press(700., 110.)?;
    a.motion(800., 110.);
    press(&mut a, "Esc")?;
    a.release()?;
    assert_eq!(a.undo.len(), 3);
    // The right button hears one take alone, and changes nothing.
    a.live.desk = Some(vec![]);
    a.looping = false;
    a.action(Play)?;
    a.adjust_at(300., 110., -1)?;
    assert_eq!(a.arrange.lanes_of.alone, Some((1, 0, 0)));
    let heard = |a: &mut Studio| {
        let out = a.live.desk.as_mut().unwrap().last_mut().unwrap();
        for _ in 0..20 {
            out.play(512, Instant::now());
        }
        out.play(1, Instant::now())[0]
    };
    assert!((heard(&mut a) - 0.1).abs() < 1e-3);
    assert_eq!(a.undo.len(), 3);
    a.adjust_at(300., 110., -1)?;
    assert!((heard(&mut a) - 0.2).abs() < 1e-3);
    a.pause()
}

#[test]
fn split_takes_and_the_pages_for_them() -> Result<()> {
    let mut a = studio(2)?;
    press(&mut a, "V")?;
    a.now.session.bpm = 240.into();
    press(&mut a, "B")?;
    assert_eq!(a.comp()?.1.comp.len(), 2);
    a.now.session.bpm = 120.into();
    // Every control of the page works by itself, or says why it cannot.
    a.open_recording()?;
    a.refresh_tools(900.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Recording));
    assert_eq!(a.panel.tools.len(), 22);
    let at = |a: &Studio, label: &str| a.panel.tools.iter().position(|t| t.label == label);
    for (label, d) in [
        ("File format", 1),
        ("Offset samples", 1),
        ("Offset samples", -1),
        ("Offset samples", -1),
        ("Pre-roll", 1),
        ("Count-in", 1),
        ("Count-in", 1),
        ("Played notes", 1),
        ("Loop rounds", 1),
        ("Quantize", 1),
        ("Quantize", 1),
        ("Crossfade", 1),
        ("Hear take", 1),
        ("Hear take", 1),
    ] {
        let k = at(&a, label).with_context(|| label.to_string())?;
        a.adjust(k, d)?;
        a.refresh_tools(900.);
    }
    let set = *a.recorder();
    assert_eq!(
        (set.offset, set.pre_roll, set.count_in, set.grid),
        (-1, 1, 2, 2)
    );
    assert!(set.replace && set.merge && set.depth == audio::takes::Depth::Bits24);
    assert_eq!(a.comp()?.1.fade, 960);
    let k = at(&a, "Punch marked time").unwrap();
    assert!(a.adjust(k, 1).is_err());
    a.arrange.range = Some((1_000, 9_000));
    a.adjust(k, 1)?;
    assert_eq!(a.arrange_punch(), Some((1_000, 9_000)));
    a.adjust(k + 1, 1)?;
    assert_eq!(a.arrange_punch(), None);
    a.adjust(0, 1)?;
    a.refresh_tools(900.);
    assert_eq!(a.sheet(), Some(controls::Sheet::Takes));
    // Settings of the track stand on the same page.
    a.tape.room = Some((RATE, 4, vec![]));
    let source = at(&a, "Records").unwrap();
    let seen = |a: &Studio| a.panel.tools[source].value.clone();
    assert_eq!(seen(&a), "In 1-2");
    let mut all = vec![];
    for _ in 0..9 {
        a.adjust(source, 1)?;
        a.refresh_tools(900.);
        all.push(seen(&a));
    }
    assert_eq!(
        all,
        ["In 3-4", "In 1", "In 2", "In 3", "In 4", "Master", "Level", "None", "In 1-2"]
    );
    a.adjust(source, -1)?;
    a.refresh_tools(900.);
    assert_eq!(seen(&a), "None");
    a.adjust(source, -1)?;
    a.refresh_tools(900.);
    assert_eq!(seen(&a), "Level");
    assert!(a.now.session.tracks[0].lane.routing.id > 0);
    Ok(())
}

#[test]
fn open_lanes_and_armed_tracks_follow_their_tracks() -> Result<()> {
    let mut a = studio(2)?;
    a.lanes_toggle()?;
    press(&mut a, "Ctrl+Alt+A")?;
    assert!(a.live.armed(1));
    let s = a.now.session.clone();
    a.arrange_change("Move", |now| {
        now.tracks = vec![s.tracks[1].clone(), s.tracks[0].clone()];
        Ok(())
    })?;
    assert!(a.arrange.lanes_of.is_open(0) && !a.arrange.lanes_of.is_open(1));
    assert!(a.live.armed(0) && !a.live.armed(1));
    // Without takes there is nothing to open.
    a.now.track = 1;
    a.now.clip = 0;
    assert!(a.lanes_toggle().is_err());
    a.live.running = true;
    assert!(a.lanes_refusal().is_some());
    Ok(())
}
/// A comp has room for so many regions. Splitting more says so and does nothing.
#[test]
fn a_comp_that_is_full_is_not_split() -> Result<()> {
    use session::takes::{Region, LEAST, MAX_REGIONS};
    let mut a = lasting(1, 480_000)?;
    press(&mut a, "V")?;
    let fill = |t: &mut session::takes::Takes| {
        let one = |i: usize| Region {
            from: i as u64 * LEAST,
            take: i.is_multiple_of(2).then_some(0),
        };
        t.comp = (0..MAX_REGIONS - 1).map(one).collect();
        Ok(vec![])
    };
    a.now.session.edit_takes(1, session::takes::Place::Clip(0), fill)?;
    a.cursor = 460_000;
    a.lanes_split()?;
    assert_eq!(a.comp()?.1.comp.len(), MAX_REGIONS);
    let (undo, full) = (a.undo.len(), a.comp()?.1.comp.clone());
    a.cursor = 470_000;
    let e = a.lanes_split().unwrap_err().to_string();
    assert_eq!(e, "A comp has up to 8192 regions. Join some first");
    assert!(a.comp()?.1.comp == full && a.undo.len() == undo);
    Ok(())
}
