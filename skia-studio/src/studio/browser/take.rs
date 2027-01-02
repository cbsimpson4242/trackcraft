// SPDX-License-Identifier: GPL-3.0-or-later
//! Putting a result to use: on a track, in place of a device, in a clip slot,
//! at a time in the song or on a track of its own. Files are read by a thread.
//! While the window is open for a device, a result sits in its place for a
//! try, and cancelling puts back what was there.
use super::*;
use crate::audio::{
    automation::{self as auto, Owner},
    instruments,
    modulation::Home,
    plugins::{self, Plugin},
};
use crate::studio::midi::instrument::waves;
use crate::studio::nest::{edits::Where, row::Seat, tree::Item as Entry};
use session::{
    elastic,
    folders::{self, Row},
    library::{book::Offer, factory},
    preset::{
        content::{ClipSound, Content, Matter, Spot, TrackSound},
        rack::{Done, Put, Rack, Voice, Which},
        whole::Whole,
        Site,
    },
    rig::Way,
    stretch::Progress,
};

/// The device that a result will take the place of.
#[derive(Clone, Debug, PartialEq)]
pub struct Goal {
    pub site: Site,
    pub which: Which,
    /// What can be there.
    pub fits: Vec<Kind>,
    /// What it is called, and what it is on.
    pub name: String,
    pub place: String,
    /// From the row of devices: what would be lost is told first.
    pub asks: bool,
}
impl Goal {
    pub(in crate::studio) fn narrow(&self, f: &mut Filter) {
        f.fits = self.fits.clone();
    }
}
/// Where a result goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// A track, at this frame if it has a time.
    Track(usize, Option<u64>),
    /// Another track, at this place among them.
    New(folders::Place, u64),
    Slot(usize, usize),
    /// In place of this device, or behind it if it is of another sort.
    Device(Site, Which),
    /// In place of this device, once it was told what would be lost.
    Swap(Site, Which),
    /// Behind the devices of a track, bus or chain.
    Channel(Site),
    /// Where this row of the list of devices is, on this track.
    Row(usize, Way, Entry),
    /// Into this gap of the row of devices.
    Seat(Seat),
    /// The curve on the automation page.
    Curve,
    /// The drawn curve in its window or with the focus.
    Drawn,
    /// The wavetable in its window or with the focus, and that of an
    /// oscillator, a module or a modulator.
    Table,
    Wave(waves::Goal),
}
/// What was read for it.
enum Cargo {
    Content(Box<Content>),
    /// The classes of a plug-in file, and which one is meant.
    Plugins(
        Vec<Plugin>,
        Option<String>,
        Option<plugins::presets::Preset>,
    ),
}
#[derive(Clone, Copy, PartialEq)]
enum Want {
    Use(Target),
    Try,
}
struct Load {
    item: Arc<Item>,
    want: Want,
    /// Asked for from the network, so it connects nothing: see `net::gear`.
    far: bool,
    work: JoinHandle<Result<Cargo>>,
}
/// A device that is being tried in place of another one.
struct Trial {
    /// The project as it was, bit for bit.
    base: Revision,
    item: Arc<Item>,
    done: Done,
}
#[derive(Default)]
pub struct Taking {
    load: Option<Load>,
    /// What is being put somewhere finds none of its connectors.
    pub(in crate::studio) apart: bool,
    trial: Option<Trial>,
    /// The device and the result that stepping through presets chose last.
    step: Option<(Site, Which, String)>,
    /// Which of how many it is, while that is on its way.
    stepping: Option<(usize, usize, String)>,
    /// What plug-ins offered when that was written down last.
    offered: u64,
}
impl Target {
    /// The track or bus it is on, if it is about its devices.
    fn owner(self) -> Option<Owner> {
        match self {
            Self::Device(site, _) | Self::Swap(site, _) | Self::Channel(site) => Some(site.owner),
            Self::Track(i, _) | Self::Row(i, ..) => Some(Owner::Track(i)),
            Self::Seat(s) => Some(Owner::Track(s.track)),
            _ => None,
        }
    }
}
impl Taking {
    pub(in crate::studio) fn active(&self) -> bool {
        self.load.is_some()
    }
    /// What is being read is not wanted any more.
    pub(in crate::studio) fn forget(&mut self) {
        self.load = None;
    }
}

pub(super) const HERE: &str =
    "This starts plug-ins or opens files, so it is used at the computer itself";
/// Whether a result can be used by somebody who is not here: a preset without
/// plug-ins, or a sample.
pub(super) fn harmless(i: &Item) -> bool {
    let kind = matches!(i.what, What::Preset(_) | What::Sample);
    kind && i.needs.is_empty() && !matches!(i.origin, Origin::Offered(..))
}
/// Read what an entry stands for. `timed` are the sections of the song and the
/// frame it is for, if a sample is to follow them.
fn fetch(item: &Item, timed: Option<(Session, u64)>) -> Result<Cargo> {
    let content = |c| Ok(Cargo::Content(Box::new(c)));
    match &item.origin {
        Origin::Factory(thing) => content(thing.content()?),
        Origin::Offered(file, id, preset) => {
            let list = Plugin::approve_all(file)?;
            Ok(Cargo::Plugins(list, Some(id.clone()), Some(preset.clone())))
        }
        Origin::File(path) => match item.what {
            What::Plugin => Ok(Cargo::Plugins(Plugin::approve_all(path)?, None, None)),
            What::Sample => content(Content::Clip(Box::new(sample(item, path, timed, false)?))),
            What::Preset(_) if item.describes_itself() => {
                let (mut c, _) = Preset::read(path)?.content()?;
                if c.plugged() {
                    let (trusted, there) = preset::installed();
                    c.locate(&trusted, &there);
                }
                content(c)
            }
            What::Preset(_) => {
                // A preset file of the plug-in's own format.
                let need = item.needs.first();
                let need = need.context("Load this file on the page of its plug-in")?;
                let (trusted, _) = preset::installed();
                let named = |p: &&PathBuf| p.file_name().is_some_and(|n| n == &*need.file);
                let file = trusted.iter().find(named);
                let file = file.with_context(|| format!("Approve {} first", need.name))?;
                let list = Plugin::approve_all(file)?;
                let own = plugins::presets::Preset {
                    name: item.about.name.clone(),
                    from: plugins::presets::From::File(path.clone(), None),
                };
                Ok(Cargo::Plugins(list, Some(need.id.clone()), Some(own)))
            }
            _ => anyhow::bail!("This file is opened as a whole"),
        },
    }
}
/// A sample as a clip, as it is or in the tempo of the song. One that is only
/// to be heard is stretched while it plays.
pub(in crate::studio) fn sample(
    item: &Item,
    path: &Path,
    timed: Option<(Session, u64)>,
    hear: bool,
) -> Result<ClipSound> {
    let t = session::import(path)?;
    let mut clip = t.lane.clips[0].clone();
    let name = item.about.name.clone();
    clip.set_cue(|c| c.name = name.clone());
    let bpm = timed.as_ref().map_or(120.into(), |(s, at)| s.bpm_at(*at));
    let plain = ClipSound {
        clip,
        slot: Some(false),
        matter: Matter::Audio(t.media),
        swing: 0,
        bpm,
        rack: Rack::default(),
    };
    let Some(((mut s, at), beats)) = timed.zip(beats(item)) else {
        return Ok(plain);
    };
    let spot = Spot::Song(None, at);
    let (progress, (track, clip, _)) = match hear {
        true => (Progress::later(), s.hear_clip(&plain, spot)?),
        false => (Progress::default(), s.put_clip(&plain, spot)?),
    };
    let place = clip.context("The timeline has no room for this")?;
    let fit = [elastic::Edit::Fit(beats)];
    s.adopt(s.warped(track, place, &fit, &progress)?)?;
    let clip = &s.tracks[track].lane.clips[clip.unwrap_or(0)];
    match hear {
        true => ClipSound::to_hear(&s, track, clip),
        false => ClipSound::of(&s, track, clip),
    }
}
/// Whole beats of a sample that has a tempo. One that ends between two beats
/// is no loop, and is left alone.
pub(in crate::studio) fn beats(item: &Item) -> Option<f64> {
    let beats = item.facts.seconds * f64::from(item.about.tempo) / 60.;
    let whole = beats.round();
    (whole >= 1. && (beats - whole).abs() < 0.12).then_some(whole)
}
/// The song without anything in it: only its tempo and meter.
pub(in crate::studio) fn frame_of(s: &Session) -> Session {
    Session {
        bpm: s.bpm,
        meter: s.meter,
        markers: s.markers.clone(),
        tempo: s.tempo.clone(),
        ..Session::default()
    }
}
/// The parts of a device that one of this sort can take the place of.
fn suits(kind: Kind, which: Which, instrument: bool) -> bool {
    match which {
        Which::Module(_) | Which::Insert(_) => {
            matches!(kind, Kind::Device | Kind::Plugin | Kind::Chain)
        }
        Which::Plugin if !instrument => matches!(kind, Kind::Device | Kind::Plugin | Kind::Chain),
        Which::Voice | Which::Plugin => matches!(kind, Kind::Instrument | Kind::Kit | Kind::Plugin),
        Which::Notes(_) | Which::Player(_) => matches!(kind, Kind::Notes),
        Which::Pad(_) => kind == Kind::Drum,
        Which::Patch => kind == Kind::Patch,
        Which::Modulator(_) => kind == Kind::Modulator,
        Which::Rig if instrument => {
            matches!(kind, Kind::Instrument | Kind::Kit | Kind::Plugin)
        }
        Which::All | Which::Rig => kind == Kind::Chain,
    }
}
/// Whether these devices play the notes of a track.
fn plays(rack: &Rack) -> bool {
    let own = rack.plugin.as_ref().is_some_and(|p| p.0.instrument());
    own || rack.voice.is_some() || rack.rigged().is_some()
}
/// The same without instruments that the program has itself.
fn hosted(rack: &Rack) -> bool {
    plays(rack) && rack.voice.is_none()
}
/// What a row of the list of devices is in a preset, and which chain it is in.
fn which_at(l: &session::Lane, way: Way, item: Entry) -> Option<(Way, Which)> {
    let which = match item {
        // A chain is all that is in it.
        Entry::Cell(id) => return Some((way.then(id), Which::All)),
        Entry::Notes(id) => Which::Notes(auto::note_ids(l).iter().position(|x| *x == id)?),
        Entry::Player(i) => Which::Player(i),
        Entry::Instrument => Which::Voice,
        Entry::Rig => Which::Rig,
        Entry::Plugin => Which::Plugin,
        Entry::Patch => Which::Patch,
        Entry::Module(id) | Entry::Chain(id, _) => Which::Module(id),
        Entry::Insert(i) => Which::Insert(i),
    };
    Some((way, which))
}
/// The row for a device that was put there.
pub(in crate::studio) fn row_of(l: &session::Lane, which: Which) -> Option<Entry> {
    Some(match which {
        Which::Notes(i) => Entry::Notes(*auto::note_ids(l).get(i)?),
        Which::Player(i) => Entry::Player(i),
        Which::Voice if l.rigged().is_some() => Entry::Rig,
        Which::Voice | Which::Pad(_) => Entry::Instrument,
        Which::Rig => Entry::Rig,
        Which::Plugin => Entry::Plugin,
        Which::Patch => Entry::Patch,
        Which::Module(id) => Entry::Module(id),
        Which::Insert(i) => Entry::Insert(i),
        Which::All | Which::Modulator(_) => return None,
    })
}
/// Where devices go for this row, seen from the lane that it is in: into a
/// chain, or behind a device of the same sort.
fn row_put(l: &session::Lane, way: Way, item: Entry, rack: &Rack) -> (Way, Put) {
    let effect = rack.plugin.as_ref().is_some_and(|p| !p.0.instrument());
    let sounds = !rack.sound.is_empty() || effect;
    let notes = !rack.notes.is_empty();
    let moves = rack.count() == 0;
    let only = sounds && rack.count() == rack.sound.len() + usize::from(effect);
    let at = which_at(l, way, item);
    let behind = |ok: bool| Put::After(at.filter(|_| ok).map(|x| x.1));
    let put = match item {
        Entry::Cell(id) => return (way.then(id), Put::After(None)),
        Entry::Chain(id, n) if sounds => Put::Inside(Which::Module(id), n),
        Entry::Module(id) => {
            let m = l.sound.index_of(id).and_then(|i| l.sound.module(i));
            match m.is_some_and(|m| m.kind == crate::audio::sound::Kind::Layer) && sounds {
                true => Put::Inside(Which::Module(id), 0),
                false => behind(sounds || moves),
            }
        }
        Entry::Notes(id) => {
            let i = auto::note_ids(l).iter().position(|x| *x == id);
            let fx = l.sequence.as_ref().map(|q| &q.fx);
            let d = i.and_then(|i| fx?.get(i));
            match (i, d.is_some_and(|d| d.kind == session::notefx::Kind::Layer)) {
                (Some(i), true) if notes => Put::Inside(Which::Notes(i), 0),
                _ => behind(notes || moves),
            }
        }
        Entry::Insert(_) => behind(true),
        Entry::Instrument | Entry::Rig if only => Put::Front,
        _ => behind(moves),
    };
    (way, put)
}
fn fits(which: Which, instrument: bool) -> Vec<Kind> {
    let all = Kind::ALL.into_iter();
    all.filter(|k| suits(*k, which, instrument)).collect()
}
fn report(done: &Done) -> String {
    let mut out = String::new();
    if !done.held.is_empty() {
        out += &format!("   •   Off until approved: {}", done.held.join(", "));
    }
    if !done.lost.is_empty() {
        out += &format!("   •   Left out: {}", done.lost.join(", "));
    }
    out
}

impl Studio {
    // ------------------------------------------------- the device in focus

    /// What a page of devices is about, by the name its modulators have for it.
    fn which_of(&self, site: Site, home: &Home) -> Option<Which> {
        let lane = self.lane_of(site);
        let place = |all: Vec<u16>, id: &u16| all.iter().position(|x| x == id);
        Some(match home {
            Home::Track => return None,
            Home::Rig => Which::Rig,
            Home::Instrument => Which::Voice,
            Home::Notes(id) => Which::Notes(place(auto::note_ids(lane?), id)?),
            Home::Patch => Which::Patch,
            Home::Plugin => Which::Plugin,
            Home::Player(k) => Which::Player(*k as usize),
            Home::Module(id) => Which::Module(*id),
            Home::Insert(id) => Which::Insert(place(auto::device_ids(lane?), id)?),
        })
    }
    pub(in crate::studio) fn lane_of(&self, site: Site) -> Option<&session::Lane> {
        match site.owner.host() {
            Owner::Track(i) | Owner::Clip(i, _) => {
                let t = self.now.session.tracks.get(i)?;
                t.lane.within(site.way.path())
            }
            _ => None,
        }
    }
    /// The row that was chosen in the list of devices, if one was.
    fn row_here(&self) -> Option<(Way, Entry)> {
        self.nest.chosen(self.now.track)?;
        self.chosen_device().map(|r| (r.way, r.item))
    }
    /// What a row of a track is in a preset, and where.
    pub(in crate::studio) fn row_device(
        &self,
        track: usize,
        r: &nest::tree::Row,
    ) -> Result<(Site, Which)> {
        let t = self.now.session.tracks.get(track).context(commands::NO_TRACKS)?;
        let l = t.lane.within(r.way.path());
        let found = l.and_then(|l| which_at(l, r.way, r.item));
        let (way, which) = found.context("This device is gone")?;
        Ok(((Owner::Track(track), way).into(), which))
    }
    /// The track, bus or chain that the page is about.
    pub(in crate::studio) fn site_here(&self) -> Option<Site> {
        Some((self.sway_owner()?, self.sway_way()).into())
    }
    /// The device that the page is about. On a page about a whole track it is
    /// what plays the notes, or else the first sound device.
    pub(in crate::studio) fn device_here(&self) -> Option<(Site, Which)> {
        let site = self.site_here()?;
        let owner = site.owner;
        if self.tab == Tab::Tools(modulation::PAGE) {
            if let Some(m) = self.sway_chosen() {
                return Some((site, Which::Modulator(m.id)));
            }
        }
        let listed = self.tab == Tab::Devices && !self.mixer_shown();
        if let Some((way, item)) = self.row_here().filter(|_| listed) {
            let l = self.lane_of((owner, way).into())?;
            let (way, which) = which_at(l, way, item)?;
            return Some(((owner, way).into(), which));
        }
        if let Some(which) = self.sway_subject().and_then(|h| self.which_of(site, &h)) {
            return Some((site, which));
        }
        let s = &self.now.session;
        let rack = s.rack(site, Which::All).ok()?;
        let plugin = rack.plugin.as_ref().map(|p| p.0.instrument());
        let first = rack.sound.modules.first().map(|m| Which::Module(m.id));
        let which = match owner {
            _ if rack.rigged().is_some() => Some(Which::Rig),
            _ if plugin == Some(true) => Some(Which::Plugin),
            Owner::Track(_) if matches!(rack.voice, Some(Voice::Collected(..))) => {
                Some(Which::Voice)
            }
            _ => first
                .or((!rack.chain.is_empty()).then_some(Which::Insert(0)))
                .or(plugin.map(|_| Which::Plugin))
                .or(rack.voice.map(|_| Which::Voice)),
        };
        which.map(|w| (site, w))
    }
    /// The chosen pad of a drum machine on show.
    pub(in crate::studio) fn pad_here(&self) -> Option<(Site, Which)> {
        let kit = self.inst_kind() == Some(instruments::Kind::Drums);
        let pad = self.inst().filter(|_| kit)?.pad;
        Some((self.site_of_track(), Which::Pad(pad)))
    }
    /// The chain on show of the selected track.
    fn site_of_track(&self) -> Site {
        (Owner::Track(self.now.track), self.way()).into()
    }
    /// What a track, bus or chain is called.
    pub(in crate::studio) fn site_name(&self, site: Site) -> String {
        let name = self.owner_name(site.owner);
        match self.chain_name(site) {
            Some(chain) => format!("{chain} of {name}"),
            None => name,
        }
    }
    fn chain_name(&self, site: Site) -> Option<String> {
        let (out, id) = site.way.out()?;
        let l = self.lane_of((site.owner, out).into())?;
        let rig = l.rig.as_ref()?;
        Some(crate::studio::nest::tree::cell_name(l, rig, rig.index(id)?))
    }
    pub(in crate::studio) fn owner_name(&self, owner: Owner) -> String {
        let s = &self.now.session;
        match owner.host() {
            Owner::Track(i) | Owner::Clip(i, _) => s
                .tracks
                .get(i)
                .map_or(String::new(), |t| t.lane.name.clone()),
            Owner::Bus(id) => s.routing.bus(id).map_or(String::new(), |b| b.name.clone()),
            Owner::Slot(..) => String::new(),
        }
    }
    fn goal_for(&self, (site, which): (Site, Which)) -> Result<Goal> {
        let rack = self.now.session.rack(site, which)?;
        ensure!(
            rack.count() > 0 || !rack.modulation.list.is_empty(),
            "Choose a device first"
        );
        let names = rack.names();
        let name = match which {
            Which::All => self.chain_name(site),
            _ => names.first().cloned(),
        };
        Ok(Goal {
            site,
            which,
            fits: fits(which, hosted(&rack)),
            name: name.unwrap_or_else(|| "device".into()),
            place: self.site_name(site),
            asks: false,
        })
    }
    /// The window over everything, to put something in place of the device in
    /// focus.
    pub fn browser_replace(&mut self) -> Result<()> {
        self.editable()?;
        let here = self
            .device_here()
            .context("Open the page of a device first")?;
        self.browser_replace_at(here)
    }
    pub(in crate::studio) fn browser_replace_at(&mut self, here: (Site, Which)) -> Result<()> {
        self.editable()?;
        let goal = self.goal_for(here)?;
        self.browser_show(Place::Popup, Some(goal))
    }
    /// The same for a card of the row of devices. What goes over and what is
    /// lost is told before anything happens, see `nest/swap.rs`.
    pub(in crate::studio) fn browser_swap(&mut self, here: (Site, Which)) -> Result<()> {
        self.editable()?;
        let mut goal = self.goal_for(here)?;
        goal.asks = true;
        if let Which::Player(_) = here.1 {
            goal.fits = vec![Kind::Plugin];
        }
        self.browser_show(Place::Popup, Some(goal))
    }
    /// A row of the list of devices of any track.
    pub(in crate::studio) fn device_in(
        &self,
        track: usize,
        (way, item): (Way, Entry),
    ) -> Option<(Site, Which)> {
        let owner = Owner::Track(track);
        let (way, which) = which_at(self.lane_of((owner, way).into())?, way, item)?;
        Some(((owner, way).into(), which))
    }
    pub fn browser_replace_pad(&mut self) -> Result<()> {
        self.editable()?;
        let here = self
            .pad_here()
            .context("Open the pads of a drum machine first")?;
        let goal = self.goal_for(here)?;
        self.browser_show(Place::Popup, Some(goal))
    }
    pub(in crate::studio) fn no_device(&self) -> Option<&'static str> {
        let none = self.now.session.tracks.is_empty();
        match none {
            true => Some(commands::NO_TRACKS),
            false => self
                .device_here()
                .is_none()
                .then_some("Open the page of a device first"),
        }
    }

    // ------------------------------------------------------------- targets

    /// Where a result goes without being dropped anywhere.
    fn usual_target(&self, item: &Item, beside: bool) -> Target {
        let s = &self.now.session;
        let end = folders::Place {
            folder: 0,
            index: s.tracks.len(),
        };
        let new = Target::New(end, self.cursor);
        let Some(t) = s.tracks.get(self.now.track) else {
            return new;
        };
        let on = Target::Track(self.now.track, None);
        match (item.what, item.sort()) {
            _ if beside => new,
            (_, Some(Kind::Curve)) => Target::Curve,
            (_, Some(Kind::Shape)) => Target::Drawn,
            (_, Some(Kind::Table)) if self.tables_goal().is_some() => Target::Table,
            (_, Some(Kind::Table)) => new,
            (_, Some(Kind::Track)) => on,
            (What::Sample, _) | (_, Some(Kind::Clip | Kind::Pattern)) => {
                match self.grid_ready() && !self.live.head {
                    true => Target::Slot(self.now.track, self.live.slot),
                    false => Target::Track(self.now.track, Some(self.cursor)),
                }
            }
            (_, Some(Kind::Instrument | Kind::Kit)) if !t.takes_notes() => new,
            _ => match self.site_here() {
                Some(site) if matches!(site.owner, Owner::Bus(_)) => Target::Channel(site),
                _ => self.list_target(),
            },
        }
    }
    /// Where the list of devices is: at the device whose page is in front, or
    /// the one that was chosen last, or else at the end of the chain on show.
    fn list_target(&self) -> Target {
        let track = self.now.track;
        let layer = self.container().filter(|_| self.container_open());
        let layer = layer.map(|(way, r, i)| {
            let cell = r.cells.get(i).map(|c| Entry::Cell(c.id));
            (way, cell.unwrap_or(Entry::Rig))
        });
        let at = layer.or(self.page_device()).or(self.row_here());
        at.map_or(Target::Channel(self.site_of_track()), |(way, item)| {
            Target::Row(track, way, item)
        })
    }
    /// What lies under the pointer, with the part of the window to mark.
    pub(in crate::studio) fn drop_target(&self, x: f32, y: f32) -> Option<(Target, Hit)> {
        use crate::{studio::arrange::Part as Lanes, studio::launch::Part as Clips};
        let hit = self.hit(x, y)?;
        let s = &self.now.session;
        let end = folders::Place {
            folder: 0,
            index: s.tracks.len(),
        };
        let row = |y: f32| {
            let field = self.field()?;
            let (at, below) = self.spot(x, y);
            let line = self.arrange.row_at(below);
            let frame = self.grid(at).min(MAX_FRAMES);
            let Some(k) = line else {
                let top = field.y + self.arrange.above(self.arrange.rows.len())
                    - self.arrange.above(self.first);
                let top = top.clamp(field.y, field.y + field.h - 24.);
                let h = field.y + field.h - top;
                return Some((Target::New(end, frame), Hit { y: top, h, ..field }));
            };
            let top = field.y + self.arrange.above(k) - self.arrange.above(self.first);
            let mark = Hit {
                y: top,
                h: self.arrange.heights[k],
                ..field
            };
            Some(match self.arrange.rows[k].row {
                Row::Track(i) => (Target::Track(i, Some(frame)), mark),
                Row::Folder(f) => {
                    let f = &s.folders[f];
                    let index = s.folder_tracks(f.id).end;
                    (
                        Target::New(
                            folders::Place {
                                folder: f.id,
                                index,
                            },
                            frame,
                        ),
                        mark,
                    )
                }
            })
        };
        let owner = |n: u16| match self.mixer.strips.get(n as usize)?.lane {
            mixer::Lane::Track(i) => Some(Owner::Track(i)),
            mixer::Lane::Folder(_, 0) | mixer::Lane::Stem(_) => None,
            // A track takes things for all of its layers.
            mixer::Lane::Layer(..) | mixer::Lane::Pad(..) => None,
            mixer::Lane::Folder(_, id) | mixer::Lane::Bus(id) => Some(Owner::Bus(id)),
        };
        match hit.action {
            Action::Library(_) | Overlay(_) => None,
            Grid(Clips::Cell(i, j) | Clips::Play(i, j)) if i < s.tracks.len() => {
                Some((Target::Slot(i, j), hit))
            }
            Action::Arrange(Lanes::Field)
            | Clip(..)
            | Left(..)
            | Right(..)
            | FadeIn(..)
            | FadeOut(..) => row(y),
            Select(i) | Mute(i) | Solo(i) | Volume(i) | Pan(i) if i < s.tracks.len() => {
                let track = match self.strip_under(x, y) {
                    Some(n) => match owner(n as u16) {
                        Some(o @ Owner::Bus(_)) => return Some((Target::Channel(o.into()), hit)),
                        Some(Owner::Track(i)) => i,
                        _ => i,
                    },
                    None => i,
                };
                Some((Target::Track(track, None), hit))
            }
            Strip(part) => {
                use mixer::Part as P;
                let n = match part {
                    P::Select(n) | P::Volume(n) | P::Pan(n) | P::Mute(n) | P::Solo(n) => n,
                    P::Insert(n, _) | P::Power(n, _) | P::Send(n, _) | P::AddSend(n) => n,
                    P::More(n, ..) => n,
                    _ => return None,
                };
                Some((Target::Channel(owner(n)?.into()), hit))
            }
            Curve | Auto(_) => Some((Target::Curve, hit)),
            // One of the devices in the row, or the one on the page.
            Device(device::Part::Open(k) | device::Part::Power(k)) => {
                let id = self.sound_patch()?.module(k)?.id;
                let way = match self.sound_bus() {
                    Some(_) => Way::default(),
                    None => self.way(),
                };
                let site = (self.sound_owner(), way).into();
                Some((Target::Device(site, Which::Module(id)), hit))
            }
            // A device of the list, or a layer of the container on its page.
            Action::Nest(nest::Part::Row(i)) => {
                let row = self.tree().into_iter().nth(i)?;
                Some((Target::Row(self.now.track, row.way, row.item), hit))
            }
            // The row: between two cards, or what a card stands for.
            Action::Nest(nest::Part::Gap(i)) => {
                Some((Target::Seat(self.plan().gaps.get(i)?.seat), hit))
            }
            Action::Nest(nest::Part::Card(i)) => {
                let row = self.plan().rows.into_iter().nth(i)?;
                Some((Target::Row(self.now.track, row.way, row.item), hit))
            }
            Action::Nest(nest::Part::List) => {
                Some((Target::Channel(Owner::Track(self.now.track).into()), hit))
            }
            Action::Nest(nest::Part::Strip(i, _)) => {
                let (way, r, _) = self.container()?;
                let cell = Entry::Cell(r.cells.get(i)?.id);
                Some((Target::Row(self.now.track, way, cell), hit))
            }
            ToggleFx(k) | Amount(k) | Mix(k) | Feedback(k) => Some((
                Target::Device(Owner::Track(self.now.track).into(), Which::Insert(k)),
                hit,
            )),
            Cell(k) if self.pad_here().is_some() && k < instruments::PADS => {
                Some((Target::Device(self.site_of_track(), Which::Pad(k)), hit))
            }
            Tool(_) | Device(_) | Action::Sampler(_) | Action::Patch(_) | Sway(_) => {
                let (site, which) = self.device_here()?;
                Some((Target::Device(site, which), hit))
            }
            _ => None,
        }
    }

    // ------------------------------------------------------------- use one

    pub(in crate::studio) fn browser_use(&mut self, beside: bool) -> Result<()> {
        let item = self.browser.item().cloned();
        let item = item.context(match self.browser.busy() {
            true => "Folders are still being read",
            false => "Nothing matches",
        })?;
        if let Some(goal) = self.browser.goal.as_ref().filter(|g| g.asks) {
            let fits = item.sort().is_some_and(|k| goal.fits.contains(&k));
            ensure!(fits, "This cannot stand in the place of {}", goal.name);
            let target = Target::Swap(goal.site, goal.which);
            self.trial_end();
            return self.take_item(item, target);
        }
        if let Some(goal) = &self.browser.goal {
            let on = self.browser.take.trial.as_ref();
            if on.is_some_and(|t| t.item.id == item.id) {
                return self.trial_accept();
            }
            let target = Target::Device(goal.site, goal.which);
            return self.take_item(item, target);
        }
        if let Some(open) = &self.browser.seat {
            let target = Target::Seat(open.seat);
            return self.take_item(item, target);
        }
        let target = self.usual_target(&item, beside);
        self.take_item(item, target)
    }
    /// Read it and put it there.
    pub(in crate::studio) fn take_item(&mut self, item: Arc<Item>, target: Target) -> Result<()> {
        match target {
            // Clips come and go while they are played.
            Target::Slot(..) => ensure!(!self.capturing(), commands::TAKING),
            _ => self.editable()?,
        }
        ensure!(
            self.browser.take.load.is_none(),
            "Wait for the last one to load"
        );
        if let Target::Seat(seat) = target {
            self.seat_takes(seat, item.sort())?;
        }
        let path = item.path().map(Path::to_owned);
        match (item.what, path) {
            (What::Project, Some(path)) => {
                self.browser_done()?;
                self.browser_used(&item.id);
                return self.take_files(vec![path], false);
            }
            (What::Midi, Some(path)) => {
                self.browser_done()?;
                self.browser_used(&item.id);
                return self.take_files(vec![path], false);
            }
            (What::Plugin, Some(path)) if !plugins::trusted(&path) => {
                // Only the Inserts page asks for trust.
                self.browser_done()?;
                let owner = target.owner().unwrap_or(Owner::Track(self.now.track));
                self.plugin_offer(path, owner)?;
                match target {
                    Target::Seat(seat) => self.plugin_seat(seat),
                    Target::Swap(site, which) => self.plugin_instead(site, which)?,
                    _ => self.plugin_there(self.plugin_row(target)),
                }
                return Ok(());
            }
            (What::Sample, Some(path)) if matches!(target, Target::Wave(_)) => {
                if let Target::Wave(goal) = target {
                    self.waves_file(goal, &path)?;
                }
                self.browser_done()?;
                self.browser_used(&item.id);
                return Ok(());
            }
            (What::Sample, Some(path)) => {
                let mut sampler = matches!(target, Target::Device(_, Which::Voice | Which::Pad(_)));
                if let Target::Row(track, way, item @ (Entry::Instrument | Entry::Cell(_))) = target
                {
                    // It is played by the instrument of that chain.
                    self.now.track = track;
                    self.tree_go(way, item);
                    sampler = true;
                }
                if sampler {
                    if let Target::Device(_, Which::Pad(k)) = target {
                        self.hover = Some(Cell(k));
                    }
                    if self.inst_takes(&path)? {
                        self.browser_done()?;
                        self.browser_used(&item.id);
                        return Ok(());
                    }
                }
            }
            _ => {}
        }
        if let Some(why) = &item.trouble {
            // A chain with one plug-in that is missing is still of use.
            ensure!(item.describes_itself() && !item.needs.is_empty(), "{why}");
        }
        self.load(item, Want::Use(target));
        Ok(())
    }
    fn load(&mut self, item: Arc<Item>, want: Want) {
        let at = match want {
            Want::Use(Target::Track(_, Some(at)) | Target::New(_, at)) => at,
            _ => self.cursor,
        };
        let fit = self.prefs.set.browser.fit && item.what == What::Sample;
        let timed = fit.then(|| (frame_of(&self.now.session), at));
        let of = item.clone();
        let far = self.browser.far || self.control.net.guard.is_some();
        #[cfg(test)]
        let config = crate::audio::plugins::same_config();
        self.browser.take.load = Some(Load {
            item,
            want,
            far,
            work: std::thread::spawn(move || {
                #[cfg(test)]
                config();
                fetch(&of, timed)
            }),
        });
    }
    /// The window has done its work. The panel stays.
    pub(super) fn browser_done(&mut self) -> Result<()> {
        if self.browser.shown == Some(Place::Popup) {
            self.browser_close()?;
        }
        Ok(())
    }
    pub(in crate::studio) fn browser_used(&mut self, id: &str) {
        self.browser.note(|book| {
            let m = book.mark(id);
            m.uses += 1;
            m.used = lib::now();
        });
    }
    /// What was being read is here.
    pub(in crate::studio) fn take_ready(&mut self) -> Result<()> {
        let there = self.browser.take.load.as_ref();
        if !there.is_some_and(|l| l.work.is_finished()) {
            return Ok(());
        }
        let Some(l) = self.browser.take.load.take() else {
            return Ok(());
        };
        let read = l.work.join();
        let read = read.unwrap_or_else(|_| Err(anyhow::anyhow!("The reader stopped")));
        let name = l.item.about.name.clone();
        let cargo = read.with_context(|| format!("{name} cannot be used"))?;
        self.browser.take.apart = l.far;
        let done = match l.want {
            Want::Use(target) => self.put(&l.item, cargo, target),
            Want::Try => self.trial_put(l.item, cargo),
        };
        self.browser.take.apart = false;
        done
    }
    fn put(&mut self, item: &Arc<Item>, cargo: Cargo, target: Target) -> Result<()> {
        let from_window = self.browser.shown == Some(Place::Popup);
        self.trial_end();
        let mut later = None;
        let content = match cargo {
            Cargo::Content(c) => self.fresh_content(item, *c),
            Cargo::Plugins(list, id, preset) => {
                // The plug-in that is there may be the one the preset is for.
                if let (Target::Device(site, which), Some(id), Some(p)) = (target, &id, &preset) {
                    let here = self.now.session.rack(site, which)?.plugins();
                    if let Some(uid) = here.iter().find(|x| x.id() == id).map(Plugin::uid) {
                        self.browser_done()?;
                        self.browser_used(&item.id);
                        self.status = format!("Loading {}", item.about.name);
                        return self.plugin_preset_load(uid, p.clone());
                    }
                }
                let owner = target.owner();
                let suits = |p: &&Plugin| match (&id, owner) {
                    (Some(id), _) => p.id() == id,
                    (None, Some(owner)) => self.plugin_suits(owner, p),
                    (None, None) => true,
                };
                let found = match target {
                    Target::Seat(seat) => self.seat_finds(seat, &list, id.as_deref())?,
                    _ => list.iter().find(suits),
                };
                let found = match target {
                    Target::Swap(_, which) => {
                        let named = |p: &&Plugin| id.as_ref().is_none_or(|id| p.id() == id);
                        let mut all = list.iter().filter(named);
                        let found = all.find(|p| nest::swap::matches(which, p));
                        ensure!(found.is_some(), "This plug-in does something else than the device there");
                        found
                    }
                    _ => found,
                };
                let found = found.or(list.first().filter(|_| id.is_none()));
                let plugin = found.context("This plug-in is not in its file any more")?;
                if let Target::Swap(site, which) = target {
                    let mut p = nest::swap::Pending::hosted((site, which), plugin.clone());
                    (p.item, p.preset) = (Some(item.id.clone()), preset);
                    self.browser_done()?;
                    return self.swap_ready(p);
                }
                let place = match target {
                    Target::Seat(s) => Some((s.track, s.way, Entry::Instrument)),
                    _ => self.plugin_row(target),
                };
                if let Some((track, way, row)) = place {
                    let mut plugin = plugin.clone();
                    plugin.renew();
                    let uid = plugin.uid();
                    self.now.track = track;
                    let label = format!("Insert {}", plugin.name());
                    let done = self.nest_change(&label, |t, around| {
                        if let Target::Seat(seat) = target {
                            return t.seat_plugin(seat, plugin, around.pace()).map(Some);
                        }
                        t.put_plugin(way, row, Where::Behind, plugin, around.pace())
                            .map(Some)
                    });
                    done?;
                    self.browser_used(&item.id);
                    let place = self.site_name(self.site_of_track());
                    let status = format!("{} on {place}   •   Ctrl+Z to undo", item.about.name);
                    if from_window {
                        self.browser_close()?;
                    }
                    self.status = status;
                    return match preset {
                        Some(p) => self.plugin_preset_load(uid, p),
                        None => Ok(()),
                    };
                }
                later = preset;
                let rack = Rack {
                    plugin: Some((plugin.clone(), true)),
                    ..Rack::default()
                };
                Content::Rack(Kind::Plugin, Box::new(rack))
            }
        };
        let name = item.about.name.clone();
        if let (Target::Swap(site, which), Content::Rack(_, rack)) = (target, &content) {
            let mut p = nest::swap::Pending::new((site, which), (**rack).clone(), name);
            p.item = Some(item.id.clone());
            p.plain = item.what == What::Device;
            self.browser_done()?;
            return self.swap_ready(p);
        }
        let (place, done) = match content {
            Content::Rack(kind, rack) => self.put_devices(kind, &rack, &name, target)?,
            Content::Track(t) => self.put_whole(&t, &name, target)?,
            Content::Whole(w) => self.whole_put(&w, &name, target)?,
            Content::Clip(c) => {
                let named = name.clone();
                self.put_part(&name, target, move |s, spot| {
                    let count = s.tracks.len();
                    let out = s.put_clip(&c, spot)?;
                    if s.tracks.len() > count && c.name().is_empty() {
                        // The clip has no name of its own and shows that of its track.
                        s.tracks[out.0].lane.name = named;
                    }
                    Ok(out)
                })?
            }
            Content::Pattern(p) => {
                let named = name.clone();
                self.put_part(&name, target, move |s, spot| {
                    let mut done = Done::default();
                    let (track, at) = match spot {
                        Spot::Song(t, at) => (t.filter(|t| drums(s, *t)), at),
                        Spot::Slot(t, _) => (Some(t), 0),
                    };
                    let track = match track {
                        Some(t) => t,
                        None => {
                            let kit = factory::Thing::Instrument(instruments::Kind::Drums, Some(0));
                            let kit = kit.content()?;
                            let rack = kit.rack().context("No drum kit")?.clone();
                            let end = folders::Place {
                                folder: 0,
                                index: s.tracks.len(),
                            };
                            let (t, d) = s.put_track(&TrackSound::with(&named, rack), end)?;
                            done = d;
                            t
                        }
                    };
                    let mut clip = s.pattern_clip(&p, track, &named)?;
                    clip.start = at;
                    let place = match spot {
                        Spot::Song(..) => {
                            let l = &mut s.tracks[track].lane;
                            l.clips.retain(|c| !c.is_blank());
                            l.clips.push(clip);
                            Some(l.clips.len() - 1)
                        }
                        Spot::Slot(_, slot) => {
                            s.put_slot(track, slot, Some(clip))?;
                            None
                        }
                    };
                    Ok((track, place, done))
                })?
            }
            Content::Curve(c) => {
                self.curve_take(&c)?;
                ("the curve".to_string(), Done::default())
            }
            Content::Shape(d) => (self.curves_take(&d)?, Done::default()),
            Content::Table(own) => (self.waves_land(own, &name, target)?, Done::default()),
        };
        self.browser_used(&item.id);
        let status = format!("{name} on {place}{}   •   Ctrl+Z to undo", report(&done));
        if from_window {
            self.browser_close()?;
        }
        self.status = status;
        self.preset_stepped(&item.id);
        if let (Some(preset), Some(which)) = (later, done.at) {
            let site = match target {
                Target::Device(site, _) | Target::Channel(site) => site,
                _ => Owner::Track(self.now.track).into(),
            };
            let there = self.now.session.rack(site, which)?.plugins();
            if let Some(p) = there.first() {
                self.plugin_preset_load(p.uid(), preset)?;
            }
        }
        Ok(())
    }
    /// Devices, on a channel, in place of one or on a track of their own.
    fn put_devices(
        &mut self,
        kind: Kind,
        rack: &Rack,
        name: &str,
        target: Target,
    ) -> Result<(String, Done)> {
        if let Target::Seat(seat) = target {
            ensure!(kind != Kind::Modulator, "Only devices can stand here");
            return self.seat_put(rack, name, seat);
        }
        let label = |verb: &str| format!("{verb} {name}");
        let s = &self.now.session;
        let here = self.device_here();
        let behind = |site: Site| {
            // Beside the device on the page if it is of the same sort.
            let own = here.filter(|h| h.0 == site).map(|h| h.1);
            own.filter(|w| kind == Kind::Modulator || suits(kind, *w, false))
        };
        let (site, put) = match target {
            Target::Device(site, which) => {
                let old = s.rack(site, which)?;
                let keep = self.prefs.set.browser.keep;
                match suits(kind, which, hosted(&old)) {
                    true => (site, Put::Instead { old: which, keep }),
                    false => (
                        site,
                        Put::After(Some(which).filter(|_| kind == Kind::Modulator)),
                    ),
                }
            }
            Target::Track(i, _) | Target::Slot(i, _) => {
                let site = Owner::Track(i).into();
                (site, Put::After(behind(site)))
            }
            Target::Channel(site) => (site, Put::After(behind(site))),
            Target::Row(i, way, item) => {
                let site = Site::from((Owner::Track(i), way));
                let l = self.lane_of(site).context("This chain is gone")?;
                // An instrument goes beside a layer, not in place of what it plays.
                let beside = plays(rack) && matches!(item, Entry::Cell(_));
                let (way, put) = match beside {
                    true => (way, Put::After(None)),
                    false => row_put(l, way, item, rack),
                };
                ((Owner::Track(i), way).into(), put)
            }
            Target::Seat(_) | Target::Swap(..) => anyhow::bail!("This has a place of its own"),
            Target::Curve | Target::Drawn => anyhow::bail!("Only a curve goes there"),
            Target::Table | Target::Wave(_) => anyhow::bail!("Only a wavetable goes there"),
            Target::New(to, _) => {
                ensure!(
                    kind != Kind::Modulator,
                    "A modulator goes on a track or a device"
                );
                let mut rack = rack.clone();
                if let Some((kit, bank)) = rack.pad.take() {
                    // A kit with nothing else on it.
                    rack.voice = Some(Voice::Collected(kit, bank));
                }
                let sound = TrackSound::with(name, rack);
                let (at, done) = self.arrange_change(&label("Add"), |s| s.put_track(&sound, to))?;
                self.landed(at, None);
                return Ok((self.owner_name(Owner::Track(at)), done));
            }
        };
        let verb = match put {
            Put::Instead { .. } => "Load",
            _ => "Add",
        };
        // Beside other layers an instrument becomes one more of them.
        let layer = match (site.owner, put, self.lane_of(site)) {
            (Owner::Track(i), Put::After(_), Some(l)) if plays(rack) => l
                .rigged()
                .map(|r| (i, r.cells.len() < *r.kind.room().end())),
            _ => None,
        };
        let near = match (target, layer) {
            (Target::Row(_, _, Entry::Cell(id)), _) => Some(id),
            // Only one of its chains can take it.
            (_, Some((_, false))) => self
                .lane_of(site)
                .and_then(|l| l.rigged()?.cells.first())
                .map(|c| c.id),
            _ => None,
        };
        let (site, mut done) = self.arrange_change(&label(verb), |s| {
            let site = match layer {
                Some((i, true)) => {
                    let t = s.tracks.get_mut(i).context(commands::NO_TRACKS)?;
                    let cell = session::Lane::cell(String::new());
                    let id = t.add_cell(site.way, near, cell)?;
                    (site.owner, site.way.then(id)).into()
                }
                Some((_, false)) => {
                    let id = near.context("This layer is gone")?;
                    (site.owner, site.way.then(id)).into()
                }
                None => site,
            };
            Ok((site, s.put_rack(site, rack, put)?))
        })?;
        if let Owner::Track(i) = site.owner {
            self.landed(i, Some(self.now.clip).filter(|_| i == self.now.track));
            // The list goes on from what is new.
            let l = self.lane_of(site);
            let row = l.and_then(|l| row_of(l, done.at?));
            if let Some(row) = row.filter(|_| layer.is_some() || matches!(target, Target::Row(..)))
            {
                self.tree_go(site.way, row);
            }
        }
        self.browser.take.step = None;
        if let (Some(which), Put::Instead { .. }) = (done.at, put) {
            self.browser.take.step = Some((site, which, String::new()));
        }
        done.lost.dedup();
        Ok((self.site_name(site), done))
    }
    fn put_whole(&mut self, t: &TrackSound, name: &str, target: Target) -> Result<(String, Done)> {
        let to = self.place_of(target);
        let label = format!("Add track {name}");
        let (at, done) = self.arrange_change(&label, |s| s.put_track(t, to))?;
        self.landed(at, None);
        Ok(("a new track".into(), done))
    }
    /// Tracks that kept what is on their timeline, at the same places in time.
    fn whole_put(&mut self, w: &Whole, name: &str, target: Target) -> Result<(String, Done)> {
        let to = self.place_of(target);
        let label = format!("Add track {name}");
        let new = self.arrange_change(&label, |s| {
            let new = w.put(s, to)?;
            crate::audio::routing::check(s)?;
            Ok(new)
        })?;
        let place = match new.folder {
            Some(id) => {
                self.pick_folder(id);
                self.reveal_row(self.focus_row());
                "a new folder"
            }
            None => {
                self.landed(new.tracks.start, None);
                "a new track"
            }
        };
        let mut done = Done::default();
        done.lost = new.lost;
        Ok((place.into(), done))
    }
    /// Where tracks go that are put there.
    pub(super) fn place_of(&self, target: Target) -> folders::Place {
        match target {
            Target::New(to, _) => to,
            Target::Track(i, _)
            | Target::Slot(i, _)
            | Target::Row(i, ..)
            | Target::Seat(Seat { track: i, .. })
            | Target::Device(
                Site {
                    owner: Owner::Track(i),
                    ..
                },
                _,
            )
            | Target::Swap(
                Site {
                    owner: Owner::Track(i),
                    ..
                },
                _,
            )
            | Target::Channel(Site {
                owner: Owner::Track(i),
                ..
            }) => folders::Place {
                folder: self.now.session.tracks[i].lane.folder,
                index: i + 1,
            },
            _ => folders::Place {
                folder: 0,
                index: self.now.session.tracks.len(),
            },
        }
    }
    /// Something with a place in time.
    fn put_part(
        &mut self,
        name: &str,
        target: Target,
        edit: impl FnOnce(&mut Session, Spot) -> Result<(usize, Option<usize>, Done)>,
    ) -> Result<(String, Done)> {
        let spot = match target {
            Target::Slot(i, j) => {
                let mut out = None;
                self.grid_change(&format!("{name} in slot {}", j + 1), |s| {
                    out = Some(edit(s, Spot::Slot(i, j))?);
                    Ok(())
                })?;
                let (_, _, done) = out.context("Choose a slot")?;
                return Ok((
                    format!("slot {} of {}", j + 1, self.owner_name(Owner::Track(i))),
                    done,
                ));
            }
            Target::Track(i, at) => Spot::Song(Some(i), at.unwrap_or(self.cursor)),
            Target::New(_, at) => Spot::Song(None, at),
            Target::Device(..)
            | Target::Swap(..)
            | Target::Channel(_)
            | Target::Row(..)
            | Target::Seat(_)
            | Target::Curve
            | Target::Drawn
            | Target::Table
            | Target::Wave(_) => Spot::Song(Some(self.now.track), self.cursor),
        };
        let label = format!("Add clip {name}");
        let count = self.now.session.tracks.len();
        let (track, clip, done) = self.arrange_change(&label, |s| edit(s, spot))?;
        let place = match self.now.session.tracks.len() > count {
            true => "a new track".into(),
            false => self.owner_name(Owner::Track(track)),
        };
        self.landed(track, clip);
        Ok((place, done))
    }
    /// Show what is new.
    fn landed(&mut self, track: usize, clip: Option<usize>) {
        let Some(t) = self.now.session.tracks.get(track) else {
            return;
        };
        self.now.track = track;
        self.now.clip = clip.unwrap_or(0).min(t.lane.clips.len().saturating_sub(1));
        self.pick_tracks(vec![track]);
        self.reveal_row(Row::Track(track));
    }

    // -------------------------------------------------------- trying it out

    pub(in crate::studio) fn trial_on(&self) -> bool {
        self.browser.take.trial.is_some()
    }
    /// The project without what is only being tried.
    pub(in crate::studio) fn truth(&self) -> &Session {
        let trial = self.browser.take.trial.as_ref();
        trial.map_or(&self.now.session, |t| &t.base.session)
    }
    pub(in crate::studio) fn trial_begin(&mut self, item: Arc<Item>) -> Result<()> {
        if item.what == What::Plugin || matches!(item.origin, Origin::Offered(..)) {
            // It would have to be started, or change by itself.
            self.trial_end();
            self.status = format!("Enter loads {}", item.about.name);
            return Ok(());
        }
        if let Some(why) = item.trouble.as_ref().filter(|_| item.needs.is_empty()) {
            anyhow::bail!("{why}");
        }
        self.load(item, Want::Try);
        Ok(())
    }
    /// The switches changed what the chosen result would do.
    pub(in crate::studio) fn trial_again(&mut self) -> Result<()> {
        let item = self.browser.take.trial.as_ref().map(|t| t.item.clone());
        match item {
            Some(item) => self.trial_begin(item),
            None => Ok(()),
        }
    }
    fn trial_put(&mut self, item: Arc<Item>, cargo: Cargo) -> Result<()> {
        let chosen = self.browser.item().is_some_and(|i| i.id == item.id);
        let window = self.browser.shown == Some(Place::Popup);
        let (Some(goal), true, true) = (self.browser.goal.clone(), window, chosen) else {
            return Ok(());
        };
        let Cargo::Content(content) = cargo else {
            return Ok(());
        };
        let content = self.fresh_content(&item, *content);
        let Some(rack) = content.rack() else {
            anyhow::bail!("{} is not a device", item.about.name);
        };
        let base = match self.browser.take.trial.take() {
            Some(t) => t.base,
            None => {
                self.editable()?;
                self.finish_write();
                self.now.clone()
            }
        };
        let keep = self.prefs.set.browser.keep;
        let put = Put::Instead {
            old: goal.which,
            keep,
        };
        let mut next = base.clone();
        let done = next.session.put_rack(goal.site, rack, put);
        let done = done.and_then(|d| next.session.check_whole().map(|_| d));
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                self.now = base;
                self.rebuild()?;
                return Err(e.context(format!("{} does not fit here", item.about.name)));
            }
        };
        self.now = next;
        self.status = format!(
            "Trying {}{}   •   Enter keeps it, Esc puts the old one back",
            item.about.name,
            report(&done)
        );
        self.browser.take.trial = Some(Trial { base, item, done });
        self.rebuild()?;
        if self.play.is_none() && self.prefs.set.browser.hear {
            self.hear_track(goal.site.owner)?;
        }
        Ok(())
    }
    /// Put back what was there.
    pub(in crate::studio) fn trial_end(&mut self) {
        if self
            .browser
            .take
            .load
            .as_ref()
            .is_some_and(|l| l.want == Want::Try)
        {
            self.browser.take.load = None;
        }
        if let Some(t) = self.browser.take.trial.take() {
            self.now = t.base;
            self.hear_stop();
            if let Err(e) = self.rebuild() {
                self.status = format!("{e:#}");
            }
        }
    }
    fn trial_accept(&mut self) -> Result<()> {
        let Some(t) = self.browser.take.trial.take() else {
            return Ok(());
        };
        let goal = self.browser.goal.clone();
        self.saying = Some(format!("Load {}", t.item.about.name));
        self.commit(t.base);
        self.saying = None;
        self.rebuild()?;
        self.browser_used(&t.item.id);
        self.hear_stop();
        self.browser_close()?;
        if let (Some(goal), Some(which)) = (goal, t.done.at) {
            self.browser.take.step = Some((goal.site, which, t.item.id.clone()));
            self.status = format!(
                "{} on {}{}   •   Ctrl+Z to undo",
                t.item.about.name,
                goal.place,
                report(&t.done)
            );
        }
        Ok(())
    }
    /// Something else changed the project while a device was being tried. Both
    /// become one step.
    pub(in crate::studio) fn trial_base(&mut self, base: Revision) -> Revision {
        self.browser.take.trial.take().map_or(base, |t| t.base)
    }

    // --------------------------------------------- one preset to the next

    /// The next or previous preset for the device in focus.
    pub fn preset_step(&mut self, d: i32) -> Result<()> {
        let here = self
            .device_here()
            .context("Open the page of a device first")?;
        self.preset_step_at(here, d, false)
    }
    /// The same for any device. Somebody who is not here, over the network, only
    /// comes by presets without plug-ins.
    pub(in crate::studio) fn preset_step_at(
        &mut self,
        (site, which): (Site, Which),
        d: i32,
        far: bool,
    ) -> Result<()> {
        self.editable()?;
        ensure!(
            self.browser.take.load.is_none(),
            "Wait for the last one to load"
        );
        self.browser_start();
        let rack = self.now.session.rack(site, which)?;
        let kind = session::preset::content::kind_of(&rack, which);
        let names = rack.names();
        let name = names.first().context("Choose a device first")?;
        let all = self.browser.catalogue();
        let mine = |i: &&Arc<Item>| {
            i.what == What::Preset(kind)
                && i.trouble.is_none()
                && (!far || harmless(i))
                && match which {
                    Which::Patch | Which::All => true,
                    // A container also names what is in it.
                    _ => i.devices.first() == Some(name),
                }
        };
        let list: Vec<&Arc<Item>> = all.items.iter().filter(mine).collect();
        ensure!(
            !list.is_empty(),
            match all.busy {
                true => "The library is still being read".to_string(),
                false => format!("There are no presets for {name} yet"),
            }
        );
        let step = self.browser.take.step.as_ref();
        let last = step.filter(|x| (x.0, x.1) == (site, which));
        let at = last.and_then(|x| list.iter().position(|i| i.id == x.2));
        let n = list.len() as i32;
        let next = match at {
            Some(at) => (at as i32 + d).rem_euclid(n),
            None if d > 0 => 0,
            None => n - 1,
        };
        let item = list[next as usize].clone();
        self.take_item(item.clone(), Target::Device(site, which))?;
        self.browser.take.stepping = Some((next as usize + 1, n as usize, item.id.clone()));
        self.status = format!("{} of {n}   •   {}", next + 1, item.about.name);
        Ok(())
    }
    /// The step is done, so the next one goes on from here.
    fn preset_stepped(&mut self, id: &str) {
        let Some((at, n, _)) = self.browser.take.stepping.take_if(|s| s.2 == id) else {
            return;
        };
        if let Some(step) = &mut self.browser.take.step {
            step.2 = id.into();
        }
        self.status = format!("{at} of {n}   •   {}", self.status);
    }

    // ----------------------------------------------------------- plug-ins

    /// The row that a new plug-in goes behind, if it has one.
    fn plugin_row(&self, target: Target) -> Option<(usize, Way, Entry)> {
        match target {
            Target::Row(i, way, item) => Some((i, way, item)),
            Target::Channel(Site {
                owner: Owner::Track(i),
                way,
            }) => way.out().map(|(out, id)| (i, out, Entry::Cell(id))),
            _ => None,
        }
    }

    /// Write down what plug-ins that are running offer, so that it is in the
    /// library also while they are not.
    pub(in crate::studio) fn offers_note(&mut self) {
        let mut new: Vec<Offer> = vec![];
        let (number, all) = self.hosted_offers();
        if number == self.browser.take.offered {
            return;
        }
        for (p, presets) in all {
            let offer = Offer {
                file: p.path().to_owned(),
                id: p.id().into(),
                name: p.name(),
                instrument: p.instrument(),
                presets: presets.to_vec(),
            };
            if !new.contains(&offer) && !self.browser.book.offers.contains(&offer) {
                new.push(offer);
            }
        }
        self.browser.take.offered = number;
        if !new.is_empty() {
            self.browser.note(|book| {
                for o in new {
                    book.offers.retain(|x| (&x.file, &x.id) != (&o.file, &o.id));
                    book.offers.push(o);
                }
            });
        }
    }
}
fn drums(s: &Session, track: usize) -> bool {
    let t = s.tracks.get(track);
    t.is_some_and(|t| t.takes_notes() && t.sequence().is_ok_and(|q| q.percussive()))
}
