// SPDX-License-Identifier: GPL-3.0-or-later
//! What part of the music a track, folder or bus is, such as the drums. A mark
//! alone changes nothing about the sound; the trim of its type does. Commands,
//! the export by type and the stems view of the mixer go by them.
//!
//! A mark counts for what is inside, until something there has one of its own.
//! So the type of a strip is, in this order: its own mark, that of the nearest
//! marked folder around it, and that of the bus it plays into. A bus that
//! belongs to a folder has the mark of the folder.
use super::folders::Row;
use super::*;
use crate::audio::{
    automation::Owner,
    routing::{Output, Send},
};

/// Characters of a name of the user's own.
pub const MAX_NAME: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    Drums,
    Bass,
    Voice,
    Melody,
    Harmony,
    Effects,
    Other,
    Named(String),
}
impl Type {
    pub const ALL: [Self; 7] = [
        Self::Drums,
        Self::Bass,
        Self::Voice,
        Self::Melody,
        Self::Harmony,
        Self::Effects,
        Self::Other,
    ];
    pub fn name(&self) -> crate::lang::Name<'_> {
        crate::lang::Name::Word(match self {
            Self::Drums => "Drums",
            Self::Bass => "Bass",
            Self::Voice => "Voice",
            Self::Melody => "Melody",
            Self::Harmony => "Harmony",
            Self::Effects => "Effects",
            Self::Other => "Other",
            Self::Named(n) => return crate::lang::Name::Own(n),
        })
    }
    /// Two letters for where there is no room for the name.
    pub fn sign(&self) -> String {
        // Other languages choose letters that differ.
        let own = match self {
            Self::Named(n) => {
                let mut letters = n.chars();
                let first = letters.next().into_iter().flat_map(char::to_uppercase);
                return first.chain(letters.next()).collect();
            }
            Self::Drums => "Dr",
            Self::Bass => "Ba",
            Self::Voice => "Vo",
            Self::Melody => "Me",
            Self::Harmony => "Ha",
            Self::Effects => "Ef",
            Self::Other => "Ot",
        };
        crate::lang::say(own).into()
    }
    /// The type that somebody types. Nothing is no type at all.
    pub fn parse(text: &str) -> Result<Option<Self>> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || crate::lang::meant(&text, &["none"]).is_some() {
            return Ok(None);
        }
        let known = Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(&text) || t.name().to_string().to_lowercase() == text.to_lowercase());
        let new = known.unwrap_or(Self::Named(text));
        ensure!(
            new.valid(),
            "A type has up to {MAX_NAME} characters, and no control characters",
            MAX_NAME);
        Ok(Some(new))
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::Named(n) => {
                !n.is_empty()
                    && n.trim() == n
                    && n.chars().count() <= MAX_NAME
                    && !n.chars().any(char::is_control)
                    && Self::ALL.iter().all(|t| !t.name().eq_ignore_ascii_case(n))
            }
            _ => true,
        }
    }
}
/// Whether a mark in a file can be used.
pub fn fits(t: &Option<Type>) -> bool {
    t.as_ref().is_none_or(Type::valid)
}

/// The types of everything in a project, looked up once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Types {
    pub tracks: Vec<Option<Type>>,
    /// By position, as the tracks.
    pub buses: Vec<Option<Type>>,
    pub folders: Vec<Option<Type>>,
}
impl Types {
    /// The types in use: the usual ones in their order, then others by name.
    pub fn used(&self) -> Vec<Type> {
        let all = self.tracks.iter().chain(&self.buses).chain(&self.folders);
        let mut all: Vec<Type> = all.flatten().cloned().collect();
        all.sort_unstable();
        all.dedup();
        all
    }
    pub fn of(&self, owner: Owner, s: &Session) -> Option<&Type> {
        match owner {
            Owner::Track(i) => self.tracks.get(i)?.as_ref(),
            Owner::Bus(id) => self.buses.get(s.routing.index(id)?)?.as_ref(),
            Owner::Clip(..) | Owner::Slot(..) => None,
        }
    }
}

/// The strips that make up a type. What happens to all of them happens once
/// to everything of the type.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Members {
    pub tracks: Vec<usize>,
    /// Buses that none of the others plays or sends into behind its fader:
    /// what comes from those has been turned down there already.
    pub buses: Vec<u16>,
}
impl Members {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.buses.is_empty()
    }
}

impl Session {
    pub fn members(&self, types: &Types, of: &Type) -> Members {
        let is = |t: &Option<Type>| t.as_ref() == Some(of);
        let tracks: Vec<usize> = (0..self.tracks.len())
            .filter(|i| is(&types.tracks[*i]))
            .collect();
        let count = self.routing.buses.len();
        // Buses that something of this type gets into behind its fader.
        let mut fed = vec![false; count];
        let mut next: Vec<usize> = vec![];
        let into = |output: Output, sends: &[Send], next: &mut Vec<usize>| {
            let sends = sends.iter().filter(|s| !s.pre).map(|s| s.bus);
            let output = match output {
                Output::Bus(id) => Some(id),
                _ => None,
            };
            next.extend(
                output
                    .into_iter()
                    .chain(sends)
                    .filter_map(|id| self.routing.index(id)),
            );
        };
        for &i in &tracks {
            let r = &self.tracks[i].lane.routing;
            into(r.output, &r.sends, &mut next);
            for l in self.tracks[i].lane.layers() {
                into(Output::Off, &l.routing.sends, &mut next);
            }
        }
        for b in self
            .routing
            .buses
            .iter()
            .zip(&types.buses)
            .filter(|b| is(b.1))
        {
            into(b.0.output, &b.0.sends, &mut next);
        }
        while let Some(k) = next.pop() {
            if !std::mem::replace(&mut fed[k], true) {
                let b = &self.routing.buses[k];
                into(b.output, &b.sends, &mut next);
            }
        }
        let buses = (0..count).filter(|k| is(&types.buses[*k]) && !fed[*k]);
        let buses = buses.map(|k| self.routing.buses[k].id).collect();
        Members { tracks, buses }
    }
    /// The mark of a folder, or of the nearest one around it.
    pub fn folder_type(&self, id: u16) -> Option<&Type> {
        let path = self.folder_path(id);
        path.iter()
            .rev()
            .find_map(|id| self.folder(*id)?.stem.as_ref())
    }
    fn bus_type(&self, id: u16) -> Option<&Type> {
        let mut at = id;
        // Outputs never go round in circles in a project that plays, but this
        // is also asked about others.
        for _ in 0..=self.routing.buses.len() {
            let b = self.routing.bus(at)?;
            let folder = self.folders.iter().find(|f| f.bus == at);
            let own = match folder {
                Some(f) => self.folder_type(f.id),
                None => b.stem.as_ref(),
            };
            match (own, b.output) {
                (Some(t), _) => return Some(t),
                (None, Output::Bus(next)) => at = next,
                _ => return None,
            }
        }
        None
    }
    pub fn track_type(&self, i: usize) -> Option<&Type> {
        let l = &self.tracks.get(i)?.lane;
        let own = l.stem.as_ref().or_else(|| self.folder_type(l.folder));
        own.or_else(|| match l.routing.output {
            Output::Bus(id) => self.bus_type(id),
            _ => None,
        })
    }
    /// The type of a folder's strip is that of its bus, if it has one.
    fn row_type(&self, k: usize) -> Option<&Type> {
        let f = &self.folders[k];
        match f.bus {
            0 => self.folder_type(f.id),
            id => self.bus_type(id),
        }
    }
    pub fn types(&self) -> Types {
        Types {
            tracks: (0..self.tracks.len())
                .map(|i| self.track_type(i).cloned())
                .collect(),
            buses: self
                .routing
                .buses
                .iter()
                .map(|b| self.bus_type(b.id).cloned())
                .collect(),
            folders: (0..self.folders.len())
                .map(|k| self.row_type(k).cloned())
                .collect(),
        }
    }
    /// Whether anything has a mark.
    pub fn typed(&self) -> bool {
        self.tracks.iter().any(|t| t.lane.stem.is_some())
            || self.folders.iter().any(|f| f.stem.is_some())
            || self.routing.buses.iter().any(|b| b.stem.is_some())
    }
    /// The mark that a strip has of its own.
    pub fn own_type(&self, owner: Owner) -> Option<&Type> {
        match owner {
            Owner::Track(i) => self.tracks.get(i)?.lane.stem.as_ref(),
            Owner::Bus(id) => match self.folders.iter().find(|f| f.bus == id) {
                Some(f) => f.stem.as_ref(),
                None => self.routing.bus(id)?.stem.as_ref(),
            },
            Owner::Clip(..) | Owner::Slot(..) => None,
        }
    }
    /// Mark a track or a folder.
    pub fn set_type(&mut self, row: Row, to: Option<Type>) {
        match row {
            Row::Track(i) => {
                if let Some(t) = self.tracks.get_mut(i) {
                    t.lane.stem = to;
                }
            }
            Row::Folder(k) => {
                if let Some(f) = self.folders.get_mut(k) {
                    f.stem = to;
                }
            }
        }
    }
    /// Mark a bus, which is its folder if it belongs to one.
    pub fn set_bus_type(&mut self, id: u16, to: Option<Type>) -> Result<()> {
        if let Some(f) = self.folders.iter_mut().find(|f| f.bus == id && id != 0) {
            f.stem = to;
            return Ok(());
        }
        let at = self.routing.index(id).context("This bus is gone")?;
        self.routing.buses[at].stem = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::folders::Place;

    fn song() -> Result<Session> {
        let mut s = Session::default();
        for name in ["Kick", "Hat", "Line", "Keys"] {
            let mut t = pattern(120, vec![(0, 60, 100)])?;
            t.lane.name = name.into();
            s.tracks.push(t);
        }
        Ok(s)
    }
    fn told(s: &Session) -> String {
        let t = s.types();
        let one = |t: &Option<Type>| t.as_ref().map_or("-".to_owned(), |t| t.name().to_string());
        let all = |t: &[Option<Type>]| t.iter().map(one).collect::<Vec<_>>().join(" ");
        format!("{} | {}", all(&t.tracks), all(&t.buses))
    }

    #[test]
    fn a_mark_counts_for_what_is_inside_until_there_is_a_nearer_one() -> Result<()> {
        let mut s = song()?;
        assert!(!s.typed() && s.types().used().is_empty());
        let (outer, _) = s.fold_tracks(&[0, 1, 2], "Rhythm")?;
        let (inner, _) = s.fold_tracks(&[0, 1], "Kit")?;
        assert_eq!(told(&s), "- - - - | - -");
        let row = |s: &Session, id| Row::Folder(s.folders.iter().position(|f| f.id == id).unwrap());
        s.set_type(row(&s, outer), Some(Type::Bass));
        assert_eq!(told(&s), "Bass Bass Bass - | Bass Bass");
        s.set_type(row(&s, inner), Some(Type::Drums));
        assert_eq!(told(&s), "Drums Drums Bass - | Bass Drums");
        s.set_type(Row::Track(1), Type::parse("  Top   hats ")?);
        assert_eq!(told(&s), "Drums Top hats Bass - | Bass Drums");
        // Out of the folder, the track is nothing in particular again.
        let map = s.move_tracks(
            &[0],
            Place {
                folder: 0,
                index: 4,
            },
        )?;
        assert_eq!(s.track_type(map[0]), None);
        // The mark of a folder's bus is that of the folder.
        let bus = s.folder(inner).unwrap().bus;
        s.set_bus_type(bus, None)?;
        assert_eq!(s.folder(inner).unwrap().stem, None);
        assert_eq!(s.own_type(Owner::Bus(bus)), None);
        assert_eq!(
            s.types().used(),
            [Type::Bass, Type::Named("Top hats".into())]
        );
        Ok(())
    }
    #[test]
    fn what_plays_into_a_marked_bus_counts_with_it() -> Result<()> {
        let mut s = song()?;
        let (a, b) = (s.routing.add("Sum")?, s.routing.add("Room")?);
        s.set_bus_type(a, Some(Type::Voice))?;
        s.tracks[0].lane.routing.output = Output::Bus(b);
        s.routing.buses[1].output = Output::Bus(a);
        s.tracks[1].lane.routing.output = Output::Bus(a);
        s.tracks[1].lane.stem = Some(Type::Effects);
        assert_eq!(told(&s), "Voice Effects - - | Voice Voice");
        // A circle has no end, and no type.
        s.routing.buses[0].output = Output::Bus(b);
        s.routing.buses[0].stem = None;
        assert_eq!(told(&s), "- Effects - - | - -");
        Ok(())
    }
    #[test]
    fn a_bus_is_a_member_unless_it_only_carries_others() -> Result<()> {
        let mut s = song()?;
        let (room, sum) = (s.routing.add("Room")?, s.routing.add("Sum")?);
        for t in &mut s.tracks[..2] {
            t.lane.stem = Some(Type::Drums);
        }
        s.set_bus_type(room, Some(Type::Drums))?;
        let of = |s: &Session| s.members(&s.types(), &Type::Drums);
        assert_eq!(of(&s).buses, [room]);
        // Sent there before the fader, it is not turned down on the way.
        let send = |pre| Send {
            bus: room,
            level: 1.,
            pre,
        };
        s.tracks[0].lane.routing.sends = vec![send(true)];
        assert_eq!(
            of(&s),
            Members {
                tracks: vec![0, 1],
                buses: vec![room]
            }
        );
        s.tracks[0].lane.routing.sends = vec![send(false)];
        assert_eq!(of(&s).buses, [0u16; 0]);
        // Also by way of a bus of no type.
        s.tracks[0].lane.routing.sends.clear();
        s.tracks[1].lane.routing.output = Output::Bus(sum);
        s.routing.buses[1].output = Output::Bus(room);
        assert_eq!(of(&s).buses, [0u16; 0]);
        assert!(s.members(&s.types(), &Type::Bass).is_empty());
        Ok(())
    }
    #[test]
    fn names_are_checked_and_the_usual_ones_are_known() {
        assert_eq!(Type::parse("dRums").unwrap(), Some(Type::Drums));
        assert_eq!(Type::parse(" none").unwrap(), None);
        assert_eq!(Type::parse("").unwrap(), None);
        let long = "x".repeat(MAX_NAME + 1);
        assert!(Type::parse(&long).is_err());
        assert!(Type::parse(&long[1..]).is_ok());
        for bad in ["", " x", "Bass", "a\u{7}b", &long] {
            assert!(!Type::Named(bad.into()).valid(), "{bad:?}");
        }
    }
    #[test]
    fn marks_are_saved_and_left_out_where_there_are_none() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a.tcs");
        let mut s = song()?;
        s.fold_tracks(&[0, 1], "Kit")?;
        let ret = s.routing.add("Echo")?;
        s.save(&path, false)?;
        let plain = std::fs::read(&path)?;
        let has = |x: &[u8]| x.windows(7).any(|w| w == b"\"stem\":");
        assert!(!has(&plain));
        s.set_type(Row::Folder(0), Some(Type::Drums));
        s.set_type(Row::Track(3), Some(Type::Named("Pads".into())));
        s.set_bus_type(ret, Some(Type::Effects))?;
        let marked = told(&s);
        s.save(&path, true)?;
        assert!(has(&std::fs::read(&path)?));
        let back = Session::open(&path)?;
        assert_eq!(told(&back), marked);
        // Without marks the file is what it was.
        let mut bare = back.clone();
        bare.set_type(Row::Folder(0), None);
        bare.set_type(Row::Track(3), None);
        bare.set_bus_type(ret, None)?;
        bare.save(&path, true)?;
        assert!(std::fs::read(&path)? == plain);
        // Copies take their marks along.
        let mut twice = back.clone();
        twice.duplicate_rows(&[], Some(twice.folders[0].id))?;
        assert_eq!(twice.folders[1].stem, Some(Type::Drums));
        // One that nobody could have typed is not opened.
        let mut bad = back;
        bad.tracks[0].lane.stem = Some(Type::Named(" ".into()));
        bad.save(&path, true).ok();
        assert!(Session::open(&path).is_err() || bad.save(&path, true).is_err());
        Ok(())
    }
}
