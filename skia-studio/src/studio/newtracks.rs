// SPDX-License-Identifier: GPL-3.0-or-later
//! New tracks, folders and buses. Each kind can have a default that the user
//! made from one of their own; without one they are plain. The files of the
//! defaults are in `session/catalog/usual.rs`.
use super::{
    dialog::{Dialog, Item, Purpose},
    templates::{keeps, kept},
    *,
};
use session::{
    catalog::{
        shelf::{self, About},
        usual::Kind,
    },
    folders::{Place, Row},
    piece::Keep,
    Track,
};

/// What a default is made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Track(usize),
    Folder(u16),
    Bus(u16),
}

impl Studio {
    /// Where the templates are. Tests without a folder of their own have none.
    pub(super) fn template_dir(&self) -> Option<PathBuf> {
        if cfg!(test) && self.shelf.root.is_none() {
            return None;
        }
        self.place("Templates").ok()
    }
    /// What new ones of a kind begin like, if the user chose something.
    pub(super) fn usual_piece(&self, kind: Kind) -> Result<Option<Session>> {
        let dir = self.template_dir().filter(|_| !self.shelf.guest);
        let Some(path) = dir.map(|d| kind.file(&d)) else {
            return Ok(None);
        };
        if !path.is_file() {
            return Ok(None);
        }
        let read = || -> Result<Session> {
            let mut s = Session::open(&path)?;
            ensure!(kind.fits(&s), "It holds something else");
            self.replant(&mut s, &About::read(&path).ports);
            Ok(s)
        };
        let named = || told!("The default for this kind cannot be used: {kind}", kind = kind.name());
        read().with_context(named).map(Some)
    }
    /// Below the row with the focus, like tracks that are pasted.
    pub(super) fn below_focus(&self) -> Place {
        let s = &self.now.session;
        match self.focus_row() {
            Row::Folder(k) => Place {
                folder: s.folders[k].parent,
                index: s.folder_tracks(s.folders[k].id).end,
            },
            Row::Track(i) => Place {
                folder: s.tracks.get(i).map_or(0, |t| t.lane.folder),
                index: (i + 1).min(s.tracks.len()),
            },
        }
    }
    pub fn new_track(&mut self, kind: Kind, plain: bool) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        let like = if plain {
            Ok(None)
        } else {
            self.usual_piece(kind)
        };
        // One that cannot be read is no reason to have no track.
        let (like, trouble) = match like {
            Ok(like) => (like, String::new()),
            Err(e) => (None, told!("   •   {e:#}", e)),
        };
        let place = self.below_focus();
        let label = told!("New {kind}", kind = lang::lower(kind.name()));
        let new = self.arrange_change(&label, |s| {
            let new = s.begin(kind, like.as_ref(), place)?;
            audio::routing::check(s)?;
            Ok(new)
        })?;
        let mut name = String::new();
        if let Some(id) = new.folder {
            self.pick_folder(id);
            name = self.now.session.folder(id).map_or(name, |f| f.name.clone());
        } else if !new.tracks.is_empty() {
            self.arrange.folder = None;
            (self.now.track, self.now.clip) = (new.tracks.start, 0);
            self.pick_tracks(new.tracks.collect());
            name = self.now.session.tracks[self.now.track].lane.name.clone();
        } else if let Some(at) = new.bus.and_then(|id| self.now.session.routing.index(id)) {
            self.bus_show(at);
            name = self.now.session.routing.buses[at].name.clone();
        }
        self.reveal_row(self.focus_row());
        self.status = match like {
            Some(_) => said!("{name} added like your default", name),
            None => said!("{name} added", name),
        };
        if !new.lost.is_empty() {
            self.status += &told!("   •   Left out: {lost}", lost = new.lost.join(", "));
        }
        self.status += &trouble;
        Ok(())
    }
    /// A plain one of the same kind as the row with the focus.
    pub fn new_plain(&mut self) -> Result<()> {
        let kind = match self.usual_source() {
            Ok(Source::Folder(_)) => Kind::Folder,
            Ok(Source::Bus(_)) => Kind::Bus,
            Ok(Source::Track(i)) => Kind::of(&self.now.session.tracks[i]),
            Err(_) => Kind::Instrument,
        };
        self.new_track(kind, true)
    }
    /// Choose what to add.
    pub fn new_ask(&mut self) -> Result<()> {
        ensure!(!self.capturing(), "Stop recording first");
        let names = Kind::ALL.map(|k| say(k.name()).to_string()).to_vec();
        let items = vec![
            Item::pick("Kind", names, 0, "What it plays, records or holds"),
            Item::switch("Plain", false, "Leave out your default for this kind"),
        ];
        self.dialog(Dialog::new(Purpose::NewTrack, "New track", items, "Add"));
        Ok(())
    }
    pub(super) fn new_done(&mut self, f: &Dialog) -> Result<bool> {
        self.new_track(Kind::ALL[f.picked(0)], f.on(1))?;
        Ok(true)
    }

    // ---------------------------------------------------- takes and others

    /// Put one like the default at the end, with nothing to play.
    pub(super) fn usual_into(s: &mut Session, kind: Kind, like: &Session) -> Result<usize> {
        let mut like = like.clone();
        like.thin(Keep {
            automation: true,
            ..Keep::NOTHING
        })?;
        let index = s.tracks.len();
        let new = s.begin(kind, Some(&like), Place { folder: 0, index })?;
        Ok(new.tracks.start)
    }
    /// Add a track like the default, once `edit` has put something on it.
    pub(super) fn add_usual(
        &mut self,
        kind: Kind,
        like: &Session,
        edit: impl FnOnce(&mut Track) -> Result<()>,
    ) -> Result<()> {
        let mut s = self.now.session.clone();
        let i = Self::usual_into(&mut s, kind, like)?;
        edit(&mut s.tracks[i])?;
        s.check_whole()?;
        let base = self.now.clone();
        self.now.session = s;
        (self.now.track, self.now.clip) = (i, 0);
        self.commit(base);
        self.action(Fit)?;
        self.rebuild()?;
        self.status = say("Track added").into();
        Ok(())
    }

    // ----------------------------------------------------------- defaults

    /// The bus that the mixer or the page of buses is at.
    fn bus_here(&self) -> Option<u16> {
        if self.arrange.focus || self.inspector.focus {
            return None;
        }
        let s = &self.now.session;
        match self.tab {
            Tab::Mixer => match self.mixer.strips.get(self.mixer.at)?.lane {
                mixer::Lane::Folder(_, id) | mixer::Lane::Bus(id) => Some(id).filter(|id| *id != 0),
                _ => None,
            },
            Tab::Tools(5) if self.routes => {
                let at = self.routing.bus(&s.routing)?;
                s.routing.buses.get(at).map(|b| b.id)
            }
            _ => None,
        }
    }

    /// What the user is at: a bus on the pages about buses, or a row.
    fn usual_source(&self) -> Result<Source> {
        let s = &self.now.session;
        if let Some(id) = self.bus_here() {
            // The bus of a folder goes with that.
            let own = s.folders.iter().find(|f| f.bus == id);
            return Ok(own.map_or(Source::Bus(id), |f| Source::Folder(f.id)));
        }
        if let Some(id) = self.arrange.folder.filter(|id| s.folder(*id).is_some()) {
            return Ok(Source::Folder(id));
        }
        ensure!(self.now.track < s.tracks.len(), commands::NO_TRACKS);
        Ok(Source::Track(self.now.track))
    }
    /// Why there is nothing to make a default from.
    pub(super) fn usual_reason(&self) -> Option<&'static str> {
        self.usual_source().is_err().then_some(commands::NO_TRACKS)
    }
    /// Ask what of the chosen one a default keeps.
    pub fn usual_ask(&mut self) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        let source = self.usual_source()?;
        let s = &self.now.session;
        let (kind, name) = match source {
            Source::Track(i) => (Kind::of(&s.tracks[i]), s.tracks[i].lane.name.clone()),
            Source::Folder(id) => {
                let f = s.folder(id).context("This folder is gone")?;
                (Kind::Folder, f.name.clone())
            }
            Source::Bus(id) => {
                let b = s.routing.bus(id).context("This bus is gone")?;
                (Kind::Bus, b.name.clone())
            }
        };
        let mut items = vec![];
        if kind != Kind::Bus {
            items.extend(keeps(Keep::NOTHING));
        } else {
            items.push(Item::switch("Automation", false, "Automation curves of the bus"));
        }
        if kind == Kind::Folder {
            let about = "Every new folder brings them along";
            items.push(Item::switch("Tracks in it", true, about));
        }
        let what = lang::lower(kind.name());
        let told = told!(
            "Every new {what} will begin like {name}, with its devices, routing, colour and \
             input. The page of templates shows it and can take it away again.",
            what,
            name);
        let title = told!("Default for a new {what}", what);
        let form = Dialog::new(
            Purpose::Usual(kind, source),
            &title,
            items,
            "Use as default",
        );
        self.dialog(form.told(vec![told]));
        Ok(())
    }
    pub(super) fn usual_done(&mut self, kind: Kind, source: Source, f: &Dialog) -> Result<bool> {
        self.hosted_flush();
        let s = &self.now.session;
        let mut piece = match source {
            Source::Track(i) => s.piece(&[i], &[], &[])?,
            Source::Folder(id) => s.piece(&[], &[id], &[])?,
            Source::Bus(id) => s.piece(&[], &[], &[id])?,
        };
        let keep = match kind {
            Kind::Bus => Keep {
                automation: f.on(0),
                ..Keep::NOTHING
            },
            _ => kept(f, 0),
        };
        if kind == Kind::Folder && !f.on(3) {
            let all: Vec<usize> = (0..piece.tracks.len()).collect();
            let inner = piece.folders.iter().filter(|f| f.parent != 0).map(|f| f.id);
            let inner: Vec<u16> = inner.collect();
            piece.remove_rows(&all, &inner)?;
        }
        piece.thin(keep)?;
        ensure!(kind.fits(&piece), "This cannot be a default");
        let ports = self.uproot(&mut piece);
        let dir = self.place("Templates")?;
        let about = About {
            ports,
            usual: Some(kind),
            ..About::default()
        };
        shelf::keep_usual(&dir, kind, &piece, &about)?;
        self.status = said!(
            "A new {kind} begins like this one now",
            kind = lang::lower(kind.name())
        );
        self.stock_look();
        Ok(true)
    }
}

#[cfg(test)]
#[path = "newtracks/tests.rs"]
mod tests;
