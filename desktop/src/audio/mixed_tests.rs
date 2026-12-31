// SPDX-License-Identifier: GPL-3.0-or-later
//! Clips of notes and clips of audio on one track, against the same clips on
//! tracks of their own: where they are added, in which order, how late, and
//! what the notes know of it.
use super::{
    graph_tests::{assert_same, noise},
    tests::render,
    *,
};
use session::{
    elastic::Edit,
    notefx::{Device as Effect, Kind as Note},
    rig::{Kind as Many, Rig},
    stretch::{Mode, Progress},
    takes::Place,
    Clip, Device, Lane, Track as Song, Voice,
};

/// A track of notes with room for more bars than it plays.
fn keys(bars: u32) -> Result<Song> {
    let notes = (0..bars * 4).map(|i| (i as u8, 48 + (i * 5 % 24) as u8, 90)).collect();
    session::synth(120, notes, Voice::Saw, 0)
}
/// Two clips of audio, one of them over the notes and one behind them.
fn sounds() -> Result<Song> {
    let mut t = noise(60_000, 5)?;
    let c = t.lane.clips[0].clone();
    let part = |start, offset, len| Clip {
        start,
        offset,
        len,
        ..c.clone()
    };
    t.lane.clips = vec![part(7_001, 3_000, 20_000), part(90_000, 500, 30_011)];
    t.lane.clips[0].fade_in = Some((3_000, 5_000));
    t.lane.clips[0].level.gain = 0.7;
    Ok(t)
}
/// The clips of both on the first track.
pub(crate) fn joined(mut keys: Song, sounds: Song) -> Result<Song> {
    let bpm = keys.sequence()?.bpm;
    keys.join_kinds(sounds, bpm)?;
    assert!(keys.lane.mixed());
    Ok(keys)
}
/// Everything at its own level, in the middle: there a fader changes nothing,
/// so that a sum is the same to the bit ahead of it and behind it.
fn songs(mut tracks: Vec<Song>) -> Session {
    for t in &mut tracks {
        (t.lane.volume, t.lane.pan) = (1., 0.);
    }
    Session {
        master: 1.,
        tracks,
        ..Session::default()
    }
}
/// The same song with both kinds on one track and on two.
fn parted(a: Song, b: Song) -> Result<(Session, Session)> {
    let one = songs(vec![joined(a.clone(), b.clone())?]);
    Ok((one, songs(vec![a, b])))
}
fn pair() -> Result<(Session, Session)> {
    parted(keys(1)?, sounds()?)
}
#[track_caller]
fn same(a: &[f32], b: &[f32], what: &str) {
    assert!(a.iter().any(|x| x.abs() > 1e-3), "{what}: silent");
    assert_eq!(a.len(), b.len(), "{what}");
    let apart = a.iter().zip(b).position(|(a, b)| a != b);
    let there = |x: &[f32]| apart.map(|i| (i / 2, x[i]));
    assert_eq!(there(a), there(b), "{what}");
}

#[test]
fn both_kinds_on_one_track_sound_as_on_two() -> Result<()> {
    let (mut one, mut two) = pair()?;
    same(&render(&one)?, &render(&two)?, "plain");
    // Faders that only move the exponent change nothing about a sum.
    for t in one.tracks.iter_mut().chain(&mut two.tracks) {
        t.lane.volume = 0.5;
    }
    same(&render(&one)?, &render(&two)?, "with a fader");
    // Any other factor rounds a sum in its own way, and no more than that.
    for t in one.tracks.iter_mut().chain(&mut two.tracks) {
        (t.lane.volume, t.lane.pan) = (0.83, 0.2);
    }
    let (a, b) = (render(&one)?, render(&two)?);
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 2e-7));
    Ok(())
}
/// While only one of the kinds is heard there is nothing to add up, so any
/// chain and fader makes the same of it.
#[test]
fn clips_apart_from_each_other_sound_as_on_two_tracks() -> Result<()> {
    let (mut one, mut two) = pair()?;
    for s in [&mut one, &mut two] {
        for t in &mut s.tracks {
            for c in &mut t.lane.clips {
                c.start += if t.lane.name == "Noise" || c.audio { 200_000 } else { 0 };
            }
            t.lane.chain = vec![Device::new(Fx::Drive)];
            (t.lane.volume, t.lane.pan) = (0.83, 0.2);
        }
    }
    same(&render(&one)?, &render(&two)?, "apart");
    Ok(())
}
/// Whatever is done to the clips of either kind, and whatever plays the notes.
#[test]
fn every_way_to_play_either_kind_is_kept() -> Result<()> {
    let check = |what: &str, a: &Song, b: &Song| -> Result<()> {
        let (one, two) = parted(a.clone(), b.clone())?;
        same(&render(&one)?, &render(&two)?, what);
        // It plays as it is exported, on any number of threads, launched or
        // not.
        assert!(assert_same(&one, 3, 30_000, 1)?, "{what}: silent");
        Ok(())
    };
    let (a, b) = (keys(1)?, sounds()?);
    // The audio.
    for mode in Mode::ALL {
        let mut s = songs(vec![b.clone()]);
        s.elastic(0, 0, Edit::Mode(mode))?;
        s.elastic(0, 0, Edit::Length(27_000))?;
        if mode != Mode::Raw {
            s.elastic(0, 0, Edit::Pitch(300))?;
        }
        check(&format!("{mode:?}"), &a, &s.tracks[0])?;
    }
    let mut turned = songs(vec![b.clone()]);
    turned.edit_events(0, Place::Clip(0), &[], &session::events::Op::Open, &Progress::default())?;
    check("events", &a, &turned.tracks[0])?;
    // The notes: effects, one of which is early, and more voices than one.
    for (what, fx) in [
        ("early", Effect::new(Note::Humanize).with(0, 40).with(1, 0)),
        ("steps", Effect::new(Note::Arpeggiator)),
        ("echo", Effect::new(Note::Echo)),
    ] {
        let mut a = a.clone();
        let mut seq = a.sequence()?;
        seq.fx.0.push(fx);
        a.lane.sequence = Some(seq);
        a.lane.notes.clear();
        check(what, &a, &b)?;
    }
    // Instruments that take their time. The audio waits for them.
    for kind in [Many::Layers, Many::Selector] {
        let mut a = a.clone();
        let mut late = Lane {
            voice: Voice::Saw,
            ..Lane::cell("Late".into())
        };
        late.sound.enabled = true;
        late.sound.insert(None, sound::Module::new(sound::Kind::PitchPlus))?;
        let mut rig = Rig::new(kind);
        rig.cells.clear();
        rig.add(late);
        a.lane.rig = Some(Box::new(rig));
        check(&format!("{kind:?}"), &a, &b)?;
    }
    let mut a = a.clone();
    a.lane.modular = modular::Patch::preset(3);
    check("a patch with a voice", &a, &b)?;
    Ok(())
}

/// A device that is not linear hears the sum, not one kind after the other.
#[test]
fn one_chain_treats_the_sum_of_both() -> Result<()> {
    let (mut one, mut two) = pair()?;
    // What the track has ahead of its devices, as one clip.
    let pcm = render(&one)?;
    let mut sum = songs(vec![session::create("Sum".into(), |w| {
        pcm.iter().try_for_each(|x| Ok(w.write_sample(*x)?))
    })?]);
    let mut drive = sound::Module::new(sound::Kind::Saturator);
    drive.on = true;
    for s in [&mut one, &mut two, &mut sum] {
        for t in &mut s.tracks {
            t.lane.sound.enabled = true;
            t.lane.sound.insert(None, drive.clone())?;
            t.lane.chain = vec![Device::new(Fx::Drive)];
        }
    }
    let (got, want) = (render(&one)?, render(&sum)?);
    let n = got.len().min(want.len());
    same(&got[..n], &want[..n], "the sum");
    let apart = render(&two)?;
    let far = got.iter().zip(&apart).any(|(a, b)| (a - b).abs() > 1e-3);
    assert!(far, "a chain for each kind does something else");
    Ok(())
}

/// A clip that has been through the devices comes in behind all of them.
#[test]
fn a_clip_that_was_bounced_with_the_devices_skips_them() -> Result<()> {
    let wet = |s: &mut Session| -> Result<()> {
        let l = &mut s.tracks[0].lane;
        l.sound.enabled = true;
        l.sound.insert(None, sound::Module::new(sound::Kind::PitchPlus))?;
        l.chain = vec![Device::new(Fx::Drive)];
        Ok(())
    };
    let (mut one, mut two) = pair()?;
    wet(&mut one)?;
    wet(&mut two)?;
    let through = render(&one)?;
    for c in one.tracks[0].lane.clips.iter_mut().filter(|c| c.audio) {
        c.past = true;
    }
    let around = render(&one)?;
    same(&around, &render(&two)?, "past the devices");
    assert!(through != around);
    assert!(assert_same(&one, 5, 30_000, 1)?);
    // On a track without notes, too.
    let mut plain = songs(vec![sounds()?]);
    let want = render(&plain)?;
    wet(&mut plain)?;
    plain.tracks[0].lane.clips.iter_mut().for_each(|c| c.past = true);
    let got = render(&plain)?;
    let n = got.len().min(want.len());
    same(&got[..n], &want[..n], "a track of audio");
    assert!(got[n..].iter().all(|x| *x == 0.));
    Ok(())
}

/// Notes that nothing plays are silent. Clips of audio beside them are not.
#[test]
fn a_track_without_an_instrument_plays_its_audio_alone() -> Result<()> {
    let (mut one, two) = pair()?;
    one.tracks[0].lane.rest.instrument = true;
    let got = render(&one)?;
    let want = render(&songs(vec![two.tracks[1].clone()]))?;
    let n = got.len().min(want.len());
    same(&got[..n], &want[..n], "hollow");
    Ok(())
}

/// A slot of either kind takes the place of all that the track plays.
#[test]
fn both_kinds_are_launched_from_slots() -> Result<()> {
    let (mut one, _) = pair()?;
    let l = &mut one.tracks[0].lane;
    l.slots = Some(l.clips.iter().cloned().map(Some).collect());
    assert!(l.slots.iter().flatten().flatten().any(|c| c.audio));
    for seed in 1..8 {
        assert_same(&one, seed, 60_000, 1)?;
    }
    // Alone it sounds as its clip does alone on a track.
    let j = one.tracks[0].lane.clips.iter().position(|c| c.audio).context("audio")?;
    let mut g = Graph::new(&one, 0, false)?;
    let (tx, _rx) = mpsc::channel();
    g.command(performance::Command::Launch(Some(0), Some(j)), &tx);
    let mut only = songs(vec![sounds()?]);
    only.tracks[0].lane.clips.truncate(1);
    only.tracks[0].lane.clips[0].start = 0;
    let want = render(&only)?;
    let mut out = [[0.; 2]; BLOCK];
    let mut got = vec![];
    while got.len() < 90_000 {
        g.block(&mut out)?;
        got.extend_from_slice(out.as_flattened());
    }
    // It begins with the next bar of its quantization at the latest.
    let first = want.iter().position(|x| x.abs() > 1e-2).context("silent")?;
    let near = |at: usize| (0..2_000).all(|i| got.get(at + i) == want.get(first + i));
    assert!((0..got.len() - 2_000).step_by(2).any(|k| near(k + first % 2)));
    Ok(())
}

/// Nothing is set up on the thread that plays, whatever comes in where.
#[test]
fn both_kinds_play_without_allocating() -> Result<()> {
    let (mut one, _) = pair()?;
    let l = &mut one.tracks[0].lane;
    l.sound.enabled = true;
    l.sound.insert(None, sound::Module::new(sound::Kind::PitchPlus))?;
    l.clips.last_mut().context("clip")?.past = true;
    l.slots = Some(l.clips.iter().cloned().map(Some).collect());
    let count = l.clips.len();
    let mut g = Graph::new(&one, 0, false)?;
    let mut out = [[0.; 2]; BLOCK];
    let (tx, _rx) = mpsc::channel();
    g.block(&mut out)?;
    for k in 0..count {
        g.command(performance::Command::Launch(Some(0), Some(k)), &tx);
        let taken = device_tests::allocations(|| {
            for _ in 0..200 {
                let _ = g.block(&mut out);
            }
        });
        assert_eq!(taken, 0, "slot {k}");
    }
    Ok(())
}
