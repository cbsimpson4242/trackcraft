// SPDX-License-Identifier: GPL-3.0-or-later
//! Track presets that keep what is on their timeline: tracks, or a folder with
//! everything in it, as a small project with nothing else in it. In the file
//! it follows whatever else a preset has, in the format that projects have, so
//! that all of a track comes back as it does in a project.
use super::{
    content::{each_piece, joined, relocated, wanted},
    *,
};
use crate::{
    audio::io::Side,
    session::{
        catalog::usual::{Kind, New},
        mixed,
        folders::Place,
        heard::Listens,
        piece::Keep,
    },
};

/// Tracks with their clips, or without them.
#[derive(Clone)]
pub struct Whole {
    pub piece: Session,
    /// Names that the user gave to the ports in it, in order.
    pub ports: Vec<String>,
    /// Those that this machine does not have.
    pub lost: Vec<String>,
}
/// An audio track with as much audio as it plays, by the rule that presets of
/// clips have: takes stay behind, and what is played of them comes along.
fn tight(t: &Track) -> Result<Option<Track>> {
    if t.tape.is_some() {
        // Its notes come along as they are.
        let half = t.half(mixed::Kind::Audio, t.sequence()?.bpm)?;
        let Some(mut new) = tight(&half)? else {
            return Ok(None);
        };
        if t.lane.slots.is_none() {
            new.lane.slots = None;
        }
        let mut t = t.clone();
        t.weave(mixed::Kind::Audio, &half, new);
        return Ok(Some(t));
    }
    let l = &t.lane;
    let slots = || l.slots.iter().flatten().flatten();
    let clips = || l.clips.iter().chain(slots()).filter(|c| !c.is_blank());
    // What a performance in the launcher left behind overlaps in its own way,
    // and an effect that was printed goes with all the audio.
    let printed = l.effect_print.is_some() || clips().any(|c| !c.blend.is_empty());
    if t.takes_notes() || printed || clips().next().is_none() {
        return Ok(None);
    }
    let mut used = vec![];
    for c in clips() {
        c.pieces().iter().for_each(|e| wanted(e, &mut used));
    }
    used.iter_mut().for_each(|r| r.1 = r.1.min(t.media.frames));
    let pieces = joined(&mut used);
    let sum: u64 = pieces.iter().map(|(a, b)| b - a).sum();
    if sum == 0 || sum == t.media.frames {
        return Ok(None);
    }
    let place = |at: u64| {
        let mut before = 0;
        for &(a, b) in &pieces {
            if at <= b {
                return before + at.max(a) - a;
            }
            before += b - a;
        }
        before
    };
    let kept = |at: u64| pieces.iter().any(|&(a, b)| (a..b).contains(&at));
    let mut reader = t.media.reader()?;
    let mut block = vec![0f32; 1 << 15];
    let media = create(String::new(), |out| {
        for &(a, b) in &pieces {
            for at in (a..b).step_by(block.len() / 2) {
                let n = (b - at).min(block.len() as u64 / 2) as usize * 2;
                reader.read(at, &mut block[..n])?;
                block[..n].iter().try_for_each(|x| out.write_sample(*x))?;
            }
        }
        Ok(())
    })?
    .media;
    let mut t = Track { media, ..t.clone() };
    let slots = t.lane.slots.iter_mut().flatten().flatten();
    let all = t.lane.clips.iter_mut().chain(slots);
    for c in all.filter(|c| !c.is_blank()) {
        c.takes = None;
        each_piece(c, |e| relocated(e, &place, &kept));
    }
    Ok(Some(t))
}
impl Whole {
    /// What is to be kept of tracks and folders of a project. Ports still have
    /// their places here, see [`Session::uproot`].
    pub fn of(s: &Session, tracks: &[usize], folders: &[u16], keep: Keep) -> Result<Self> {
        let mut piece = s.piece(tracks, folders, &[])?;
        piece.thin(keep)?;
        Ok(Self {
            piece,
            ports: vec![],
            lost: vec![],
        })
    }
    /// Leave out audio that nothing in it plays.
    pub(super) fn tighten(&mut self) -> Result<()> {
        for t in &mut self.piece.tracks {
            if let Some(new) = tight(t)? {
                *t = new;
            }
        }
        Ok(())
    }
    /// Put it at a place in a project, below what is there. Buses that it feeds
    /// are looked for by their names.
    pub fn put(&self, s: &mut Session, to: Place) -> Result<New> {
        let kind = match self.piece.tracks.first() {
            Some(t) if self.piece.folders.is_empty() => Kind::of(t),
            _ => Kind::Folder,
        };
        let mut new = s.begin(kind, Some(&self.piece), to)?;
        new.lost.extend(self.lost.iter().cloned());
        Ok(new)
    }
    /// A folder without anything in it.
    pub fn alone(&mut self) -> Result<()> {
        let all: Vec<usize> = (0..self.piece.tracks.len()).collect();
        let inner = self.piece.folders.iter().filter(|f| f.parent != 0);
        let inner: Vec<u16> = inner.map(|f| f.id).collect();
        self.piece.remove_rows(&all, &inner)
    }
    /// Put the user's names in place of the ports of this machine.
    pub(super) fn name_ports(&mut self, inputs: &Side, outputs: &Side) {
        self.ports = self.piece.uproot(inputs, outputs);
    }
    pub(super) fn uproot(&mut self) {
        // Ports without a name are left out. One that has been here before has
        // none any more, and its names stay.
        let none = Side::default();
        self.piece.uproot_ports(&none, &none);
        if self.ports.is_empty() {
            self.piece.uproot_keys(&none);
        }
    }
    pub(super) fn find_ports(&mut self, inputs: &Side, outputs: &Side) {
        let names = std::mem::take(&mut self.ports);
        self.lost = self.piece.replant(&names, (inputs, outputs), (&[], &[]));
    }
    pub(super) fn locate(&mut self, trusted: &[PathBuf], there: &[PathBuf]) {
        let none = Side::default();
        self.piece.replant(&[], (&none, &none), (trusted, there));
    }
    pub(super) fn plugins(&self) -> Vec<Plugin> {
        let mut all = vec![];
        self.piece.clone().hosted_mut(&mut |p| all.push(p.clone()));
        all
    }
    /// What the devices of its first track are called.
    pub(super) fn names(&self) -> Vec<String> {
        let track = crate::audio::automation::Owner::Track(0);
        let rack = self.piece.rack(track, Which::All);
        rack.map_or(vec![], |r| r.names())
    }
    pub(super) fn facts(&self) -> Facts {
        let clips = || self.piece.tracks.iter().flat_map(|t| &t.lane.clips);
        let real = || clips().filter(|c| !c.is_blank());
        let from = real().map(|c| c.start).min().unwrap_or(0);
        let end = real().map(Clip::end).max().unwrap_or(0);
        let notes = self.piece.tracks.iter().filter(|t| t.takes_notes());
        let notes = notes.filter_map(|t| t.lane.sequence.as_ref());
        let samples = self.piece.tracks.iter().filter_map(|t| t.sounds());
        Facts {
            samples: samples.filter(|m| m.frames > 0).count() as u32,
            seconds: (end - from) as f64 / RATE as f64,
            notes: notes.map(|s| s.notes.len() as u32).sum(),
            ..Facts::default()
        }
    }
    pub(super) fn tree(&self) -> Map<String, Value> {
        let mut out = Map::new();
        let ports = self.ports.iter().cloned().map(Value::String);
        out.insert("ports".into(), Value::Array(ports.collect()));
        out
    }
    pub(super) fn read(piece: &Packed, map: &Map<String, Value>) -> Self {
        let ports = map.get("ports").and_then(Value::as_array);
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        Self {
            piece: piece.session.clone(),
            ports: ports.into_iter().flatten().map(text).collect(),
            lost: vec![],
        }
    }
}
/// The same as a file.
pub(super) struct Packed {
    file: NamedTempFile,
    pub size: u64,
    session: Session,
}
impl Packed {
    pub fn new(session: &Session) -> Result<Self> {
        let mut file = NamedTempFile::new()?;
        session.write_to(&mut file)?;
        file.flush()?;
        let size = file.as_file().metadata()?.len();
        Ok(Self {
            file,
            size,
            session: session.clone(),
        })
    }
    pub fn write(&self, out: &mut impl Write) -> Result<()> {
        let n = io::copy(&mut File::open(self.file.path())?, out)?;
        ensure!(n == self.size, "The tracks changed on the way");
        Ok(())
    }
    pub fn read(input: &mut impl BufRead, size: u64) -> Result<Self> {
        let mut file = NamedTempFile::new()?;
        let got = io::copy(&mut input.take(size), &mut file)?;
        ensure!(got == size, "This preset is cut short");
        file.flush()?;
        let session = Session::open(file.path()).context("Damaged preset")?;
        ensure!(
            !session.tracks.is_empty() || !session.folders.is_empty(),
            "There are no tracks in this preset"
        );
        Ok(Self {
            file,
            size,
            session,
        })
    }
}
