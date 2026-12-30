// SPDX-License-Identifier: GPL-3.0-or-later
//! What new tracks begin like. For each kind there can be one file among the
//! templates: a small project with that track, folder or bus and nothing else.
use super::*;
use crate::session::{
    folders::{copy_name, Place},
    sequence::{sequence_track, Sequence},
    transfer::Tracks,
};

/// The folder in that of the templates.
pub const SHELF: &str = "New tracks";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Instrument,
    Audio,
    Folder,
    Bus,
}
impl Kind {
    pub const ALL: [Self; 4] = [Self::Instrument, Self::Audio, Self::Folder, Self::Bus];
    /// What it is called, also as a file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Instrument => "Instrument track",
            Self::Audio => "Audio track",
            Self::Folder => "Folder",
            Self::Bus => "Bus",
        }
    }
    /// The kind of a track.
    pub fn of(t: &Track) -> Self {
        match t.takes_notes() {
            true => Self::Instrument,
            false => Self::Audio,
        }
    }
    pub fn file(self, templates: &Path) -> PathBuf {
        templates.join(SHELF).join(format!("{}.tcs", self.name()))
    }
    /// The file holds what it should.
    pub fn fits(self, s: &Session) -> bool {
        match self {
            Self::Folder => s.folders.iter().any(|f| f.parent == 0),
            Self::Bus => s.tracks.is_empty() && !s.routing.buses.is_empty(),
            _ => s.folders.is_empty() && s.tracks.len() == 1 && Self::of(&s.tracks[0]) == self,
        }
    }
}
/// What was put into a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct New {
    pub tracks: std::ops::Range<usize>,
    pub folder: Option<u16>,
    pub bus: Option<u16>,
    /// Buses that it fed and that are not here.
    pub lost: Vec<String>,
}

impl Session {
    /// A new track, folder or bus, like the one in a piece or plain without
    /// one. Its name is one that nothing of its kind has here.
    pub fn begin(&mut self, kind: Kind, like: Option<&Session>, to: Place) -> Result<New> {
        match like {
            Some(like) => self.begin_like(kind, like, to),
            None => self.begin_plain(kind, to),
        }
    }
    fn begin_plain(&mut self, kind: Kind, to: Place) -> Result<New> {
        let mut track = match kind {
            Kind::Folder => {
                let name = self.unused(kind, "Folder 1");
                let id = self.add_folder(&name, to)?;
                let f = self.folder(id).context("No folder was made")?;
                return Ok(New {
                    folder: Some(id),
                    bus: Some(f.bus).filter(|b| *b != 0),
                    ..New::default()
                });
            }
            Kind::Bus => {
                let name = self.unused(kind, "Bus 1");
                return Ok(New {
                    bus: Some(self.routing.add(&name)?),
                    ..New::default()
                });
            }
            Kind::Audio => import_rest()?,
            Kind::Instrument => {
                let seq = Sequence::new(self.bpm, 1);
                let mut t = sequence_track(String::new(), seq, Voice::Saw, 0, &[])?;
                t.lane.clips = vec![Clip::blank()];
                t
            }
        };
        let plain = match kind {
            Kind::Audio => "Audio 1",
            _ => "Instrument 1",
        };
        track.lane.name = self.unused(kind, plain);
        let what = Tracks::alone(track, vec![]);
        let (at, _) = self.drop_tracks(&what, to, false)?;
        Ok(New {
            tracks: at..at + 1,
            ..New::default()
        })
    }
    fn begin_like(&mut self, kind: Kind, like: &Session, to: Place) -> Result<New> {
        ensure!(
            kind.fits(like),
            "The default for this kind holds something else"
        );
        let what = like.lift_all()?;
        let (had, buses) = (self.folders.len(), self.routing.buses.len());
        let taken = self.clone();
        let (at, lost) = self.drop_tracks(&what, to, false)?;
        let new = New {
            tracks: at..at + what.tracks.len(),
            folder: self.folders.get(had).map(|f| f.id),
            bus: self.routing.buses.get(buses).map(|b| b.id),
            lost,
        };
        match kind {
            Kind::Folder => {
                let id = new.folder.context("No folder was made")?;
                let f = self.folder_mut(id).context("No folder was made")?;
                f.name = taken.unused(kind, &f.name);
                let (bus, name) = (f.bus, f.name.clone());
                if let Some(b) = self.routing.buses.iter_mut().find(|b| b.id == bus) {
                    b.name = name;
                }
            }
            Kind::Bus => {
                let b = self.routing.buses.get_mut(buses);
                let b = b.context("No bus was made")?;
                b.name = taken.unused(kind, &b.name);
            }
            _ => {
                let l = &mut self.tracks[at].lane;
                l.name = taken.unused(kind, &l.name);
            }
        }
        Ok(new)
    }
    /// This name, or the next one like it that nothing has.
    fn unused(&self, kind: Kind, name: &str) -> String {
        let taken = |n: &str| match kind {
            Kind::Folder | Kind::Bus => {
                self.folders.iter().any(|f| f.name.eq_ignore_ascii_case(n))
                    || self
                        .routing
                        .buses
                        .iter()
                        .any(|b| b.name.eq_ignore_ascii_case(n))
            }
            _ => self.tracks.iter().any(|t| t.lane.name == n),
        };
        match taken(name) {
            true => copy_name(name, taken),
            false => name.into(),
        }
    }
}
