// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawn curves of many points, the modules, modulators and drums that came
//! with them, and clips and lanes on the same tracks.
use super::*;
use automation::{self as auto, Owner, Param, Point, Shape};
use curves::{places, Dot, Drawing, Line, MOST};
use instruments::{percussion, Kind as Sort};
use modular::{Cable, Kind as Node, Patch as Modules};
use modulation::{Home, Kind as Mover, Modulator};
use session::{clips, key::Key, Sequence};

pub(super) const TRACKS: [u32; 2] = [103, 103];
const BAR: u64 = 96_000;
const PHASES: Owner = Owner::Track(1);

/// Where the shared phase stands, which has a lane and a route around its ends.
pub(super) fn turn(s: &Session) -> Result<Param> {
    let mut all = auto::list(s, PHASES).into_iter();
    let own = |p: &Param| {
        matches!(
            p,
            Param::Node {
                kind: Node::SharedPhase,
                param: 2,
                ..
            }
        )
    };
    all.find(own).context("no shared phase")
}
pub(super) fn hills() -> Drawing {
    let dots = (0..MOST).map(|i| Dot {
        at: i as f64 / (MOST - 1) as f64,
        level: ((i * 37) % 64) as f64 / 64.,
        line: [Line::Hold, Line::Straight, Line::Curved, Line::Smooth, Line::Bent][i % 5],
        bend: [0., 0., 0.5, 0., -0.25][i % 5],
    });
    Drawing::new(false, dots.collect())
}

#[test]
fn a_project_with_drawn_curves_and_later_drums_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("../fixtures/drawn-header.json"),
        include_bytes!("../fixtures/drawn-mix.json"),
        &TRACKS,
        1e-6,
    )?;
    let l = &s.tracks[0].lane;
    let kit = l.sequence.as_ref().and_then(|q| q.patch.as_ref());
    let kit = kit.context("no kit")?;
    assert_eq!(kit.kind, Sort::Drums);
    assert!((0..16).filter(|i| kit.pad_model(*i) >= percussion::EARLY).count() > 10);
    assert!(l.clips[0].loops() && l.clips[0].linked_to(&l.clips[1]));
    let l = &s.tracks[1].lane;
    let drawn = l.modulation.list.iter().find(|m| m.kind == Mover::Drawn);
    let drawn = places::of_modulator(drawn.context("no curve")?).context("no points")?;
    assert_eq!(drawn.points.len(), MOST);
    for (p, q) in drawn.points.iter().zip(&hills().points) {
        assert!((p.at - q.at).abs() < 1e-6 && (p.level - q.level).abs() < 1e-6);
    }
    let to = turn(&s)?;
    let routes = l.modulation.list.iter().flat_map(|m| &m.routes);
    let around: Vec<_> = routes.filter(|r| r.around).collect();
    assert!(around.len() == 1 && around[0].to == to);
    assert_eq!(s.shelf(PHASES).rows[0].param, to);
    assert!(auto::points(&s, PHASES, &to).is_some_and(|p| p.len() == 2));
    assert_eq!(s.tonal.marks.len(), 1);
    // A pad that goes from one of the later drums to another one has a curve.
    let hits = &s.tracks[0].lane.curves;
    assert!(matches!(&hits[0].param, Param::Patch { id, .. } if id.ends_with(".later")));
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

fn steps(all: &[(u64, f32)]) -> Vec<Point> {
    let all = all.iter().map(|p| Point::new(p.0, p.1, Shape::Hold));
    all.collect()
}
fn track(name: &str, keys: [u8; 6], sound: instruments::Patch) -> Result<session::Track> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = (0..6u32)
        .map(|i| session::Note {
            tick: i * 160,
            key: keys[i as usize],
            len: 120 + i * 20,
            velocity: 70 + (i * 13 % 50) as u8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq.play_with(sound);
    let mut t = session::sequence::instrument_track(name.into(), seq, 0, vec![])?;
    let mut wav = WavReader::new(std::io::Cursor::new(media(TRACKS[0])?))?;
    let frames: Vec<f32> = wav.samples::<f32>().collect::<Result<_, _>>()?;
    t.media = session::bank::keep(&frames)?;
    t.lane.volume = 0.5;
    Ok(t)
}
pub(super) fn project() -> Result<Session> {
    let kit = instruments::factory(Sort::Drums).into_iter();
    let kit = kit.rev().find(|p| p.name == "Ringing circuits");
    let sound = instruments::factory(Sort::Polysynth).swap_remove(0);
    let mut s = Session {
        tracks: vec![
            track("Hits", [36, 42, 38, 43, 46, 37], kit.context("no kit")?)?,
            track("Phases", [48, 53, 50, 55, 48, 58], sound)?,
        ],
        ..Session::default()
    };
    // The tuner lets the sound through. The phase and the key push its filter.
    let mut p = Modules::default();
    for kind in [
        Node::Input,
        Node::Tuner,
        Node::Sixteen,
        Node::SharedPhase,
        Node::RootKey,
        Node::Output,
    ] {
        p.add(modular::Node::new(kind))?;
    }
    for (from, to, input, amount) in
        [(0, 1, 0, 1.), (1, 2, 0, 1.), (3, 2, 1, 2.), (4, 2, 2, 0.5), (2, 5, 0, 1.)]
    {
        p.connect(Cable {
            from,
            output: 0,
            to,
            input,
            amount,
        })?;
    }
    p.enabled = true;
    s.tracks[1].lane.modular = p;
    s.tonal.set(0, Some(Key::new(2, 1)));
    s.tonal.change(BAR / 4, Some(Key::new(9, 4)))?;
    // Clips: half a bar over and over, and the same once more.
    s.use_phrases_everywhere()?;
    for t in 0..2 {
        s.loop_clips(&[(t, 0)], clips::Looping::Ticks(0, session::BAR / 2))?;
        s.duplicate_clips(&[(t, 0)], true)?;
    }
    // A lane, a route around the ends, and one that stops there.
    let to = turn(&s)?;
    let line = vec![
        Point::new(0, 0.3, Shape::smooth(0.5)),
        Point::new(BAR / 3, 0.8, Shape::Linear),
    ];
    auto::store(&mut s, PHASES, &to, line)?;
    s.with_shelf(PHASES, |f| f.open(&to));
    // Settings of the instruments move, so that both are played as they go: the
    // first pad changes its drum, and the other sound its first control.
    let layout = Sort::Drums.layout();
    let pad = Param::Patch {
        kind: Sort::Drums,
        id: layout.id(instruments::pad_place(0, instruments::LATER)),
    };
    let hits = Owner::Track(0);
    auto::store(&mut s, hits, &pad, steps(&[(0, 0.1), (BAR / 2, 0.9)]))?;
    let mut all = auto::list(&s, PHASES).into_iter();
    let first = all.find(|p| {
        let own = matches!(p, Param::Patch { .. });
        own && auto::fixed(&s, PHASES, p).is_none()
    });
    let first = first.context("no control")?;
    auto::store(&mut s, PHASES, &first, steps(&[(0, 0.4), (BAR / 2, 0.6)]))?;
    let mut drawn = Modulator::new(Mover::Drawn, Home::Track);
    places::to_modulator(&mut drawn, &hills())?;
    let ear = Modulator::new(Mover::Follower, Home::Track)
        .with(&[("Low cut", 200.), ("High cut", 4_000.)]);
    let all = &mut s.tracks[1].lane.modulation;
    let (drawn, ear) = (all.add(drawn)?, all.add(ear)?);
    modulation::assign(&mut s, PHASES, drawn, 0, &to, 0.7)?;
    modulation::assign(&mut s, PHASES, ear, 0, &Param::Volume, 0.2)?;
    let all = &mut s.tracks[1].lane.modulation;
    let m = all.get_mut(drawn).context("no modulator")?;
    m.routes.iter_mut().for_each(|r| r.around = true);
    s.tidy_phrases()?;
    s.check_whole()?;
    Ok(s)
}

/// Writes the project of this stage: `FIXTURES=folder cargo test
/// write_the_drawn_project -- --ignored`. Without a folder it only shows that
/// the project can still be written and played.
#[test]
#[ignore = "only for writing the files of a new stage"]
fn write_the_drawn_project() -> Result<()> {
    let spare = tempdir()?;
    let given = std::env::var_os("FIXTURES").map(PathBuf::from);
    let dir = given.unwrap_or_else(|| spare.path().into());
    let path = dir.join("drawn.tcs");
    project()?.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let header = &bytes[16..16 + size];
    ensure!(
        file(header, &TRACKS)? == bytes,
        "the audio beside it is something else"
    );
    fs::write(dir.join("drawn-header.json"), header)?;
    let mix = super::super::tests::render(&Session::open(&path)?)?;
    let some: Vec<f32> = mix.into_iter().step_by(151).collect();
    ensure!(some.iter().any(|x| x.abs() > 1e-2), "it is silent");
    fs::write(dir.join("drawn-mix.json"), serde_json::to_vec(&some)?)?;
    Ok(())
}
