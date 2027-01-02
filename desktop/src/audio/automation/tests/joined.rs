// SPDX-License-Identifier: GPL-3.0-or-later
//! Relative curves, automation clips, event curves and operators on everything
//! that songs have gained since: containers, routes that come round, drawn
//! curves, later drums, modules and settings.
use super::{carried::spread, over::over, *};
use crate::audio::{
    automation::relative::{takes, Mix},
    graph_tests::{assert_same, song},
    modulation::{self, carried::refusal},
    pool, stage_tests,
};
use crate::session::{
    carried::{Change, Trace},
    rig,
};

const SLOW: bool = cfg!(debug_assertions);

fn stage(name: &str) -> Result<Session> {
    let all = stage_tests::files()?;
    let all = all
        .into_iter()
        .find(|x| x.0 == name)
        .context("no such stage")?
        .1;
    let dir = tempdir()?;
    let path = dir.path().join("a.tcs");
    std::fs::write(&path, all)?;
    Session::open(&path)
}
/// A random song with something of everything: relative curves and automation
/// clips on nearly every setting, curves and operators on notes and events, and
/// some of the routes come round.
fn full(seed: u64) -> Result<Session> {
    let mut s = song(seed)?;
    // Every third one has its instruments in containers. Some kinds play beside
    // an instrument and never go around one.
    let kinds: Vec<_> = rig::Kind::ALL.into_iter().filter(|k| !k.beside()).collect();
    let plays =
        |t: &&mut session::Track| t.lane.sequence.as_ref().is_some_and(|q| q.sample.is_none());
    let all = s.tracks.iter_mut().filter(|_| seed.is_multiple_of(3)).filter(plays);
    for (n, t) in all.enumerate() {
        t.enclose(kinds[(seed as usize / 3 + n) % kinds.len()])?;
    }
    let mut s = over(s)?;
    assert!(spread(&mut s, seed as usize)? > 0 || s.tracks.is_empty() || seed > 0);
    for owner in owners(&s) {
        let all: Vec<_> = curves(&s, owner).iter().map(|c| c.param.clone()).collect();
        // The tempo has no automation clips.
        let all = all.into_iter().filter(|p| *p != Param::Tempo);
        for (n, param) in all.enumerate() {
            if n % 3 == 0 && fixed(&s, owner, &param).is_none() {
                let from = 1_000 + n as u64 * 700;
                s.make_block(owner, &param, (from, from + 9_000))?;
            }
        }
        for (n, m) in modulation::all_mut(&mut s, owner)
            .into_iter()
            .flat_map(|a| &mut a.list)
            .enumerate()
        {
            m.routes
                .iter_mut()
                .for_each(|r| r.around = r.around || n % 2 == 0);
        }
    }
    s.check_whole()?;
    Ok(s)
}

/// What is played is what is exported, bit for bit, however many threads there
/// are, and a file keeps all of it.
#[test]
fn random_songs_with_all_of_both_lines_are_the_same_everywhere() -> Result<()> {
    let dir = tempdir()?;
    let (mut heard, mut rigs, mut blocks) = (0, 0, 0);
    for seed in 1..=if SLOW { 3 } else { 16 } {
        let s = full(seed)?;
        rigs += s.tracks.iter().filter(|t| t.lane.rig.is_some()).count();
        blocks += owners(&s)
            .iter()
            .flat_map(|o| curves(&s, *o).iter().map(|c| (*o, c)))
            .filter(|(o, c)| !s.blocks(*o, &c.param).is_empty())
            .count();
        let frames = if SLOW { 9_000 } else { 70_000 };
        heard += usize::from(assert_same(&s, seed, frames, 1)?);
        let path = dir.path().join(format!("{seed}.tcs"));
        s.save(&path, false)?;
        let open = Session::open(&path)?;
        let again = dir.path().join(format!("{seed}-again.tcs"));
        open.save(&again, false)?;
        assert!(
            std::fs::read(&path)? == std::fs::read(&again)?,
            "seed {seed}"
        );
        if SLOW && seed > 1 {
            continue;
        }
        let mut files = vec![];
        for threads in [1, 8] {
            let to = dir.path().join(format!("{seed}-{threads}.wav"));
            pool::FORCED.set(threads);
            let all = mastering::Options::default();
            let made = mastering::render(&open, &to, all, &mastering::Progress::default());
            pool::FORCED.set(0);
            made?;
            files.push(std::fs::read(to)?);
        }
        assert!(files[0] == files[1], "seed {seed}");
        let file = wav(&dir.path().join(format!("{seed}-1.wav")))?;
        pool::FORCED.set(3);
        let (mut p, mut out) = Playback::simulated_mix(&s, 0, false)?;
        let mut live: Vec<f32> = vec![];
        while live.len() < file.len() {
            out.waits(500);
            live.extend(out.frames(500).as_flattened());
        }
        pool::FORCED.set(0);
        p.stop()?;
        // Live, what is louder than full scale ends there.
        let apart = file
            .iter()
            .zip(&live)
            .position(|(a, b)| a.clamp(-1., 1.) != *b);
        assert_eq!(apart, None, "seed {seed}");
    }
    assert!(heard > 1 && blocks > 10, "{heard} {rigs} {blocks}");
    assert!(rigs > 0, "no song has a container");
    Ok(())
}

/// Every setting there is on the tracks of the newest stages, those that came
/// last among them: a curve that adds comes to the same as one that stands
/// there, an automation clip as the points it was made of, and an event curve
/// is either taken and played or refused with a reason.
#[test]
fn later_settings_take_every_kind_of_curve() -> Result<()> {
    let frames = if SLOW { 2_000 } else { 9_000 };
    let play = |s: &Session| -> Result<Vec<f32>> {
        let mut g = Graph::new(s, 0, false)?;
        let mut out = [[0.; 2]; BLOCK];
        let mut all = vec![];
        while all.len() < frames * 2 {
            let n = g.block(&mut out)?;
            all.extend_from_slice(out[..n].as_flattened());
        }
        Ok(all)
    };
    let (mut done, mut carried) = (0, 0);
    for name in ["drawn", "deeper", "containers"] {
        let s = stage(name)?;
        for i in 0..s.tracks.len() {
            let owner = Owner::Track(i);
            // Counted with those of older projects, which are left out.
            let all = every(&s, owner).into_iter().enumerate();
            for (n, param) in all.filter(|(_, p)| !session::older::is_old(p) && !matches!(p.base(), Param::Macro(_))) {
                let step = if SLOW { 41 } else { 5 };
                let node = matches!(param.inmost(), Param::Node { .. } | Param::Patch { .. });
                if n % step != 0 && !(node && !SLOW && n % 2 == 0) {
                    continue;
                }
                let what = format!("{name}, track {i}, {param:?}");
                if takes(&s, owner, Layer::Add, &param)
                    && curves(&s, owner).iter().all(|c| c.param != param)
                {
                    // The older level of a track jumps on its frame, and what lies
                    // over it takes 64. Without a jump both are alike.
                    let how = if param == Param::Gain { LINE } else { HOLD };
                    // Sums that come out exactly: some sounds tell even the smallest
                    // rounding. A setting with a few steps stands on one of them.
                    let scale = info(&s, owner, &param).context("no setting")?.scale;
                    let (stands, from) = match Mix::of(&scale).stepped() {
                        true => (scale.norm(scale.plain(0.5)), 0.8),
                        false => (0.5, 0.75),
                    };
                    let line = |v: f32| vec![Point::new(0, v, how), Point::new(700, v / 2., how)];
                    let (mut one, mut two) = (s.clone(), s.clone());
                    store(&mut one, owner, &param, line(from))?;
                    store(&mut two, owner, &param, vec![Point::new(0, 0.5, HOLD)])?;
                    let more = param.kind(Some(Layer::Add));
                    // What adds up to the first value, and then to the second.
                    let add = |v: f32| (v - stands + 1.) / 2.;
                    let up = vec![
                        Point::new(0, add(from), how),
                        Point::new(700, add(from / 2.), how),
                    ];
                    store(&mut two, owner, &more, up)?;
                    let (a, b) = (play(&one)?, play(&two)?);
                    let d = apart(&a, &b);
                    assert!(d < 2e-3, "{what}: {d}");
                    two.make_block(owner, &more, (0, 5_000))?;
                    assert!(play(&two)? == b, "{what}");
                    done += 1;
                }
                let mut s = s.clone();
                let Some(q) = s.tracks[i].lane.sequence.as_mut() else {
                    continue;
                };
                let put = Change::Put(Trace {
                    amount: 0.3,
                    points: vec![Point::new(0, 0.2, LINE), Point::new(100, 0.9, LINE)],
                    ..Trace::new(param.clone(), String::new())
                });
                for n in &mut q.notes {
                    n.expression.carry = put.on(Default::default())?;
                }
                match refusal(&s, owner, &param) {
                    Some(why) => assert!(why.len() > 10, "{what}"),
                    None => {
                        s.check_whole()?;
                        assert!(play(&s)?.iter().all(|x| x.is_finite()), "{what}");
                        carried += 1;
                    }
                }
            }
        }
    }
    println!("{done} settings with curves over curves, {carried} with event curves");
    assert!(
        done > if SLOW { 10 } else { 100 } && carried > 10,
        "{done} {carried}"
    );
    Ok(())
}
