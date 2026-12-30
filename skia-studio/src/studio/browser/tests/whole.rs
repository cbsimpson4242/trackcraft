// SPDX-License-Identifier: GPL-3.0-or-later
//! Tracks and folders as presets that keep what is on their timeline, through
//! the form and back into a project.
use super::*;
use session::folders::Row;

fn save(a: &mut Studio, name: &str, turns: &str) -> Result<()> {
    a.perform(commands::index("preset.save-track"))?;
    a.type_text(name)?;
    keys(a, turns)?;
    keys(a, "Enter")?;
    assert!(a.browser.form.is_none(), "{}", a.status);
    settle(a)
}
fn find(a: &mut Studio, name: &str) -> Result<()> {
    if a.browser.shown.is_some() {
        a.browser_close()?;
    }
    a.browser_panel()?;
    until(a, "seen", |a| {
        let all = a.browser.catalogue();
        let found = all.items.iter().any(|i| i.about.name == name);
        found && !all.busy
    })?;
    search(a, name)?;
    assert_eq!(first(a), name);
    Ok(())
}
fn real(t: &session::Track) -> usize {
    t.lane.clips.iter().filter(|c| !c.is_blank()).count()
}
fn wave(s: &Session) -> Result<Vec<f32>> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("x.wav");
    crate::audio::export(s, &p)?;
    let mut r = hound::WavReader::open(p)?;
    Ok(r.samples::<f32>().map(|x| x.unwrap()).collect())
}

#[test]
fn a_track_is_saved_with_its_clips_when_the_form_says_so() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.track = 0;
    let own = real(&a.now.session.tracks[0]);
    assert!(own > 0);
    // Without a word it is the kind of preset that it always was.
    save(&mut a, "Plain one", "")?;
    let file = |name: &str| keep::path_for(&library(dir.path()), Kind::Track, name);
    assert_eq!(preset::peek(&file("Plain one"))?.format, 1);
    save(&mut a, "Full one", "Up Right Up Right")?;
    assert_eq!(preset::peek(&file("Full one"))?.format, 3);
    find(&mut a, "Full one")?;
    let (before, had) = (a.now.session.clone(), steps(&a));
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert_eq!(
        a.now.session.tracks.len(),
        before.tracks.len() + 1,
        "{}",
        a.status
    );
    assert_eq!(steps(&a), had + 1);
    let new = &a.now.session.tracks[a.now.track];
    assert_eq!(real(new), own);
    let starts =
        |t: &session::Track| -> Vec<u64> { t.lane.clips.iter().map(|c| c.start).collect() };
    assert_eq!(starts(new), starts(&before.tracks[0]));
    a.action(Undo)?;
    same(&a.now.session, &before, "after undo");
    // The other one lands empty, as before.
    find(&mut a, "Plain one")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    assert_eq!(real(&a.now.session.tracks[a.now.track]), 0);
    Ok(())
}

#[test]
fn a_folder_is_saved_with_its_tracks_and_lands_as_a_whole() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.session.fold_tracks(&[0, 1], "Section")?;
    let id = a.now.session.folders[0].id;
    a.pick_folder(id);
    assert!(matches!(a.focus_row(), Row::Folder(_)));
    let alone = {
        let mut s = a.now.session.clone();
        let rest: Vec<usize> = (2..s.tracks.len()).collect();
        s.remove_rows(&rest, &[])?;
        for t in &mut s.tracks {
            t.lane.routing.sends.clear();
        }
        a.now.session.tracks[..2]
            .iter_mut()
            .for_each(|t| t.lane.routing.sends.clear());
        wave(&s)?
    };
    save(&mut a, "Section", "Up Up Right Up Right")?;
    let mut frame = a.now.session.frame();
    (frame.master, frame.bus_gain) = (a.now.session.master, a.now.session.bus_gain);
    let mut a = Studio::from_session(frame, "Another".into());
    begin(&mut a, dir.path());
    find(&mut a, "Section")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    let s = &a.now.session;
    assert_eq!((s.tracks.len(), s.folders.len()), (2, 1), "{}", a.status);
    assert_eq!(s.folders[0].name, "Section");
    assert!(matches!(a.focus_row(), Row::Folder(_)));
    let new = wave(s)?;
    let far = new.iter().zip(&alone).map(|(x, y)| (x - y).abs());
    let far = far.fold(0f32, f32::max);
    assert!(new == alone, "{} {} {far}", new.len(), alone.len());
    // Nothing in it if the form says so.
    let id = s.folders[0].id;
    a.pick_folder(id);
    save(&mut a, "Shell", "Up Right")?;
    find(&mut a, "Shell")?;
    keys(&mut a, "Enter")?;
    settle(&mut a)?;
    let s = &a.now.session;
    assert_eq!((s.tracks.len(), s.folders.len()), (2, 2), "{}", a.status);
    Ok(())
}

#[test]
fn a_whole_track_is_heard_before_it_is_used_and_its_form_fits() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut a = open(dir.path())?;
    a.now.track = 0;
    save(&mut a, "Heard one", "Up Up Right")?;
    find(&mut a, "Heard one")?;
    keys(&mut a, "Ctrl+Space")?;
    until(&mut a, "made", |a| a.browser.hear.made.is_some())?;
    let show = a.browser.hear.made.take().context("Nothing made")??;
    assert!(show.session.tracks.iter().any(|t| real(t) > 0));
    a.pick_folder(a.now.session.folders.first().map_or(0, |f| f.id));
    a.perform(commands::index("preset.save-track"))?;
    everywhere(&mut a, |hits, _| {
        let fields = hits
            .iter()
            .filter(|h| matches!(h.action, Library(Part::Input(_))));
        assert!(fields.count() >= 10);
    })
}
