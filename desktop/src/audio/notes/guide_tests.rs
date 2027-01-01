// SPDX-License-Identifier: GPL-3.0-or-later
//! Note effects that need more than the notes they are given: the chords of
//! another track, the pitch of a note as others hear it, and time to wait.
use super::*;
use crate::audio::{routing, sound, tests::render};
use session::{
    notefx::{Chain, Device, Kind, Plan, NOTES, OWN},
    sequence_track, Note, BAR,
};

fn note(tick: u32, key: u8, len: u32) -> Note {
    Note {
        tick,
        key,
        len,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    }
}
fn track(notes: Vec<Note>, fx: Vec<Device>) -> Result<session::Track> {
    let mut seq = Sequence::new(120, 2);
    seq.notes = notes;
    seq.fx = Chain(fx);
    sequence_track("Keys".into(), seq, session::Voice::Saw, 0, &[])
}
/// Attacks as an instrument gets them, frame and key, and what follows.
type Told = (Vec<(u64, u8)>, Vec<Touch>);
fn told(s: &Session, track: usize, from: u64, until: u64) -> Result<Told> {
    let t = &s.tracks[track];
    let mut n = Notes::prepare(s, t, true, s.sections().into())?.context("nothing plays")?;
    let (mut all, mut touches) = (vec![], vec![]);
    let mut at = from;
    while at < until {
        let end = at + BLOCK as u64;
        n.begin(at, at == from);
        for c in t
            .lane
            .clips
            .iter()
            .filter(|c| c.start < end && c.end() > at)
        {
            let begin = c.start.max(at);
            n.clip(c, begin, c.end().min(end), c.offset + begin - c.start, 0)?;
        }
        n.finish(end);
        let on = n.events.iter().filter(|e| e.2 > 0);
        all.extend(on.map(|e| (at + e.0 as u64, e.1)));
        touches.extend(n.touches.iter().copied());
        at = end;
    }
    Ok((all, touches))
}
/// C major for a bar, then F minor, on the first track. The second one runs up
/// the white keys and listens.
fn pair() -> Result<Session> {
    let chord = |bar: u32, keys: [u8; 3]| keys.map(|k| note(bar * BAR, k, BAR));
    let notes = chord(0, [48, 52, 55])
        .into_iter()
        .chain(chord(1, [53, 56, 60]));
    let run = (0..16u32).map(|i| note(i * 240, 60 + (i % 8) as u8, 200));
    let mut s = Session {
        tracks: vec![
            track(notes.collect(), vec![])?,
            track(run.collect(), vec![Device::new(Kind::ChordFit)])?,
        ],
        ..Default::default()
    };
    let routing::Key::Track(id) = routing::track_key(&mut s, 0)? else {
        bail!("no identity");
    };
    let fx = &mut s.tracks[1].lane.sequence.as_mut().unwrap().fx;
    fx.0[0].values[1] = id as i16;
    Ok(s)
}

#[test]
fn notes_follow_the_chords_of_another_track_wherever_the_song_is() -> Result<()> {
    let mut s = pair()?;
    let bar = 96_000;
    let (all, _) = told(&s, 1, 0, 2 * bar)?;
    let keys = |from: usize, to: usize| all[from..to].iter().map(|n| n.1).collect::<Vec<_>>();
    assert_eq!(keys(0, 8), [60, 60, 60, 64, 64, 64, 67, 67]);
    assert_eq!(keys(8, 16), [60, 60, 60, 65, 65, 65, 65, 68]);
    // From the middle, and with the clip in another place, it is the chord of
    // that place.
    let (late, _) = told(&s, 1, bar, 2 * bar)?;
    assert_eq!(late, all[8..]);
    let mut other = s.clone();
    let half = other.tracks[1].lane.clips[0].clone();
    other.tracks[1].lane.clips = vec![Clip {
        start: bar,
        len: bar,
        ..half
    }];
    let (moved, _) = told(&other, 1, bar, 2 * bar)?;
    let moved: Vec<_> = moved.iter().map(|n| n.1).collect();
    assert_eq!(moved, [60, 60, 60, 65, 65, 65, 65, 68]);
    // Other chords, other notes. The plan knows that it has changed.
    let sections: Arc<[session::Section]> = s.sections().into();
    let plan = |s: &Session| Plan::of(s, &s.tracks[1], sections.clone()).unwrap();
    let old = plan(&s);
    assert!(old.same(&plan(&s)));
    s.tracks[0].lane.sequence.as_mut().unwrap().notes[1].key = 51;
    assert!(!old.same(&plan(&s)));
    let (minor, _) = told(&s, 1, 0, bar)?;
    assert_eq!(minor[4].1, 63);
    // The guide can be mute, and may itself have effects.
    s.tracks[0].lane.mute = true;
    let up = Device::new(Kind::Transpose).with(0, 2);
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![up]);
    let (raised, _) = told(&s, 1, 0, bar)?;
    assert_eq!(raised[0].1, 62);
    // Two tracks that listen to each other do not wait for ever, and one whose
    // guide is gone plays on.
    let routing::Key::Track(id) = routing::track_key(&mut s, 1)? else {
        bail!("no identity");
    };
    let back = Device::new(Kind::ChordFit).with(1, id as i16);
    s.tracks[0].lane.sequence.as_mut().unwrap().fx = Chain(vec![back]);
    assert_eq!(told(&s, 1, 0, bar)?.0.len(), 8);
    s.tracks.remove(0);
    let (alone, _) = told(&s, 0, 0, bar)?;
    let alone: Vec<_> = alone.iter().map(|n| n.1).collect();
    assert_eq!(alone, [60, 61, 62, 63, 64, 65, 66, 67]);
    Ok(())
}

#[test]
fn launched_rounds_hear_the_chord_of_the_song_they_play_over() -> Result<()> {
    let s = pair()?;
    let t = &s.tracks[1];
    let list = Plan::held(&s, &s.tracks[0], &s.sections().into());
    let bits = |keys: &[u8]| keys.iter().map(|k| 1u16 << (k % 12)).sum::<u16>();
    assert_eq!(
        list[..],
        [
            (0, bits(&[0, 4, 7])),
            (96_000, bits(&[5, 8, 0])),
            (192_000, 0)
        ]
    );
    // The first bar of the clip, launched over the second bar of the song, in
    // a song that loops there.
    let plan = Plan::of(&s, t, s.sections().into()).context("no plan")?;
    let keys = |song: Song| -> Vec<u8> {
        let mut pass = plan.pass(Span {
            start: 500_000,
            from: 0,
            to: 192_000,
            cycle: 0,
            straight: false,
            song,
            pass: 0,
            spot: Default::default(),
            grid: Default::default(),
        });
        let mut out = vec![];
        pass.advance(900_000, |c| {
            if c.on {
                out.push(c.key);
            }
        });
        out
    };
    let looped = keys(Song {
        at: 96_000,
        lap: 96_000,
        from: 96_000,
    });
    assert_eq!(looped[..8], looped[8..]);
    assert_eq!(looped[..8], [60, 60, 60, 65, 65, 65, 65, 68]);
    let both = keys(Song {
        at: 96_000,
        lap: 192_000,
        from: 0,
    });
    assert_eq!(both[..8], looped[..8]);
    assert_eq!(both[8..], [60, 60, 60, 64, 64, 64, 67, 67]);
    Ok(())
}

/// What a plug-in, a patch or an instrument outside is told about the pitch.
#[test]
fn bends_and_tunings_reach_whoever_plays_the_notes() -> Result<()> {
    let own = Device::new(Kind::Retune)
        .with(0, OWN as i16)
        .with(NOTES, -200);
    let bend = Device::new(Kind::Bend).with(0, -2).with(3, 100);
    let s = Session {
        tracks: vec![track(vec![note(0, 60, 960)], vec![own, bend])?],
        ..Default::default()
    };
    let (_, touches) = told(&s, 0, 0, 48_000)?;
    assert!(touches.iter().all(|t| t.key == 60));
    let pitch: Vec<f32> = touches
        .iter()
        .filter(|t| t.lane == Lane::Pitch)
        .map(|t| t.value)
        .collect();
    assert!((pitch[0] + 2.2).abs() < 0.02, "{pitch:?}");
    assert!((pitch.last().unwrap() + 0.2).abs() < 0.02);
    assert!(pitch.windows(2).all(|w| w[1] > w[0]) && pitch.len() > 40);
    Ok(())
}

fn saw(hz: f64, at: u64) -> f32 {
    ((hz * at as f64 / RATE as f64).fract() as f32 - 0.5) * 0.4
}
/// A device that hurries its track, or is late itself, leaves all others where
/// they are, and stems still add up to the mix.
#[test]
fn moved_tracks_move_alone_and_stems_add_up() -> Result<()> {
    let make = |hz: f64| {
        session::create("Tone".into(), |w| {
            for n in 0..48_000u64 {
                let x = if n < 9600 { 0. } else { saw(hz, n) };
                w.write_sample(x)?;
                w.write_sample(x)?;
            }
            Ok(())
        })
    };
    let set = |kind: sound::Kind, params: &[(usize, f32)]| {
        let mut m = sound::Module::new(kind);
        params.iter().for_each(|&(i, v)| m.params[i] = v);
        sound::Patch {
            enabled: true,
            modules: vec![m],
            ..Default::default()
        }
    };
    let mut s = Session {
        tracks: vec![make(220.)?, make(331.)?],
        ..Default::default()
    };
    let plain = render(&s)?;
    let solo = |s: &Session, i: usize| {
        let mut s = s.clone();
        (0..2).for_each(|n| s.tracks[n].lane.mute = n != i);
        render(&s)
    };
    // The look-ahead alone changes nothing at all.
    s.tracks[0].lane.sound = set(sound::Kind::Nudge, &[]);
    let same = render(&s)?;
    let apart = |a: &[f32], b: &[f32]| {
        let all = a.iter().zip(b).map(|(a, b)| (a - b).abs());
        all.fold(0f32, f32::max)
    };
    assert!(apart(&same, &plain) < 1e-6);
    // Ten milliseconds early, against a track that is late by its device.
    s.tracks[0].lane.sound = set(sound::Kind::Nudge, &[(1, -10.)]);
    s.tracks[1].lane.sound = set(sound::Kind::Contour, &[]);
    let (first, second) = (solo(&s, 0)?, solo(&s, 1)?);
    let begins = |x: &[f32]| x.iter().position(|v| v.abs() > 0.02).unwrap() / 2;
    assert_eq!(begins(&first), 9600 - 480);
    assert!(begins(&second).abs_diff(9600) < 8, "{}", begins(&second));
    let sum: Vec<f32> = first.iter().zip(&second).map(|(a, b)| a + b).collect();
    let n = sum.len().min(render(&s)?.len());
    assert!(apart(&render(&s)?[..n], &sum[..n]) < 1e-5);
    // The files of an export say the same.
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("mix.stems");
    crate::audio::export(&s, &folder)?;
    let mix = render(&s)?;
    let mut sum = vec![0f32; mix.len()];
    for file in std::fs::read_dir(folder)? {
        let wav = WavReader::open(file?.path())?;
        for (sum, x) in sum.iter_mut().zip(wav.into_samples::<f32>()) {
            *sum += x?;
        }
    }
    assert!(apart(&sum, &mix) < 1e-5);
    Ok(())
}

/// Copies listen to the copy of their guide, and to nothing where there is
/// none. A track that is gone leaves no name behind for another one.
#[test]
fn copies_listen_to_the_copy_of_their_guide() -> Result<()> {
    let mut s = pair()?;
    let hears = |s: &Session, i: usize| {
        let q = s.tracks[i].lane.sequence.as_ref().unwrap();
        q.fx.0.first().and_then(session::notefx::source)
    };
    let id = s.tracks[0].lane.routing.id;
    assert_eq!(hears(&s, 1), Some(id));
    let mut both = s.clone();
    both.duplicate_rows(&[0, 1], None)?;
    let ids: Vec<_> = both.tracks.iter().map(|t| t.lane.routing.id).collect();
    let at = |id: Option<u16>| ids.iter().position(|x| Some(*x) == id);
    let heard: Vec<_> = (0..4)
        .filter(|&i| hears(&both, i).is_some())
        .map(|i| at(hears(&both, i)).unwrap())
        .collect();
    assert_eq!(heard.len(), 2);
    assert_ne!(heard[0], heard[1]);
    // Alone, it goes on listening to the first one, or in another project to
    // nobody.
    let mut one = s.clone();
    one.duplicate_rows(&[1], None)?;
    assert_eq!((hears(&one, 1), hears(&one, 2)), (Some(id), Some(id)));
    let mut other = Session::default();
    let end = |index: usize| session::folders::Place { folder: 0, index };
    let piece = s.lift_tracks(&[1], &[])?;
    other.drop_tracks(&piece, end(0), false)?;
    assert_eq!(hears(&other, 0), None);
    let piece = s.lift_tracks(&[0, 1], &[])?;
    other.drop_tracks(&piece, end(1), false)?;
    assert_eq!(hears(&other, 2), Some(other.tracks[1].lane.routing.id));
    // Its name is not given to another track.
    s.tracks.remove(0);
    s.tracks.push(other.tracks.remove(0));
    assert_ne!(routing::track_key(&mut s, 1)?, routing::Key::Track(id));
    Ok(())
}

/// The channel that a note effect gives is the one that a patch behind it
/// hears.
#[test]
fn channels_of_note_effects_reach_the_patch_of_the_track() -> Result<()> {
    use modular::{Cable, Kind as Module, Node, Patch};
    let mut t = track(vec![note(0, 60, 1900)], vec![])?;
    let mut p = Patch {
        enabled: true,
        ..Patch::default()
    };
    for kind in [Module::NoteIn, Module::Output] {
        p.add(Node::new(kind))?;
    }
    // The fourth output is the channel, from one.
    p.connect(Cable {
        from: 0,
        output: 3,
        to: 1,
        input: 0,
        amount: 0.01,
    })?;
    t.lane.modular = p;
    let level = |fx: Vec<Device>| -> Result<f32> {
        let mut t = t.clone();
        t.lane.sequence.as_mut().unwrap().fx = Chain(fx);
        let s = Session {
            master: 1.,
            tracks: vec![t],
            ..Default::default()
        };
        Ok(render(&s)?[20_000])
    };
    let one = level(vec![Device::new(Kind::Transpose)])?;
    let five = level(vec![Device::new(Kind::ChannelMap).with(1, 5)])?;
    assert!(
        one.abs() > 1e-4 && (five / one - 5.).abs() < 1e-3,
        "{one} {five}"
    );
    Ok(())
}
