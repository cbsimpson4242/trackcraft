// SPDX-License-Identifier: GPL-3.0-or-later
//! A project has to sound as before once a bounce has taken the place of what
//! it is of, or plays beside it.
use super::*;
use crate::audio::{
    automation::{Curve, Shape},
    plugins::studio_tests::studio,
    routing,
    routing::{Bus, Dynamics},
    sound::{Kind, Module},
    tests::render,
};

fn order(what: What, point: Point, tail: Tail) -> Order {
    Order {
        what,
        point,
        tail,
        returns: false,
    }
}
fn print(s: &Session, o: &Order, inside: bool) -> Result<Vec<Take>> {
    let dir = tempfile::tempdir()?;
    let takes = s.print(o, inside, dir.path(), &Progress::default())?;
    // Scratch files go with what was printed, and nothing else is written.
    for file in std::fs::read_dir(dir.path())? {
        let name = file?.file_name();
        assert!(name.to_string_lossy().starts_with(".tape-"), "{name:?}");
    }
    Ok(takes)
}
fn beside(s: &Session, o: &Order) -> Result<Session> {
    let mut new = s.clone();
    let made = new.onto_tracks(&print(s, o, false)?, Source::Mute)?;
    assert!(!made.is_empty());
    assert!(made.iter().all(|i| new.tracks[*i].lane.name.ends_with(" (audio)")));
    Ok(new)
}
fn inside(s: &Session, o: &Order) -> Result<Session> {
    let mut new = s.clone();
    new.in_place(&print(s, o, true)?)?;
    new.check_whole()?;
    Ok(new)
}
#[track_caller]
fn near(a: &[f32], b: &[f32], most: f32, what: &str) {
    // A tail may go on behind the old end, where nothing was played before.
    let at = |x: &[f32], i: usize| x.get(i).copied().unwrap_or(0.);
    for i in 0..b.len() {
        let (x, y) = (at(a, i), at(b, i));
        assert!((x - y).abs() <= most, "{what}: frame {} is {x} for {y}", i / 2);
    }
}
fn clip(start: u64, offset: u64, len: u64) -> Clip {
    Clip {
        start,
        offset,
        len,
        ..Clip::default()
    }
}
fn tone(name: &str, by: f32) -> Result<Track> {
    create(name.into(), |w| {
        for i in 0..60_000 {
            let x = (i as f32 * by).sin() * 0.3;
            w.write_sample(x)?;
            w.write_sample(x * -0.7)?;
        }
        Ok(())
    })
}
fn keys(name: &str) -> Result<Track> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = [(0, 48), (480, 55), (960, 60), (1440, 52)]
        .map(|(tick, key)| Note {
            tick,
            key,
            len: 300,
            velocity: 90,
            expression: Default::default(),
            ops: Default::default(),
        })
        .to_vec();
    sequence_track(name.into(), seq, Voice::Saw, 0, &[])
}
/// Audio in three clips with devices, a synth, and a kick that ducks both.
fn song() -> Result<Session> {
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    let mut a = tone("Lead", 0.031)?;
    a.lane.clips = vec![
        clip(2_000, 100, 20_000),
        clip(30_000, 9_000, 15_000),
        clip(60_000, 0, 24_000),
    ];
    a.lane.clips[0].level.gain = 0.6;
    a.lane.clips[1].fade_in = Some((9_000, 12_000));
    a.lane.sound.insert(None, Module::new(Kind::DelayPlus))?;
    a.lane.sound.enabled = true;
    (a.lane.volume, a.lane.pan) = (0.7, -0.3);
    let mut b = keys("Keys")?;
    (b.lane.volume, b.lane.pan) = (0.5, 0.4);
    let mut c = tone("Kick", 0.004)?;
    c.lane.clips = vec![clip(10_000, 0, 5_000), clip(40_000, 0, 5_000)];
    s.tracks = vec![a, b, c];
    let key = routing::track_key(&mut s, 2)?;
    for i in 0..2 {
        s.tracks[i].lane.routing.dynamics = Dynamics {
            key,
            threshold_db: -40.,
            ..Default::default()
        };
    }
    Ok(s)
}

#[test]
fn a_new_track_takes_over_where_the_sound_was_taken() -> Result<()> {
    let s = song()?;
    let was = render(&s)?;
    for i in 0..2 {
        for point in Point::ALL {
            let o = order(What::Spots(vec![Spot::Track(i)], None), point, Tail::Silent);
            let new = beside(&s, &o)?;
            assert_eq!(new.tracks.len(), 4);
            assert!(new.tracks[i].lane.mute && !new.tracks[i + 1].lane.mute);
            if point == Point::Raw {
                // The new track goes on ahead of the devices, without them.
                continue;
            }
            near(&render(&new)?, &was, 1e-5, &format!("track {i}, {point:?}"));
        }
    }
    Ok(())
}
#[test]
fn a_bounce_in_place_sounds_the_same_and_is_not_processed_twice() -> Result<()> {
    let s = song()?;
    let was = render(&s)?;
    for i in 0..2 {
        for point in Point::ALL {
            let o = order(What::Spots(vec![Spot::Track(i)], None), point, Tail::Silent);
            let new = inside(&s, &o)?;
            let (old, l) = (&s.tracks[i].lane, &new.tracks[i].lane);
            assert_eq!(new.tracks.len(), 3);
            assert!(new.tracks[i].sequence().is_err());
            // Settings of what is switched off stay.
            assert_eq!(l.sound.modules, old.sound.modules);
            assert_eq!(l.sound.enabled, old.sound.enabled && point == Point::Raw);
            near(&render(&new)?, &was, 1e-5, &format!("track {i}, {point:?}"));
        }
    }
    Ok(())
}
#[test]
fn single_clips_and_ranges_leave_the_rest_alone() -> Result<()> {
    let s = song()?;
    let was = render(&s)?;
    // Without devices in the way one clip can be printed on its own.
    let one = order(What::Clips(vec![(0, 1)]), Point::Raw, Tail::None);
    let new = inside(&s, &one)?;
    let l = &new.tracks[0].lane;
    assert_eq!(l.clips.len(), 3);
    assert_eq!(l.clips[0], s.tracks[0].lane.clips[0]);
    assert_eq!(l.clips[2], s.tracks[0].lane.clips[2]);
    assert_eq!((l.clips[1].start, l.clips[1].len), (30_000, 15_000));
    assert!(l.clips[1].fade_in.is_none());
    near(&render(&new)?, &was, 1e-6, "one clip");
    // Through the devices, all clips of the track have to go along.
    let one = order(What::Clips(vec![(0, 1)]), Point::Devices, Tail::Silent);
    near(&render(&inside(&s, &one)?)?, &was, 1e-5, "one clip and devices");
    // Clips on a new track, and the source silent there.
    let two = order(What::Clips(vec![(0, 0), (0, 2)]), Point::Raw, Tail::None);
    let new = beside(&s, &two)?;
    assert_eq!(new.tracks[1].lane.clips.len(), 2);
    let quiet: Vec<_> = new.tracks[0].lane.clips.iter().map(|c| c.silent).collect();
    assert_eq!(quiet, [true, false, true]);
    // A range over two clips becomes one.
    let range = What::Spots(vec![Spot::Track(0)], Some((10_000, 40_000)));
    let new = inside(&s, &order(range.clone(), Point::Raw, Tail::None))?;
    let starts: Vec<_> = new.tracks[0].lane.clips.iter().map(|c| c.start).collect();
    assert_eq!(starts, [2_000, 10_000, 40_000, 60_000]);
    near(&render(&new)?, &was, 1e-6, "range");
    let new = inside(&s, &order(range.clone(), Point::Devices, Tail::Silent))?;
    near(&render(&new)?, &was, 1e-5, "range and devices");
    let new = beside(&s, &order(range, Point::Raw, Tail::None))?;
    let c = &new.tracks[1].lane.clips;
    assert_eq!((c.len(), c[0].start, c[0].len), (1, 10_000, 30_000));
    Ok(())
}
#[test]
fn folders_and_buses_go_to_one_track() -> Result<()> {
    let mut s = song()?;
    let bus = s.routing.add("Group")?;
    s.tracks[0].lane.routing.output = Output::Bus(bus);
    s.tracks[1].lane.routing.output = Output::Bus(bus);
    let b = s.routing.buses.iter_mut().find(|b| b.id == bus);
    let b: &mut Bus = b.context("bus")?;
    (b.gain, b.pan) = (0.8, 0.2);
    let was = render(&s)?;
    for point in [Point::Devices, Point::Strip] {
        let o = order(What::Spots(vec![Spot::Bus(bus)], None), point, Tail::Silent);
        let new = beside(&s, &o)?;
        assert_eq!(new.tracks.len(), 4);
        near(&render(&new)?, &was, 1e-5, &format!("bus, {point:?}"));
        assert!(s.print(&o, true, Path::new("."), &Progress::default()).is_err());
    }
    let mut s = song()?;
    let (id, _) = s.fold_tracks(&[0, 1], "Both")?;
    let was = render(&s)?;
    for point in [Point::Devices, Point::Strip] {
        let what = What::Spots(vec![Spot::Folder(id)], None);
        let new = beside(&s, &order(what, point, Tail::Silent))?;
        assert_eq!(new.tracks.len(), 4);
        near(&render(&new)?, &was, 1e-5, &format!("folder, {point:?}"));
    }
    let raw = order(What::Spots(vec![Spot::Folder(id)], None), Point::Raw, Tail::None);
    assert!(s.bounce_length(&raw, false).is_err());
    Ok(())
}
#[test]
fn slots_keep_their_loop_and_how_they_are_launched() -> Result<()> {
    let mut s = song()?;
    let mut c = s.tracks[1].lane.clips[0].clone();
    c.set_cue(|q| {
        q.looped = true;
        q.name = "Riff".into();
        q.color = 3;
    });
    let len = c.len;
    s.put_slot(1, 0, Some(c))?;
    for tail in [Tail::None, Tail::Silent] {
        let o = order(What::Slots(vec![(1, 0)]), Point::Devices, tail);
        let new = inside(&s, &o)?;
        let t = &new.tracks[1];
        let c = t.lane.slot(0).context("slot")?;
        let (a, b) = c.loop_range();
        assert_eq!((b - a, c.cue().looped), (len, true));
        assert_eq!((&*c.cue().name, c.cue().color), ("Riff", 3));
        assert!(t.sequence().is_err(), "the clips went along");
        near(&render(&new)?, &render(&s)?, 1e-5, "arrangement");
        let new = beside(&s, &o)?;
        assert!(new.tracks[1].lane.slot(0).is_some() && new.tracks[2].lane.slot(0).is_some());
        assert_eq!(new.tracks[2].lane.slot(0).context("slot")?.cue().name, "Riff");
    }
    // A clip that notes play live, for a track that takes audio.
    let (t, c) = s.lend(
        &s.tracks[1].clone(),
        s.tracks[1].lane.slot(0).context("slot")?,
        Path::new("."),
        &Progress::default(),
    )?;
    s.paste_slot(&t, &c, 0, 1)?;
    assert!(s.tracks[0].lane.slot(1).is_some());
    Ok(())
}
#[test]
fn curves_and_plugins_are_in_the_bounce_once() -> Result<()> {
    let _dir = crate::audio::plugins::tests::setup();
    let mut s = song()?;
    let line = |param, a, b| Curve {
        param,
        label: String::new(),
        points: vec![
            automation::Point::new(0, a, Shape::Linear),
            automation::Point::new(80_000, b, Shape::Linear),
        ],
    };
    s.tracks[0].lane.curves = vec![
        line(Param::Volume, 0.2, 0.9),
        line(Param::Gain, 0.3, 0.8),
    ];
    let late = studio("late");
    assert_eq!(late.latency(), 100);
    let owner = automation::Owner::Track(0);
    crate::session::hosted::insert(&mut s, owner, late, None)?;
    s.settle_plugins();
    let was = render(&s)?;
    for point in Point::ALL {
        let o = order(What::Spots(vec![Spot::Track(0)], None), point, Tail::Silent);
        // Off by a single sample would be heard here.
        near(&render(&inside(&s, &o)?)?, &was, 1e-5, &format!("{point:?}"));
        if point != Point::Raw {
            near(&render(&beside(&s, &o)?)?, &was, 1e-5, &format!("{point:?} beside"));
        }
    }
    Ok(())
}
#[test]
fn what_cannot_sound_the_same_is_refused() -> Result<()> {
    let s = song()?;
    let whole = |i| What::Spots(vec![Spot::Track(i)], None);
    #[track_caller]
    fn no(s: &Session, o: &Order) -> String {
        match s.bounce_length(o, true) {
            Ok(n) => panic!("{n} frames of {o:?}"),
            Err(why) => why.to_string(),
        }
    }
    let mut t = s.clone();
    t.tracks[1].lane.bus = true;
    assert!(no(&t, &order(whole(1), Point::Strip, Tail::None)).contains("ducking"));
    let mut t = s.clone();
    let mut m = Module::new(Kind::Resonator);
    m.params[2] = 1.;
    t.tracks[1].lane.sound.insert(None, m)?;
    t.tracks[1].lane.sound.enabled = true;
    assert!(no(&t, &order(whole(1), Point::Raw, Tail::None)).contains("follow its notes"));
    assert!(t.bounce_length(&order(whole(1), Point::Devices, Tail::None), true).is_ok());
    let mut t = s.clone();
    t.tracks[0].lane.clips.iter_mut().for_each(|c| c.silent = true);
    assert!(no(&t, &order(whole(0), Point::Raw, Tail::None)).contains("Nothing plays"));
    assert!(no(&t, &order(What::Clips(vec![(0, 0)]), Point::Raw, Tail::None)).contains("silenced"));
    assert!(no(&s, &order(What::Slots(vec![(0, 9)]), Point::Raw, Tail::None)).contains("slot"));
    // Stopped halfway, nothing is left.
    let dir = tempfile::tempdir()?;
    let stop = Progress::default();
    stop.cancel();
    let o = order(whole(0), Point::Devices, Tail::Silent);
    assert!(s.print(&o, true, dir.path(), &stop).is_err());
    assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}
#[test]
fn tails_are_as_long_as_they_were_ordered() -> Result<()> {
    let s = song()?;
    let len = |tail| -> Result<u64> {
        let o = order(What::Clips(vec![(0, 2)]), Point::Devices, tail);
        let takes = print(&s, &o, false)?;
        Ok(takes[0].printed.prints[0].len())
    };
    assert_eq!(len(Tail::None)?, 24_000);
    // Two bars at 120 beats a minute are four seconds.
    assert_eq!(len(Tail::Bars(2))?, 24_000 + 4 * RATE as u64);
    let quiet = len(Tail::Silent)?;
    assert!(quiet > 24_000 && quiet < 24_000 + bounce::CEILING, "{quiet}");
    Ok(())
}
#[test]
fn bounced_projects_are_saved_like_any_other() -> Result<()> {
    let s = song()?;
    let dir = tempfile::tempdir()?;
    let before = dir.path().join("before.tcs");
    s.save(&before, false)?;
    let whole = What::Spots(vec![Spot::Track(1)], None);
    let new = inside(&s, &order(whole, Point::Devices, Tail::Silent))?;
    let (one, two) = (dir.path().join("one.tcs"), dir.path().join("two.tcs"));
    new.save(&one, false)?;
    let back = Session::open(&one)?;
    back.save(&two, false)?;
    assert!(std::fs::read(&one)? == std::fs::read(&two)?);
    near(&render(&back)?, &render(&new)?, 0., "opened again");
    // The state before it is still what it was, to the last byte.
    let after = dir.path().join("after.tcs");
    s.save(&after, false)?;
    assert!(std::fs::read(&before)? == std::fs::read(&after)?);
    Ok(())
}
