// SPDX-License-Identifier: GPL-3.0-or-later
//! Names that are typed into a field of `entry.rs`: of tracks, projects, clips,
//! scenes and remote controls, and of files and folders.
use super::{entry::What, *};

const MAX_NAME: usize = 80;

impl Studio {
    /// A field that is typed into waits for whatever is under way.
    fn name_ready(&mut self) -> Result<()> {
        ensure!(!self.live.running, "Stop the performance first");
        self.name_free()
    }
    fn name_free(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        self.release()?;
        self.finish_write();
        Ok(())
    }
    /// Ask for the name of the selected track.
    pub(super) fn track_name_open(&mut self) -> Result<()> {
        self.name_ready()?;
        let i = self.now.track;
        let t = self.now.session.tracks.get(i);
        let name = t.context("Select a track first")?.lane.name.clone();
        self.enter(What::Track(i, name.clone()), "Name of this track", name, "");
        Ok(())
    }
    pub(super) fn project_name_open(&mut self) -> Result<()> {
        self.name_ready()?;
        let note = "Save as suggests it. The file keeps its name until then";
        self.enter(What::Project, "Name of this project", self.title.clone(), note);
        Ok(())
    }
    /// The clip in the chosen slot of the launcher, or the scene. This works
    /// during a performance.
    pub(super) fn launch_name_open(&mut self) -> Result<()> {
        self.name_free()?;
        let (track, j, name) = self.grid_label();
        let title = match track {
            Some(_) => "Name of this clip",
            None => "Name of this scene",
        };
        self.enter(What::Launch(track, j), title, name, "It may be empty");
        Ok(())
    }
    /// The page of remote controls, or its chosen knob.
    pub(super) fn remote_name_open(&mut self, knob: bool) -> Result<()> {
        self.name_ready()?;
        let title = match knob {
            true => "Name of this knob",
            false => "Name of this page",
        };
        self.enter(What::Remote(knob), title, self.remote_label(knob), "");
        Ok(())
    }
    /// An exclusive message for the plug-in on show.
    pub(super) fn message_open(&mut self) -> Result<()> {
        self.name_ready()?;
        let uid = self.guest_message_goal();
        let uid = uid.context("This plug-in does not run now")?;
        let note = "Its bytes in hexadecimal, like 7E 7F 06 01";
        self.enter(What::Message(uid), "Message for this plug-in", String::new(), note);
        Ok(())
    }
    /// A folder that plug-ins are looked for in.
    pub(super) fn plugin_folder_open(&mut self) -> Result<()> {
        self.name_ready()?;
        let note = "A full path, or one from your home folder with ~/";
        self.enter(What::PluginFolder, "Folder with plug-ins", String::new(), note);
        Ok(())
    }
    pub(super) fn track_named(&mut self, i: usize, old: &str, text: &str) -> Result<()> {
        let name = clean(text)?;
        let t = self.now.session.tracks.get(i);
        ensure!(
            t.is_some_and(|t| t.lane.name == old),
            "That track changed. Press Esc and select it again"
        );
        if name == old {
            self.status = say("Name unchanged").into();
            return Ok(());
        }
        let base = self.now.clone();
        self.now.session.tracks[i].lane.name = name.clone();
        self.commit(base);
        self.status = said!("Track renamed to {name}   •   Ctrl+Z to undo", name);
        Ok(())
    }
    pub(super) fn project_named(&mut self, text: &str) -> Result<()> {
        let name = clean(text)?;
        ensure!(!self.busy(), "Wait for the current file to finish");
        if name == self.title {
            self.status = say("Name unchanged").into();
            return Ok(());
        }
        // The name lives in the file name, so it is unsaved work.
        self.title = name;
        self.serial += 1;
        self.now.id = self.serial;
        self.status = say("Project renamed   •   Save as writes a file with this name").into();
        Ok(())
    }
}
fn clean(text: &str) -> Result<String> {
    let name = text.trim();
    ensure!(!name.is_empty(), "Type a name first");
    ensure!(
        name.chars().count() <= MAX_NAME && !name.chars().any(char::is_control),
        "Use a name up to {MAX_NAME} characters",
        MAX_NAME);
    Ok(name.into())
}
fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
pub(super) fn expand(text: &str) -> Result<PathBuf> {
    let path = match text.strip_prefix("~/") {
        Some(rest) => home()?.join(rest),
        None if text == "~" => home()?,
        None => PathBuf::from(text),
    };
    ensure!(path.is_absolute(), "Type a full path starting with / or ~/");
    Ok(path)
}
/// A place for a new file. Existing files are refused here and again when the
/// finished file is put in place.
pub(super) fn target(text: &str, dir: impl FnOnce() -> Result<PathBuf>) -> Result<PathBuf> {
    let path = any_target(text, dir)?;
    ensure!(
        path.symlink_metadata().is_err(),
        "{what} already exists. Choose another name",
        what = file_name(&path)
    );
    Ok(path)
}
/// A bare name goes in `dir`. A path must name an existing folder.
pub(super) fn any_target(text: &str, dir: impl FnOnce() -> Result<PathBuf>) -> Result<PathBuf> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && !text.ends_with('/'),
        "Type a file name first"
    );
    let mut path = if text.contains('/') {
        expand(text)?
    } else {
        dir()?.join(text)
    };
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .context("Type a file name")?;
    let base = match name.rsplit_once('.') {
        Some((base, ext)) if ext.eq_ignore_ascii_case("tcs") => base,
        _ => name,
    }
    .trim();
    ensure!(
        !base.is_empty() && !base.starts_with('.') && base.len() <= 200,
        "Choose a visible file name up to 200 bytes"
    );
    let name = format!("{base}.tcs");
    path.set_file_name(name);
    ensure!(
        path.parent().is_some_and(Path::is_dir),
        "That folder does not exist"
    );
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_checked_before_anything_is_written() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = || Ok(dir.path().to_owned());
        assert_eq!(target("Mix v1.2", base)?, dir.path().join("Mix v1.2.tcs"));
        assert_eq!(target(" Mix.TCS ", base)?, dir.path().join("Mix.tcs"));
        for bad in ["", "  ", "a/", "../x", ".hidden", ".tcs", "/", "/no/such/x"] {
            assert!(target(bad, base).is_err(), "{bad:?}");
        }
        Ok(())
    }

    #[test]
    fn tracks_and_projects_get_their_names() -> Result<()> {
        let mut a = Studio::new(None)?;
        // From the mixer in the whole window, which stays.
        a.layout_show(layout::Kind::Mix)?;
        a.track_name_open()?;
        assert!(a.layout.mixing() && a.entering());
        a.entry_key("\u{1b}")?;
        a.action(Select(1))?;
        a.track_name_open()?;
        a.entry_key("\u{8}")?;
        a.type_text("s")?;
        a.entry_key("\n")?;
        assert_eq!(a.now.session.tracks[1].lane.name, "Deep Kics");
        a.action(Undo)?;
        assert_eq!(a.now.session.tracks[1].lane.name, "Deep Kick");
        assert!(!a.dirty());
        a.track_name_open()?;
        a.type_text(&"x".repeat(200))?;
        assert_eq!(a.desk.entry.as_ref().unwrap().text.len(), MAX_NAME);
        a.entry_key("\u{1b}")?;
        assert!(!a.entering() && !a.dirty());
        a.track_name_open()?;
        a.type_text(" ")?;
        a.entry_key("\n").unwrap_err();
        assert!(a.entering(), "a refused name stays for another try");
        a.entry_key("\u{1b}")?;
        a.project_name_open()?;
        a.type_text("Sunrise\u{7}")?;
        a.entry_key("\n")?;
        assert!(a.title == "Sunrise" && a.dirty());
        Ok(())
    }
}
