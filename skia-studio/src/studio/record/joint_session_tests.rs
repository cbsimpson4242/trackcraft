// SPDX-License-Identifier: GPL-3.0-or-later
//! A whole session in a second process that is killed: notes are recorded from
//! simulated keys while a hand moves a setting deep in a container, the clip is
//! looped and linked, bounced in place and brought back, and saved.
use super::{events::killed, *};
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        sound::{Kind, Module},
    },
    session::rig::Kind as Container,
    studio::{envelope::Hold, shell_tests::see},
};

const FULL: u64 = 96_000;
const FIRST: Owner = Owner::Track(0);

/// The gain in the first layer of a container around the instrument.
fn nested(s: &mut Session) -> Result<Param> {
    s.tracks[0].enclose(Container::Layers)?;
    let rig = s.tracks[0].lane.rig.as_mut().context("no container")?;
    let cell = &mut rig.cells[0];
    cell.lane.sound.insert(None, Module::new(Kind::Gain))?;
    cell.lane.sound.enabled = true;
    let own = Param::Module {
        module: cell.lane.sound.modules[0].id,
        kind: Kind::Gain,
        param: 0,
    };
    Ok(Param::Within {
        cell: cell.id,
        param: Box::new(own),
    })
}
fn bytes(s: &Session, dir: &Path) -> Result<Vec<u8>> {
    let path = dir.join("state.tcs");
    s.save(&path, true)?;
    Ok(std::fs::read(path)?)
}
fn work(dir: &Path) -> Result<()> {
    let mut r = Rig::new(vec![keys(), track("Voice", FULL * 4, |n| sung(n as i64) / 4.)])?;
    let gain = nested(&mut r.now.session)?;
    r.app.tidy();
    r.now.session.check_whole()?;
    // Notes and the hand, both while it records.
    r.envelope.mode = 2;
    r.arm(&[0])?;
    r.toggle_record()?;
    r.until(2_000)?;
    let line = [(6_000, 60), (30_000, 64), (54_000, 67), (78_000, 72)];
    for (k, (at, note)) in line.into_iter().enumerate() {
        r.until(at)?;
        r.key(at, note, 100);
        r.key(at + 12_000, note, 0);
        let v = 0.2 + 0.2 * k as f32;
        r.app.take_hold(FIRST, gain.clone(), v, Hold::Drag);
        assert!(r.envelope_writing(), "{}", r.status);
    }
    r.until(FULL - 2_000)?;
    r.app.finish_write();
    r.finish()?;
    assert_eq!(r.notes(0).len(), 4, "{}", r.status);
    let drawn = auto::points(&r.now.session, FIRST, &gain).unwrap_or_default();
    let at = |x: u64| auto::value(&drawn, x).unwrap_or(9.);
    assert!(at(20_000) < at(45_000) && at(45_000) < at(70_000), "{drawn:?}");
    r.app.strand_show(FIRST, gain.clone())?;

    // Four rounds of the clip, and a linked copy behind them.
    r.app.arrange.focus = true;
    r.app.arrange.strands.focus = false;
    r.pick_clips(vec![(0, 0)]);
    see(&mut r.app);
    r.app.perform(commands::index("clips.loop"))?;
    r.arrange_change("Longer", |s| {
        let len = s.tracks[0].lane.clips[0].len;
        s.resize_clips(&[(0, 0)], false, len as i64 * 3)?;
        s.copy_clips(&[(0, 0)], len as i64 * 4, Some, true)
    })?;
    let clips = r.now.session.tracks[0].lane.clips.clone();
    assert!(clips.len() == 2 && clips[0].loops() && clips[0].linked(), "{}", r.status);

    // A bounce in place, and back again to the byte.
    let before = bytes(&r.now.session, dir)?;
    r.pick_clips(vec![]);
    (r.app.now.track, r.app.arrange.on) = (0, arrange::On::Tracks);
    let until = Instant::now() + Duration::from_secs(60);
    while r.app.busy() {
        assert!(Instant::now() < until, "{}", r.status);
        r.app.tick()?;
    }
    r.app.perform(commands::index("bounce.in-place"))?;
    let until = Instant::now() + Duration::from_secs(60);
    while r.bounce.is_some() {
        assert!(Instant::now() < until, "{}", r.status);
        r.app.tick()?;
    }
    let t = &r.now.session.tracks[0];
    assert!(!t.takes_notes() && t.lane.clips.len() == 2, "{}", r.status);
    r.action(Undo)?;
    assert!(r.now.session.tracks[0].takes_notes());
    assert!(bytes(&r.now.session, dir)? == before);

    let path = dir.join("Song.tcs");
    r.save_named(path.to_str().unwrap())?;
    let until = Instant::now() + Duration::from_secs(60);
    while r.dirty() {
        assert!(Instant::now() < until, "{}", r.status);
        r.app.tick()?;
    }
    audio::export(&r.now.session, &dir.join("before.wav"))?;
    r.now.session.save(&dir.join("before.tcs"), false)?;
    // Whatever was done last is not saved. Then the lights go out.
    r.arrange_change("Up", |s| s.transpose_clips(&[(0, 0)], 12))?;
    std::fs::write(dir.join("ready"), b"")?;
    std::thread::sleep(Duration::from_secs(600));
    Ok(())
}

#[test]
fn a_looped_take_with_a_nested_curve_survives_a_kill_and_exports_the_same() -> Result<()> {
    killed(work)
}
