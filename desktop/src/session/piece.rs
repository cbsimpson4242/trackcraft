// SPDX-License-Identifier: GPL-3.0-or-later
//! Parts of a project as a small project of their own: templates, tracks that
//! new ones begin like, and presets of tracks with what is on them. They are
//! written and read like any project, so nothing of a track is ever forgotten.
//!
//! What is kept for other projects says nothing about the machine that it was
//! made on, see `uproot`.
use super::{folders::Place, heard::Listens, mixed::Kind, transfer::Tracks, *};
use crate::audio::{
    automation::Param,
    io::{Jack, Side},
    modular::{self, gear},
    modulation::{self, volts::INPUT},
    plugins::Plugin,
    routing::{Bus, Key, Output},
    sound::{volts::tuning::Tuning, Module},
};

/// What stays on the tracks of a piece. Their devices and routing always do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keep {
    /// Clips with notes, in the arrangement and in the launcher.
    pub clips: bool,
    /// Clips of audio, with all the audio of their tracks.
    pub audio: bool,
    /// Curves, wherever they are.
    pub automation: bool,
}
impl Default for Keep {
    fn default() -> Self {
        Self::ALL
    }
}
impl Keep {
    pub const ALL: Self = Self {
        clips: true,
        audio: true,
        automation: true,
    };
    pub const NOTHING: Self = Self {
        clips: false,
        audio: false,
        automation: false,
    };
}

impl Track {
    /// The same track with nothing to play.
    pub fn emptied(&self) -> Result<Self> {
        self.remade(None)
    }
    /// The same instrument and devices with these notes, and one clip of them.
    pub fn playing(&self, notes: sequence::Sequence) -> Result<Self> {
        ensure!(self.takes_notes(), "This track plays no notes");
        self.remade(Some(notes))
    }
    fn remade(&self, notes: Option<sequence::Sequence>) -> Result<Self> {
        let l = &self.lane;
        let blank = notes.is_none();
        let mut new = match self.sequence() {
            Ok(mut seq) => {
                // The source of an older sampler stands behind its notes.
                let source = match seq.sample {
                    Some(s) => self.media.samples(seq.frames(), s.len)?,
                    None => vec![],
                };
                seq.phrases.clear();
                match notes {
                    Some(n) => (seq.bars, seq.bpm, seq.notes) = (n.bars, n.bpm, n.notes),
                    None => (seq.bars, seq.notes) = (1, vec![]),
                }
                let bank = self.bank.clone();
                sequence::blank_track(seq, (l.voice, l.swing), &source, bank)?
            }
            Err(_) => import_rest()?,
        };
        new.lane = Lane {
            clips: match blank {
                true => vec![Clip::blank()],
                false => new.lane.clips,
            },
            slots: Some(vec![]),
            sequence: new.lane.sequence,
            notes: vec![],
            has_appended_audio: false,
            effect_print: None,
            ..l.clone()
        };
        Ok(new)
    }
}

impl Session {
    /// The tempo, the meter, the key and the rate of this project, and nothing
    /// in it.
    pub fn frame(&self) -> Self {
        Self {
            play: self.play,
            meter: self.meter,
            markers: self.markers.clone(),
            tempo: self.tempo.clone(),
            bpm: self.bpm,
            quantum: self.quantum,
            tonal: self.tonal.clone(),
            chosen: self.chosen,
            ..Self::default()
        }
    }
    /// Leave out what is not to be kept.
    pub fn thin(&mut self, keep: Keep) -> Result<()> {
        // Splits that wait are for clips of this very project.
        *self.stems = Default::default();
        // Pages of remote controls stay, whatever becomes of the lanes.
        let bare = |s: &lanes::Shelf| lanes::Shelf {
            remotes: s.remotes.clone(),
            guests: s.guests.clone(),
            ..Default::default()
        };
        let pace = self.pace();
        for t in &mut self.tracks {
            for kind in Kind::ALL {
                let stays = match kind {
                    Kind::Notes => keep.clips,
                    Kind::Audio => keep.audio,
                };
                if stays {
                    continue;
                }
                if t.only(kind) {
                    *t = t.emptied()?;
                } else if t.tape.is_some() {
                    t.without(kind, pace)?;
                }
            }
            if keep.automation {
                continue;
            }
            let l = &mut t.lane;
            l.automation.clear();
            l.pan_curve.clear();
            l.strands = bare(&l.strands);
            // The chains of a container have none of their own.
            l.curves.clear();
            let slots = l.slots.iter_mut().flatten().flatten();
            l.clips
                .iter_mut()
                .chain(slots)
                .for_each(|c| c.curves.clear());
            l.sweeps.clear();
            // Those that notes and events carry, too.
            l.rename_carried(|_| false);
        }
        if !keep.automation {
            for b in &mut self.routing.buses {
                b.curves.clear();
                b.sweeps.clear();
            }
            self.routing.master.curves.clear();
            self.strands.buses.iter_mut().for_each(|b| b.1 = bare(&b.1));
            self.strands.buses.retain(|b| !b.1.is_default());
        }
        Ok(())
    }
    /// Tracks, whole folders and buses of this project as a project with
    /// nothing else in it. Buses that they feed are there by name only.
    pub fn piece(&self, tracks: &[usize], folders: &[u16], buses: &[u16]) -> Result<Self> {
        let what = self.lift_with(tracks, folders, buses)?;
        let mut out = self.frame();
        for (id, name) in &what.strangers {
            if !out.outside.iter().any(|x| x.1 == *name) {
                out.outside.push((*id, name.clone()));
            }
        }
        for (_, name) in what.wanted() {
            let same = |b: &Bus| b.name.eq_ignore_ascii_case(&name);
            if !out.routing.buses.iter().any(same) {
                out.routing.add(&name)?;
            }
        }
        out.drop_tracks(
            &what,
            Place {
                folder: 0,
                index: 0,
            },
            false,
        )?;
        // What came along stands before what is only there by name.
        out.routing.buses.rotate_right(what.own.len());
        Ok(out)
    }
    /// The same as something to put into a project.
    pub fn lift_with(&self, tracks: &[usize], folders: &[u16], buses: &[u16]) -> Result<Tracks> {
        let mut what = match tracks.is_empty() && folders.is_empty() {
            true => Tracks {
                strangers: vec![],
                tracks: vec![],
                folders: vec![],
                own: vec![],
                shelves: vec![],
                others: self.bus_names(),
            },
            false => self.lift_tracks(tracks, folders)?,
        };
        what.along(self, buses);
        what.meet(self);
        Ok(what)
    }
    fn bus_names(&self) -> Vec<(u16, String)> {
        let all = self.routing.buses.iter();
        all.map(|b| (b.id, b.name.clone())).collect()
    }
    /// Everything in a piece. Buses that nothing but their name is known of are
    /// left for `drop_tracks` to find.
    pub fn lift_all(&self) -> Result<Tracks> {
        let tracks: Vec<usize> = (0..self.tracks.len()).collect();
        let folders: Vec<u16> = self.folders.iter().map(|f| f.id).collect();
        let buses: Vec<u16> = match tracks.is_empty() && folders.is_empty() {
            true => self.routing.buses.iter().take(1).map(|b| b.id).collect(),
            false => vec![],
        };
        self.lift_with(&tracks, &folders, &buses)
    }
}

impl Tracks {
    /// Bring these buses along as well, as they are in their project.
    pub fn along(&mut self, from: &Session, buses: &[u16]) {
        for id in buses {
            let known = self.own.iter().any(|b| b.id == *id);
            if let Some(b) = from.routing.bus(*id).filter(|_| !known) {
                self.own.push(b.clone());
                self.shelves.push(from.strands.of(*id).clone());
            }
        }
        // In their order there, as sums of many signals are not the same in
        // another one down to the last bit.
        let own = std::mem::take(&mut self.own);
        let mut all: Vec<_> = own
            .into_iter()
            .zip(std::mem::take(&mut self.shelves))
            .collect();
        all.sort_by_key(|(b, _)| from.routing.index(b.id));
        (self.own, self.shelves) = all.into_iter().unzip();
    }
    /// Buses that something here feeds or listens to, and that do not come
    /// along themselves.
    pub fn wanted(&self) -> Vec<(u16, String)> {
        let mut used: Vec<u16> = vec![];
        let mut key = |k: Key| {
            if let Key::Bus(id) = k {
                used.push(id);
            }
        };
        let out = |o: Output, sends: &[crate::audio::routing::Send]| {
            let own = match o {
                Output::Bus(id) => Some(id),
                _ => None,
            };
            own.into_iter()
                .chain(sends.iter().map(|s| s.bus))
                .collect::<Vec<_>>()
        };
        let mut fed = vec![];
        for t in &self.tracks {
            let mut l = t.lane.clone();
            fed.extend(out(l.routing.output, &[]));
            key(l.routing.dynamics.key);
            if let takes::Input::Bus(id) = l.record.input {
                fed.push(id);
            }
            l.taps_mut(&mut |t| key(t.map_or(Key::None, |t| t.key)));
            for l in t.lane.lanes() {
                fed.extend(l.routing.sends.iter().map(|s| s.bus));
                fed.extend(l.modulation.sends());
            }
            let curves = t
                .lane
                .curves
                .iter()
                .chain(t.lane.clips.iter().flat_map(|c| &c.curves))
                .chain(launcher::sweeps::curves(&t.lane.sweeps));
            let curves = curves.map(|c| &c.param).chain(t.lane.carried());
            fed.extend(curves.filter_map(Param::sends_to));
        }
        for b in &self.own {
            let mut b = b.clone();
            fed.extend(out(b.output, &b.sends));
            key(b.dynamics.key);
            hosted::bus_taps_mut(&mut b, &mut |t| key(t.map_or(Key::None, |t| t.key)));
            fed.extend(b.modulation.sends());
        }
        used.extend(fed);
        used.sort_unstable();
        used.dedup();
        let own = |id: &u16| self.own.iter().any(|b| b.id == *id);
        let all = self
            .others
            .iter()
            .filter(|b| used.contains(&b.0) && !own(&b.0));
        all.cloned().collect()
    }
    /// Those of them that a project has none of the same name for, and what
    /// these need in turn. In their own project they are all there.
    pub fn missing(&self, from: &Session, to: &Session) -> Vec<(u16, String)> {
        let mut all = self.clone();
        let mut out: Vec<(u16, String)> = vec![];
        loop {
            let there = |name: &str| {
                let mut buses = to.routing.buses.iter();
                buses.any(|b| b.name.eq_ignore_ascii_case(name))
            };
            let mut next = all.wanted();
            next.retain(|b| !there(&b.1) && !out.iter().any(|x| x.0 == b.0));
            if next.is_empty() {
                return out;
            }
            all.along(from, &next.iter().map(|b| b.0).collect::<Vec<_>>());
            out.extend(next);
        }
    }
    /// How many tracks, folders and buses there are.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.tracks.len(), self.folders.len(), self.own.len())
    }
}

// ----------------------------------------------------------- other machines

/// Something in a project that is connected to the outside of this machine.
enum Socket<'a> {
    Input(&'a mut takes::Input),
    Output(&'a mut Output),
    Device(&'a mut Module),
    /// A module of a patch that reaches out of the computer, and a modulator.
    Node(&'a mut modular::Node),
    Mover(&'a mut modulation::Modulator),
}
/// Every place of a project that can have one, always in the same order.
fn sockets(s: &mut Session, f: &mut dyn FnMut(Socket<'_>)) {
    fn modules(list: &mut [Module], f: &mut dyn FnMut(Socket<'_>)) {
        preset::ports::each(list, &mut |m| f(Socket::Device(m)));
    }
    for t in &mut s.tracks {
        f(Socket::Input(&mut t.lane.record.input));
        f(Socket::Output(&mut t.lane.routing.output));
        t.lane.lanes_mut(&mut |l| {
            modules(&mut l.sound.modules, f);
            let gear = l.modular.nodes.iter_mut().filter(|n| n.kind.gear());
            gear.for_each(|n| f(Socket::Node(n)));
            l.modulation.list.iter_mut().for_each(|m| f(Socket::Mover(m)));
        });
    }
    for b in &mut s.routing.buses {
        f(Socket::Output(&mut b.output));
        modules(&mut b.effects.modules, f);
        b.modulation.list.iter_mut().for_each(|m| f(Socket::Mover(m)));
    }
    let master = &mut s.routing.master.modulation;
    master.list.iter_mut().for_each(|m| f(Socket::Mover(m)));
}
/// The setting of a modulator that says which input it reads, if it reads one.
fn gauge(m: &mut modulation::Modulator) -> Option<&mut f32> {
    match m.kind {
        modulation::Kind::VoltIn => m.params.get_mut(INPUT),
        _ => None,
    }
}
impl Session {
    /// Leave out everything that only means something here: channels and names
    /// of devices, MIDI ports, and where plug-ins are. The names that the user
    /// gave to inputs and outputs are returned, to find the same ones again.
    pub fn uproot(&mut self, inputs: &Side, outputs: &Side) -> Vec<String> {
        let mut names = self.uproot_ports(inputs, outputs);
        // Behind all others, as older programs have none of these.
        names.append(&mut self.uproot_keys(inputs));
        while names.last().is_some_and(String::is_empty) {
            names.pop();
        }
        names
    }
    /// All of it but for inputs that devices listen to.
    pub(super) fn uproot_ports(&mut self, inputs: &Side, outputs: &Side) -> Vec<String> {
        let mut names = vec![];
        let name =
            |side: &Side, jack: Option<Jack>| jack.and_then(|j| side.named(j)).unwrap_or_default();
        sockets(self, &mut |socket| match socket {
            Socket::Input(x) => {
                let jack = match *x {
                    takes::Input::Mono(n) => Some(Jack::Mono(n)),
                    takes::Input::Pair(n) => Some(Jack::Pair(n)),
                    _ => None,
                };
                names.push(name(inputs, jack));
                if jack.is_some() {
                    *x = Default::default();
                }
            }
            Socket::Output(x) => {
                let jack = match *x {
                    Output::Port(j) => Some(j),
                    _ => None,
                };
                names.push(name(outputs, jack));
                if jack.is_some() {
                    *x = Output::Master;
                }
            }
            Socket::Device(m) => {
                let (send, back) = preset::ports::places(m.kind);
                for (side, at) in [(outputs, send), (inputs, back)] {
                    if let Some(at) = at {
                        names.push(name(side, Jack::of_code(m.params[at])));
                    }
                }
                for at in preset::ports::outlets(m.kind) {
                    names.push(name(outputs, Jack::of_code(m.params[at])));
                }
                preset::rig_unplug(m);
            }
            Socket::Node(n) => {
                let side = if n.kind.hears_gear() { inputs } else { outputs };
                names.push(name(side, Jack::of_code(n.params[gear::PORT])));
            }
            Socket::Mover(m) => {
                if let Some(code) = gauge(m) {
                    names.push(name(inputs, Jack::of_code(*code)));
                    *code = Jack::code(None);
                }
                m.port.clear();
            }
        });
        for t in &mut self.tracks {
            t.lane.lanes_mut(&mut |l| preset::ports::loosen(&mut l.modular));
            t.lane.midi.input.port = None;
            if let Some(o) = &mut t.lane.midi.output {
                o.port.clear();
            }
        }
        let mut seen: Vec<control::Mapping> = vec![];
        for mut m in std::mem::take(&mut self.mappings) {
            m.from.port.clear();
            if !seen.iter().any(|x| x.from == m.from && x.to == m.to) {
                seen.push(m);
            }
        }
        self.mappings = seen;
        self.hosted_mut(&mut |p: &mut Plugin| {
            let file = p.path().file_name().unwrap_or_default().into();
            // It goes on listening to what comes along.
            p.uproot(file);
        });
        names
    }
    /// The same for inputs that devices listen to. One without a name is given
    /// up.
    pub(super) fn uproot_keys(&mut self, inputs: &Side) -> Vec<String> {
        let mut names = vec![];
        self.keys_mut(&mut |key| match key {
            Key::Input(jack) => {
                let name = inputs.named(jack).filter(|n| !n.is_empty())?;
                names.push(name);
                Some(Key::Input(Jack::Mono(0)))
            }
            key => Some(key),
        });
        names
    }
    /// Connect what has these names here, and find the plug-ins among the files
    /// that were approved and all others that are installed. Returns names that
    /// nothing here has.
    pub fn replant(
        &mut self,
        names: &[String],
        (inputs, outputs): (&Side, &Side),
        (trusted, there): (&[PathBuf], &[PathBuf]),
    ) -> Vec<String> {
        let mut rest = names.iter();
        let mut lost = vec![];
        let mut search = |look: &dyn Fn(&str) -> Option<Jack>| {
            let name = rest.next().filter(|n| !n.is_empty())?;
            let jack = look(name);
            if jack.is_none() && !lost.contains(name) {
                lost.push(name.clone());
            }
            jack
        };
        sockets(self, &mut |socket| match socket {
            Socket::Input(x) => match search(&|n| inputs.find(n)) {
                Some(Jack::Mono(n)) => *x = takes::Input::Mono(n),
                Some(Jack::Pair(n)) => *x = takes::Input::Pair(n),
                None => {}
            },
            Socket::Output(x) => {
                if let Some(jack) = search(&|n| outputs.find(n)) {
                    *x = Output::Port(jack);
                }
            }
            Socket::Device(m) => {
                let (send, back) = preset::ports::places(m.kind);
                for (side, at) in [(outputs, send), (inputs, back)] {
                    let jack = at.and_then(|at| Some((at, search(&|n| side.find(n))?)));
                    if let Some((at, jack)) = jack {
                        m.params[at] = Jack::code(Some(jack));
                    }
                }
                for at in preset::ports::outlets(m.kind) {
                    if let Some(jack) = search(&|n| preset::ports::channel(outputs, n)) {
                        m.params[at] = Jack::code(Some(jack));
                    }
                }
            }
            Socket::Node(n) => {
                let side = if n.kind.hears_gear() { inputs } else { outputs };
                let most = n.kind.info().params[gear::PORT].max;
                if let Some(jack) = search(&|n| preset::ports::node_jack(side, n, most)) {
                    n.params[gear::PORT] = Jack::code(Some(jack));
                }
            }
            Socket::Mover(m) => {
                let Some(code) = gauge(m) else { return };
                if let Some(jack) = search(&|n| preset::ports::channel(inputs, n)) {
                    *code = Jack::code(Some(jack));
                }
            }
        });
        if !names.is_empty() {
            self.keys_mut(&mut |key| match key {
                Key::Input(_) => {
                    let jack = search(&|n| preset::ports::node_jack(inputs, n, f32::MAX));
                    jack.map(Key::Input)
                }
                key => Some(key),
            });
        }
        self.hosted_mut(&mut |p| {
            // One that says where it is was never uprooted.
            if p.path().is_absolute() {
                return;
            }
            let name = p.path().file_name().map(|n| n.to_owned());
            let same = |x: &&PathBuf| x.file_name().map(|n| n.to_owned()) == name;
            if let Some(path) = trusted.iter().find(same).or(there.iter().find(same)) {
                p.relocate(path.clone());
            }
        });
        lost
    }
    /// Take the calibrations of those names that this machine has.
    pub fn find_tunings(&mut self, all: &[Tuning]) {
        let each = &mut |m: &mut Module| preset::ports::retune(&mut m.tuning, all);
        for t in &mut self.tracks {
            t.lane.lanes_mut(&mut |l| {
                preset::ports::each(&mut l.sound.modules, each);
                for n in &mut l.modular.nodes {
                    preset::ports::retune(&mut n.tuning, all);
                }
            });
        }
        for b in &mut self.routing.buses {
            preset::ports::each(&mut b.effects.modules, each);
        }
    }
    /// Some plug-in is part of it.
    pub fn has_plugins(&self) -> bool {
        !self.seats().is_empty()
    }
}

#[cfg(test)]
#[path = "piece/tests.rs"]
mod tests;
