// SPDX-License-Identifier: GPL-3.0-or-later
//! Automation clips in the library. Everything about the files themselves is in
//! `session/autoclips/library.rs`.
use super::*;
use session::autoclips::library::{Library, Saved};

/// Below the folder of the user.
const FOLDER: &str = "Music/TrackCraft/Skia/Automation";

impl Studio {
    pub(in crate::studio) fn blocks_library(&self) -> Result<Library> {
        if let Some(folder) = &self.arrange.strands.blocks.folder {
            return Ok(Library::new(folder));
        }
        let home = std::env::var_os("HOME").context("Missing home directory")?;
        Ok(Library::new(PathBuf::from(home).join(FOLDER)))
    }
    pub(in crate::studio::strands) fn blocks_save(&mut self, name: &str) -> Result<()> {
        let all = self.blocks_aim();
        let p = all.first().context(NONE)?;
        let b = self.blocks_get(p).context(NONE)?;
        let map = self.now.session.sections();
        let saved = Saved::of(b, p.param.layer(), &map, name.trim());
        let path = self.blocks_library()?.save(&saved, false)?;
        self.status = said!("Saved as {path}", path = path.display());
        Ok(())
    }
    /// The files as a list: name, and what there is to say about each.
    pub(in crate::studio) fn blocks_files(&self) -> Vec<(String, String)> {
        let Ok(library) = self.blocks_library() else {
            return vec![];
        };
        let line = |name: String| {
            let about = match library.load(&name) {
                Ok(s) => {
                    let beats = s.beats as f64 / tempo::QUARTER as f64;
                    told!("{beats:.2} quarter notes of {kind_of}", beats, kind_of = kind_of(s.kind))
                }
                Err(e) => told!("{e:#}", e),
            };
            (name, about)
        };
        library.list().into_iter().map(line).collect()
    }
    /// Put one at the playhead, in the lane of its kind for the setting with
    /// the keys.
    pub(in crate::studio) fn blocks_load(&mut self, name: &str) -> Result<()> {
        let saved = self.blocks_library()?.load(name)?;
        let place = self.strand_lane()?;
        let to = Place::new(place.owner, place.param.kind(saved.kind));
        if let Some(why) = auto::fixed(&self.now.session, to.owner, &to.param) {
            bail!(why);
        }
        let at = at_of(&to, self.cursor);
        let rule = self.lane_new_rule(to.owner, &to.param);
        self.blocks_change(Deed::Load, false, |s| {
            s.with_shelf(to.owner, |f| {
                let i = f.open_with(&to.param, rule);
                f.rows[i].blocks = true;
            });
            auto::settle(s, to.owner, &to.param);
            let b = saved.block(&s.sections(), at.at);
            s.lay_block(&at, b, false)
        })?;
        self.strand_give(to);
        self.strand_reveal();
        self.blocks_pick(vec![at]);
        self.status = said!("{name} at the playhead   •   Ctrl+Z to undo", name = own(name));
        Ok(())
    }
}
