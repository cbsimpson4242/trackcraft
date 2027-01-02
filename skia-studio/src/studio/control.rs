// SPDX-License-Identifier: GPL-3.0-or-later
//! Controllers: which ports are open, what every message does, and what the
//! devices are told in return.
//!
//! A message goes, in this order, to a control that is being learned, to the
//! mappings of the project, of the user and of the port's profile, to the
//! profile itself, and then on to the notes. The older targets of the F4 page
//! get whatever nothing else has a use for.
use super::*;
use crate::{
    audio::automation::{self as auto, Owner, Param},
    session::{
        control::{Goal, Mapping, Reading, Source, Takeover},
        LiveMidi,
    },
};
use std::{collections::HashMap, sync::Arc, time::Duration};

#[path = "control/external.rs"]
pub mod external;
#[path = "control/direct.rs"]
pub mod direct;
#[path = "control/mapping.rs"]
pub mod mapping;
#[path = "control/motors.rs"]
pub mod motors;
#[cfg(test)]
#[path = "control/more_tests.rs"]
mod more_tests;
#[path = "control/net.rs"]
pub mod net;
#[path = "control/notice.rs"]
pub mod notice;
#[path = "control/pages.rs"]
pub mod pages;
#[cfg(test)]
#[path = "control/place_tests.rs"]
mod place_tests;
#[cfg(test)]
pub(super) use place_tests::read_at;
#[path = "control/places.rs"]
pub mod places;
#[path = "control/ports.rs"]
pub mod ports;
#[cfg(test)]
#[path = "control/post_tests.rs"]
mod post_tests;
#[path = "control/posts.rs"]
pub mod posts;
#[path = "control/profile.rs"]
pub mod profile;
#[path = "control/reach.rs"]
pub mod reach;
#[path = "control/reference.rs"]
pub mod reference;
#[path = "control/remote.rs"]
pub mod remote;
#[cfg(test)]
#[path = "control/remote_tests.rs"]
mod remote_tests;
#[path = "control/script.rs"]
pub mod script;
#[path = "control/station_pages.rs"]
pub mod station_pages;
#[cfg(test)]
#[path = "control/press_tests.rs"]
mod press_tests;
#[cfg(test)]
#[path = "control/station_tests.rs"]
mod station_tests;
#[path = "control/stations.rs"]
pub mod stations;
#[path = "control/stir.rs"]
pub mod stir;
#[path = "control/surface.rs"]
pub mod surface;
#[cfg(test)]
#[path = "control/tests.rs"]
pub(super) mod tests;
#[path = "control/user.rs"]
pub mod user;
#[path = "control/walk.rs"]
pub mod walk;

use mapping::{Assembler, Grip, Move, Probe, Value};
use ports::{Change, Heard, Ports};
use profile::Profile;

/// Where a mapping is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// In the project file.
    #[default]
    Project,
    /// In the user's settings, for every project.
    Global,
    /// With the profile of the port it came from.
    Profile,
}
impl Scope {
    pub const ALL: [Self; 3] = [Self::Project, Self::Global, Self::Profile];
    pub fn name(self) -> &'static str {
        match self {
            Self::Project => "Project",
            Self::Global => "Everywhere",
            Self::Profile => "Profile",
        }
    }
}
/// A mapping by its place and position. Those of a profile name the profile.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Spot {
    pub scope: Scope,
    pub profile: String,
    pub at: usize,
}

struct Learn {
    goal: Goal,
    label: String,
    /// What the top of the control stands for.
    high: f32,
}
/// A mapping that has just been made, while its control may still show what
/// kind it is.
struct Fresh {
    probe: Probe,
    port: usize,
    spot: Spot,
}

pub struct Control {
    pub ports: Ports,
    pub external: external::External,
    /// The settings folder. None keeps everything in memory.
    folder: Option<PathBuf>,
    pub global: Vec<Mapping>,
    pub profiles: Vec<Arc<Profile>>,
    /// Files that could not be read.
    pub trouble: Vec<String>,
    units: Vec<surface::Unit>,
    assemblers: HashMap<String, Assembler>,
    grips: HashMap<Spot, Grip>,
    /// Slots that are held by a button with a launch command.
    held: HashMap<Spot, (usize, usize)>,
    pub scope: Scope,
    learn: Option<Learn>,
    fresh: Option<Fresh>,
    pub focus: remote::Focus,
    stay: remote::Stay,
    /// The page of the device in focus while surfaces are brought up to date,
    /// which look at it many times.
    glance: Option<(session::control::Page, usize, usize)>,
    pub page: pages::Page,
    /// Pages for kinds of devices, and how often they were changed.
    kinds: remote::Kinds,
    pub(super) kinds_at: u64,
    /// A place on a page that waits for a control.
    catch: Option<remote::Catch>,
    /// Knobs outside of any device, and a message on the screen.
    user: user::Bank,
    pub notice: notice::Notice,
    /// Addresses of settings, as scripts and the network name them.
    book: reach::Book,
    pub stations: stations::Stations,
    pub net: net::host::Net,
    pub click: bool,
    /// When something came from outside that is to be drawn.
    stir: stir::Stir,
    /// What the threads for clock and instruments were told last.
    pub(super) clocked: Vec<String>,
    routed: Vec<((usize, Seat), session::control::Output, u64, u32)>,
    pub(super) posted: Vec<senders::Posted>,
    /// Counts openings of each port.
    opened: HashMap<String, u64>,
    /// A port for notes that vanished since this was last looked at.
    pub lost: Option<String>,
    /// The input of an outside instrument, heard beside the mix.
    pub listen: Option<(audio::takes::Line, audio::takes::thru::Thru)>,
}
impl Default for Control {
    fn default() -> Self {
        let (profiles, trouble) = profile::load(None);
        Self {
            ports: Ports::default(),
            external: Default::default(),
            folder: None,
            global: vec![],
            profiles,
            trouble,
            units: vec![],
            assemblers: HashMap::new(),
            grips: HashMap::new(),
            held: HashMap::new(),
            scope: Scope::default(),
            learn: None,
            fresh: None,
            focus: Default::default(),
            stay: Default::default(),
            glance: None,
            page: Default::default(),
            kinds: Default::default(),
            kinds_at: 0,
            catch: None,
            user: Default::default(),
            notice: Default::default(),
            book: Default::default(),
            stations: Default::default(),
            net: Default::default(),
            click: false,
            stir: Default::default(),
            clocked: vec![],
            routed: vec![],
            posted: vec![],
            opened: HashMap::new(),
            lost: None,
            listen: None,
        }
    }
}

impl Control {
    /// Go on beside another project. What pointed into the one before is let
    /// go of, so that nothing there can be moved by mistake.
    pub fn moved_on(&mut self) {
        self.learn = None;
        self.fresh = None;
        self.catch = None;
        self.glance = None;
        self.focus = Default::default();
        self.stay = Default::default();
        self.grips.retain(|spot, _| spot.scope != Scope::Project);
        self.units.iter_mut().for_each(surface::Unit::moved_on);
        self.book = Default::default();
        self.stations.moved_on();
        self.net.moved_on();
    }
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stations.leave();
        self.units.iter_mut().for_each(surface::Unit::leave);
    }
}

/// An instrument on a track, as `way` and `device` of a `Pulse`.
type Seat = (session::rig::Way, u32);
/// Everything outside of the computer that plays the notes of a track: its own
/// output, and the hardware instruments among its devices.
fn instruments(
    track: usize,
    t: &session::Track,
    rate: session::Rate,
) -> impl Iterator<Item = (Seat, session::control::Output)> {
    let own = t.lane.midi.output.clone();
    let own = own.map(|o| ((session::rig::Way::default(), 0), o));
    let spots = audio::io::bay::on_track(track, &t.lane, rate).into_iter();
    let devices = spots.filter_map(|s| Some(((s.way, s.module as u32 + 1), s.notes?)));
    own.into_iter().chain(devices)
}
impl Control {
    /// How often a port was opened so far.
    pub(super) fn opening(&self, port: &str) -> u64 {
        self.opened.get(port).copied().unwrap_or(0)
    }
}
impl Studio {
    // ------------------------------------------------------------ settings

    /// Read what is remembered about ports, controllers and profiles, and
    /// begin to look for ports. Only the program itself calls this, so tests
    /// never touch a real settings folder or device.
    pub fn load_control(&mut self, folder: Option<PathBuf>) {
        self.control.folder = folder;
        self.control_profiles();
        if let Some(path) = self.control_file() {
            match control_read(&path) {
                Ok(Some(mut s)) => {
                    for name in s.ports.values_mut().filter_map(|s| s.profile.as_mut()) {
                        *name = profile::today(name).into();
                    }
                    self.control.ports.setups = s.ports;
                    self.control.global = s.mappings;
                }
                Ok(None) => {}
                Err(e) => {
                    // Kept as it is until something new is stored.
                    let _ = std::fs::copy(&path, path.with_extension("json.old"));
                    self.status = format!("MIDI settings could not be read   •   {e:#}");
                }
            }
        }
        self.kinds_load();
        self.stations_load();
        self.control.ports.watch();
    }
    fn control_file(&self) -> Option<PathBuf> {
        let folder = self.control.folder.as_ref()?;
        Some(folder.join("midi.json"))
    }
    /// Keep the settings of ports and the mappings that work everywhere.
    pub(super) fn control_store(&mut self) {
        let Some(path) = self.control_file() else {
            return;
        };
        let data = ports::Settings {
            ports: self.control.ports.setups.clone(),
            mappings: self.control.global.clone(),
        };
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::atomic_file(&path, true, |file| {
                Ok(serde_json::to_writer_pretty(file, &data)?)
            })
        };
        if let Err(e) = write() {
            self.status = format!("MIDI settings could not be saved   •   {e:#}");
        }
    }
    fn profile_folder(&self) -> Option<PathBuf> {
        Some(self.control.folder.as_ref()?.join("controllers"))
    }
    /// Read the profiles again.
    pub(super) fn control_profiles(&mut self) {
        let folder = self.profile_folder();
        if let Some(f) = &folder {
            // Something to start from, once.
            let example = f.join("example.txt");
            if !f.exists() && std::fs::create_dir_all(f).is_ok() {
                let _ = std::fs::write(example, profile::EXAMPLE);
            }
        }
        let (profiles, trouble) = profile::load(folder.as_deref());
        (self.control.profiles, self.control.trouble) = (profiles, trouble);
        // Surfaces start over with what is in the files now.
        self.control.units.iter_mut().for_each(surface::Unit::leave);
        self.control.units.clear();
    }
    pub(super) fn profile_of(&self, port: &str) -> Option<Arc<Profile>> {
        let setup = self.control.ports.setups.get(port)?;
        let name = setup.profile.as_ref()?;
        let mut all = self.control.profiles.iter();
        all.find(|p| p.name == *name).cloned()
    }

    // --------------------------------------------------------- connections

    /// Bring ports, clock, instruments and surfaces in line with their
    /// settings and with what is plugged in.
    pub(super) fn control_connect(&mut self) -> Result<()> {
        self.stations_ports();
        let changes = self.control.ports.sync();
        for change in changes {
            match change {
                Change::Joined { id, name } => {
                    self.control.units.retain(|u| u.port != id);
                    *self.control.opened.entry(id).or_default() += 1;
                    self.status = format!("{name} is connected");
                }
                Change::Left { name, notes } => {
                    if notes {
                        self.control.lost = Some(name.clone());
                    }
                    self.status =
                        format!("{name} disconnected   •   It goes on when it is plugged in again");
                }
                Change::Refused(e) => self.status = e,
            }
        }
        self.clock_connect()?;
        let leads = !self.control.ports.with_role(|r| r.clock_in).is_empty();
        if leads && !self.following() && !self.sync.enabled() {
            // As it was when the program was last used.
            self.follow_begin();
        }
        self.instruments_connect();
        self.stations_connect();
        self.surfaces_connect();
        Ok(())
    }
    fn clock_connect(&mut self) -> Result<()> {
        let ports = &self.control.ports;
        let want = ports.with_role(|r| r.clock_out);
        let want: Vec<String> = want
            .into_iter()
            .filter(|p| ports.out(p).is_some())
            .map(|p| {
                let n = self.control.opened.get(&p).copied().unwrap_or(0);
                format!("{p}#{n}")
            })
            .collect();
        if want == self.control.clocked {
            return Ok(());
        }
        let outs: Vec<ports::Out> = want
            .iter()
            .filter_map(|p| ports.out(p.rsplit_once('#')?.0))
            .collect();
        self.control.clocked = want;
        self.sync.disconnect();
        self.clocks_make_way();
        if !outs.is_empty() {
            let port = |o| Box::new(o) as Box<dyn std::io::Write + Send>;
            let ports = outs.into_iter().map(port).zip(self.sync_ways()).collect();
            self.sync.open_all(ports, self.sync.prefs.tape())?;
            if let Some(p) = &self.play {
                self.sync.play(p.clock());
            }
        }
        Ok(())
    }
    /// Tell the thread that plays instruments which tracks go where.
    pub(super) fn instruments_connect(&mut self) {
        // A project may name a port that was never used on this computer.
        let ports = &self.control.ports;
        let fresh =
            |id: &String| !ports.setups.contains_key(id) && ports.known.iter().any(|p| p.id == *id);
        let rate = self.now.session.chosen;
        let named = self.now.session.tracks.iter();
        let named = named.enumerate().flat_map(|(i, t)| instruments(i, t, rate));
        let own = self.senders().into_iter().filter_map(|s| s.port);
        let named: Vec<_> = named.map(|(_, o)| o.port).chain(own).collect();
        if let Some(id) = named.into_iter().find(fresh) {
            self.instrument_port(&id);
        }
        let control = &self.control;
        let mut want = vec![];
        let mut routes = vec![];
        let tracks = self.now.session.tracks.iter().enumerate();
        for (i, (seat, o)) in tracks.flat_map(|(i, t)| instruments(i, t, rate).map(move |o| (i, o))) {
            let setup = control.ports.setups.get(&o.port);
            let latency = setup.map_or(0., |s| s.latency);
            let Some(out) = control.ports.out(&o.port) else {
                continue;
            };
            let serial = control.opened.get(&o.port).copied().unwrap_or(0);
            want.push(((i, seat), o.clone(), serial, latency.to_bits()));
            routes.push(external::Route {
                track: i,
                way: seat.0,
                device: seat.1,
                output: o,
                serial,
                out,
                latency,
            });
        }
        let (posted, posts) = self.posts();
        if want == control.routed && posted == control.posted {
            return;
        }
        let fresh = !self.control.external.running();
        let gains = self.clocks_gain(&posted);
        (self.control.routed, self.control.posted) = (want, posted);
        self.control.external.routes(routes, posts);
        if let Some(p) = self.play.as_ref().filter(|_| fresh) {
            self.control.external.play(p.clock());
        }
        if gains {
            self.clocks_begin();
        }
    }
    /// The port that a track sends to has to be open for that.
    pub(super) fn instrument_port(&mut self, id: &str) {
        let setup = self.control.ports.setup_mut(id);
        if !setup.roles.instrument {
            setup.roles.instrument = true;
            self.control_store();
        }
    }
    pub(super) fn control_play(&mut self) {
        if let Some(p) = &self.play {
            p.click(self.control.click);
            self.listening_play(p);
            self.control.external.play(p.clock());
        }
    }
    /// Hear the beats, or not.
    pub fn toggle_click(&mut self) -> Result<()> {
        self.control.click ^= true;
        if let Some(p) = &self.play {
            p.click(self.control.click);
        }
        self.status = if self.control.click {
            "Metronome on   •   It is heard here and stays out of exports"
        } else {
            "Metronome off"
        }
        .into();
        Ok(())
    }
    /// Let every key go, everywhere.
    pub fn panic(&mut self) -> Result<()> {
        self.control.external.panic();
        self.midi_hush();
        self.piano_quiet();
        self.status = "All notes off".into();
        Ok(())
    }

    // ------------------------------------------------------------ messages

    /// Everything that has come in, and what is left of it for the notes: the
    /// moment, the message on a channel of its own port, and the port.
    /// What has come to be played: when, from where, and whether tracks play it
    /// already.
    pub(super) fn control_messages(&mut self) -> Vec<(Instant, LiveMidi, usize, bool)> {
        if let Err(e) = self.control_connect() {
            self.status = format!("{e:#}");
        }
        let heard = self.control.ports.drain();
        if !heard.is_empty() {
            self.stirs();
        }
        let own = |(at, m)| (at, m, piano::SLOT, false);
        let mut notes = vec![];
        self.stations_system();
        for h in heard {
            let (roles, id) = {
                let p = &self.control.ports;
                (p.role(h.slot), p.id_of(h.slot).to_string())
            };
            let scripted = self.control.stations.hears(&id);
            let mine = roles.surface || roles.notes || scripted;
            let learning = self.control.learn.is_some() && mine;
            if !learning {
                self.sway_midi(h.message, &id, h.at.elapsed());
            }
            // A knob that its script gives away is learned as what it is there.
            let free = learning && scripted && self.station_frees(&h, &id);
            let used =
                (roles.surface || learning) && !free && self.control_message(&h, &id);
            // A mapping goes before a script, and a script before the notes.
            let used = used || (scripted && self.station_message(&h, &id));
            let played = self.stations_notes().into_iter();
            notes.extend(played.map(own));
            if used || !(roles.notes || self.control.stations.plays(&id)) {
                continue;
            }
            self.control
                .ports
                .notes(&h, |m| notes.push((h.at, m, h.slot, h.struck)));
        }
        self.guests_hear();
        if self.control.lost.is_some() {
            // Keys of a port that has gone would sound for ever.
            self.midi_hush();
        }
        self.remote_stay();
        self.remote_listen();
        let far = self.net_tick();
        self.stations_tick();
        self.control.notice.pass(Instant::now());
        self.surfaces_show();
        let played = self.stations_notes().into_iter().chain(far);
        notes.extend(played.map(own));
        let keys = self.playing.drain();
        notes.extend(keys.map(|(at, m, slot)| (at, m, slot, false)));
        notes
    }
    /// Exclusive messages of the ports that play notes. Those of surfaces are
    /// answered where these are looked after.
    fn guests_hear(&mut self) {
        let p = &self.control.ports;
        let answers = |id: &str| {
            let mut all = self.control.units.iter();
            all.any(|u| u.port == id && u.answers())
        };
        let slots = p.slots();
        let slots = slots.filter(|slot| p.role(*slot).notes && !answers(p.id_of(*slot)));
        let all: Vec<_> = slots.flat_map(|slot| p.system(slot)).collect();
        if !all.is_empty() {
            self.guest_played(all);
        }
    }
    /// Give a message to whatever wants it. True if something did.
    fn control_message(&mut self, h: &Heard, id: &str) -> bool {
        let mut moves: Vec<Move> = vec![];
        let assembler = self.control.assemblers.entry(id.into()).or_default();
        assembler.feed(h.message, |m| moves.push(m));
        if self.control_learn(h, id, &moves) {
            return true;
        }
        let ago = h.at.elapsed();
        let mut used = false;
        for m in &moves {
            for spot in self.control_spots(id, m) {
                used = true;
                self.control_mapped(spot, m, ago);
            }
        }
        used || self.surface_message(h, id, &moves, ago)
    }
    /// Mappings that a message belongs to. The project's come before those
    /// that work everywhere, and those before the profile's.
    fn control_spots(&self, port: &str, m: &Move) -> Vec<Spot> {
        let profile = self.profile_of(port);
        let scopes = [
            (Scope::Project, "", &self.now.session.mappings[..]),
            (Scope::Global, "", &self.control.global[..]),
            (
                Scope::Profile,
                profile.as_ref().map_or("", |p| p.name.as_str()),
                profile.as_ref().map_or(&[][..], |p| &p.mappings[..]),
            ),
        ];
        for (scope, name, all) in scopes {
            let mine = |x: &Mapping| {
                x.from.signal == m.signal
                    && x.from.channel.is_none_or(|c| c == m.channel)
                    && (x.from.port.is_empty() || x.from.port == port)
            };
            let found: Vec<_> = (0..all.len())
                .filter(|&i| mine(&all[i]))
                .map(|at| Spot {
                    scope,
                    profile: name.into(),
                    at,
                })
                .collect();
            if !found.is_empty() {
                return found;
            }
        }
        vec![]
    }
    pub(super) fn mapping(&self, spot: &Spot) -> Option<&Mapping> {
        match spot.scope {
            Scope::Project => self.now.session.mappings.get(spot.at),
            Scope::Global => self.control.global.get(spot.at),
            Scope::Profile => {
                let mut all = self.control.profiles.iter();
                let p = all.find(|p| p.name == spot.profile)?;
                p.mappings.get(spot.at)
            }
        }
    }
    /// A mapped control has moved.
    fn control_mapped(&mut self, spot: Spot, m: &Move, ago: Duration) {
        let Some(mapping) = self.mapping(&spot).cloned() else {
            return;
        };
        // The mouse owns the session until its drag ends.
        if self.drag.is_some() {
            return;
        }
        if let Goal::Command(id) = &mapping.to {
            let pressed = matches!(m.value, Value::At(x, _) if x > 0.);
            if !pressed {
                if let Some((i, j)) = self.control.held.remove(&spot) {
                    if let Err(e) = self.slot_press(i, j, false) {
                        self.status = format!("{e:#}");
                    }
                }
            }
            let grip = self.control.grips.entry(spot.clone()).or_default();
            // A button gives one, a knob gives one whenever it passes half.
            let on = grip.turn(&mapping, m.value, 0., 1);
            if pressed && on.is_some_and(|x| x >= 0.5) {
                match self.button_holds(id) {
                    Some(at) => drop(self.control.held.insert(spot, at)),
                    None => self.control_command(id),
                }
            }
            return;
        }
        let Some((goal, now, steps)) = self.control_goal(&mapping.to) else {
            self.status = format!("{} is not here now", self.goal_name(&mapping));
            return;
        };
        let grip = self.control.grips.entry(spot).or_default();
        if let Some(v) = grip.turn(&mapping, m.value, now, steps) {
            self.control_set(goal, v, ago);
        }
    }
    /// What a goal means now, with its value and number of steps.
    fn control_goal(&self, goal: &Goal) -> Option<(Aim, f32, u32)> {
        let track = |i: usize, p: &Param| self.aim(Owner::Track(i), p.clone());
        match goal {
            Goal::Selected(p) => track(self.now.track, p),
            Goal::Track(id, p) => {
                let mut all = self.now.session.tracks.iter();
                track(all.position(|t| t.lane.routing.id == *id)?, p)
            }
            Goal::Bus(id, p) => self.aim(Owner::Bus(*id), p.clone()),
            Goal::Master => Some((Aim::Master, self.now.session.master / 1.5, 0)),
            Goal::Remote(i) => {
                let r = self.remote(*i as usize)?;
                Some((Aim::Param(r.owner, r.param), r.value, r.steps))
            }
            Goal::Command(_) => None,
        }
    }
    fn aim(&self, owner: Owner, param: Param) -> Option<(Aim, f32, u32)> {
        let steps = auto::info(&self.now.session, owner, &param)?.scale.steps();
        let now = self.param_now(owner, &param)?;
        Some((Aim::Param(owner, param), now, steps))
    }
    /// Where a parameter is, whatever moves it: a setting that waits to be
    /// rendered, its curve while that plays, or the control itself.
    pub(super) fn param_now(&self, owner: Owner, param: &Param) -> Option<f32> {
        if let Some(m) = self.now.session.successor(owner, param) {
            return Some(m.back(self.param_now(owner, &m.to)?));
        }
        if let Some(v) = self.midi.pending(owner, param) {
            return Some(v);
        }
        if let Some(v) = self.hand_on(owner, param) {
            return Some(v);
        }
        if *param == Param::Tempo {
            return self.tempo_now();
        }
        // An automation clip of the launcher comes before the lane.
        if let Some(v) = self.live.covered(owner, param) {
            return Some(v);
        }
        let s = &self.now.session;
        let curve = auto::points(s, owner, param).filter(|p| !p.is_empty());
        let curve = curve.filter(|_| s.reads(owner, param));
        let curve = curve.filter(|_| self.play.is_some() && !param.envelope());
        match curve {
            Some(p) => auto::value(&p, self.cursor),
            None => auto::read(s, owner, param),
        }
    }
    fn control_set(&mut self, aim: Aim, v: f32, ago: Duration) {
        let done = match aim {
            Aim::Master => self.midi_master(v * 1.5),
            // Nothing writes this curve during playback.
            Aim::Param(owner, param) if self.strand_writes(owner) && param != Param::Tempo => {
                self.controller(owner, param, v, ago);
                Ok(())
            }
            Aim::Param(owner, param) => self.param_moved(owner, param, v),
        };
        if let Err(e) = done {
            self.status = format!("{e:#}");
        }
    }
    /// Run a registered action, or say why it cannot run.
    pub(super) fn control_command(&mut self, id: &str) {
        let done = match commands::registry().find(id) {
            None => Err(anyhow::anyhow!("This build has no action called {id}")),
            Some(i) => self.perform(i),
        };
        if let Err(e) = done {
            self.status = format!("{e:#}");
        }
    }

    // ------------------------------------------------------------ learning

    /// Bind the next control that moves to this.
    pub(super) fn control_learn_goal(&mut self, goal: Goal, label: String) -> Result<()> {
        ensure!(
            self.control.ports.active() || self.control.stations.busy(),
            "Choose a MIDI input on F4 or the MIDI ports page first"
        );
        self.status = format!("Move a controller for {label}");
        self.control.learn = Some(Learn {
            goal,
            label,
            high: 1.,
        });
        self.control.fresh = None;
        Ok(())
    }
    /// The same for the targets of the F4 page, whose fader ends at unity.
    pub(super) fn control_learn_target(&mut self, goal: Goal, label: &str, high: f32) {
        self.control.learn = Some(Learn {
            goal,
            label: label.into(),
            high,
        });
    }
    pub(super) fn control_cancel_learn(&mut self) {
        self.control.learn = None;
        self.midi.learning_done();
    }
    pub(super) fn control_learning(&self) -> Option<&str> {
        self.control.learn.as_ref().map(|l| l.label.as_str())
    }
    /// Watch a control that is being learned, or has just been.
    fn control_learn(&mut self, h: &Heard, id: &str, moves: &[Move]) -> bool {
        if let Some(mut fresh) = self.control.fresh.take() {
            if fresh.port == h.slot && !fresh.probe.over(h.at) {
                for m in moves {
                    if let Some((m, reading)) = fresh.probe.watch(*m, h.at) {
                        let source = |x: &mut Mapping| {
                            (x.from.signal, x.reading) = (m.signal, reading);
                        };
                        let known = self.mapping(&fresh.spot);
                        let news = known
                            .is_some_and(|x| (x.from.signal, x.reading) != (m.signal, reading));
                        if news {
                            self.mapping_change(&fresh.spot, source);
                            self.control.grips.remove(&fresh.spot);
                        }
                    }
                }
                self.control.fresh = Some(fresh);
            }
        }
        if self.control.learn.is_none() {
            return false;
        }
        let mut probe = Probe::default();
        let mut found = None;
        for m in moves {
            found = found.or(probe.watch(*m, h.at));
        }
        let Some((m, reading)) = found else {
            return false;
        };
        let Some(learn) = self.control.learn.take() else {
            return false;
        };
        self.midi.learning_done();
        let mut mapping = Mapping::new(
            Source {
                port: id.into(),
                channel: Some(m.channel),
                signal: m.signal,
            },
            learn.goal,
        );
        mapping.reading = reading;
        mapping.high = learn.high;
        if mapping.to == Goal::Bus(0, Param::Tempo) {
            (mapping.low, mapping.high) = pace::LEARNED.map(auto::song::norm).into();
        }
        mapping.label = learn.label.chars().take(200).collect();
        // The port has to listen to its controls from now on.
        let roles = &mut self.control.ports.setup_mut(id).roles;
        if !roles.surface {
            roles.surface = true;
            self.control_store();
        }
        let name = self.port_name(id);
        self.status = format!(
            "{} on {name} now moves {}   •   {}",
            m.signal.name(),
            mapping.label,
            mapping.takeover.name()
        );
        match self.mapping_add(mapping) {
            Ok(spot) => {
                self.control.fresh = Some(Fresh {
                    probe,
                    port: h.slot,
                    spot,
                })
            }
            Err(e) => self.status = format!("{e:#}"),
        }
        true
    }
    pub(super) fn port_name(&self, id: &str) -> String {
        let all = self.control.ports.all();
        let found = all.into_iter().find(|p| p.0 == id);
        found.map_or_else(|| id.into(), |p| p.1)
    }
    /// Keep a new mapping. One for the same control or the same goal in the
    /// same place makes way.
    pub(super) fn mapping_add(&mut self, m: Mapping) -> Result<Spot> {
        let scope = self.control.scope;
        let profile = match scope {
            Scope::Profile => {
                let p = self.profile_of(&m.from.port);
                p.context("Choose a profile for this port first")?
                    .name
                    .clone()
            }
            _ => String::new(),
        };
        let place = |all: &mut Vec<Mapping>| {
            all.retain(|x| x.from != m.from && x.to != m.to);
            all.push(m.clone());
            all.len() - 1
        };
        let at = match scope {
            Scope::Project => {
                ensure!(
                    self.now.session.mappings.len() < session::control::MAX_MAPPINGS,
                    "This project has too many mappings"
                );
                let base = self.now.clone();
                let at = place(&mut self.now.session.mappings);
                self.commit(base);
                at
            }
            Scope::Global => {
                let at = place(&mut self.control.global);
                self.control_store();
                at
            }
            Scope::Profile => {
                let mut at = 0;
                self.profile_change(&profile, |all| at = place(all))?;
                at
            }
        };
        self.control.grips.clear();
        Ok(Spot { scope, profile, at })
    }
    /// Change one mapping where it is kept.
    pub(super) fn mapping_change(&mut self, spot: &Spot, edit: impl FnOnce(&mut Mapping)) {
        match spot.scope {
            Scope::Project => {
                let base = self.now.clone();
                if let Some(m) = self.now.session.mappings.get_mut(spot.at) {
                    edit(m);
                    if self.now.session.mappings != base.session.mappings {
                        self.commit(base);
                    }
                }
            }
            Scope::Global => {
                if let Some(m) = self.control.global.get_mut(spot.at) {
                    edit(m);
                    self.control_store();
                }
            }
            Scope::Profile => {
                let done = self.profile_change(&spot.profile.clone(), |all| {
                    if let Some(m) = all.get_mut(spot.at) {
                        edit(m);
                    }
                });
                if let Err(e) = done {
                    self.status = format!("{e:#}");
                }
            }
        }
        self.control.grips.remove(spot);
    }
    pub(super) fn mapping_remove(&mut self, spot: &Spot) -> Result<()> {
        match spot.scope {
            Scope::Project => {
                ensure!(spot.at < self.now.session.mappings.len(), "It is gone");
                let base = self.now.clone();
                self.now.session.mappings.remove(spot.at);
                self.commit(base);
            }
            Scope::Global => {
                ensure!(spot.at < self.control.global.len(), "It is gone");
                self.control.global.remove(spot.at);
                self.control_store();
            }
            Scope::Profile => self.profile_change(&spot.profile, |all| {
                if spot.at < all.len() {
                    all.remove(spot.at);
                }
            })?,
        }
        self.control.grips.clear();
        self.control.fresh = None;
        Ok(())
    }
    /// Change the mappings of a profile, here and in the file beside it.
    fn profile_change(&mut self, name: &str, edit: impl FnOnce(&mut Vec<Mapping>)) -> Result<()> {
        let folder = self.profile_folder();
        let mut all = self.control.profiles.iter_mut();
        let p = all.find(|p| p.name == name);
        let p = Arc::make_mut(p.context("This profile is gone")?);
        edit(&mut p.mappings);
        if let Some(folder) = folder {
            profile::store(&folder, name, &p.mappings)?;
        }
        // Surfaces hold a copy.
        let fresh = Arc::new(p.clone());
        for u in &mut self.control.units {
            if u.profile.name == name {
                u.profile = fresh.clone();
            }
        }
        Ok(())
    }
    /// What a mapping moves, as it is called now or was last.
    pub(super) fn goal_name(&self, m: &Mapping) -> String {
        let of = |owner: Owner, p: &Param, whose: String| {
            let info = auto::info(&self.now.session, owner, p);
            info.map(|i| format!("{whose}{}", i.label()))
        };
        let name = match &m.to {
            Goal::Selected(p) => of(Owner::Track(self.now.track), p, String::new()),
            Goal::Track(id, p) => {
                let mut all = self.now.session.tracks.iter().enumerate();
                let found = all.find(|(_, t)| t.lane.routing.id == *id);
                found.and_then(|(i, t)| of(Owner::Track(i), p, format!("{}: ", t.lane.name)))
            }
            Goal::Bus(0, p) => of(Owner::PROJECT, p, String::new()),
            Goal::Bus(id, p) => {
                let name = self.now.session.routing.bus(*id).map(|b| b.name.clone());
                name.and_then(|n| of(Owner::Bus(*id), p, format!("{n}: ")))
            }
            Goal::Master => Some("Master volume".into()),
            Goal::Remote(i) => Some(format!("Remote control {}", i + 1)),
            Goal::Command(id) => {
                let found = commands::registry().find(id);
                found.map(|i| commands::registry().list[i].name.to_string())
            }
        };
        match name {
            Some(n) => n,
            None if m.label.is_empty() => "Unknown".into(),
            None => m.label.clone(),
        }
    }
    /// The controls that move a parameter, in words.
    pub(super) fn mapped_text(&self, owner: Owner, param: &Param) -> Option<String> {
        let id = match owner {
            Owner::Track(i) => self.now.session.tracks.get(i)?.lane.routing.id,
            _ => 0,
        };
        let mine = |m: &&Mapping| match (&m.to, owner) {
            (Goal::Selected(p), Owner::Track(_)) => p == param,
            (Goal::Track(t, p), Owner::Track(_)) => id > 0 && *t == id && p == param,
            (Goal::Bus(b, p), Owner::Bus(id)) => *b == id && p == param,
            _ => false,
        };
        let profiles = self.control.profiles.iter().flat_map(|p| &p.mappings);
        let all = self.now.session.mappings.iter();
        let mut all = all.chain(&self.control.global).chain(profiles);
        all.find(mine).map(|m| m.from.signal.name())
    }
    /// Every parameter of this owner that a control moves now.
    pub(super) fn controlled(&self, owner: Owner) -> Vec<Param> {
        let id = match owner {
            Owner::Track(i) => self.now.session.tracks.get(i).map(|t| t.lane.routing.id),
            _ => None,
        };
        let on = owner == Owner::Track(self.now.track);
        let mine = |m: &Mapping| match (&m.to, owner) {
            (Goal::Selected(p), _) if on => Some(p.clone()),
            (Goal::Track(t, p), _) if *t > 0 && Some(*t) == id => Some(p.clone()),
            (Goal::Bus(b, p), Owner::Bus(id)) if *b == id => Some(p.clone()),
            _ => None,
        };
        let profiles = self.control.profiles.iter().flat_map(|p| &p.mappings);
        let all = self.now.session.mappings.iter();
        let mut out: Vec<Param> = vec![];
        for p in all
            .chain(&self.control.global)
            .chain(profiles)
            .filter_map(mine)
        {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }
    /// Bind a controller to a parameter of the selected track.
    #[cfg(test)]
    pub(super) fn midi_map_for_test(&mut self, cc: u8, param: &Param) {
        let from = session::control::Source {
            port: String::new(),
            channel: None,
            signal: session::control::Signal::Cc(cc),
        };
        let m = Mapping::new(from, Goal::Selected(param.clone()));
        self.now.session.mappings.push(m);
    }
    /// Forget every control that moves a parameter.
    pub(super) fn unmap(&mut self, owner: Owner, param: &Param) {
        let id = match owner {
            Owner::Track(i) => self
                .now
                .session
                .tracks
                .get(i)
                .map_or(0, |t| t.lane.routing.id),
            _ => 0,
        };
        let param = param.clone();
        let keep = |m: &Mapping| match (&m.to, owner) {
            (Goal::Selected(p), Owner::Track(_)) => *p != param,
            (Goal::Track(t, p), Owner::Track(_)) => *t != id || *p != param,
            (Goal::Bus(b, p), Owner::Bus(id)) => *b != id || *p != param,
            _ => true,
        };
        if !self.now.session.mappings.iter().all(keep) {
            let base = self.now.clone();
            self.now.session.mappings.retain(keep);
            self.commit(base);
        }
        if !self.control.global.iter().all(keep) {
            self.control.global.retain(keep);
            self.control_store();
        }
        self.control.grips.clear();
    }
}
/// What a control sets.
#[derive(Clone, Debug, PartialEq)]
enum Aim {
    Param(Owner, Param),
    Master,
}

fn control_read(path: &Path) -> Result<Option<ports::Settings>> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(data.len() < 4 << 20, "The file is too large");
    let settings: ports::Settings = serde_json::from_slice(&data)?;
    ensure!(Ports::setups_valid(&settings), "Values are out of range");
    Ok(Some(settings))
}
