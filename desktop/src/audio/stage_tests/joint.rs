// SPDX-License-Identifier: GPL-3.0-or-later
//! What two long lines of work brought, in one project: devices inside devices
//! and deactivated ones from the first, and clips with their own notes, events,
//! lanes and curves that repeat from the second.
use super::*;
use automation::{self as auto, Owner, Param, Point, Shape};
use session::{clips, events, rig, stretch::Progress, takes::Place, Sequence};
use sound::{Kind as Sound, Module};

pub(super) const TRACKS: [u32; 2] = [103, 1];
const BAR: u64 = 96_000;

/// The setting of the device that is deepest in there.
fn deep(s: &Session) -> Result<Param> {
    let all = auto::list(s, Owner::Track(0));
    let mut own = all.into_iter().filter(|p| {
        let (way, p) = p.split();
        let gain = matches!(
            p,
            Param::Module {
                kind: Sound::Gain,
                param: 0,
                ..
            }
        );
        gain && way.path().len() == 1
    });
    own.next().context("no device in the container")
}

#[test]
fn a_project_with_clips_and_lanes_in_containers_is_unchanged() -> Result<()> {
    let s = check(
        include_bytes!("../fixtures/joint-header.json"),
        include_bytes!("../fixtures/joint-mix.json"),
        &TRACKS,
        1e-6,
    )?;
    let l = &s.tracks[0].lane;
    assert_eq!(l.rig.as_ref().map(|r| r.kind), Some(rig::Kind::Layers));
    let c = &l.clips[0];
    assert!(c.loops() && c.linked() && !c.curves.is_empty());
    assert!(l.clips[1].linked_to(c));
    // Two lanes, one of them for a setting in the container.
    let gain = deep(&s)?;
    let owner = Owner::Track(0);
    let rows: Vec<_> = s.shelf(owner).rows.iter().map(|r| r.param.clone()).collect();
    assert_eq!(rows, [gain.clone(), Param::Volume]);
    assert!(rows.iter().all(|p| auto::points(&s, owner, p).is_some()));
    assert!(matches!(gain, Param::Within { .. }));
    let l = &s.tracks[1].lane;
    assert!(l.clips[0].pieces().len() > 2);
    assert!(l.sound.modules[0].off && l.sound.modules[0].on);
    assert!(graph_tests::assert_same(&s, 1, FRAMES as usize, 1)?);
    Ok(())
}

fn stand_in(i: u32) -> Result<Arc<session::Media>> {
    let mut wav = WavReader::new(std::io::Cursor::new(media(i)?))?;
    let frames: Vec<f32> = wav.samples::<f32>().collect::<Result<_, _>>()?;
    session::bank::keep(&frames)
}
fn project() -> Result<Session> {
    let mut seq = Sequence::new(120, 1);
    seq.notes = (0..6u32)
        .map(|i| session::Note {
            tick: i * 300,
            key: 48 + (i * 5 % 12) as u8,
            len: 200 + i * 20,
            velocity: 70 + (i * 13 % 50) as u8,
            expression: Default::default(),
            ops: Default::default(),
        })
        .collect();
    seq.play_with(instruments::factory(instruments::Kind::Polysynth).swap_remove(0));
    let mut a = session::sequence::instrument_track("Keys".into(), seq, 0, vec![])?;
    a.media = stand_in(TRACKS[0])?;
    let mut b = session::Track::whole("Voice".into(), stand_in(TRACKS[1])?);
    let mut echo = Module::new(Sound::DelayPlus);
    echo.off = true;
    b.lane.sound.insert(None, echo)?;
    b.lane.sound.enabled = true;
    (a.lane.volume, b.lane.volume) = (0.6, 0.5);
    let mut s = Session {
        tracks: vec![a, b],
        ..Session::default()
    };
    // A device in a layer around the instrument, and one behind them all.
    let id = s.tracks[0].enclose(rig::Kind::Layers)?;
    let l = &mut s.tracks[0].lane;
    let own = l.within_mut(&[id]).context("no layer")?;
    own.sound.insert(None, Module::new(Sound::Gain))?;
    own.sound.enabled = true;
    l.sound.insert(None, Module::new(Sound::Eq))?;
    l.sound.enabled = true;
    // Half a bar over and over, and the same once more.
    s.use_phrases(0)?;
    s.loop_clips(&[(0, 0)], clips::Looping::Ticks(0, session::BAR / 2))?;
    s.duplicate_clips(&[(0, 0)], true)?;
    // Events with a gap, a gain and a crossfade.
    let none = Progress::default();
    let c = &mut s.tracks[1].lane.clips[0];
    (c.start, c.offset, c.len) = (BAR / 2, 2_000, 34_000);
    let lead = events::LEAD;
    let cross = events::Cross {
        len: 1_200,
        shape: session::level::Fade::Power,
    };
    let cuts = vec![lead + 11_000, lead + 23_000];
    s.edit_events(1, Place::Clip(0), &[0], &events::Op::Split(cuts, Some(cross)), &none)?;
    // Curves: of the clip, of the track and of what is in the container.
    let line = |all: &[(u64, f32, Shape)]| -> Vec<Point> {
        all.iter().map(|p| Point::new(p.0, p.1, p.2)).collect()
    };
    let owner = Owner::Track(0);
    let gain = deep(&s)?;
    let eq = auto::list(&s, Owner::Clip(0, 0));
    let eq = eq.into_iter().find(|p| {
        let first = matches!(p, Param::Module { kind: Sound::Eq, .. });
        first && auto::fixed(&s, owner, p).is_none()
    });
    let eq = eq.context("no setting")?;
    let wave = line(&[(0, 0.3, Shape::smooth(0.5)), (BAR / 3, 0.7, Shape::Linear)]);
    auto::store(&mut s, Owner::Clip(0, 0), &eq, wave)?;
    let rise = line(&[(0, 0.4, Shape::Linear), (BAR, 0.8, Shape::Curve(0.4))]);
    auto::store(&mut s, owner, &gain, rise)?;
    let fall = line(&[(BAR / 2, 0.7, Shape::Hold), (BAR, 0.5, Shape::Hold)]);
    auto::store(&mut s, owner, &Param::Volume, fall)?;
    s.with_shelf(owner, |f| {
        f.open(&gain);
        f.open(&Param::Volume);
    });
    s.tidy_phrases()?;
    s.check_whole()?;
    Ok(s)
}

/// Writes the project of this stage: `FIXTURES=folder cargo test
/// write_the_joint_project -- --ignored`. Without a folder it only shows that
/// the project can still be written and played.
#[test]
#[ignore = "only for writing the files of a new stage"]
fn write_the_joint_project() -> Result<()> {
    let spare = tempdir()?;
    let given = std::env::var_os("FIXTURES").map(PathBuf::from);
    let dir = given.unwrap_or_else(|| spare.path().into());
    let path = dir.join("joint.tcs");
    project()?.save(&path, false)?;
    let bytes = fs::read(&path)?;
    let size = u64::from_le_bytes(bytes[8..16].try_into()?) as usize;
    let header = &bytes[16..16 + size];
    ensure!(
        file(header, &TRACKS)? == bytes,
        "the audio beside it is something else"
    );
    fs::write(dir.join("joint-header.json"), header)?;
    let mix = super::super::tests::render(&Session::open(&path)?)?;
    let some: Vec<f32> = mix.into_iter().step_by(151).collect();
    ensure!(some.iter().any(|x| x.abs() > 1e-2), "it is silent");
    fs::write(dir.join("joint-mix.json"), serde_json::to_vec(&some)?)?;
    Ok(())
}
