// SPDX-License-Identifier: GPL-3.0-or-later
//! The beginning of a MIDI file or a project, to be heard before it is opened.
//! Both are read on the thread of the preview and only for it.
use super::{hear::Stage, *};
use crate::audio::preview::Show;
use session::tempo::Bpm;

/// Longest beginning, in seconds.
pub(in crate::studio) const START: u64 = 30;
/// Bars of a MIDI file.
const BARS: u32 = 16;
/// A project with more bytes than this is not read for listening.
const LARGEST: u64 = 1 << 30;

/// Something to hear of a file that is opened as a whole. No plug-in is started
/// for it.
pub(super) fn beginning(path: &Path, what: &What) -> Result<Show> {
    let mut s = match what {
        What::Midi => notes(path)?,
        _ => project(path)?,
    };
    s.conform()?;
    let clips = s.tracks.iter().flat_map(|t| &t.lane.clips);
    let clips = clips.filter(|c| !c.is_blank());
    let from = clips.clone().map(|c| c.start).min();
    let from = from.context("There is nothing to hear in it")?;
    let end = clips.map(|c| c.end()).max().unwrap_or(from);
    let most = START * RATE as u64;
    Ok(Stage::show(s, from, (end - from).min(most)))
}
fn notes(path: &Path) -> Result<Session> {
    let mut s = Session::default();
    let file = session::read_sequence(path, s.bpm)?;
    s.bpm = file.bpm.unwrap_or(s.bpm).clamp(Bpm::MIN, Bpm::MAX);
    for mut part in file.parts {
        part.bpm = s.bpm;
        part.resize(part.bars.min(BARS));
        if !part.notes.is_empty() {
            let voice = session::Voice::Saw;
            let t = session::sequence_track(say("Preview").into(), part, voice, 0, &[])?;
            s.tracks.push(t);
        }
    }
    ensure!(!s.tracks.is_empty(), "No notes in the first {BARS} bars", BARS);
    Ok(s)
}
fn project(path: &Path) -> Result<Session> {
    ensure!(
        path.metadata()?.len() <= LARGEST,
        "This project is too large for a preview. Open it instead"
    );
    let mut s = match session::interchange::is_project(path) {
        true => session::interchange::open(path, &Default::default())?.session,
        false => Session::open(path)?,
    };
    s.rest_plugins();
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beginning_of_a_file_is_short_and_starts_no_plug_in() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut project = Studio::new(None)?.now.session;
        let plugin: crate::audio::plugins::Plugin = serde_json::from_str(
            r#"{"path":"/untrusted.clap","id":"x","label":"Untrusted"}"#,
        )?;
        project.tracks[0].lane.plugin = Some(plugin.clone());
        let hosted = crate::audio::sound::Module::host(plugin);
        let bus = project.routing.add("Echo")?;
        assert_eq!(bus, project.routing.buses[0].id);
        project.routing.buses[0].effects.modules.push(hosted);
        let path = dir.path().join("received.tcs");
        project.save(&path, false)?;
        let before = std::fs::read(&path)?;
        let show = beginning(&path, &What::Project)?;
        assert!(show.session.has_plugins());
        assert!(show.session.seats().iter().all(|(_, on, _)| !on));
        assert!(show.frames <= START * RATE as u64);
        crate::audio::Graph::new(&show.session, 0, false)?;
        assert!(std::fs::read(&path)? == before);

        let midi = dir.path().join("riff.mid");
        session::write_midi(&midi, 90, &[(0, 60, 100), (8, 67, 90)])?;
        let show = beginning(&midi, &What::Midi)?;
        assert!(show.session.bpm == 90 && show.frames > 0);
        assert!(beginning(dir.path(), &What::Midi).is_err());
        assert!(beginning(&midi, &What::Project).is_err());
        Ok(())
    }
    /// By the key alone, and not from the network.
    #[test]
    fn a_project_is_heard_when_asked_for() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut a = Studio::new(None)?;
        browser::tests::begin(&mut a, dir.path());
        let song = a.now.session.clone();
        let files = dir.path().join("files");
        std::fs::create_dir_all(&files)?;
        song.save(&files.join("Wolkenbank.tcs"), false)?;
        session::write_midi(&files.join("Wolkenbank.mid"), 90, &[(0, 60, 100)])?;
        a.folder_add(files.to_str().context("No text")?)?;
        a.browser_panel()?;
        a.browser_type("wolkenbank")?;
        browser::tests::settle(&mut a)?;
        let mut heard = 0;
        for _ in 0..2 {
            let item = a.browser.item().context("No result")?.clone();
            assert!(matches!(item.what, What::Midi | What::Project), "{item:?}");
            a.browser_key(Key::Hear)?;
            let made = a.browser.hear.made.take().context("Not heard")??;
            assert!(!made.session.tracks.is_empty());
            heard += 1;
            // What came with a message has no way to files.
            a.browser.far = true;
            a.hear_stop();
            assert!(a.hear_item(item).is_err());
            assert!(a.browser.hear.made.is_none());
            a.browser.far = false;
            a.browser_key(Key::Move(1))?;
        }
        assert_eq!(heard, 2);
        Ok(())
    }
}
