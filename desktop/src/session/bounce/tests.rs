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
    assert!(made
        .iter()
        .all(|i| new.tracks[*i].lane.name.ends_with(" (audio)")));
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
        assert!(
            (x - y).abs() <= most,
            "{what}: frame {} is {x} for {y}",
            i / 2
        );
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
            let mut modules = l.sound.modules.clone();
            assert!(modules.iter().all(|m| m.off == (point != Point::Raw)));
            modules.iter_mut().for_each(|m| m.off = false);
            assert_eq!(modules, old.sound.modules);
            assert_eq!(l.sound.enabled, old.sound.enabled);
            near(&render(&new)?, &was, 1e-5, &format!("track {i}, {point:?}"));
        }
    }
    Ok(())
}
/// Whether a patch on another track listens to one that is behind the others,
/// as devices that look ahead make it. The patch hears it that much late, and
/// on time once those devices are printed.
fn heard_late(s: &Session, track: usize) -> Result<bool> {
    use crate::audio::{bounce::tests::late, modular::Kind as Part};
    let id = s.tracks[track].lane.routing.id;
    let mut nodes = s.tracks.iter().flat_map(|t| &t.lane.modular.nodes);
    let hears = nodes.any(|n| n.kind == Part::Sidechain && n.params[0] as u16 == id);
    Ok(id != 0 && hears && late(s, track)? > 0)
}
/// A bus with devices waits for a track with a device that needs time, and no
/// longer does so once that is printed. A bus cannot look ahead: a wave that runs
/// on its own there, like that of a phaser, begins when the bus does, and so
/// meets the sound at another place.
fn waves_move(old: &Session, new: &Session) -> Result<bool> {
    use crate::audio::bounce::tests::late;
    for (i, b) in old.routing.buses.iter().enumerate() {
        let busy = b.effects.modules.iter().any(|m| m.on && !m.off);
        let [was, is] = [
            late(old, old.tracks.len() + i)?,
            late(new, new.tracks.len() + i)?,
        ];
        if busy && was != is {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Everything there is, along a changing tempo. A bounce either sounds the same
/// or says why it cannot be made.
#[test]
fn any_track_is_replaced_by_its_sound_or_says_why_not() -> Result<()> {
    use crate::audio::{bounce::tests::along_a_curve, graph_tests::newer};
    let (mut done, mut wrong, mut moved) = ([0; 3], vec![], 0);
    let mut why: std::collections::BTreeMap<String, usize> = Default::default();
    for seed in 0..if cfg!(debug_assertions) { 3 } else { 36 } {
        let mut s = newer(2_000 + seed)?;
        along_a_curve(&mut s, seed)?;
        // These may be made longer than their audio, which no file can hold.
        for t in s.tracks.iter_mut().filter(|t| t.sequence().is_err()) {
            let slots = t.lane.slots.iter_mut().flatten().flatten();
            slots.for_each(|c| c.len = c.len.min(t.media.frames - c.offset));
        }
        // Solo is a way to listen, and no part of what is printed. A patch that
        // listens to a track which solo keeps silent would hear it there.
        s.tracks.iter_mut().for_each(|t| t.lane.solo = false);
        s.routing.buses.iter_mut().for_each(|b| b.solo = false);
        let was = render(&s)?;
        let point = Point::ALL[seed as usize % 3];
        let count = s.tracks.len();
        for i in (0..count).map(|k| (k + seed as usize / 3) % count) {
            let what = What::Spots(vec![Spot::Track(i)], None);
            let o = order(what, point, Tail::Silent);
            if let Err(e) = s.bounce_length(&o, true) {
                let text = e.to_string();
                *why.entry(text.replace(&s.tracks[i].lane.name, "X"))
                    .or_default() += 1;
                continue;
            }
            if point != Point::Raw && heard_late(&s, i)? {
                *why.entry("A patch hears X late".into()).or_default() += 1;
                continue;
            }
            let new = inside(&s, &o);
            let (now, new) = match new.and_then(|new| Ok((render(&new)?, new))) {
                Ok(both) => both,
                // How long it rings on is only known once it is printed.
                Err(e) if e.to_string().contains("which the tail makes longer") => {
                    *why.entry("A modulator follows the whole song".into())
                        .or_default() += 1;
                    continue;
                }
                Err(e) => {
                    wrong.push(format!("song {seed}, track {i}, {point:?}: {e:#}"));
                    continue;
                }
            };
            let off = |k: usize| (now.get(k).copied().unwrap_or(0.) - was[k]).abs();
            let worst = (0..was.len()).map(off).fold(0f32, f32::max);
            if worst > 1e-4 && waves_move(&s, &new)? {
                *why.entry("A bus with a wave waits for X".into())
                    .or_default() += 1;
                moved += 1;
                continue;
            }
            done[seed as usize % 3] += 1;
            if worst > 1e-4 {
                let at = (0..was.len()).position(|k| off(k) > 1e-4).unwrap_or(0) / 2;
                wrong.push(format!(
                    "song {seed}, track {i}, {point:?}: {worst} from {at} on"
                ));
            }
            // One of each song that can be is enough.
            break;
        }
    }
    println!("{done:?} bounced, others: {why:#?}");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(moved <= 2, "{moved} buses waited");
    assert!(cfg!(debug_assertions) || done.iter().all(|n| *n > 6));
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
    // Through the devices as well. The new clip skips them from now on, and
    // the others still go through.
    let one = order(What::Clips(vec![(0, 1)]), Point::Devices, Tail::Silent);
    let new = inside(&s, &one)?;
    let l = &new.tracks[0].lane;
    assert!(l.clips.len() == 3 && l.clips[1].past && l.sound == s.tracks[0].lane.sound);
    near(&render(&new)?, &was, 1e-5, "one clip and devices");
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
        assert!(s
            .print(&o, true, Path::new("."), &Progress::default())
            .is_err());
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
    let raw = order(
        What::Spots(vec![Spot::Folder(id)], None),
        Point::Raw,
        Tail::None,
    );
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
        assert!(c.audio && c.past && t.sequence().is_ok(), "the clips went along");
        let place = |c: &Clip| (c.start, c.offset, c.len, c.audio);
        let of = |t: &Track| t.lane.clips.iter().map(place).collect::<Vec<_>>();
        assert_eq!(of(t), of(&s.phrased()?.tracks[1]));
        near(&render(&new)?, &render(&s)?, 1e-5, "arrangement");
        let new = beside(&s, &o)?;
        assert!(new.tracks[1].lane.slot(0).is_some() && new.tracks[2].lane.slot(0).is_some());
        assert_eq!(
            new.tracks[2].lane.slot(0).context("slot")?.cue().name,
            "Riff"
        );
    }
    // On a track of audio it stays what it is.
    let from = s.tracks[1].clone();
    let c = from.lane.slot(0).context("slot")?;
    s.paste_slot(&from, c, 0, 1)?;
    let l = &s.tracks[0].lane;
    assert!(l.slot(1).is_some_and(|c| l.keys(c)));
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
    s.tracks[0].lane.curves = vec![line(Param::Volume, 0.2, 0.9), line(Param::Gain, 0.3, 0.8)];
    let late = studio("late");
    assert_eq!(late.latency(Rate::FILE), 100);
    let owner = automation::Owner::Track(0);
    crate::session::hosted::insert(&mut s, owner, late, None)?;
    s.settle_plugins();
    let was = render(&s)?;
    for point in Point::ALL {
        let o = order(What::Spots(vec![Spot::Track(0)], None), point, Tail::Silent);
        // Off by a single sample would be heard here.
        near(
            &render(&inside(&s, &o)?)?,
            &was,
            1e-5,
            &format!("{point:?}"),
        );
        if point != Point::Raw {
            near(
                &render(&beside(&s, &o)?)?,
                &was,
                1e-5,
                &format!("{point:?} beside"),
            );
        }
    }
    Ok(())
}
/// What a plug-in goes on with behind its input is in the bounce, for as long as
/// it says.
#[test]
fn a_plugin_rings_out_in_a_bounce() -> Result<()> {
    let _dir = crate::audio::plugins::tests::setup();
    let mut s = Session {
        master: 1.,
        ..Session::default()
    };
    s.tracks = vec![tone("Short", 0.031)?];
    s.tracks[0].lane.clips = vec![clip(0, 0, 5_000)];
    let owner = automation::Owner::Track(0);
    let ring = crate::audio::plugins::guest_tests::guest("rings");
    let seat = crate::session::hosted::insert(&mut s, owner, ring, None)?;
    for frames in [4_800, 90_000] {
        let p = s.plugin_mut(seat).context("gone")?;
        p.set(1000, frames.into())?;
        *p = p.refresh()?;
        assert_eq!(p.has().tail, frames);
        p.ring = 10;
        let was = render(&s)?;
        assert_eq!(was.len(), (5_000 + frames as usize) * 2);
        assert_ne!(was[was.len() - 4], 0.);
        let o = order(
            What::Spots(vec![Spot::Track(0)], None),
            Point::Devices,
            Tail::Silent,
        );
        for new in [beside(&s, &o)?, inside(&s, &o)?] {
            let now = render(&new)?;
            assert!(now.len() + 8 >= was.len(), "{} of {}", now.len(), was.len());
            near(&now, &was, 1e-5, &format!("{frames} frames"));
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
    assert!(t
        .bounce_length(&order(whole(1), Point::Devices, Tail::None), true)
        .is_ok());
    let mut t = s.clone();
    t.tracks[0]
        .lane
        .clips
        .iter_mut()
        .for_each(|c| c.silent = true);
    assert!(no(&t, &order(whole(0), Point::Raw, Tail::None)).contains("Nothing plays"));
    assert!(no(
        &t,
        &order(What::Clips(vec![(0, 0)]), Point::Raw, Tail::None)
    )
    .contains("silenced"));
    assert!(no(
        &s,
        &order(What::Slots(vec![(0, 9)]), Point::Raw, Tail::None)
    )
    .contains("slot"));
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
    assert!(
        quiet > 24_000 && quiet < 24_000 + bounce::CEILING,
        "{quiet}"
    );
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
/// A ramp of the tempo and other meters on the way, with everything moved
/// along.
fn winding() -> Result<Session> {
    use crate::session::tempo::{parts, Bpm, Meter, Point as At};
    let mut s = song()?;
    let mut again = s.tracks[1].lane.clips[0].clone();
    again.start = 96_000;
    s.tracks[1].lane.clips.push(again);
    let point = |beat, bpm: f64, ramp| At {
        at: parts(beat),
        bpm: Bpm::near(bpm),
        ramp,
    };
    let meter = |beat, over, under| Meter {
        at: parts(beat),
        over,
        under,
    };
    s.retime(
        &[
            point(0., 120., false),
            point(1., 120., true),
            point(6., 71.5, false),
        ],
        &[meter(0., 3, 4), meter(3., 6, 8), meter(9., 5, 16)],
    )?;
    s.refit_audio()?;
    s.check_whole()?;
    assert!(s.tracks[1].flows());
    Ok(s)
}
#[test]
fn bounces_keep_to_a_tempo_that_changes() -> Result<()> {
    let s = winding()?;
    let was = render(&s)?;
    let span = (s.ahead(0, 1.5), s.ahead(0, 5.25));
    for i in 0..2 {
        for point in Point::ALL {
            for range in [None, Some(span)] {
                let o = order(
                    What::Spots(vec![Spot::Track(i)], range),
                    point,
                    Tail::Silent,
                );
                let new = inside(&s, &o)?;
                assert!(!new.tracks[i].flows());
                near(
                    &render(&new)?,
                    &was,
                    1e-5,
                    &format!("track {i}, {point:?}, {range:?}"),
                );
                // A range ends in the devices it goes through.
                if point != Point::Raw && range.is_none() {
                    near(
                        &render(&beside(&s, &o)?)?,
                        &was,
                        1e-5,
                        &format!("{i} beside"),
                    );
                }
            }
        }
    }
    // Bars of a tail are those that follow, however long they are.
    let len = |tail| -> Result<(u64, u64)> {
        let o = order(What::Clips(vec![(0, 0)]), Point::Raw, tail);
        let takes = print(&s, &o, false)?;
        let print = &takes[0].printed.prints[0];
        Ok((print.from, print.from + print.len()))
    };
    let (from, end) = len(Tail::None)?;
    let clip = &s.tracks[0].lane.clips[0];
    assert_eq!((from, end), (clip.start, clip.end()));
    let end = s.quarters(0, end);
    assert!(end < 3.);
    for (n, beats) in [(1, 3.), (2, 6.), (3, 7.25)] {
        let after = s.quarters(0, len(Tail::Bars(n))?.1);
        assert!(
            (after - end - beats).abs() < 1e-3,
            "{n} bars: {}",
            after - end
        );
    }
    Ok(())
}
/// A loop is as long as it was, and nothing comes in its place while it is
/// printed.
#[test]
fn slots_are_bounced_at_one_tempo_and_keep_what_follows_them() -> Result<()> {
    use crate::session::launcher::After;
    let mut s = winding()?;
    let mut c = s.tracks[1].lane.clips[0].clone();
    c = c.loose(s.tracks[1].sequence()?.bpm, 0);
    c.set_cue(|q| (q.looped, q.name) = (true, "Riff".into()));
    let mut other = c.clone();
    other.offset = 20_000;
    other.len -= 20_000;
    s.put_slot(1, 0, Some(c.clone()))?;
    s.put_slot(1, 1, Some(other))?;
    let sound = |s: &Session| -> Result<(Vec<f32>, Clip)> {
        let o = order(What::Slots(vec![(1, 0)]), Point::Devices, Tail::Silent);
        let new = beside(s, &o)?;
        let c = new.tracks[2].lane.slot(0).context("slot")?.clone();
        Ok((new.tracks[2].media.samples(c.offset, c.len)?, c))
    };
    let (plain, new) = sound(&s)?;
    assert_eq!((new.len, new.loop_range()), (c.len, c.loop_range()));
    let mut chain = s.clone();
    let slots = chain.tracks[1].lane.slots.iter_mut().flatten().flatten();
    slots.for_each(|c| {
        c.set_cue(|q| {
            q.then(Some(After::Next));
            q.beats = 1;
        })
    });
    chain.tracks[1].lane.follow = 2;
    let (same, new) = sound(&chain)?;
    assert!(same == plain);
    assert_eq!((new.cue().next, new.cue().beats), (Some(After::Next), 1));
    // The same as in a song that never changes its tempo.
    let (even, _) = sound(&s.at_one_tempo()?)?;
    assert!(even == plain);
    Ok(())
}
#[test]
fn notes_are_joined_along_a_tempo_that_changes() -> Result<()> {
    use crate::session::{join::Pieces, stretch::Progress};
    let mut s = winding()?;
    s.tracks[1].lane.clips[0].comment = "One".into();
    s.tracks[1].lane.clips[1].comment = "Two".into();
    let was = render(&s)?;
    let end = s.tracks[1].lane.clips[1].end();
    // Between two notes, as one that is cut begins anew.
    let cut = s.ahead(0, 2.95);
    for (what, clips) in [(Pieces::Clips(vec![0, 1]), 1), (Pieces::Range(cut, end), 2)] {
        let mut new = s.clone();
        let j = s.join(1, &what, &Progress::default())?;
        let at = j.clip;
        new.place_joined(j)?;
        new.conform()?;
        new.check_whole()?;
        let l = &new.tracks[1].lane;
        assert_eq!(l.clips.len(), clips, "{what:?}");
        assert!(l.clips[at].flow.is_some() && new.tracks[1].sequence().is_ok());
        assert_eq!(l.clips[at].comment, "One\nTwo");
        assert!(l.clips[at].end().abs_diff(end) <= 1);
        near(&render(&new)?, &was, 2e-2, &format!("{what:?}"));
    }
    Ok(())
}
#[test]
fn the_crossfader_and_the_cue_stay_ahead_of_a_bounce() -> Result<()> {
    use crate::audio::master::Side;
    let mut s = song()?;
    let bus = s.routing.add("Group")?;
    s.tracks[1].lane.routing.output = Output::Bus(bus);
    s.tracks[0].lane.routing.side = Some(Side::A);
    s.tracks[0].lane.routing.cue = true;
    s.tracks[2].lane.routing.side = Some(Side::B);
    let b = s.routing.buses.iter_mut().find(|b| b.id == bus);
    let b = b.context("bus")?;
    (b.side, b.cue, b.gain) = (Some(Side::B), true, 0.7);
    s.routing.master.curves = vec![Curve {
        param: Param::Crossfade,
        label: String::new(),
        points: vec![
            automation::Point::new(0, 0.2, Shape::Linear),
            automation::Point::new(60_000, 0.9, Shape::Linear),
        ],
    }];
    let was = render(&s)?;
    let at = |spots: Vec<Spot>, point| order(What::Spots(spots, None), point, Tail::Silent);
    for point in [Point::Devices, Point::Strip] {
        for (spot, new_at, side) in [(Spot::Track(0), 1, Side::A), (Spot::Bus(bus), 3, Side::B)] {
            let new = beside(&s, &at(vec![spot], point))?;
            let r = &new.tracks[new_at].lane.routing;
            assert_eq!((r.side, r.cue), (Some(side), false));
            near(&render(&new)?, &was, 1e-5, &format!("{spot:?}, {point:?}"));
        }
        let new = inside(&s, &at(vec![Spot::Track(0)], point))?;
        let r = &new.tracks[0].lane.routing;
        assert_eq!((r.side, r.cue), (Some(Side::A), true));
        near(&render(&new)?, &was, 1e-5, &format!("{point:?} in place"));
    }
    // Two sides that came together have been through it.
    let (id, _) = s.fold_tracks(&[0, 2], "Both")?;
    let own = s.folder(id).map_or(0, |f| f.bus);
    if own != 0 {
        routing::remove_bus(&mut s, own)?;
        s.folders.iter_mut().for_each(|f| f.bus = 0);
    }
    // The kick does not duck the others once it is muted.
    s.tracks
        .iter_mut()
        .for_each(|t| t.lane.routing.dynamics.key = Key::None);
    let was = render(&s)?;
    let new = beside(&s, &at(vec![Spot::Folder(id)], Point::Strip))?;
    let made = new.tracks.iter().find(|t| t.lane.name.starts_with("Both"));
    assert_eq!(made.context("new")?.lane.routing.side, None);
    near(&render(&new)?, &was, 1e-5, "a folder without a bus");
    Ok(())
}
#[test]
fn what_is_deactivated_stays_out_and_what_was_printed_rests() -> Result<()> {
    let _dir = crate::audio::plugins::tests::setup();
    let s = song()?;
    let whole = |i| What::Spots(vec![Spot::Track(i)], None);
    let mut off = s.clone();
    off.tracks[1].lane.rest.track = true;
    let o = order(whole(1), Point::Devices, Tail::None);
    let why = off.bounce_length(&o, false).unwrap_err().to_string();
    assert!(why.contains("Keys is deactivated"), "{why}");
    // Among others it is left out.
    let both = What::Spots(vec![Spot::Track(0), Spot::Track(1)], None);
    let takes = print(&off, &order(both, Point::Devices, Tail::None), false)?;
    assert_eq!(takes.len(), 1);
    let mut off = s.clone();
    off.tracks[1].lane.rest.instrument = true;
    let why = off.bounce_length(&o, false).unwrap_err().to_string();
    assert!(why.contains("instrument"), "{why}");
    let mut off = s.clone();
    off.tracks[0].lane.clips[1].off = true;
    let clips = order(What::Clips(vec![(0, 1)]), Point::Raw, Tail::None);
    assert!(off.bounce_length(&clips, false).is_err());
    let new = inside(&off, &order(whole(0), Point::Devices, Tail::Silent))?;
    near(&render(&new)?, &render(&off)?, 1e-5, "a clip that is off");
    let left = new.tracks[0].lane.clips.iter().filter(|c| c.off);
    assert_eq!(left.count(), 1);

    // Everything on a track that plays a hosted instrument.
    let mut s = s;
    let l = &mut s.tracks[1].lane;
    l.plugin = Some(studio("midi"));
    l.chain = vec![Device::new(Fx::Filter), Device::new(Fx::Drive)];
    l.chain[1].enabled = false;
    l.sound.insert(None, Module::new(Kind::Eq))?;
    l.sound.insert(None, Module::new(Kind::Eq))?;
    l.sound.modules[1].on = false;
    l.sound.enabled = true;
    s.settle_plugins();
    let was = render(&s)?;
    assert!(was.iter().any(|x| x.abs() > 1e-3));
    let new = inside(&s, &order(whole(1), Point::Devices, Tail::Silent))?;
    near(&render(&new)?, &was, 1e-5, "a hosted instrument");
    let l = &new.tracks[1].lane;
    // None of it is loaded any more, and all of it is as it was.
    let owner = automation::Owner::Track(1);
    let awake = new.awake();
    assert!(!awake.seats().iter().any(|s| s.1 && s.0.owner == owner));
    assert!(l.rest.plugin && !l.rest.track && !l.hollow());
    let on: Vec<_> = l.chain.iter().map(|d| (d.enabled, d.off)).collect();
    assert_eq!(on, [(true, true), (false, true)]);
    let on: Vec<_> = l.sound.modules.iter().map(|m| (m.on, m.off)).collect();
    assert_eq!(on, [(true, true), (false, true)]);
    Ok(())
}
#[test]
fn tracks_that_follow_its_notes_keep_a_track_from_being_replaced() -> Result<()> {
    use crate::audio::modulation::{Kind as Mover, Modulator};
    let plain = song()?;
    let o = order(
        What::Spots(vec![Spot::Track(1)], None),
        Point::Devices,
        Tail::Silent,
    );
    plain.bounce_length(&o, true)?;
    let mut fits = plain.clone();
    let Key::Track(id) = routing::track_key(&mut fits, 1)? else {
        unreachable!()
    };
    let mut starts = fits.clone();
    let mut other = keys("Fits")?;
    let q = other.lane.sequence.as_mut().unwrap();
    q.fx.0 = vec![notefx::Device::new(notefx::Kind::ChordFit).with(1, id as i16)];
    fits.tracks.push(other);
    let mut m = Modulator::new(Mover::Cue, Home::Track);
    m.key = id;
    starts.tracks[0].lane.modulation.add(m)?;
    for mut s in [fits, starts] {
        s.check_whole()?;
        let why = s.bounce_length(&o, true).unwrap_err();
        assert!(
            why.to_string().contains("follow the notes of Keys"),
            "{why}"
        );
        // Beside it, the notes go on.
        assert_eq!(beside(&s, &o)?.tracks.len(), s.tracks.len() + 1);
        // A device that is switched off asks for nothing.
        for t in &mut s.tracks {
            t.lane.modulation.list.iter_mut().for_each(|m| m.on = false);
            let fx = t.lane.sequence.iter_mut().flat_map(|q| &mut q.fx.0);
            fx.for_each(|d| d.on = false);
        }
        s.bounce_length(&o, true)?;
    }
    Ok(())
}
#[test]
fn modulators_that_need_notes_are_not_left_without_them() -> Result<()> {
    use crate::audio::modulation::{Kind as Mover, Modulator};
    let mut s = song()?;
    let all = &mut s.tracks[1].lane.modulation;
    let id = all.add(Modulator::new(Mover::Adsr, Home::Instrument))?;
    all.connect(id, 0, Param::Volume, -0.5, String::new())?;
    s.check_whole()?;
    let was = render(&s)?;
    let at = |point| order(What::Spots(vec![Spot::Track(1)], None), point, Tail::Silent);
    let why = s.bounce_length(&at(Point::Devices), true).unwrap_err();
    assert!(why.to_string().contains("after the fader"), "{why}");
    assert!(s.moves_along(&at(Point::Devices)).is_err());
    let o = at(Point::Strip);
    s.moves_along(&o)?;
    near(&render(&inside(&s, &o)?)?, &was, 1e-5, "in place");
    near(&render(&beside(&s, &o)?)?, &was, 1e-5, "beside");
    // One that keeps time by itself goes on, though its home rests.
    let l = &mut s.tracks[1].lane;
    l.sound.insert(None, Module::new(Kind::Eq))?;
    l.sound.enabled = true;
    l.modulation = Default::default();
    let home = Home::Module(l.sound.modules[0].id);
    let id = l.modulation.add(Modulator::new(Mover::Lfo, home))?;
    l.modulation
        .connect(id, 0, Param::Volume, -0.5, String::new())?;
    s.check_whole()?;
    let was = render(&s)?;
    let new = inside(&s, &at(Point::Devices))?;
    assert_eq!(new.tracks[1].lane.modulation.list[0].home, Home::Track);
    near(&render(&new)?, &was, 1e-5, "a slow wave");
    Ok(())
}
/// A patch may sound where no clip is, and a device that looks ahead is heard
/// before its clip. Both are part of what takes the place of the track.
#[test]
fn a_track_is_replaced_with_what_it_sounds_outside_of_its_clips() -> Result<()> {
    use crate::audio::modular::{Cable, Kind as Part, Node, Patch};
    let mut s = song()?;
    s.tracks.truncate(1);
    let start = |s: &Session| -> Vec<_> {
        let clips = &s.tracks[0].lane.clips;
        clips.iter().map(|c| (c.start, c.end())).collect()
    };
    let was = start(&s);
    // Nothing is heard ahead of these clips, so they begin where they did.
    let o = order(
        What::Spots(vec![Spot::Track(0)], None),
        Point::Devices,
        Tail::Silent,
    );
    let new = start(&inside(&s, &o)?);
    let same = new.iter().zip(&was).all(|(a, b)| a.0 == b.0 && a.1 >= b.1);
    assert!(same && new.len() == 3, "{new:?}");

    let mut linear = s.clone();
    let mut m = Module::new(Kind::Contour);
    m.params[7..23].fill(-40.);
    linear.tracks[0].lane.sound.insert(None, m)?;
    let l = &mut linear.tracks[0].lane;
    l.clips.truncate(1);
    l.clips[0].start = 6_000;
    l.clips[0].set_cue(|q| {
        (q.loop_start, q.loop_len, q.entry) = (1_000, 8_000, 500);
        q.name = "Riff".into();
    });
    let new = inside(&linear, &o)?;
    near(&render(&new)?, &render(&linear)?, 1e-5, "ahead of the clip");
    let c = &new.tracks[0].lane.clips[0];
    let lead = 6_000 - c.start;
    assert!((1..2_048).contains(&lead), "{lead}");
    let q = c.cue();
    let at = (q.loop_start, q.loop_len, q.entry, q.name.as_str());
    assert_eq!(at, (1_000 + lead, 8_000, 500 + lead, "Riff"));

    // A tone that is always there, below a song that goes on for longer.
    let mut drone = song()?;
    drone.tracks[0].lane.clips = vec![clip(20_000, 0, 4_000), clip(60_000, 0, 1_000)];
    drone.tracks[0].lane.modular = Patch {
        enabled: true,
        nodes: (0..)
            .zip([Part::Input, Part::Triangle, Part::Output])
            .map(|(id, kind)| Node {
                id,
                ..Node::new(kind)
            })
            .collect(),
        cables: vec![Cable {
            from: 1,
            output: 0,
            to: 2,
            input: 0,
            amount: 0.3,
        }],
        ..Patch::default()
    };
    // It keeps its pitch, so it waits for no key.
    drone.tracks[0].lane.modular.nodes[1].params[3] = 1.;
    drone.tracks[2].lane.clips[1].start = 300_000;
    let was = render(&drone)?;
    assert!(was[..2_000].iter().any(|x| x.abs() > 1e-3));
    let late = &was[500_000..580_000];
    assert!(late.iter().any(|x| x.abs() > 1e-3));
    for point in [Point::Devices, Point::Strip] {
        let o = order(What::Spots(vec![Spot::Track(0)], None), point, Tail::Silent);
        let new = inside(&drone, &o)?;
        near(&render(&new)?, &was, 1e-5, &format!("a drone, {point:?}"));
        // The wave rises from nothing.
        assert!(start(&new)[0].0 < 10);
    }
    // Asked for no tail, it plays where the clips are and nowhere else.
    let o = order(
        What::Spots(vec![Spot::Track(0)], None),
        Point::Devices,
        Tail::None,
    );
    let new = start(&inside(&drone, &o)?);
    assert_eq!(new, [(20_000, 24_000), (60_000, 61_000)]);
    Ok(())
}
/// What ducks by a track ahead of its fader would have the fader in its key.
#[test]
fn a_key_ahead_of_the_fader_keeps_the_fader_out_of_the_sound() -> Result<()> {
    let mut s = song()?;
    s.tracks[2].lane.volume = 0.2;
    let kick = |point| order(What::Spots(vec![Spot::Track(2)], None), point, Tail::Silent);
    // Behind the fader the key has it in any case.
    let was = render(&s)?;
    near(
        &render(&inside(&s, &kick(Point::Strip))?)?,
        &was,
        1e-5,
        "behind",
    );
    let hall = s.routing.add("Hall")?;
    let key = s.tracks[0].lane.routing.dynamics;
    let mut on_bus = s.clone();
    let bus = on_bus.routing.buses.iter_mut().find(|b| b.id == hall);
    bus.context("bus")?.dynamics = Dynamics { pre: true, ..key };
    s.tracks[0].lane.routing.dynamics.pre = true;
    for s in [s, on_bus] {
        let was = render(&s)?;
        let why = inside(&s, &kick(Point::Strip)).err().context("printed")?;
        assert!(why.to_string().contains("ahead of its fader"), "{why}");
        near(
            &render(&inside(&s, &kick(Point::Devices))?)?,
            &was,
            1e-5,
            "ahead",
        );
    }
    Ok(())
}
/// The sidechain of another track or of a bus that listens ahead of the fader
/// would hear the fader once that is printed.
#[test]
fn a_sidechain_ahead_of_the_fader_is_not_given_another_sound() -> Result<()> {
    let mut plain = song()?;
    let own = routing::track_key(&mut plain, 0)?;
    let hall = plain.routing.add("Hall")?;
    let all = |point| order(What::Spots(vec![Spot::Track(0)], None), point, Tail::Silent);
    let key = |pre| Dynamics {
        key: own,
        pre,
        threshold_db: -40.,
        ..Default::default()
    };
    type Give = fn(&mut Session, Dynamics);
    let track: Give = |s, d| s.tracks[1].lane.routing.dynamics = d;
    let bus: Give = |s, d| {
        let hall = s.routing.buses.iter_mut().find(|b| b.name == "Hall");
        hall.unwrap().dynamics = d;
    };
    for (what, change) in [("track", track), ("bus", bus)] {
        let mut s = plain.clone();
        s.tracks[1].lane.routing.output = Output::Bus(hall);
        change(&mut s, key(true));
        s.check_whole()?;
        let why = s.bounce_length(&all(Point::Strip), true).unwrap_err();
        assert!(why.to_string().contains("ahead of its fader"), "{what}: {why}");
        let was = render(&s)?;
        let new = render(&inside(&s, &all(Point::Devices))?)?;
        near(&new, &was, 1e-5, what);
        // Behind the fader it hears the same as before.
        change(&mut s, key(false));
        let was = render(&s)?;
        let new = render(&inside(&s, &all(Point::Strip))?)?;
        near(&new, &was, 1e-5, what);
    }
    Ok(())
}
/// A send ahead of the fader would get what is behind it once that is printed.
#[test]
fn a_send_ahead_of_the_fader_keeps_the_fader_out_of_the_sound() -> Result<()> {
    let mut s = song()?;
    let hall = s.routing.add("Hall")?;
    let send = |pre| routing::Send {
        bus: hall,
        level: 0.5,
        pre,
    };
    let all = |spot, point| order(What::Spots(vec![spot], None), point, Tail::Silent);
    let track = |point| all(Spot::Track(0), point);
    s.tracks[0].lane.routing.sends = vec![send(true)];
    let was = render(&s)?;
    let why = s.bounce_length(&track(Point::Strip), true).unwrap_err();
    assert!(why.to_string().contains("before the fader"), "{why}");
    assert!(s.moves_along(&track(Point::Strip)).is_err());
    let before = track(Point::Devices);
    s.moves_along(&before)?;
    near(&render(&inside(&s, &before)?)?, &was, 1e-5, "in place");
    near(&render(&beside(&s, &before)?)?, &was, 1e-5, "beside");
    // Behind the fader, or with a fader that does nothing, it can be printed.
    for change in [
        |l: &mut Lane| l.routing.sends[0].pre = false,
        |l: &mut Lane| (l.volume, l.pan) = (1., 0.),
    ] {
        let mut s = s.clone();
        change(&mut s.tracks[0].lane);
        let was = render(&s)?;
        s.moves_along(&track(Point::Strip))?;
        near(
            &render(&inside(&s, &track(Point::Strip))?)?,
            &was,
            1e-5,
            "behind",
        );
    }
    // The same for a bus.
    let group = s.routing.add("Group")?;
    s.tracks[1].lane.routing.output = Output::Bus(group);
    let b = s.routing.buses.iter_mut().find(|b| b.id == group);
    let b = b.context("bus")?;
    (b.gain, b.sends) = (0.5, vec![send(true)]);
    let bus = |point| all(Spot::Bus(group), point);
    assert!(s.moves_along(&bus(Point::Strip)).is_err());
    s.moves_along(&bus(Point::Devices))?;
    Ok(())
}
/// A sidechain turns down what is in the room too, so the two are printed
/// together or not at all.
#[test]
fn the_room_is_not_left_behind_a_sidechain() -> Result<()> {
    let mut s = song()?;
    s.tracks[0].lane.send = 0.6;
    let was = render(&s)?;
    let at = |point| order(What::Spots(vec![Spot::Track(0)], None), point, Tail::Silent);
    let why = s.bounce_length(&at(Point::Devices), true).unwrap_err();
    assert!(why.to_string().contains("after the fader"), "{why}");
    assert!(s.moves_along(&at(Point::Devices)).is_err());
    for point in [Point::Raw, Point::Strip] {
        s.moves_along(&at(point))?;
        near(&render(&inside(&s, &at(point))?)?, &was, 1e-5, "in place");
    }
    // Either of them alone is no trouble.
    for change in [
        |l: &mut Lane| l.send = 0.,
        |l: &mut Lane| l.routing.dynamics.key = Key::None,
    ] {
        let mut s = s.clone();
        change(&mut s.tracks[0].lane);
        let was = render(&s)?;
        let new = inside(&s, &at(Point::Devices))?;
        near(&render(&new)?, &was, 1e-5, "one of them");
    }
    Ok(())
}
/// Curves that notes carry are gone with the notes, so what they move has to be
/// in the sound that takes their place.
#[test]
fn curves_that_notes_carry_are_in_the_bounce_or_it_is_refused() -> Result<()> {
    use crate::{audio::automation::Point as Mark, session::carried::Trace};
    let mut s = song()?;
    let l = &mut s.tracks[1].lane;
    l.sound.insert(None, Module::new(Kind::Compressor))?;
    l.sound.enabled = true;
    let ratio = Param::Module {
        module: l.sound.modules[0].id,
        kind: Kind::Compressor,
        param: 1,
    };
    let plain = render(&s)?;
    let with = |to: &Param| -> Result<Session> {
        let mut s = s.clone();
        let mut q = s.tracks[1].sequence()?;
        let ends = [(0, 0.9), (200, 0.1)].map(|(at, v)| Mark::new(at, v, Shape::Linear));
        let t = Trace {
            amount: 0.6,
            points: ends.to_vec(),
            len: 200,
            ..Trace::new(to.clone(), String::new())
        };
        let c = crate::session::carried::Carry::new(vec![t], false)?;
        q.notes.iter_mut().for_each(|n| n.expression.carry = c);
        let l = &s.tracks[1].lane;
        let (voice, swing) = (l.voice, l.swing);
        s.resequence(1, q, voice, swing)?;
        Ok(s)
    };
    // The first point that has all of it, and whatever is behind that.
    for (to, first) in [(ratio, Point::Devices), (Param::Volume, Point::Strip)] {
        let s = with(&to)?;
        let was = render(&s)?;
        assert!(was.iter().zip(&plain).any(|(a, b)| (a - b).abs() > 1e-3), "{to:?}");
        let mut there = false;
        for point in Point::ALL {
            there |= point == first;
            let o = order(What::Spots(vec![Spot::Track(1)], None), point, Tail::Silent);
            match s.bounce_length(&o, true) {
                Ok(_) => assert!(there, "{to:?} {point:?}"),
                Err(why) => {
                    let why = why.to_string();
                    assert!(!there && why.contains("Event curves of Keys move"), "{why}");
                    continue;
                }
            }
            near(&render(&inside(&s, &o)?)?, &was, 1e-5, &format!("{to:?}, {point:?}"));
        }
    }
    Ok(())
}

/// A modulator can follow how far the song is between its ends. What rings on
/// past the end of the last clip would make the song longer.
#[test]
fn a_tail_does_not_make_the_song_longer_for_who_follows_it() -> Result<()> {
    use crate::audio::modulation::{Input, Kind as Mover, Modulator};
    let mut s = song()?;
    let all = &mut s.tracks[2].lane.modulation;
    let id = all.add(Modulator::new(Mover::Song, Home::Track))?;
    let place = |s: &mut Session, output| {
        let all = &mut s.tracks[2].lane.modulation;
        all.list[0].routes.clear();
        all.connect(id, output, Param::Balance, 0.5, String::new())
    };
    let lead = |tail| order(What::Spots(vec![Spot::Track(0)], None), Point::Devices, tail);
    let refused = |s: &Session| {
        let error = inside(s, &lead(Tail::Silent)).err().map(|e| e.to_string());
        error.is_some_and(|e| e.starts_with("A modulator of Kick follows the whole song"))
    };
    // Bars and beats do not ask where the song ends.
    place(&mut s, 1)?;
    let new = inside(&s, &lead(Tail::Silent))?;
    assert!(new.end() > s.end());
    place(&mut s, 0)?;
    assert!(refused(&s));
    // Without a tail the song stays as long as it was.
    assert_eq!(inside(&s, &lead(Tail::None))?.end(), s.end());
    // What another modulator takes in counts as well, and one that is off not.
    let mut other = Modulator::new(Mover::Hold, Home::Track);
    other.inputs[0] = Some(Input {
        modulator: id,
        output: 0,
    });
    s.tracks[2].lane.modulation.list[0].routes.clear();
    inside(&s, &lead(Tail::Silent))?;
    s.tracks[2].lane.modulation.add(other)?;
    assert!(refused(&s));
    s.tracks[2].lane.modulation.list[0].on = false;
    inside(&s, &lead(Tail::Silent))?;
    Ok(())
}

#[path = "alone_tests.rs"]
mod alone_tests;
