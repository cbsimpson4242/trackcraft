// SPDX-License-Identifier: GPL-3.0-or-later
//! Splits as they are used: in line, on the way, stopped, saved and undone.
use super::*;
use crate::session::{create, folders::Row};
use std::{fs, time::Duration};

fn loops(name: &str, seconds: f64) -> Result<Track> {
    create(name.into(), |w| {
        for i in 0..(seconds * RATE as f64) as u32 {
            let t = i as f32 / RATE as f32;
            let tone = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
            let noise = (i.wrapping_mul(0x9e37_79b1) >> 8) as f32 / (1 << 23) as f32 - 1.;
            let hit = noise * (-(t % 0.25) * 50.).exp() * 0.3;
            let y = tone(60.) * 0.2 + tone(440.) * 0.1 + hit;
            w.write_sample(y)?;
            w.write_sample(y * 0.8)?;
        }
        Ok(())
    })
}
pub(in crate::studio) struct Rig {
    pub a: Studio,
    pub dir: tempfile::TempDir,
}
impl std::ops::Deref for Rig {
    type Target = Studio;
    fn deref(&self) -> &Studio {
        &self.a
    }
}
impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Studio {
        &mut self.a
    }
}
impl Rig {
    fn new(tracks: Vec<Track>) -> Result<Self> {
        let s = Session {
            tracks,
            master: 1.,
            ..Session::default()
        };
        let dir = tempfile::tempdir()?;
        let mut a = Studio::from_session(s, "Song".into());
        a.shelf.root = Some(dir.path().into());
        a.live.desk = Some(vec![]);
        a.shelf.settings.stems.quality = Quality::Fast;
        a.arrange_refresh();
        Ok(Self { a, dir })
    }
    /// Go on until every split is done.
    fn wait(&mut self) -> Result<()> {
        let until = Instant::now() + Duration::from_secs(120);
        while self.splitting() {
            assert!(Instant::now() < until, "{}", self.status);
            std::thread::sleep(Duration::from_millis(2));
            self.a.tick()?;
        }
        Ok(())
    }
    fn bytes(&self) -> Result<Vec<u8>> {
        let path = self.dir.path().join("state.tcs");
        self.now.session.save(&path, true)?;
        Ok(fs::read(path)?)
    }
    fn saved(&mut self, path: &Path) -> Result<()> {
        let path = path.to_string_lossy().into_owned();
        self.a.save_named(&path)?;
        let until = Instant::now() + Duration::from_secs(60);
        while self.writes() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
            self.a.save_tick()?;
        }
        Ok(())
    }
    fn names(&self) -> String {
        let s = &self.now.session;
        let all = s.outline(true).into_iter().map(|l| match l.row {
            Row::Track(i) => s.tracks[i].lane.name.clone(),
            Row::Folder(i) => format!("[{}]", s.folders[i].name),
        });
        all.collect::<Vec<_>>().join(" ")
    }
}

#[test]
fn a_split_is_one_step_and_undo_is_exact() -> Result<()> {
    let mut a = Rig::new(vec![loops("Loop", 1.)?, loops("Other", 0.5)?])?;
    let before = a.bytes()?;
    a.split_go()?;
    assert!(a.splitting() && a.animating() && !a.busy());
    let s = &a.now.session;
    assert!(a
        .split_of(&s.tracks[0], &s.tracks[0].lane.clips[0])
        .is_some());
    assert!(a
        .split_of(&s.tracks[1], &s.tracks[1].lane.clips[0])
        .is_none());
    a.wait()?;
    assert_eq!(
        a.names(),
        "Loop [Loop] Drums Bass Voice Rest Other",
        "{}",
        a.status
    );
    assert_eq!((a.undo.len(), a.now.track), (1, 1));
    assert!(a.status.contains("Split into stems"), "{}", a.status);
    let after = a.bytes()?;
    a.action(Action::Undo)?;
    assert!(a.bytes()? == before);
    a.action(Action::Redo)?;
    assert!(a.bytes()? == after);
    Ok(())
}
#[test]
fn splits_wait_in_line_while_the_project_goes_on() -> Result<()> {
    let mut a = Rig::new(vec![loops("One", 0.6)?, loops("Two", 0.6)?])?;
    for i in 0..2 {
        a.pick_clips(vec![(i, 0)]);
        a.split_go()?;
    }
    assert!(
        a.status.contains("Two is split after 1 other"),
        "{}",
        a.status
    );
    let s = &a.now.session;
    let of = |i: usize| a.split_of(&s.tracks[i], &s.tracks[i].lane.clips[0]);
    assert!(matches!((of(0), of(1)), (Some(Some(_)), Some(None))));
    // The second one is moved meanwhile, and its stems lie where it is then.
    a.arrange_change("Move", |s| {
        s.tracks[1].lane.clips[0].start = 30_000;
        Ok(())
    })?;
    a.wait()?;
    assert_eq!(
        a.names(),
        "One [One] Drums Bass Voice Rest Two [Two] Drums Bass Voice Rest"
    );
    assert_eq!(a.now.session.tracks[6].lane.clips[0].start, 30_000);
    assert_eq!(a.undo.len(), 3);
    // Both sides are not quite the same here, so nothing is said about that.
    assert!(!a.status.contains("mono"), "{}", a.status);
    Ok(())
}
#[test]
fn a_cancelled_split_leaves_nothing() -> Result<()> {
    let mut a = Rig::new(vec![loops("One", 3.)?])?;
    let before = a.bytes()?;
    a.split_go()?;
    a.split_go()?;
    a.split_cancel()?;
    a.wait()?;
    assert!(a.status.contains("Nothing changed"), "{}", a.status);
    assert!(a.bytes()? == before && a.undo.is_empty());
    let rest = fs::read_dir(a.dir.path().join("Takes"))?.count();
    assert_eq!(rest, 0);
    // One whose clip is gone by then changes nothing either, and says so.
    a.split_go()?;
    a.arrange_change("Trim", |s| {
        s.tracks[0].lane.clips[0].len -= 100;
        Ok(())
    })?;
    let e = a.wait().unwrap_err();
    assert!(e.to_string().contains("changed meanwhile"), "{e}");
    assert_eq!(a.now.session.tracks.len(), 1);
    Ok(())
}
#[test]
fn a_file_saved_meanwhile_goes_on_when_it_is_opened() -> Result<()> {
    let mut a = Rig::new(vec![loops("One", 1.)?, loops("Two", 0.5)?])?;
    let file = a.dir.path().join("Song.tcs");
    a.split_go()?;
    a.pick_clips(vec![(1, 0)]);
    a.split_go()?;
    a.saved(&file)?;
    // As if the program had been killed: what it did since is gone.
    let kept = fs::read(&file)?;
    a.wait()?;
    let done = a.names();
    let sound = crate::audio::tests::render(&a.now.session)?;
    let dir = a.dir.path().to_owned();
    assert_eq!(Session::open(&file)?.stems.waiting.len(), 2);
    assert!(fs::read(&file)? == kept);

    let mut b = Studio::new(Some(&file))?;
    assert!(b.now.session.stems.waiting.is_empty() && b.splitting());
    b.shelf.root = Some(dir.clone());
    b.live.desk = Some(vec![]);
    let mut b = Rig {
        a: b,
        dir: tempfile::tempdir()?,
    };
    b.wait()?;
    assert_eq!(b.names(), done);
    // The same samples as in the program that went on.
    assert!(crate::audio::tests::render(&b.now.session)? == sound);
    // Saved again, there is nothing left to do.
    b.saved(&dir.join("Done.tcs"))?;
    assert!(Session::open(&dir.join("Done.tcs"))?
        .stems
        .waiting
        .is_empty());
    Ok(())
}
#[test]
fn the_page_has_every_setting_and_keeps_it() -> Result<()> {
    let mut a = Rig::new(vec![loops("One", 0.3)?])?;
    a.open_bounce()?;
    a.a.tick()?;
    let at = a
        .bounce_tools()
        .iter()
        .position(|t| t.label == "Split into stems")
        .unwrap();
    let value = |a: &Studio, k: usize| a.bounce_tools()[at + k].value.to_string();
    assert_eq!(value(&a, 1), "Drums, bass, voice and the rest");
    a.bounce_tool(at + 1, 1)?;
    assert_eq!(a.splitter().ways, Ways::Five);
    a.bounce_tool(at + 1, 1)?;
    a.bounce_tool(at + 2, -1)?;
    assert_eq!(
        (a.splitter().ways, a.splitter().quality),
        (Ways::Two, Quality::Careful)
    );
    a.shelf.settings.stems.quality = Quality::Fast;
    // A program is asked for, and only one that can be run is taken.
    a.bounce_tool(at + 3, 1)?;
    assert!(a.entering());
    assert!(a.split_program_set("/nowhere/at/all").is_err());
    let path = a.dir.path().join("copies");
    let text = "#!/bin/sh\nin=$1; out=$2; shift 2; for n; do cp \"$in\" \"$out/$n.wav\"; done\n";
    crate::audio::tests::write_program(&path, text.as_bytes())?;
    assert!(a.split_program_set(&path.to_string_lossy()).is_err());
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    a.split_program_set(&path.to_string_lossy())?;
    assert_eq!(value(&a, 3), "copies");
    a.desk.entry = None;
    a.bounce_tool(at, 1)?;
    a.wait()?;
    assert_eq!(a.names(), "One [One] Drums Rest", "{}", a.status);
    // It has handed the source on, so both sound like that.
    let t = &a.now.session.tracks;
    let all = |t: &Track| t.media.samples(0, t.media.frames);
    assert!(all(&t[1])? == all(&t[2])?);
    a.split_program_set("")?;
    assert_eq!(value(&a, 3), "Built in");
    Ok(())
}
#[test]
fn what_cannot_be_split_says_why() -> Result<()> {
    let notes = crate::session::pattern(120., vec![(0, 60, 100)])?;
    let mut a = Rig::new(vec![notes, loops("One", 0.3)?])?;
    // Notes are bounced for it, if something plays them.
    a.a.now.session.tracks[0].lane.rest.instrument = true;
    let e = a.split_go().unwrap_err().to_string();
    assert!(e.contains("Reactivate it"), "{e}");
    a.arrange.range = Some((100, 3_000));
    (a.arrange.on, a.arrange.lanes) = (On::Time, Some(vec![0, 1]));
    a.split_go()?;
    a.wait()?;
    assert_eq!(a.now.session.tracks[2].lane.clips[0].start, 100);
    // Mono is said to be weak.
    let mono = create("Mono".into(), |w| {
        for i in 0..9_000 {
            let y = (i as f32 * 0.05).sin() * 0.3;
            w.write_sample(y)?;
            w.write_sample(y)?;
        }
        Ok(())
    })?;
    let mut a = Rig::new(vec![mono])?;
    a.split_go()?;
    a.wait()?;
    assert!(a.status.contains("mono"), "{}", a.status);
    Ok(())
}
