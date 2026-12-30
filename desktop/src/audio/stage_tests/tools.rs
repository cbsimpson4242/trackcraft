// SPDX-License-Identifier: GPL-3.0-or-later
//! Two lines of work in one project: a clip that a tool cut and another one
//! stretched, events with operators and with a curve of their own, a relative
//! lane and an automation clip, beside a drawn curve that comes from a file and
//! a route that comes round.
use super::*;
use automation::{self as auto, Layer, Owner, Param, Point, Shape};
use session::{
    carried::{Change, Trace},
    elastic::Edit,
    events::Op,
    notefx::Operators,
    preset::{About, Content, Preset},
    stretch::{Knob, Mode, Progress},
    takes::Place,
};

pub(super) const TRACKS: [u32; 3] = [103, 103, 114];
const HITS: Owner = Owner::Track(0);
const PHASES: Owner = Owner::Track(1);
const TOOLS: Owner = Owner::Track(2);

fn add(p: &Param) -> Param {
    p.kind(Some(Layer::Add))
}
#[test]
fn a_project_with_tools_curves_and_routes_of_two_lines_is_unchanged() -> Result<()> {
    let (header, mix) = (
        include_bytes!("../fixtures/tools-header.json"),
        include_bytes!("../fixtures/tools-mix.json"),
    );
    let s = check(header, mix, &TRACKS, 1e-6)?;
    assert_eq!(&file(header, &TRACKS)?[..8], b"TCSTUD05");
    // Cut in two with the knife. The first half is stretched as one.
    let clips = &s.tracks[2].lane.clips;
    assert_eq!(clips.len(), 2);
    let first = clips[0].events().context("no events")?;
    let style = first[0].elastic.as_ref().context("not stretched")?.style();
    assert_eq!((style.mode, style.cycle.length), (Mode::Cycle, 140));
    let events = clips[1].events().context("no events")?;
    assert_eq!((events[0].acts().repeats, events[0].acts().chance), (3, 80));
    assert_eq!(events[1].carry().traces()[0].to, Param::Volume);
    // A lane that adds to a setting that a route leads around its ends.
    let to = super::drawn::turn(&s)?;
    assert_eq!(auto::points(&s, PHASES, &add(&to)).context("no curve")?.len(), 2);
    let own = &s.tracks[1].lane.modulation.list;
    let mut routes = own.iter().flat_map(|m| &m.routes);
    assert!(routes.any(|r| r.around && r.to == to));
    let drawn = own.iter().find(|m| m.kind == modulation::Kind::Drawn);
    let drawn = curves::places::of_modulator(drawn.context("no curve")?);
    assert!(drawn.context("no points")?.points.len() == curves::MOST);
    let blocks = s.blocks(HITS, &Param::Volume);
    assert_eq!((blocks.len(), blocks[0].at, blocks[0].end()), (1, 12_000, 30_000));
    let notes = &s.tracks[0].sequence()?.notes;
    assert!(!notes[0].expression.carry.is_empty() && notes[1].ops.repeats == 4);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

/// A curve over so many ticks or frames that goes up and comes back.
fn hill(to: Param, len: u64, amount: f32) -> Trace {
    Trace {
        amount,
        len,
        points: vec![
            Point::new(0, 0.5, Shape::Linear),
            Point::new(len / 2, 0.9, Shape::smooth(0.3)),
            Point::new(len, 0.2, Shape::Hold),
        ],
        ..Trace::new(to, "Volume".into())
    }
}
fn project() -> Result<Session> {
    let mut s = super::drawn::project()?;
    // The curve goes into a file of the library and comes back from there.
    let dir = tempdir()?;
    let path = dir.path().join("hills.tcpreset");
    let hills = Content::Shape(super::drawn::hills());
    Preset::new(About::named("Hills"), &hills)?.write(&path, false)?;
    let (Content::Shape(hills), _) = Preset::read(&path)?.content()? else {
        anyhow::bail!("it is something else");
    };
    let list = &mut s.tracks[1].lane.modulation.list;
    let own = list.iter_mut().find(|m| m.kind == modulation::Kind::Drawn);
    curves::places::to_modulator(own.context("no modulator")?, &hills)?;

    let mut wav = WavReader::new(std::io::Cursor::new(media(0)?))?;
    let frames: Vec<f32> = wav.samples::<f32>().collect::<Result<_, _>>()?;
    let mut t = session::create("Tools".into(), |w| {
        frames.iter().try_for_each(|x| Ok(w.write_sample(*x)?))
    })?;
    t.lane.volume = 0.6;
    s.tracks.push(t);
    // The knife, and what the pages for events do.
    s.split_clips_along(&[(2, 0)], 18_000)?;
    let none = Progress::default();
    let warp = vec![
        Edit::Mode(Mode::Cycle),
        Edit::Knob(Knob::Length(140)),
        Edit::Length(18_000),
        Edit::Pitch(300),
    ];
    s.edit_events(2, Place::Clip(0), &[0], &Op::Warp(warp), &none)?;
    let second = Place::Clip(1);
    s.edit_events(2, second, &[0], &Op::Open, &none)?;
    let e = &s.tracks[2].lane.clips[1].events().context("no events")?[0];
    let middle = e.start + e.len / 2;
    s.edit_events(2, second, &[0], &Op::Split(vec![middle], None), &none)?;
    let acts = Operators {
        repeats: 3,
        chance: 80,
        ramp: -30,
        ..Operators::default()
    };
    s.edit_events(2, second, &[0], &Op::Act(acts), &none)?;
    let sway = Change::Put(hill(Param::Volume, 480, 0.4));
    s.edit_events(2, second, &[1], &Op::Carry(sway), &none)?;
    // Notes of the drums: one with a curve, and one with repeats.
    let q = s.tracks[0].lane.sequence.as_mut().context("no notes")?;
    let carry = Change::Put(hill(Param::Pan, 240, 0.5)).on(Default::default())?;
    q.notes[0].expression.carry = carry;
    (q.notes[1].ops.repeats, q.notes[1].ops.chance) = (4, 90);
    let twin = q.notes[0].tick + session::BAR;
    for n in q.notes.iter_mut().filter(|n| n.tick == twin) {
        n.expression.carry = carry;
    }
    // Lanes: one that adds to a setting that comes round, one that scales, and
    // an automation clip.
    let to = super::drawn::turn(&s)?;
    let up = vec![
        Point::new(0, 0.5, Shape::Linear),
        Point::new(24_000, 0.8, Shape::Linear),
    ];
    auto::store(&mut s, PHASES, &add(&to), up)?;
    let scale = Param::Volume.kind(Some(Layer::Scale));
    let down = vec![
        Point::new(6_000, 1., Shape::Linear),
        Point::new(30_000, 0.4, Shape::Hold),
    ];
    auto::store(&mut s, TOOLS, &scale, down)?;
    s.with_shelf(TOOLS, |f| f.open(&scale));
    let swing = vec![
        Point::new(12_000, 0.7, Shape::Linear),
        Point::new(20_000, 0.4, Shape::Curve(0.4)),
        Point::new(30_000, 0.8, Shape::Linear),
    ];
    auto::store(&mut s, HITS, &Param::Volume, swing)?;
    s.make_block(HITS, &Param::Volume, (12_000, 30_000))?;
    s.tidy_phrases()?;
    s.check_whole()?;
    Ok(s)
}

/// Writes the project of this stage: `FIXTURES=folder cargo test
/// write_the_project_of_tools -- --ignored`. Without a folder it only shows
/// that the project can still be written and played.
#[test]
#[ignore = "only for writing the files of a new stage"]
fn write_the_project_of_tools() -> Result<()> {
    let spare = tempdir()?;
    let given = std::env::var_os("FIXTURES").map(PathBuf::from);
    let dir = given.unwrap_or_else(|| spare.path().into());
    let path = dir.join("tools.tcs");
    project()?.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let header = &bytes[16..16 + size];
    fs::write(dir.join("tools-header.json"), header)?;
    // The audio of the tracks can be made anew, but for what the stretch has
    // written behind that of the last one. A run of the same length stands in
    // for it, since the project does not say what is in there.
    let small = file(header, &TRACKS)?;
    ensure!(small.len() == bytes.len(), "the audio beside it is longer");
    let own = bytes.len() - 18_000 * 8;
    ensure!(small[..own] == bytes[..own], "the audio beside it is something else");
    fs::write(&path, small)?;
    let mix = super::super::tests::render(&Session::open(&path)?)?;
    let some: Vec<f32> = mix.into_iter().step_by(151).collect();
    ensure!(some.iter().any(|x| x.abs() > 1e-2), "it is silent");
    fs::write(dir.join("tools-mix.json"), serde_json::to_vec(&some)?)?;
    Ok(())
}
