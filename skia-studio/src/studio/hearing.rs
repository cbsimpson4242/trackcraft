// SPDX-License-Identifier: GPL-3.0-or-later
//! What the sampler's pages find out by listening: the pitch of zones, which
//! is offered and only set once it is taken, and the notes of a line that is
//! cut where they change. All of it runs beside the window.
use super::*;
use crate::{
    audio::instruments::Pick,
    session::{pitches, rig::Way},
};

/// What cuts a sample.
pub(super) const HOWS: [&str; 4] = ["Onsets", "Beats", "Equal parts", "Pitch changes"];
/// Number of groups that zones can share settings in.
const GROUPS: u8 = crate::audio::instruments::GROUP_COUNT as u8;

/// A pitch that was found for a zone, and the zone it was found for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub zone: usize,
    of: (u16, u64, u64),
    pub pitch: Option<Pitch>,
}
/// What pitches were asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The root key of the zone on show.
    Zone,
    /// Those of all zones that are chosen together.
    Together,
    /// Those of every zone, which are laid out by them as well.
    Lay,
}
/// Pitches that wait to be taken as root keys.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// The track, and the chain of its containers with the sampler.
    home: (usize, Way),
    ask: Ask,
    notes: Vec<Note>,
}
impl Offer {
    fn found(&self) -> impl Iterator<Item = (usize, Pitch)> + '_ {
        self.notes.iter().filter_map(|n| Some((n.zone, n.pitch?)))
    }
}
/// The part of a zone that says what its pitch belongs to.
fn mark_of(z: &Zone) -> (u16, u64, u64) {
    (z.sample, z.start, z.end)
}
/// A root key with the tuning that goes with it.
fn show_root(p: Pitch) -> String {
    let (root, cents) = p.root();
    match cents {
        0 => key_name(root),
        n => told!("{key_name} {n:+} ct", key_name = key_name(root), n),
    }
}
/// Listen to zones, several at once.
fn listen(jobs: Vec<(usize, Zone, Arc<Media>)>, ask: Ask, home: (usize, Way)) -> Result<Done> {
    // Zones that play the same part of a sample are heard once.
    let mut parts: Vec<((u16, u64, u64), Arc<Media>)> = vec![];
    for (_, z, media) in &jobs {
        if !parts.iter().any(|p| p.0 == mark_of(z)) {
            parts.push((mark_of(z), media.clone()));
        }
    }
    let hear = |(of, media): &((u16, u64, u64), Arc<Media>)| -> Result<Option<Pitch>> {
        let len = (of.2 - of.1).min(RATE as u64 * LISTEN);
        let p = analysis::pitch(&media.samples(of.1, len)?);
        Ok(p.filter(|p| p.certainty >= Pitch::LEAST))
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() / 2);
    let work = || {
        let mut out = vec![];
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(part) = parts.get(i) else { return out };
            out.push((part.0, hear(part)));
        }
    };
    let heard: Vec<_> = std::thread::scope(|s| {
        let jobs: Vec<_> = (0..threads.clamp(1, 8)).map(|_| s.spawn(work)).collect();
        jobs.into_iter()
            .flat_map(|j| j.join().unwrap_or_default())
            .collect()
    });
    let mut notes = vec![];
    for (zone, z, _) in &jobs {
        let of = mark_of(z);
        let pitch = match heard.iter().find(|h| h.0 == of) {
            Some((_, Ok(p))) => *p,
            Some((_, Err(e))) => bail!("{e:#}", e),
            None => None,
        };
        let zone = *zone;
        notes.push(Note { zone, of, pitch });
    }
    Ok(Done::Pitches(Offer { home, ask, notes }))
}

/// Zones that were chosen together, as long as there are as many as there were.
#[derive(Default)]
pub struct Chosen {
    of: (usize, Way, usize),
    all: Vec<usize>,
}
impl Studio {
    /// The zones that were chosen together, in order. None for a single one.
    pub(in crate::studio) fn zones_chosen(&self) -> &[usize] {
        let c = &self.midi.inst.more.chosen;
        let patch = self
            .lane()
            .and_then(|l| l.sequence.as_ref()?.patch.as_deref());
        match patch.map_or(0, |p| p.zones.len()) {
            0 => &[],
            n if c.of == (self.now.track, self.way(), n) => &c.all,
            _ => &[],
        }
    }
    /// Those, or else the one on show.
    fn zones_meant(&self) -> Vec<usize> {
        match self.zones_chosen() {
            [] => self.inst().map(|s| s.zone).into_iter().collect(),
            all => all.to_vec(),
        }
    }
    fn zones_choose(&mut self, all: Vec<usize>) {
        let count = self.inst().map_or(0, |s| s.patch.zones.len());
        let of = (self.now.track, self.way(), count);
        self.midi.inst.more.chosen = Chosen { of, all };
    }
    /// Add a zone to those that are chosen together, or take it away.
    pub(super) fn zone_toggle(&mut self, zone: usize) {
        let mut all = self.zones_chosen().to_vec();
        match all.binary_search(&zone) {
            Ok(i) => {
                all.remove(i);
            }
            Err(i) => all.insert(i, zone),
        }
        self.status = match all.len() {
            0 => say("No zones chosen together").into(),
            n => said!(
                "{plural} chosen   •   The card Together works on them",
                plural = plural(n, "zone")
            ),
        };
        self.zones_choose(all);
    }
    /// Choose every zone, or only the one on show.
    pub(super) fn zones_all(&mut self) {
        let count = self.inst().map_or(0, |s| s.patch.zones.len());
        let next = match self.zones_chosen().len() {
            n if n == count => vec![],
            _ => (0..count).collect(),
        };
        self.status = match next.len() {
            0 => say("Only the zone on show").into(),
            n => said!("All {n} zones are chosen   •   The card Together works on them", n),
        };
        self.zones_choose(next);
    }
    pub(super) fn show_chosen(&self, count: usize) -> String {
        match self.zones_chosen().len() {
            0 => say("This one").into(),
            n if n == count => told!("All {n}", n),
            n => told!("{n} chosen", n),
        }
    }

    // --------------------------------------------------------------- pitch

    /// The zones that a question is about.
    fn asked(&self, ask: Ask) -> Vec<usize> {
        let Some(s) = self.inst() else { return vec![] };
        match ask {
            Ask::Zone => vec![s.zone],
            Ask::Together => self.zones_meant(),
            Ask::Lay => (0..s.patch.zones.len()).collect(),
        }
    }
    /// Listen for the pitches of zones, and offer them.
    fn pitch_find(&mut self, ask: Ask) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        let s = self.inst().context("Open the sampler's pages first")?;
        let mut jobs = vec![];
        for i in self.asked(ask) {
            let z = s.patch.zones.get(i).context("Add a sample first")?;
            let media = s.bank.get(z.sample as usize).context("Missing sample")?;
            jobs.push((i, z.clone(), media.clone()));
        }
        ensure!(!jobs.is_empty(), "Add a sample first");
        let (track, way) = (self.now.track, self.way());
        let count = plural(jobs.len(), "zone");
        self.midi.inst.more.offer = None;
        self.midi.inst.job = Some(Job {
            worker: std::thread::spawn(move || listen(jobs, ask, (track, way))),
            target: Target::Zones,
            track,
            way,
        });
        self.status = said!("Listening to {count}…", count);
        Ok(())
    }
    /// The pitches on offer for a question, while the zones are as they were.
    fn offered(&self, ask: Ask) -> Option<&Offer> {
        let o = self.midi.inst.more.offer.as_ref()?;
        let zones = &self.inst()?.patch.zones;
        let same = |n: &Note| zones.get(n.zone).is_some_and(|z| mark_of(z) == n.of);
        let mine = (o.home, o.ask) == ((self.now.track, self.way()), ask);
        let about = || o.notes.iter().map(|n| n.zone).eq(self.asked(ask));
        (mine && about() && o.notes.iter().all(same)).then_some(o)
    }
    /// What another press would set, or None before anything was found.
    pub(super) fn show_offer(&self, ask: Ask) -> Option<String> {
        let o = self.offered(ask)?;
        Some(match (o.notes.len(), o.found().next()) {
            _ if ask == Ask::Lay => say("Again to set").into(),
            (1, Some((_, p))) => told!("Set {show_root}", show_root = show_root(p)),
            (n, _) => told!("Set {count} of {n}", count = o.found().count(), n),
        })
    }
    pub(in crate::studio) fn pitches_heard(&mut self, o: Offer) -> Result<()> {
        let (count, found) = (o.notes.len(), o.found().count());
        ensure!(
            found > 0,
            "No clear pitch in {what}. Set the root key by hand",
            what = match count {
                1 => "this sample",
                _ => "any of these samples",
            }
        );
        let again = match o.ask {
            Ask::Lay => "Map by pitch again sets the root keys",
            _ => "Find pitch again sets it, a right click forgets it",
        };
        self.status = match (count, o.found().next()) {
            (1, Some((_, p))) => said!(
                "Root {show_root}   •   {certainty:.0}% sure   •   {again}",
                show_root = show_root(p),
                certainty = p.certainty * 100.,
                again
            ),
            _ => said!("Pitch found in {found} of {count}   •   {again}", found, count, again),
        };
        self.midi.inst.more.offer = Some(o);
        Ok(())
    }
    /// Set the root keys that are on offer.
    fn pitch_set(&mut self, o: Offer) -> Result<()> {
        let lay = o.ask == Ask::Lay;
        self.midi.inst.last = None;
        self.patch_edit("", |p, _| {
            for (i, pitch) in o.found() {
                let z = p.zones.get_mut(i).context("Select a zone")?;
                (z.root, z.cents) = pitch.root();
            }
            if lay {
                by_root(&mut p.zones);
            }
            Ok(())
        })?;
        self.midi.inst.more.offer = None;
        let (count, found) = (o.notes.len(), o.found().count());
        self.status = match (lay, count, o.found().next()) {
            (false, 1, Some((_, p))) => {
                said!("Root {show_root}   •   Ctrl+Z to undo", show_root = show_root(p))
            }
            (false, ..) => said!("{plural} set   •   Ctrl+Z to undo", plural = plural(found, "root key")),
            (true, ..) => said!("Laid out by pitch   •   {found} of {count} clear", found, count),
        };
        Ok(())
    }
    /// Listen at first, and set what was found when it is asked for again. The
    /// other way round forgets it.
    pub(super) fn pitch_ask(&mut self, ask: Ask, d: i32) -> Result<()> {
        match self.offered(ask).cloned() {
            Some(_) if d < 0 => {
                self.midi.inst.more.offer = None;
                self.status = say("The root keys stay as they are").into();
                Ok(())
            }
            Some(o) => self.pitch_set(o),
            None => self.pitch_find(ask),
        }
    }

    // -------------------------------------------------------------- slices

    /// Do something to the zone on show that takes a while.
    fn zone_beside(
        &mut self,
        about: &str,
        work: impl FnOnce(&Media, &mut Zone) -> Result<String> + Send + 'static,
    ) -> Result<()> {
        ensure!(!self.midi.inst.loading(), "Wait for the last samples");
        let (was, media) = self.zone_now()?;
        self.midi.inst.job = Some(Job {
            worker: std::thread::spawn(move || {
                let mut next = was.clone();
                let said = work(&media, &mut next)?;
                Ok(Done::Zone(Box::new((was, next)), said))
            }),
            target: Target::Zones,
            track: self.now.track,
            way: self.way(),
        });
        self.status = about.to_string().into();
        Ok(())
    }
    /// What that came to, if the zone is still there.
    pub(in crate::studio) fn zone_heard(
        &mut self,
        (track, way): (usize, Way),
        was: Zone,
        next: Zone,
        said: String,
    ) -> Result<()> {
        let mine = |a: &Self| {
            let lane = a.now.session.tracks.get(track)?.lane.within(way.path())?;
            lane.sequence
                .as_ref()?
                .patch
                .as_ref()?
                .zones
                .iter()
                .position(|z| *z == was)
        };
        let i = mine(self).context("The zone changed in the meantime. Try again")?;
        if self.now.track != track {
            (self.now.track, self.now.clip) = (track, 0);
        }
        self.walk_to(way);
        self.zone_change(i, "", |z| {
            *z = next;
            Ok(())
        })?;
        self.status = said.into();
        Ok(())
    }
    /// Cut the zone where its line goes to another note.
    pub(super) fn slice_line(&mut self) -> Result<()> {
        let sense = self.midi.inst.more.sense;
        self.zone_beside("Following the pitch…", move |media, z| {
            pitches::cut(media, z, sense)?;
            let count = z.marks.len() + 1;
            Ok(told!("{count} slices, one for each note", count))
        })
    }
    /// Find the pitch of every slice, however it was cut.
    pub(super) fn slice_names(&mut self) -> Result<()> {
        self.zone_beside("Listening to the slices…", |media, z| {
            let all = z.slices().len();
            let found = pitches::name(media, z)?;
            Ok(told!(
                "Pitch found in {found} of {plural}",
                found,
                plural = plural(all, "slice")
            ))
        })
    }
    pub(super) fn slice_pick(&mut self, zone: usize, i: usize, d: i32) -> Result<()> {
        self.inst_turn(i, "", |p| {
            let z = p.zones.get_mut(zone).context("Select a zone")?;
            let at = Pick::ALL.iter().position(|w| *w == z.pick).unwrap_or(0);
            z.pick = Pick::ALL[cycle(at, Pick::ALL.len(), d)];
            Ok(())
        })?;
        let (z, _) = self.zone_now()?;
        self.status = match z.pick {
            Pick::Knob => say("The knob Slice on the page Slices, tone chooses").into(),
            Pick::Random => {
                say("Any slice   •   Seed on the page Slices, tone changes the order").into()
            }
            pick => said!("Plays   •   {pick}", pick = pick.name()),
        };
        if z.pick != Pick::Whole && z.marks.is_empty() {
            self.status = say("Find slices first. Without them all of the zone plays").into();
        }
        Ok(())
    }

    // -------------------------------------------------------------- groups

    /// Put the chosen zones into the next group.
    pub(super) fn zones_group(&mut self, ask: Ask, i: usize, d: i32) -> Result<()> {
        let meant = self.asked(ask);
        let zone = self.inst().context("Control changed")?.zone;
        self.inst_turn(i, "", |p| {
            let now = p.zones.get(zone).context("Select a zone")?.group;
            let next = cycle(now as usize, GROUPS as usize + 1, d) as u8;
            for i in &meant {
                p.zones.get_mut(*i).context("Select a zone")?.group = next;
            }
            Ok(())
        })?;
        let (z, _) = self.zone_now()?;
        let zones = plural(meant.len(), "zone");
        self.status = match z.group {
            0 => said!("{zones} in no group", zones),
            n => said!("{zones} in group {n}   •   Its settings are on the page of the groups", zones, n),
        };
        Ok(())
    }
}
