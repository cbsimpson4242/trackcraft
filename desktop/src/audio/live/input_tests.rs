// SPDX-License-Identifier: GPL-3.0-or-later
//! An input that is listened to sounds as a clip of the same audio does.
use super::{
    carry_tests::{Act, Player, Voices},
    hand_tests::{put, same, written},
    through_tests::{devices, studio},
    *,
};
use crate::{
    audio::{
        plugins::{studio_tests as hosted, tests::setup},
        sound::{Kind, Module},
        takes::{self, Lane},
        BLOCK,
    },
    session::{self, Clip, Rate, Track},
};

/// The callback that the singer begins at, which is after everything else has
/// settled, and that at which the song starts.
const SINGS: usize = 40;
const STARTS: usize = 20;
const N: usize = 256;

fn noise(i: usize) -> f32 {
    let x = (i as u32).wrapping_mul(0x9E37_79B9);
    ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 8) as f32 / (1 << 24) as f32 - 0.5
}
fn sung(at: usize) -> f32 {
    at.checked_sub(SINGS * N).map_or(0., noise)
}
/// A track that has nothing on it.
fn empty() -> Result<Track> {
    let mut t = session::create("Voice".into(), |w| {
        (0..2).try_for_each(|_| Ok(w.write_sample(0f32)?))
    })?;
    t.lane.clips = vec![Clip::blank()];
    t.lane.volume = 1.;
    Ok(t)
}
/// What was sung, on a clip that begins there.
fn tape(frames: usize, start: u64) -> Result<Track> {
    let mut t = session::create("Voice".into(), |w| {
        (0..frames).try_for_each(|i| {
            w.write_sample(noise(i))?;
            Ok(w.write_sample(noise(i) / -2.)?)
        })
    })?;
    t.lane.clips[0].start = start;
    t.lane.volume = 1.;
    Ok(t)
}
/// The second track is there to make the song long, and has nothing to say.
fn alone() -> Result<Session> {
    let quiet = session::create("Nothing".into(), |w| {
        (0..400_000).try_for_each(|_| Ok(w.write_sample(0f32)?))
    })?;
    Ok(Session {
        tracks: vec![empty()?, quiet],
        master: 1.,
        ..Session::default()
    })
}
/// The singer on the first track, through what stands there.
fn heard(s: &Session, playing: bool, calls: usize) -> Result<Vec<Frame>> {
    let mut p = Player::new(s, N)?;
    p.sing(&[0], sung)?;
    let start = [(STARTS, Act::Start(0))];
    Ok(p.play(calls, if playing { &start } else { &[] })?.heard)
}
/// How long the way from the input to the output is, with nothing on it.
fn way() -> Result<usize> {
    let all = heard(&alone()?, false, SINGS + 4)?;
    let first = all.iter().position(|f| f[0] != 0.).context("nothing is heard")?;
    Ok(first - SINGS * N)
}

#[test]
fn an_input_is_heard_within_a_block() -> Result<()> {
    for rate in [48_000, 96_000, 44_100] {
        let mut s = alone()?;
        s.chosen = Rate::try_from(rate).map_err(anyhow::Error::msg)?;
        for playing in [false, true] {
            let all = heard(&s, playing, SINGS + 8)?;
            let first = all.iter().position(|f| f[0].abs() > 1e-3).context("nothing is heard")?;
            assert!(first - SINGS * N <= N, "{rate} {playing}: {}", first - SINGS * N);
        }
    }
    Ok(())
}
/// Devices, one of which listens to another track, dynamics with a key, pan,
/// fader, sends on both sides of it, a folder, buses and the mix.
#[test]
fn an_input_goes_the_way_of_a_clip() -> Result<()> {
    let way = way()?;
    for (behind, playing) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut s = studio(behind)?;
        if !playing {
            // The others have nothing to say while the song stands.
            for i in [1, 2] {
                let mut seq = s.tracks[i].sequence()?;
                seq.notes.clear();
                let bank = s.tracks[i].bank.clone();
                s.reinstrument(i, seq, bank)?;
            }
        }
        let dress = |mut t: Track| {
            let own = &s.tracks[0].lane;
            (t.lane.sound, t.lane.routing) = (own.sound.clone(), own.routing.clone());
            (t.lane.volume, t.lane.pan) = (own.volume, own.pan);
            t
        };
        let calls = SINGS + 100;
        let begun = if playing { STARTS } else { 0 };
        // It comes as late as its own devices and those behind it are.
        let late = |p: &crate::audio::sound::Patch| p.latency_at(s.chosen);
        let [folder, .., mix] = &s.routing.buses[..] else { unreachable!() };
        let delay = late(&s.tracks[0].lane.sound) + late(&folder.effects) + late(&mix.effects);
        let start = (SINGS - begun) * N + way + delay;
        let (live, clip) = (dress(empty()?), dress(tape(120 * N, start as u64)?));
        s.tracks[0] = live;
        let a = heard(&s, playing, calls)?;
        s.tracks[0] = clip;
        let b = written(&s, (calls - begun) * N / BLOCK)?;
        // What comes before the first frame of a song that is late by then is
        // not there when something has sounded on.
        same(&format!("late {behind}, playing {playing}"), &a[begun * N..], &b);
    }
    Ok(())
}
/// An edit somewhere else takes nothing away from it: whatever it goes through
/// goes on with all that it holds.
#[test]
fn an_input_does_not_notice_an_edit_elsewhere() -> Result<()> {
    let mut s = alone()?;
    let all = [Kind::Saturator, Kind::CompPlus, Kind::DelayPlus];
    s.tracks[0].lane.sound = devices(all.map(Module::new).into());
    let room = s.routing.add("Echoes")?;
    let echoes = vec![Module::new(Kind::DelayPlus), Module::new(Kind::EqPlus)];
    s.routing.buses[0].effects = devices(echoes);
    s.tracks[0].lane.routing.sends = vec![crate::audio::routing::Send {
        bus: room,
        level: 0.5,
        pre: false,
    }];
    let edit = |on: fn(&mut Session)| Act::Edit(on);
    let edits = [
        (SINGS + 20, edit(|s| s.tracks[1].lane.clips[0].silent = true)),
        (SINGS + 70, edit(|s| s.tracks[1].lane.volume = 0.3)),
    ];
    for playing in [false, true] {
        let start = playing.then_some((STARTS, Act::Start(0)));
        let sing = |edits: &[(usize, Act)]| -> Result<Vec<Frame>> {
            let mut p = Player::new(&s, N)?;
            p.sing(&[0], sung)?;
            let all: Vec<_> = start.iter().chain(edits).copied().collect();
            Ok(p.play(SINGS + 140, &all)?.heard)
        };
        let (plain, edited) = (sing(&[])?, sing(&edits)?);
        assert!(plain.iter().any(|f| f[0].abs() > 0.01));
        same(&format!("playing {playing}"), &plain, &edited);
    }
    Ok(())
}
/// On a track with an instrument, audio comes in behind it, and both are heard.
#[test]
fn an_input_comes_in_beside_what_plays_the_notes() -> Result<()> {
    let way = way()?;
    let mut s = crate::audio::notes::curve_tests::session(
        crate::audio::notes::curve_tests::track("Organ", Default::default())?,
    );
    s.tracks[0].lane.sound = devices(vec![Module::new(Kind::Saturator), Module::new(Kind::EqPlus)]);
    let note = session::Note {
        tick: session::STEP,
        key: 50,
        len: session::STEP * 3,
        velocity: 100,
        expression: Default::default(),
        ops: Default::default(),
    };
    put(&mut s, vec![note])?;
    s.tracks[0].adopt()?;
    let a = heard(&s, true, SINGS + 100)?;
    let start = (SINGS - STARTS) * N + way + s.tracks[0].lane.sound.latency_at(s.chosen);
    let pace = s.pace();
    s.tracks[0].join_kinds(tape(120 * N, start as u64)?, pace)?;
    let b = written(&s, (SINGS + 100 - STARTS) * N / BLOCK)?;
    same("beside", &a[STARTS * N..], &b);
    Ok(())
}
fn steps(all: &[Frame]) -> f32 {
    let far = |w: &[Frame]| (w[1][0] - w[0][0]).abs();
    all.windows(2).map(far).fold(0., f32::max)
}

/// Whether an input is heard is decided by a gate, which never clicks, and the
/// take has nothing of it or of what comes behind.
#[test]
fn gates_open_softly_and_the_take_has_the_input_alone() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = alone()?;
    s.tracks[0].lane.volume = 0.5;
    s.tracks[0].lane.sound = devices(vec![Module::new(Kind::Gain)]);
    s.tracks[0].lane.sound.modules[0].params[0] = 6.;
    let mut p = Player::new(&s, N)?;
    p.sing(&[0], |_| 0.2)?;
    let keep = takes::Keep {
        dir: dir.path().into(),
        depth: takes::Depth::Float,
        scratch: None,
    };
    let lanes = [Lane {
        name: "A".into(),
        picks: vec![0],
    }];
    let Voices { line, .. } = p.voices.as_mut().context("nobody sings")?;
    let mut reel = line.record(&keep, &lanes, s.chosen)?;
    let acts = [(0, Act::Gate(false)), (40, Act::Gate(true)), (70, Act::Gate(false))];
    let mut p = p.play(100, &acts)?;
    let level = |call: usize| p.heard[call * N][0].abs();
    assert_eq!((level(38), level(99)), (0., 0.));
    assert!(level(60) > 0.1, "{}", level(60));
    assert!(steps(&p.heard) < 0.002, "{}", steps(&p.heard));
    let Voices { line, mouth, .. } = p.voices.as_mut().context("nobody sings")?;
    line.finish();
    mouth.hear(&[0.; 2], 2, 0, std::time::Instant::now());
    reel.stop()?;
    use std::io::{Read, Seek};
    let mut file = reel.files[0].tape.file()?;
    let mut bytes = vec![];
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    let all = bytes.as_chunks::<4>().0;
    assert!(all.len() >= 100 * N && all.iter().all(|b| f32::from_le_bytes(*b) == 0.2));
    Ok(())
}
/// A block that comes too late leaves a gap with soft ends. Later the input is
/// as quick as it was before.
#[test]
fn an_input_that_was_late_once_gets_quick_again() -> Result<()> {
    let mut p = Player::new(&alone()?, N)?;
    p.sing(&[0], |_| 0.5)?;
    let mut p = p.play(900, &[(60, Act::Deaf)])?;
    let all = &p.heard[30 * N..];
    assert!(steps(all) < 0.6 / 64., "{}", steps(all));
    assert!(all.iter().any(|f| f[0] == 0.), "there was no gap");
    let Voices { listening, .. } = p.voices.as_mut().context("nobody sings")?;
    let count = |x: &std::sync::atomic::AtomicU64| x.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(count(&listening.state.missed), 1);
    assert_eq!(count(&listening.state.skipped), 1);
    assert!(listening.state.waits.load(std::sync::atomic::Ordering::Relaxed) < 2 * N as i64);
    Ok(())
}
/// A card that stops for a while tells what was missed when it is back. The take
/// needs to know that, and whoever listens goes on with what comes now.
#[test]
fn an_input_that_was_gone_is_as_quick_as_before() -> Result<()> {
    // How loud it is tells which frame it is.
    const EACH: f32 = 1e-6;
    let mut p = Player::new(&alone()?, N)?;
    p.sing(&[0], |i| i as f32 * EACH)?;
    let p = p.play(160, &[(60, Act::Gone(40))])?;
    for k in [50, 59, 103, 110, 159] {
        let at = k * N + N - 1;
        let behind = at as f32 - p.heard[at][0] / EACH;
        assert!(behind < (N + 1) as f32, "{behind} frames late in block {k}");
    }
    let gap = &p.heard[62 * N..100 * N];
    assert!(gap.iter().all(|f| f[0] == 0.));
    Ok(())
}
/// An output may open long after its input. By then more has come in than is
/// ever kept, and none of it is heard later.
#[test]
fn an_input_that_ran_before_the_output_is_as_quick() -> Result<()> {
    const EACH: f32 = 1e-6;
    let mut p = Player::new(&alone()?, N)?;
    p.sing(&[0], |i| i as f32 * EACH)?;
    let v = p.voices.as_mut().context("nobody sings")?;
    for _ in 0..100 {
        v.mouth.hear(&[0f32; 2 * N], 2, 0, std::time::Instant::now());
    }
    let p = p.play(60, &[])?;
    for k in [20, 40, 59] {
        let at = k * N + N - 1;
        let behind = at as f32 - p.heard[at][0] / EACH;
        assert!(behind < (N + 1) as f32, "{behind} frames late in block {k}");
    }
    Ok(())
}
/// The input may run at a rate of its own, and the song may start and stop.
#[test]
fn an_input_at_another_rate_never_runs_dry() -> Result<()> {
    for rate in [44_100, 96_000, 192_000] {
        let mut p = Player::new(&alone()?, N)?;
        p.sing_at(rate, &[0], |_| 0.5)?;
        let acts = [(60, Act::Start(0)), (150, Act::Stop), (220, Act::Start(9_000))];
        let mut p = p.play(600, &acts)?;
        let all = &p.heard[40 * N..];
        assert!(all.iter().all(|f| (f[0] - all[0][0]).abs() < 1e-4), "{rate}");
        assert!(all[0][0] > 0.4, "{rate}");
        let Voices { listening, .. } = p.voices.as_mut().context("nobody sings")?;
        assert_eq!(listening.state.missed.load(std::sync::atomic::Ordering::Relaxed), 0);
    }
    Ok(())
}
/// Who is heard when the song comes to its end is heard on.
#[test]
fn an_input_goes_on_behind_the_end_of_the_song() -> Result<()> {
    for frames in [30 * N - 77, 1] {
        let mut s = alone()?;
        s.tracks[1].lane.clips[0].len = frames as u64;
        let mut p = Player::new(&s, N)?;
        p.sing(&[0], |_| 0.5)?;
        let p = p.play(150, &[(60, Act::Start(0)), (120, Act::Stop)])?;
        let all = &p.heard[40 * N..];
        assert!(all[0][0] > 0.4);
        let gone = all.iter().position(|f| (f[0] - all[0][0]).abs() > 1e-4);
        assert_eq!(gone, None, "{frames}");
    }
    Ok(())
}
/// A delay in beats is as long as the tempo makes it.
#[test]
fn what_an_input_goes_through_has_the_tempo_of_the_song() -> Result<()> {
    fn click(at: usize) -> f32 {
        if at == SINGS * N { 0.9 } else { 0. }
    }
    for bpm in [96.5, 120., 171.25] {
        let mut s = alone()?;
        s.bpm = bpm.into();
        let mut echo = Module::new(Kind::Echo);
        for (v, spec) in echo.params.iter_mut().zip(Kind::Echo.specs()) {
            *v = match spec.name {
                "Sync" | "Mix" => 1.,
                "Beats" => 0.25,
                "Feedback" => 0.,
                _ => *v,
            };
        }
        s.tracks[0].lane.sound = devices(vec![echo]);
        let mut p = Player::new(&s, N)?;
        p.sing(&[0], click)?;
        let all = p.play(SINGS + 60, &[])?.heard;
        let loudest = all.iter().enumerate().max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs()));
        let at = loudest.context("nothing")?.0 - SINGS * N;
        let quarter = (15. / bpm * s.chosen.f64()) as usize;
        assert!(at.abs_diff(quarter) <= N, "{bpm}: {at} for {quarter}");
    }
    Ok(())
}
/// A plug-in makes what it is given as late as it says, and no later.
#[test]
fn an_input_goes_through_plugins() -> Result<()> {
    let _setup = setup();
    let way = way()?;
    let mut s = alone()?;
    s.tracks[0].lane.sound = devices(vec![Module::host(hosted::studio("late"))]);
    s.settle_plugins();
    let delay = s.tracks[0].lane.sound.latency_at(s.chosen);
    assert!(delay > 0);
    for playing in [false, true] {
        let all = heard(&s, playing, SINGS + 30)?;
        let from = SINGS * N + way + delay;
        for (i, x) in all[from..].iter().enumerate() {
            assert!((x[0] - noise(i)).abs() < 1e-5, "{playing}: {i}");
        }
    }
    Ok(())
}
