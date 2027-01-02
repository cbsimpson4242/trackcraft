// SPDX-License-Identifier: GPL-3.0-or-later
//! The audio device of the program, and the page about it: which system and
//! device, how its channels are put together, where the mix is heard, how long
//! a round trip takes, and what a project asks for that is not there. The
//! settings are kept with the program's own, never in a project.
use super::*;
use crate::{
    audio::{
        io::{
            bay::{self, Print, Spot},
            claims::{self, Who},
            loopback::{Found, Probe},
            ports::Mark,
            shelf::{Real, Shelf},
            Book, Jack, Kind, Lost, Monitor, News, Place, Port, Report, Rig, Section, Side,
        },
        routing::Output,
        sound::{outboard, Unit},
        AudioConfig,
    },
    bridge::Tool,
    session::{preset::content::Content, rig::Way, takes::Input},
};
use std::sync::Arc;

#[path = "volts/used.rs"]
mod used;
#[path = "wires/check.rs"]
mod check;
#[path = "wires/set.rs"]
mod set;
#[path = "wires/welcome.rs"]
pub(super) mod welcome;

/// Rows of the card about the chosen port.
const PORT_ROWS: usize = 7;
/// Rows with ports, in cards of six.
const LIST: usize = 18;
const BUFFERS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const CHANNELS: [u16; 13] = [0, 1, 2, 4, 6, 8, 10, 12, 16, 24, 32, 48, 64];
/// A server that was told to roll or stop does so within this time.
const OBEYS: std::time::Duration = std::time::Duration::from_secs(2);
/// How often to look for a device that is gone.
const SEEK: std::time::Duration = std::time::Duration::from_secs(2);

/// What the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Face {
    #[default]
    Device,
    Set,
    Monitors,
    Connectors,
    Hardware,
    Used,
    Missing,
    Check,
}
impl Face {
    pub const ALL: [Face; 8] = [
        Face::Device,
        Face::Set,
        Face::Monitors,
        Face::Connectors,
        Face::Hardware,
        Face::Used,
        Face::Missing,
        Face::Check,
    ];
    fn name(self) -> &'static str {
        match self {
            Face::Device => "Device",
            Face::Set => "Several devices",
            Face::Monitors => "Monitors",
            Face::Connectors => "Connectors",
            Face::Hardware => "Hardware",
            Face::Used => "In use",
            Face::Missing => "Missing routes",
            Face::Check => "System check",
        }
    }
}
/// What is kept in the file.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Kept {
    io: Option<AudioConfig>,
    #[serde(flatten)]
    book: Book,
    /// Whether the test tone was heard the last time.
    #[serde(skip_serializing_if = "Option::is_none")]
    heard: Option<welcome::Heard>,
}
/// What follows a pass in real time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Then {
    Export(mastering::Work),
    Bounce,
}
/// The song plays once from start to end, and what hardware gives back is kept.
struct Pass {
    print: Arc<Print>,
    of: (u64, u64),
    tail: u32,
    then: Then,
}
/// What such a pass has kept, for one state of one project.
struct Printed {
    print: Arc<Print>,
    of: (u64, u64),
    tail: u32,
}
/// Something that a project wants and the device does not have.
#[derive(Clone, Debug, PartialEq)]
struct Gone {
    name: String,
    wants: String,
    from: Route,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    Track(usize),
    Bus(u16),
    Input(usize),
    /// The send or the return of a hardware device.
    Gear(Who),
}
use audio::automation as auto;

pub(super) struct Wires {
    rig: Rig,
    pub(super) book: Book,
    path: Option<PathBuf>,
    /// The sound cards to choose from.
    pub(super) shelf: Arc<dyn Shelf>,
    /// The chosen one of a set.
    card: usize,
    /// The last look at what the devices are.
    learnt: Option<Instant>,
    /// What the system has for sound.
    check: check::Checked,
    /// As in the file, to see changes.
    saved: Kept,
    /// The page is on show in place of the Session page.
    pub open: bool,
    face: Face,
    /// Connectors: the inputs are on show, the chosen port and the list's page.
    input: bool,
    at: usize,
    leaf: usize,
    /// Channels of the input and the output, as last seen, and for which
    /// device. Nothing in it if the device did not say.
    counts: [Option<(AudioConfig, Option<usize>)>; 2],
    /// The device was opened for the page.
    pub(super) tried: Option<AudioConfig>,
    /// The rate of the project that everything here was last asked for.
    pub(super) near: session::Rate,
    /// What converts its audio, and for which state of the project.
    pub(super) warm: Option<((u64, session::Rate), Option<audio::warm::Warm>)>,
    report: Report,
    /// Levels of the inputs, falling slowly.
    heard: Vec<f32>,
    /// Ports of the measurement, and how it went.
    test: (Jack, Jack),
    probe: Option<Probe>,
    found: Option<Result<Found, String>>,
    /// Which of the hardware devices the page is about.
    spot: usize,
    pass: Option<Pass>,
    print: Option<Printed>,
    /// Playback at the last look, and the transport of the server.
    played: bool,
    rolled: Option<bool>,
    told: Option<(bool, Instant)>,
    pub tuner: volts::Tuner,
    /// What was passed over in the choice of a connector, to be told behind it.
    note: Option<String>,
    /// The project that was looked through for missing routes.
    seen: Option<u64>,
    /// Why the device went away in the middle of a recording, to be told when
    /// the takes are kept.
    broke: Option<String>,
    /// What was on show at the last look, as a number, and whether that is
    /// something else by now. The window is only drawn again when it has to be.
    shown: u64,
    stirred: bool,
    /// The first steps and the test tone.
    pub(super) way: welcome::Welcome,
}
impl Default for Wires {
    fn default() -> Self {
        Self {
            rig: Rig::new(Kind::Direct.make(), AudioConfig::default()),
            book: Book::default(),
            path: None,
            shelf: Arc::new(Real),
            card: 0,
            learnt: None,
            check: Default::default(),
            saved: Kept::default(),
            open: false,
            face: Face::Device,
            input: true,
            at: 0,
            leaf: 0,
            counts: [None, None],
            tried: None,
            near: Default::default(),
            warm: None,
            report: Report::default(),
            heard: vec![],
            test: (Jack::Pair(0), Jack::Mono(0)),
            probe: None,
            found: None,
            spot: 0,
            pass: None,
            print: None,
            played: false,
            rolled: None,
            told: None,
            tuner: Default::default(),
            note: None,
            seen: None,
            broke: None,
            shown: 0,
            stirred: false,
            way: Default::default(),
        }
    }
}
impl Wires {
    /// The part of the page that is on show, and the page of its list. They
    /// belong to the view of a window.
    pub(super) fn seen(&mut self) -> (&mut Face, &mut usize) {
        (&mut self.face, &mut self.leaf)
    }
    /// All of it belongs to the program. Only the page stays with a project.
    pub fn moved_on(&mut self) {
        (self.open, self.played) = (false, false);
        (self.pass, self.probe) = (None, None);
    }
    /// Use this device from now on.
    #[cfg(test)]
    pub fn plug(&mut self, rig: Rig) {
        self.rig = rig;
    }
}

fn on(x: bool) -> &'static str {
    if x {
        "On"
    } else {
        "Off"
    }
}
/// The next of some values, or the first after one that is not among them.
fn turn<T: Clone + PartialEq, R: Into<choices::Row>>(
    all: &[T],
    now: &T,
    d: i32,
    row: impl Fn(&T) -> R,
) -> Result<T> {
    let d = if all.contains(now) { d.signum() } else { 0 };
    choices::turn(all, now, d, row)
}
fn frames(n: i64, rate: u32) -> String {
    let ms = n as f64 * 1000. / rate.max(1) as f64;
    format!("{ms:.1} ms • {n}")
}
fn jack_of(input: Input) -> Option<Jack> {
    match input {
        Input::Mono(n) => Some(Jack::Mono(n)),
        Input::Pair(n) => Some(Jack::Pair(n)),
        _ => None,
    }
}

impl Studio {
    /// Read the settings of the device. Only the program itself calls this, so
    /// tests never touch a real settings folder.
    pub fn load_audio(&mut self, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        self.wires.way.known = path.exists();
        let read = || -> Result<Kept> {
            ensure!(path.metadata()?.len() < 1 << 20, "File too large");
            Ok(serde_json::from_slice(&std::fs::read(&path)?)?)
        };
        match read() {
            Ok(kept) => {
                self.wires.book = kept.book.sane();
                self.wires.way.heard = kept.heard;
                if let Some(io) = kept.io.filter(timeline::usable) {
                    self.panel.io = io;
                    self.panel.output_rate = None;
                }
                self.wires_learn(false);
            }
            Err(_) if !path.exists() => {}
            Err(e) => {
                let _ = std::fs::copy(&path, path.with_extension("json.bak"));
                self.status = format!("{} unreadable: {e:#}", path.display());
            }
        }
        self.wires.path = Some(path);
        self.wires.saved = self.wires_kept();
    }
    fn wires_kept(&self) -> Kept {
        Kept {
            io: Some(self.panel.io.clone()),
            book: self.wires.book.clone(),
            heard: self.wires.way.heard.clone(),
        }
    }
    /// Find out what the devices in use are. One that the system calls otherwise
    /// than when it was chosen is found again.
    fn wires_learn(&mut self, chosen: bool) -> bool {
        self.wires.learnt = Some(Instant::now());
        let shelf = self.wires.shelf.clone();
        self.wires.book.learn(&*shelf, &mut self.panel.io, chosen)
    }
    /// Look for a device that is gone, in case that it is back by another name.
    fn wires_seek(&mut self) {
        let r = &self.wires.report;
        let gone = r.lost.is_some() || r.parts.iter().any(|p| p.lost.is_some());
        let lately = |t: Instant| t.elapsed() < SEEK;
        if gone && !self.wires.learnt.is_some_and(lately) && self.wires_learn(false) {
            self.wires.counts = [None, None];
            self.rig();
        }
    }
    fn wires_store(&mut self) {
        let Some(path) = &self.wires.path else { return };
        let now = self.wires_kept();
        if now == self.wires.saved {
            return;
        }
        let write = || -> Result<()> {
            std::fs::create_dir_all(path.parent().context("Missing settings folder")?)?;
            session::swap_file(path, |f| Ok(serde_json::to_writer_pretty(f, &now)?))
        };
        if let Err(e) = write() {
            self.status = format!("Audio settings not saved: {e:#}");
        }
        self.wires.saved = now;
    }
    /// The settings of the device. How many tracks a recording makes is none.
    pub(super) fn device(&self) -> AudioConfig {
        AudioConfig {
            channels: 0,
            near: self.now.session.chosen,
            ..self.panel.io.clone()
        }
    }
    /// The device that everything plays on and listens to, as it is set now.
    pub(super) fn rig(&self) -> Rig {
        let (w, io) = (&self.wires, self.device());
        w.rig.call(w.book.inputs(&io), w.book.outputs(&io));
        w.rig.wire(w.book.section(&io));
        // Whoever plays is told if it does not go on.
        let _ = w.rig.configure(&io, || io.system.make());
        w.rig.clone()
    }
    pub(super) fn section(&self) -> Section {
        self.wires.book.section(&self.device())
    }
    /// Change something about a port of the device, which has so many channels.
    fn port_edit<T>(
        &mut self,
        input: bool,
        (jack, count): (Jack, usize),
        change: impl FnOnce(&mut Side, Jack, usize) -> T,
    ) -> T {
        let io = self.device();
        let done = self.wires.book.edit(&io, input, (jack, count), change);
        self.rig();
        done
    }
    fn section_keep(&mut self, section: Section) {
        let io = self.device();
        *self.wires.book.section_mut(&io) = section.sane();
    }

    // ------------------------------------------------------------- the ports

    /// How many channels there are, as far as that is known.
    pub(super) fn channels(&self, input: bool) -> Option<usize> {
        #[cfg(test)]
        if let (true, Some(room)) = (input, &self.tape.room) {
            return Some(room.1);
        }
        let known = self.wires.counts[usize::from(!input)].as_ref();
        known.filter(|c| c.0 == self.device())?.1
    }
    /// The same after asking the device, once.
    pub(super) fn ask_channels(&mut self, input: bool) -> Option<usize> {
        let io = self.device();
        let slot = &mut self.wires.counts[usize::from(!input)];
        if slot.as_ref().is_none_or(|c| c.0 != io) {
            let count = audio::io::count(input, &io).ok();
            *slot = Some((io, count));
        }
        self.channels(input)
    }
    /// A preset takes the names that the user gave the ports, and no channels.
    pub(super) fn ports_name(&self, content: &mut Content) {
        let (io, book) = (self.device(), &self.wires.book);
        content.name_ports(&book.inputs(&io), &book.outputs(&io));
    }
    /// The ports of this machine that are called as a preset says.
    pub(super) fn ports_find(&self, mut content: Content) -> Content {
        let (io, book) = (self.device(), &self.wires.book);
        // Nobody connects anything from the network.
        let far = self.browser.take.apart || self.control.net.guard.is_some();
        let (inputs, outputs) = match far {
            true => Default::default(),
            false => (book.inputs(&io), book.outputs(&io)),
        };
        content.find_ports(&inputs, &outputs);
        content.find_tunings(&book.tunings);
        content
    }
    /// Leave out what is only true on this machine. Gives the names of ports.
    pub(super) fn uproot(&self, s: &mut Session) -> Vec<String> {
        let (io, book) = (self.device(), &self.wires.book);
        s.uproot(&book.inputs(&io), &book.outputs(&io))
    }
    /// Connect a piece from a file to what this machine has.
    pub(super) fn replant(&self, s: &mut Session, names: &[String]) -> Vec<String> {
        let (io, book) = (self.device(), &self.wires.book);
        let there = match s.has_plugins() {
            true => session::preset::installed(),
            false => Default::default(),
        };
        let sides = (&book.inputs(&io), &book.outputs(&io));
        s.find_tunings(&book.tunings);
        s.replant(names, sides, (&there.0, &there.1))
    }
    /// The name of a port, or its numbers, and whether it is there.
    pub(super) fn jack_name(&self, input: bool, jack: Jack) -> String {
        let (io, book) = (self.device(), &self.wires.book);
        let side = match input {
            true => book.inputs(&io),
            false => book.outputs(&io),
        };
        let name = side.named(jack).unwrap_or_else(|| {
            let word = if input { "In" } else { "Out" };
            format!("{word} {}", jack.label())
        });
        match self.jack_there(input, jack) {
            true => name,
            false => format!("{name} (missing)"),
        }
    }
    pub(super) fn jack_there(&self, input: bool, jack: Jack) -> bool {
        let one = |n| input && n == 1 && jack == Jack::Pair(0);
        self.channels(input).is_none_or(|n| jack.there(n) || one(n))
    }
    /// Whether a track can record from it on this device.
    pub(super) fn input_there(&self, input: Input) -> bool {
        jack_of(input).is_none_or(|j| self.jack_there(true, j))
    }
    /// Whether the user has marked a port as DC-coupled.
    pub(super) fn port_dc(&self, input: bool, jack: Jack) -> bool {
        let (io, book) = (self.device(), &self.wires.book);
        match input {
            true => book.inputs(&io).dc(jack),
            false => book.outputs(&io).dc(jack),
        }
    }
    fn side(&self, input: bool) -> Side {
        let (io, book) = (self.device(), &self.wires.book);
        match input {
            true => book.inputs(&io),
            false => book.outputs(&io),
        }
    }
    /// All ports, for the page about them.
    fn ports(&self, input: bool) -> Vec<Port> {
        self.side(input).all(self.channels(input).unwrap_or(2))
    }
    /// The ports to choose from, wherever one is chosen: favourites first, and
    /// without those that the user has hidden.
    pub(super) fn port_choice(&self, input: bool) -> Vec<Jack> {
        let all = self.side(input).choice(self.channels(input).unwrap_or(2));
        all.iter().map(|p| p.jack).collect()
    }
    /// The same for whatever takes one channel.
    pub(super) fn port_singles(&self, input: bool) -> Vec<Jack> {
        self.side(input).singles(self.channels(input).unwrap_or(2))
    }
    /// Inputs to record from: favourites, the pairs as they were put together,
    /// then every channel.
    pub(super) fn input_choice(&self, count: usize) -> Vec<Input> {
        let side = self.side(true);
        let ports = side.choice(count);
        let first = ports.iter().filter(|p| p.favourite).map(|p| p.jack);
        let pairs = ports.iter().map(|p| p.jack).filter(|j| j.width() == 2);
        let mut all = vec![];
        for jack in first.chain(pairs).chain(side.singles(count)) {
            let input = match jack {
                Jack::Pair(n) => Input::Pair(n),
                Jack::Mono(n) => Input::Mono(n),
            };
            if !all.contains(&input) {
                all.push(input);
            }
        }
        all
    }
    /// Outputs of the device to choose from, and the one that is chosen.
    pub(super) fn output_ports(&self, now: Output) -> Vec<Output> {
        let mut all: Vec<Output> = vec![];
        if self.channels(false).is_some() {
            // No sound goes where a voltage is.
            let claimed = self.claimed();
            let free = |p: &Jack| {
                let meets = |jack| audio::io::volts::meet(*p, jack);
                !claimed.iter().any(|c| c.volts && meets(c.jack))
            };
            let ports = self.port_choice(false).into_iter();
            all.extend(ports.filter(free).map(Output::Port));
        }
        if matches!(now, Output::Port(_)) && !all.contains(&now) {
            all.push(now);
        }
        all
    }
    /// The next port, among those of the device and none at all.
    fn jack_step(&self, input: bool, now: Option<Jack>, d: i32) -> Result<Option<Jack>> {
        let mut all = vec![None];
        all.extend(self.port_choice(input).into_iter().map(Some));
        if now.is_some() && !all.contains(&now) {
            all.push(now);
        }
        self.jack_turned(input, &all, now, d)
    }
    /// The next of these, or one that is taken from their list.
    pub(super) fn jack_turned(
        &self,
        input: bool,
        all: &[Option<Jack>],
        now: Option<Jack>,
        d: i32,
    ) -> Result<Option<Jack>> {
        let name = |j: &Option<Jack>| j.map_or("None".into(), |j| self.jack_name(input, j));
        turn(all, &now, d, name)
    }
    fn jack_turn(&self, input: bool, now: Jack, d: i32) -> Result<Jack> {
        let mut all: Vec<_> = self.port_choice(input).into_iter().map(Some).collect();
        if !all.contains(&Some(now)) {
            all.push(Some(now));
        }
        Ok(self.jack_turned(input, &all, Some(now), d)?.unwrap_or(now))
    }

    // --------------------------------------------- hardware devices of a sound

    /// A setting of a device in words. Connectors have the names of the user.
    pub(super) fn setting_text(&self, m: &audio::sound::Module, n: usize) -> String {
        let spec = &m.kind.specs()[n];
        match (spec.unit, Jack::of_code(m.params[n])) {
            (Unit::Jack, Some(jack)) => self.jack_name(spec.name == "Return", jack),
            _ => spec.show(m.params[n]),
        }
    }
    /// The next value of a setting that is a connector.
    pub(super) fn setting_step(
        &mut self,
        m: &audio::sound::Module,
        n: usize,
        d: i32,
    ) -> Option<Result<f32>> {
        let spec = m.kind.specs().get(n)?;
        if spec.unit != Unit::Jack {
            return None;
        }
        if Self::is_output(m, n) {
            return Some(self.output_step(m, n, d).map(Jack::code));
        }
        let input = spec.name == "Return";
        self.ask_channels(input);
        let now = Jack::of_code(m.params[n]);
        Some(self.jack_step(input, now, d).map(Jack::code))
    }
    pub(super) fn wires_note(&mut self, note: Option<String>) {
        self.wires.note = note;
    }
    /// Tell what was passed over, once the choice is made.
    pub(super) fn wires_noted(&mut self) {
        if let Some(note) = self.wires.note.take() {
            self.status = note;
        }
    }
    /// The next MIDI port for the notes of a hardware instrument.
    pub(super) fn note_port(&self, now: Option<&str>, d: i32) -> Result<Option<String>> {
        let ports = self.control.ports.all().into_iter().map(|p| Some(p.0));
        let mut all: Vec<Option<String>> = vec![None];
        all.extend(ports);
        let now = now.map(str::to_owned);
        if !all.contains(&now) {
            all.push(now.clone());
        }
        let name = |p: &Option<String>| p.as_ref().map_or("None".into(), |p| self.port_name(p));
        turn(&all, &now, d, name)
    }

    // --------------------------------------------------------- what is missing

    fn gone(&self) -> Vec<Gone> {
        let s = &self.now.session;
        let mut all = vec![];
        let mut look = |input: bool, jack: Option<Jack>, name: &str, from: Route| {
            if let Some(jack) = jack.filter(|j| !self.jack_there(input, *j)) {
                let word = if input { "from" } else { "to" };
                all.push(Gone {
                    name: format!("{name} {word}"),
                    wants: self.jack_name(input, jack).replace(" (missing)", ""),
                    from,
                });
            }
        };
        let port = |o: Output| match o {
            Output::Port(jack) => Some(jack),
            _ => None,
        };
        for (i, t) in s.tracks.iter().enumerate() {
            let l = &t.lane;
            look(false, port(l.routing.output), &l.name, Route::Track(i));
            let input = l.record.input;
            if t.lane.records(session::mixed::Kind::Audio) && input != Input::default() {
                look(true, jack_of(input), &l.name, Route::Input(i));
            }
        }
        for b in &s.routing.buses {
            look(false, port(b.output), &b.name, Route::Bus(b.id));
        }
        for input in [false, true] {
            for c in claims::gear(s, input) {
                let (owner, what) = match (c.who, c.volts) {
                    (Who::Device { owner, .. }, true) => (owner, "volts"),
                    (Who::Device { owner, .. }, _) => (owner, if input { "back" } else { "sent" }),
                    (Who::Modulator { owner, .. }, _) => (owner, "volts"),
                    (Who::Node { owner, .. }, _) => (owner, "patch"),
                    (Who::Key { owner, .. }, _) => (owner, "key input"),
                    _ => continue,
                };
                let name = bay::name(s, owner).unwrap_or_default();
                look(
                    input,
                    Some(c.jack),
                    &format!("{name}, {what}"),
                    Route::Gear(c.who),
                );
            }
        }
        all
    }
    /// Ask the device about its channels if the project has a use for them.
    fn gone_learn(&mut self) {
        let s = &self.now.session;
        let spots = bay::spots(s);
        let outs = !audio::io::desk::ports(s).is_empty()
            || spots.iter().any(|x| x.to.is_some())
            || !audio::io::volts::leads(s).is_empty();
        let other = |t: &session::Track| {
            t.lane.records(session::mixed::Kind::Audio)
                && t.lane.record.input != Input::default()
                && !t.lane.record.input.inside()
        };
        let ins = s.tracks.iter().any(other) || spots.iter().any(|x| x.from.is_some());
        for (input, wanted) in [(false, outs), (true, ins)] {
            if wanted {
                self.ask_channels(input);
            }
        }
    }
    fn gone_note(&self) -> Option<String> {
        let all = self.gone();
        let one = all.first()?;
        let rest = match all.len() {
            1 => String::new(),
            n => format!(" and {} more", n - 1),
        };
        let key = self.key_text("go.audio");
        Some(format!(
            "Not on this device: {} {}{rest}   •   {key} shows what is missing",
            one.name, one.wants
        ))
    }
    /// Give a route up for good, for something that is there.
    fn gone_mend(&mut self, g: &Gone) -> Result<()> {
        self.route_end(g, "Missing route")
    }
    fn route_end(&mut self, g: &Gone, label: &str) -> Result<()> {
        let from = g.from;
        self.arrange_mark(label, move |s| {
            match from {
                Route::Track(i) => s.tracks[i].lane.routing.output = Output::Master,
                Route::Input(i) => s.tracks[i].lane.record.input = Input::default(),
                Route::Bus(id) => {
                    let mut all = s.routing.buses.iter_mut();
                    let b = all.find(|b| b.id == id).context("This bus is gone")?;
                    b.output = Output::Master;
                }
                Route::Gear(Who::Key { owner, way, jack }) => {
                    let sound = sound_mut(s, (owner, way));
                    let sound = sound.context("This chain is gone")?;
                    session::hosted::taps_mut(sound, &mut |t| {
                        t.take_if(|t| t.jack() == Some(jack));
                    });
                }
                Route::Gear(who) => {
                    let at = match who {
                        Who::Device {
                            owner,
                            way,
                            module,
                            param,
                        } => {
                            let m = module_mut(s, (owner, way), module);
                            m.context("This device is gone")?.params.get_mut(param)
                        }
                        Who::Modulator { owner, way, id } => {
                            let all = audio::modulation::all_mut_in(s, owner, way);
                            let m = all.and_then(|all| all.get_mut(id));
                            let at = audio::modulation::volts::INPUT;
                            m.context("This modulator is gone")?.params.get_mut(at)
                        }
                        Who::Node { owner, way, id } => {
                            let track = match owner {
                                auto::Owner::Track(i) => s.tracks.get_mut(i),
                                _ => None,
                            };
                            let lane = track.and_then(|t| t.lane.within_mut(way.path()));
                            let n = lane.and_then(|l| l.modular.node_mut(id));
                            n.context("This module is gone")?.params.get_mut(0)
                        }
                        _ => None,
                    };
                    *at.context("No such setting")? = Jack::code(None);
                }
            }
            Ok(())
        })?;
        self.rebuild()?;
        self.status = format!("{} {} no longer   •   Ctrl+Z to undo", g.name, g.wants);
        Ok(())
    }

    // ------------------------------------------------------------- real time

    /// The hardware of this project was heard in real time, as it is now.
    pub(super) fn printed(&self) -> Result<Option<Arc<Print>>> {
        let names = bay::needs(&self.now.session);
        if names.is_empty() {
            return Ok(None);
        }
        let now = (self.key, self.now.id);
        if let Some(p) = self.wires.print.as_ref().filter(|p| p.of == now) {
            return Ok(Some(p.print.clone()));
        }
        anyhow::bail!(
            "{} {} hardware, which only plays in real time   •   {} plays the song once and exports it",
            names.join(", "),
            if names.len() == 1 { "uses" } else { "use" },
            self.key_text("file.export-live")
        )
    }
    /// The song plays for what hardware gives back.
    pub(super) fn passing(&self) -> bool {
        self.wires.pass.is_some()
    }
    /// Why no pass in real time can begin.
    pub(super) fn unwired(&self) -> Option<&'static str> {
        if self.busy() {
            return Some("Wait for the current file to finish");
        }
        bay::needs(&self.now.session)
            .is_empty()
            .then_some("No track uses hardware, so nothing has to play in real time")
    }
    pub(super) fn export_live(&mut self) -> Result<()> {
        let tail = self.mastering_tail()?;
        self.pass_start(Then::Export(mastering::Work::Master), tail)
    }
    pub(super) fn stems_live(&mut self) -> Result<()> {
        let tail = self.mastering_tail()?;
        self.pass_start(Then::Export(mastering::Work::Stems), tail)
    }
    /// Play the song for a bounce, which goes on once that is over.
    pub(super) fn pass_bounce(&mut self, tail: u32) -> Result<()> {
        self.pass_start(Then::Bounce, tail)
    }
    /// `tail` counts seconds behind the end.
    fn pass_start(&mut self, then: Then, tail: u32) -> Result<()> {
        ensure!(!self.busy(), "Wait for the current file to finish");
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let names = bay::needs(&self.now.session);
        ensure!(
            !names.is_empty(),
            "No track uses hardware, so nothing has to play in real time   •   {} exports",
            self.key_text("file.export")
        );
        let missing = self.gone();
        let cut = |g: &&Gone| matches!(g.from, Route::Gear(..));
        if let Some(g) = missing.iter().find(cut) {
            anyhow::bail!("{} {} is not on this device", g.name, g.wants);
        }
        if self.play.is_some() {
            self.pause()?;
        }
        self.hosted_flush();
        let end = self.now.session.end();
        let mut s = self.now.session.clone();
        s.cycle = None;
        let last = (end + tail as u64 * RATE as u64).min(session::MAX_FRAMES);
        if last > end {
            // Effects outside ring on as well.
            s.tracks[0].lane.clips.push(session::Clip {
                start: last - 1,
                ..session::Clip::blank()
            });
        }
        let print = Arc::new(Print::new(&s, &folder("Skia")?)?);
        let roll = audio::takes::Roll {
            print: Some(print.clone()),
            ..Default::default()
        };
        self.hand_close();
        self.hear_leave();
        let play = Playback::on(&self.rig(), &s, 0, false, None, roll);
        self.play = Some(play.context("The real-time pass cannot start")?);
        self.wires.print = None;
        self.cursor = 0;
        self.sync.play(self.play.as_ref().unwrap().clock());
        self.control_play();
        self.live.base = Some(self.now.session.clone());
        self.wires.pass = Some(Pass {
            print,
            of: (self.key, self.now.id),
            tail,
            then,
        });
        self.wires.played = true;
        self.status = format!(
            "Real-time pass for {}   •   Leave the project alone. Space ends it",
            names.join(", ")
        );
        Ok(())
    }
    fn pass_tick(&mut self) -> Result<()> {
        let Some(pass) = &self.wires.pass else {
            return Ok(());
        };
        let over = self.play.as_ref().is_some_and(Playback::done);
        let ended = self.play.is_none();
        let changed = pass.of != (self.key, self.now.id);
        if !over && !ended && !changed {
            return Ok(());
        }
        let pass = self.wires.pass.take().context("No pass")?;
        let done = self.pause();
        let what = match pass.then {
            Then::Export(_) => "exported",
            Then::Bounce => "bounced",
        };
        // It goes on only if all of the song was heard.
        let whole = over && !changed && !ended && pass.print.trouble() == 0 && done.is_ok();
        if !whole {
            let _ = self.bounce_passed(false);
        }
        ensure!(
            !changed,
            "The project was changed during the real-time pass. Run it again"
        );
        if ended {
            self.status = format!("Real-time pass ended early. Nothing was {what}");
            return Ok(());
        }
        done.with_context(|| format!("The real-time pass broke off. Nothing was {what}"))?;
        self.cursor = 0;
        let late = pass.print.trouble();
        ensure!(
            late == 0,
            "The hardware came back too late {late} times, so nothing was {what}. Try a larger \
             buffer, or measure the delay on the audio page"
        );
        self.wires.print = Some(Printed {
            print: pass.print,
            of: pass.of,
            tail: pass.tail,
        });
        match pass.then {
            Then::Export(work) => self.mastering_start(work),
            Then::Bounce => self.bounce_passed(true),
        }
    }
    /// Seconds behind the song that the last pass has kept.
    pub(super) fn printed_tail(&self) -> u32 {
        self.wires.print.as_ref().map_or(0, |p| p.tail)
    }

    // --------------------------------------------------------------- the clock

    /// The page wants to show the levels of the inputs.
    pub(super) fn wires_listen(&self) -> bool {
        let w = &self.wires;
        let page = w.open && self.tab == Tab::Tools(0);
        w.way.listens() || page && w.face == Face::Connectors && w.input
    }
    /// Levels of single inputs, from the line that is open.
    pub(super) fn wires_heard(&mut self, peaks: &[f32]) {
        let heard = &mut self.wires.heard;
        heard.resize(peaks.len(), 0.);
        for (x, now) in heard.iter_mut().zip(peaks) {
            *x = (*x * 0.8).max(*now);
        }
    }
    pub(super) fn wires_tick(&mut self) -> Result<()> {
        self.rate_tick();
        self.wires_store();
        match self.rig().tick() {
            None => {}
            Some(News::Lost(why)) => self.wires_lost(&why),
            Some(News::Back(name)) => {
                self.wires.tried = None;
                self.wires.counts = [None, None];
                self.status = format!("Audio is back: {name}   •   Space to play");
            }
            Some(News::Told(text)) if !self.capturing() && self.wires.pass.is_none() => {
                self.status = text;
            }
            Some(News::Told(_)) => {}
            // The others go on, and so does a recording. It has to know.
            Some(News::Part(text)) => {
                self.wires.counts = [None, None];
                self.status = text;
            }
        }
        if !self.recording() {
            if let Some(why) = self.wires.broke.take() {
                self.status += &format!("   •   The audio device is gone: {why}");
            }
        }
        self.wires_seek();
        self.pass_tick()?;
        if !self.wires_shown().is_empty() {
            self.wires_look();
        }
        let report = self.wires.rig.report();
        let io = self.device();
        for (slot, shape) in self
            .wires
            .counts
            .iter_mut()
            .zip([report.input, report.output])
        {
            if let Some(shape) = shape {
                *slot = Some((io.clone(), Some(shape.channels)));
            }
        }
        if let Some(out) = report.output {
            self.panel.output_rate = Some(out.rate);
        }
        self.wires.report = report;
        self.welcome_tick();
        self.probe_tick();
        self.tuner_tick();
        if self.wires.seen != Some(self.key) {
            self.wires.seen = Some(self.key);
            self.gone_learn();
            if let Some(note) = self.gone_note() {
                self.status = note;
            }
        }
        let playing = self.play.is_some();
        if playing && !self.wires.played && self.status.starts_with("Playing") {
            if let Some(note) = self.gone_note() {
                self.status = note;
            }
        }
        self.check_tick();
        self.server_tick()?;
        self.wires.played = self.play.is_some();
        self.wires_stir();
        Ok(())
    }
    /// Whether the window has to be drawn again for the device.
    pub(super) fn wires_active(&self) -> bool {
        self.wires.stirred || self.wires.way.active() || self.wires.probe.is_some() || self.wires.check.testing() || self.tuner_active()
    }
    /// The parts of the page that are on show in any window, each with the page
    /// of its list.
    fn wires_shown(&self) -> Vec<(Face, usize)> {
        let own = self.wires.open && self.tab == Tab::Tools(0);
        let own = own.then_some((self.wires.face, self.wires.leaf));
        let others = self.windows.others().filter_map(|o| o.listens());
        own.into_iter().chain(others).collect()
    }
    fn wires_stir(&mut self) {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut all = DefaultHasher::new();
        self.status.hash(&mut all);
        let own = (self.wires.face, self.wires.leaf);
        for part in self.wires_shown() {
            (self.wires.face, self.wires.leaf) = part;
            for t in self.wires_tools() {
                (t.label, t.value, t.active).hash(&mut all);
            }
        }
        (self.wires.face, self.wires.leaf) = own;
        let now = all.finish();
        self.wires.stirred = std::mem::replace(&mut self.wires.shown, now) != now;
    }
    /// The device went away. Playback ends where it was. A recording ends by
    /// itself and keeps what it has.
    fn wires_lost(&mut self, why: &str) {
        self.wires.counts = [None, None];
        self.wires.tried = Some(self.device());
        self.hand_close();
        self.control.listen = None;
        if self.play.is_some() && !self.recording() && self.wires.pass.is_none() {
            let _ = self.pause();
        }
        let key = self.key_text("go.audio");
        self.wires.broke = self.recording().then(|| why.into());
        self.status = format!(
            "The audio device is gone: {why}   •   It goes on when it is back, or choose another with {key}"
        );
    }
    /// Open what the page shows, once for every device.
    fn wires_look(&mut self) {
        let io = self.device();
        let fresh = self.wires.tried.as_ref() != Some(&io);
        self.wires.tried = Some(io);
        let there = self.wires.report.output.is_some();
        if fresh || there {
            // Asking also keeps it open.
            let done = self.wires.rig.output().map(drop);
            if let (true, Err(e)) = (fresh, done) {
                self.status = format!("The audio device does not open: {e:#}");
            }
        }
        if fresh {
            self.ask_channels(true);
        }
        if self.wires_listen() && fresh | !self.tape.is_open() && self.wires.report.lost.is_none() {
            // Without an input there are no levels, and that is all.
            let known = self.channels(true).is_some_and(|n| n > 0);
            if known && self.tape.pass.is_none() {
                let _ = self.line_ready(1);
            }
        }
    }
    fn server_tick(&mut self) -> Result<()> {
        let (follow, lead) = (self.wires.book.follow, self.wires.book.lead);
        let transport = match follow || lead {
            true => self.wires.rig.transport(),
            false => None,
        };
        let Some((rolls, at)) = transport else {
            self.wires.rolled = None;
            return Ok(());
        };
        let playing = self.play.is_some();
        if lead && playing != self.wires.played && playing != rolls {
            self.wires.rig.roll(playing, playing.then_some(self.cursor));
            self.wires.told = Some((playing, Instant::now()));
        }
        let before = self.wires.rolled.replace(rolls);
        if before.is_none_or(|b| b == rolls) {
            return Ok(());
        }
        if let Some((want, when)) = self.wires.told.take() {
            if want == rolls && when.elapsed() < OBEYS {
                return Ok(());
            }
        }
        if !follow || playing == rolls || self.wires.pass.is_some() {
            return Ok(());
        }
        if rolls {
            self.cursor = at.min(session::MAX_FRAMES - 1);
            self.start_playing()?;
            self.status = "Playing with the server   •   Space to pause".into();
        } else if self.recording() {
            self.tape_end()?;
        } else {
            self.pause()?;
            self.status = "Stopped with the server".into();
        }
        Ok(())
    }

    // ---------------------------------------------------------- the measurement

    pub(super) fn measure(&mut self) -> Result<()> {
        if self.wires.probe.take().is_some() {
            self.status = "Measurement stopped".into();
            return Ok(());
        }
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(self.play.is_none(), "Stop playback before measuring");
        let (out, input) = self.wires.test;
        self.wires.found = None;
        self.wires.probe = Some(Probe::start(&self.rig(), out, input)?);
        self.status = format!(
            "Measuring from {} to {}   •   A short burst of noise is heard",
            self.jack_name(false, out),
            self.jack_name(true, input)
        );
        Ok(())
    }
    fn probe_tick(&mut self) {
        let Some(found) = self.wires.probe.as_mut().and_then(Probe::poll) else {
            return;
        };
        self.wires.probe = None;
        self.status = match &found {
            Ok(f) => format!(
                "Round trip of {} samples at {}   •   Use it as recording offset or for a device",
                f.frames,
                audio::khz(f.rate)
            ),
            Err(e) => format!("No result: {e:#}"),
        };
        self.wires.found = Some(found.map_err(|e| format!("{e:#}")));
    }
    fn found(&self) -> Result<Found> {
        let found = self.wires.found.as_ref();
        found
            .and_then(|f| f.as_ref().ok())
            .copied()
            .context("Measure a round trip first")
    }
    /// Devices with hardware behind them, without what else reads an input.
    fn hard(&self) -> Vec<Spot> {
        let mut all = bay::spots(&self.now.session);
        all.retain(|x| x.seat == bay::Seat::Device);
        all
    }
    /// Hardware devices of the project, and the one the page is about.
    fn chosen_spot(&self) -> (usize, Option<Spot>) {
        let mut all = self.hard();
        let at = self.wires.spot.min(all.len().saturating_sub(1));
        let spot = (at < all.len()).then(|| all.swap_remove(at));
        (at, spot)
    }
    fn found_to_device(&mut self) -> Result<()> {
        let late = self.found()?.round_trip();
        let (_, spot) = self.chosen_spot();
        let spot = spot.context("Add a hardware effect or instrument to a track first")?;
        ensure!(
            late <= bay::LATEST as i64,
            "No device can make up for so much"
        );
        self.arrange_mark("Delay of the hardware", |s| {
            let m = module_mut(s, (spot.owner, spot.way), spot.module)
                .context("This device is gone")?;
            let at = outboard::delay(m.kind).context("This device has no delay")?;
            m.params[at] = late as f32;
            Ok(())
        })?;
        self.rebuild()?;
        self.status = format!("{late} samples are made up for   •   Ctrl+Z to undo");
        Ok(())
    }
    fn found_to_recorder(&mut self) -> Result<()> {
        let offset = self.found()?.offset();
        ensure!(
            offset.abs() <= record::Settings::FAR,
            "This is more than recordings can be moved by"
        );
        self.recorder_set(|r| r.offset = offset);
        self.status = format!("Recordings are put {offset} samples earlier from now on");
        Ok(())
    }

    // --------------------------------------------------------- the monitors

    fn section_set(&mut self, change: impl FnOnce(&mut Section)) {
        let mut section = self.section();
        change(&mut section);
        self.section_keep(section);
        self.rig();
    }
    /// Both pairs of speakers together.
    pub(super) fn dim_toggle(&mut self) -> Result<()> {
        let next = !self.section().main.dim;
        self.section_set(|s| (s.main.dim, s.second.dim) = (next, next));
        self.status = format!(
            "Dim {}   •   Exports are not touched",
            on(next).to_lowercase()
        );
        Ok(())
    }
    pub(super) fn mono_toggle(&mut self) -> Result<()> {
        let next = !self.section().main.mono;
        self.section_set(|s| (s.main.mono, s.second.mono) = (next, next));
        self.status = format!(
            "Mono {}   •   Exports are not touched",
            on(next).to_lowercase()
        );
        Ok(())
    }
    /// Refuse to have speakers or headphones play where a voltage is.
    fn sound_there(&self, jack: Jack, on: bool) -> Result<()> {
        match self.refused(Who::Monitor, jack, false).filter(|_| on) {
            Some(no) => anyhow::bail!(no),
            None => Ok(()),
        }
    }
    pub(super) fn place_toggle(&mut self, place: Place) -> Result<()> {
        self.ask_channels(false);
        let next = !self.section().at(place).on;
        self.sound_there(self.section().at(place).jack, next)?;
        self.section_set(|s| s.at_mut(place).on = next);
        let jack = self.section().at(place).jack;
        self.status = format!(
            "{} {}   •   {}",
            place.name(),
            on(next).to_lowercase(),
            self.jack_name(false, jack)
        );
        Ok(())
    }

    // -------------------------------------------------------------- the page

    pub fn open_audio(&mut self) -> Result<()> {
        self.action(Action::Tab(Tab::Tools(0)))?;
        self.wires.open = true;
        self.gone_learn();
        if !self.gone().is_empty() {
            self.wires.face = Face::Missing;
        }
        self.status = "Audio device   •   Page shows more   •   F1 returns to Session".into();
        Ok(())
    }
    pub(super) fn open_monitors(&mut self) -> Result<()> {
        self.open_face(Face::Monitors)
    }
    /// The page with one of its parts on show.
    pub(super) fn open_face(&mut self, face: Face) -> Result<()> {
        self.open_audio()?;
        (self.wires.face, self.wires.leaf) = (face, 0);
        Ok(())
    }
    /// The part of the page that is on show.
    pub(super) fn wires_face(&self) -> Face {
        self.wires.face
    }
    /// The list of ports, by its page, and how many pages there are.
    fn leaf(&self, count: usize) -> (usize, usize) {
        let pages = count.div_ceil(LIST).max(1);
        (self.wires.leaf.min(pages - 1), pages)
    }
    pub(super) fn wires_tools(&self) -> Vec<Tool> {
        let w = &self.wires;
        let mut all = vec![
            tool("Audio", "Page", w.face.name(), false),
            tool(
                "Audio",
                "Back to settings",
                self.key_text("go.settings"),
                false,
            ),
        ];
        match w.face {
            Face::Device => self.device_rows(&mut all),
            Face::Set => self.set_rows(&mut all),
            Face::Monitors => self.monitor_rows(&mut all),
            Face::Connectors => self.port_rows(&mut all),
            Face::Hardware => self.hardware_rows(&mut all),
            Face::Used => self.used_rows(&mut all),
            Face::Check => self.check_rows(&mut all),
            Face::Missing => {
                let gone = self.gone();
                let (leaf, pages) = self.leaf(gone.len());
                let turn = format!("{} of {pages}", leaf + 1);
                all.push(tool("Audio", "Missing", gone.len(), !gone.is_empty()));
                all.push(tool("Audio", "More of the list", turn, false));
                let lost = match self.section().lost {
                    Lost::Master => "Master",
                    Lost::Silence => "Silent",
                };
                all.push(tool("Audio", "Missing outputs", lost, false));
                for (k, g) in gone.iter().skip(leaf * LIST).take(LIST).enumerate() {
                    let group = ["Not on this device", "More of them", "Even more"][k / 6];
                    all.push(tool(group, &g.name, &g.wants, false));
                }
            }
        }
        all
    }
    fn device_rows(&self, all: &mut Vec<Tool>) {
        let (w, io) = (&self.wires, &self.panel.io);
        let r = &w.report;
        // Somebody else decides which device it is, or about all of it.
        let direct = io.system == Kind::Direct;
        let server = io.system == Kind::Jack;
        let state = match (&r.lost, r.output) {
            (Some(_), _) => "Gone, try again".into(),
            (None, Some(s)) => format!("Open, {}", audio::khz(s.rate)),
            _ => "Opens to play".into(),
        };
        all.push(tool("Audio", "State", state, r.lost.is_some()));
        let g = "Device";
        let name = |n: &Option<String>| match direct {
            true => n.clone().unwrap_or("Default".into()),
            false if server => "The server's".into(),
            false => format!("{} in a set", io.parts.len()),
        };
        all.push(tool(g, "Sound system", io.system.name(), !direct));
        all.push(tool(g, "Output device", name(&io.output), false));
        all.push(tool(g, "Input device", name(&io.input), false));
        let rate = match (io.rate, r.output) {
            _ if server => r
                .output
                .map_or("The server's".into(), |s| audio::khz(s.rate)),
            (0, Some(s)) => format!("Auto • {}", audio::khz(s.rate)),
            (0, None) => "Auto".into(),
            (n, _) => audio::khz(n),
        };
        all.push(tool(g, "Sample rate", rate, !server && io.rate != 0));
        let buffer = match (server, r.output) {
            (true, None) => "The server's".into(),
            (true, Some(s)) => format!("{} samples", s.block),
            (false, _) if io.buffer == 0 => "512 samples".into(),
            _ => format!("{} samples", io.buffer),
        };
        all.push(tool(g, "Buffer size", buffer, false));
        let g = "Channels";
        let count = |set: u16, open: Option<usize>| match (set, open) {
            (0, Some(n)) => format!("All • {n}"),
            (0, None) => "All".into(),
            (n, Some(have)) if (n as usize) > have => format!("{n}, has {have}"),
            (n, _) => n.to_string(),
        };
        let outs = r.output.map(|s| s.channels).or(self.channels(false));
        let ins = r.input.map(|s| s.channels).or(self.channels(true));
        all.push(tool(g, "Outputs open", count(io.outs, outs), io.outs > 0));
        all.push(tool(g, "Inputs open", count(io.ins, ins), io.ins > 0));
        let g = "Now";
        let out = r.output.map(|s| s.rate);
        let none = || "–".to_string();
        let late = out.map(|rate| frames(r.late_out as i64, rate));
        all.push(tool(g, "Output latency", late.unwrap_or_else(none), false));
        let rate = r.input.map(|s| s.rate);
        let late = rate.map(|rate| frames(r.late_in as i64, rate));
        all.push(tool(g, "Input latency", late.unwrap_or_else(none), false));
        let both = r
            .output
            .and(r.input)
            .map(|_| format!("{:.1} ms", r.round_trip()));
        all.push(tool(g, "Both ways", both.unwrap_or_else(none), false));
        all.push(tool(g, "Dropouts", r.dropouts, r.dropouts > 0));
        let load = format!(
            "{} • peak {}",
            engine::percent(r.load),
            engine::percent(r.worst)
        );
        all.push(Tool {
            level: r.load.min(1.),
            ..tool(g, "Callback load", load, r.worst >= 1.)
        });
        let g = "Server transport";
        all.push(tool(g, "Follow it", on(w.book.follow), w.book.follow));
        all.push(tool(g, "Control it", on(w.book.lead), w.book.lead));
        let rolls = match w.rig.transport() {
            None => "None".into(),
            Some((rolls, at)) => {
                let word = if rolls { "Rolls" } else { "Stands" };
                format!("{word} at {:.1} s", at as f64 / RATE as f64)
            }
        };
        all.push(tool(g, "Its state", rolls, false));
    }
    fn monitor_rows(&self, all: &mut Vec<Tool>) {
        let s = self.section();
        for place in Place::ALL {
            let (g, m) = (place.name(), s.at(place));
            all.push(tool(g, "Heard", on(m.on), m.on));
            all.push(tool(g, "Plays on", self.jack_name(false, m.jack), false));
            let level = match m.level {
                x if x <= Monitor::LOW => "Silent".into(),
                0. => "0 dB".into(),
                x => format!("{x:+.0} dB"),
            };
            all.push(tool(g, "Level", level, m.level != 0.));
            all.push(tool(g, "Dim", on(m.dim), m.dim));
            all.push(tool(g, "Mono", on(m.mono), m.mono));
        }
        let g = "For all";
        all.push(tool(g, "Dim by", format!("{:.0} dB", s.dim), false));
        let cue = s.cue.map(|j| self.jack_name(false, j));
        let cue = cue.unwrap_or("Master".into());
        all.push(tool(g, "Preview on", cue, s.cue.is_some()));
        let lost = match s.lost {
            Lost::Master => "Master",
            Lost::Silence => "Silent",
        };
        all.push(tool(g, "Missing outputs", lost, false));
    }
    fn port_rows(&self, all: &mut Vec<Tool>) {
        let w = &self.wires;
        let ports = self.ports(w.input);
        let at = w.at.min(ports.len().saturating_sub(1));
        let (leaf, pages) = self.leaf(ports.len());
        let g = "Connector";
        let side = if w.input { "Inputs" } else { "Outputs" };
        all.push(tool(g, "Side", side, false));
        let port = ports.get(at);
        let name = port.map_or("None".into(), |p| match p.name.is_empty() {
            true => "Give a name".into(),
            false => p.name.clone(),
        });
        all.push(tool(g, "Name", name, false));
        let kind = match port.map(|p| p.jack) {
            Some(Jack::Pair(_)) => "Stereo",
            Some(Jack::Mono(_)) => "Mono",
            None => "None",
        };
        all.push(tool(g, "Width", kind, false));
        let dc = port.is_some_and(|p| p.dc);
        all.push(tool(g, "DC-coupled", on(dc), dc));
        let first = port.is_some_and(|p| p.favourite);
        all.push(tool(g, "Favourite", on(first), first));
        let hidden = port.is_some_and(|p| p.hidden);
        all.push(tool(g, "Hidden", on(hidden), hidden));
        let turn = format!("{} of {pages}", leaf + 1);
        all.push(tool(g, "More of the list", turn, false));
        for (k, (i, p)) in ports
            .iter()
            .enumerate()
            .skip(leaf * LIST)
            .take(LIST)
            .enumerate()
        {
            let group = match (w.input, k / 6) {
                (true, 0) => "Inputs",
                (true, 1) => "More inputs",
                (true, _) => "Even more inputs",
                (_, 0) => "Outputs",
                (_, 1) => "More outputs",
                _ => "Even more outputs",
            };
            let marks = [
                (p.hidden, "Hidden"),
                (p.favourite, "Favourite"),
                (p.dc, if p.name.is_empty() { "DC-coupled" } else { "DC" }),
            ];
            let mut name = p.name.clone();
            for (_, word) in marks.iter().filter(|m| m.0) {
                if !name.is_empty() {
                    name += " • ";
                }
                name += word;
            }
            if name.is_empty() {
                name = "–".into();
            }
            let heard = (p.jack.first()..=p.jack.last()).filter_map(|c| w.heard.get(c));
            let level = heard.fold(0f32, |a, b| a.max(*b));
            all.push(Tool {
                level: if w.input { level.min(1.) } else { 0. },
                ..tool(group, &p.jack.label(), name, i == at)
            });
        }
    }
    fn hardware_rows(&self, all: &mut Vec<Tool>) {
        let w = &self.wires;
        let g = "Test signal";
        all.push(tool(g, "Plays on", self.jack_name(false, w.test.0), false));
        all.push(tool(
            g,
            "Comes back on",
            self.jack_name(true, w.test.1),
            false,
        ));
        let state = if w.probe.is_some() {
            "Listening"
        } else {
            "Start"
        };
        all.push(tool(g, "Measure", state, w.probe.is_some()));
        let g = "Round trip";
        let found = match &w.found {
            None => "Not measured".into(),
            Some(Err(_)) => "Not found".into(),
            Some(Ok(f)) => frames(f.frames as i64, f.rate),
        };
        all.push(tool(g, "Result", found, matches!(w.found, Some(Ok(_)))));
        let offset = self.found().map(|f| f.offset().to_string());
        let offset = offset.unwrap_or("–".into());
        all.push(tool(g, "Use as offset", offset, false));
        if self.set_used() {
            let more = self.found().map(|f| frames(f.offset(), RATE));
            let more = more.unwrap_or("–".into());
            all.push(tool(g, "Use for its device", more, false));
        }
        all.push(tool(g, "Recording offset", self.recorder().offset, false));
        let g = "Hardware devices";
        let (at, spot) = self.chosen_spot();
        let count = self.hard().len();
        let name = spot.as_ref().map(|x| {
            let name = bay::name(&self.now.session, x.owner).unwrap_or_default();
            format!("{} of {count} • {name}", at + 1)
        });
        all.push(tool(g, "Device", name.unwrap_or("None".into()), false));
        let late = spot.map_or("–".into(), |x| format!("{} samples", x.late));
        all.push(tool(g, "Its delay", late, false));
        let whole = self.found().map(|f| f.round_trip().to_string());
        let whole = whole.unwrap_or("–".into());
        all.push(tool(g, "Use as delay", whole, false));
        let g = "Real time";
        let needs = bay::needs(&self.now.session);
        let names = match needs.is_empty() {
            true => "Nothing".into(),
            false => needs.join(", "),
        };
        all.push(tool(g, "Needed by", names, !needs.is_empty()));
        let state = match &w.pass {
            Some(_) => "Plays",
            None if !needs.is_empty() && self.printed().is_ok() => "Kept",
            None => "Start",
        };
        all.push(tool(g, "Play and export", state, w.pass.is_some()));
        all.push(tool(g, "Play for stems", state, false));
        all.push(tool(g, "Play and bounce", state, false));
    }
    pub(super) fn wires_tool(&mut self, k: usize, d: i32) -> Result<()> {
        let what = self.panel.tools.get(k).map(|t| (t.group, t.label.clone()));
        let (group, label) = what.context("Control changed")?;
        match (group, label.as_str()) {
            ("Audio", "Page") => {
                self.wires.face = turn(&Face::ALL, &self.wires.face, d, |f| f.name())?;
                self.wires.leaf = 0;
                return Ok(());
            }
            ("Audio", "Back to settings") => return self.open_settings(),
            ("Audio", "State") => {
                self.wires.tried = None;
                self.wires.counts = [None, None];
                let shape = self.rig().output()?;
                self.status = format!(
                    "Open   •   {} outputs at {}",
                    shape.channels,
                    audio::khz(shape.rate)
                );
                return Ok(());
            }
            ("Audio", "Missing") => {
                self.status = match self.gone_note() {
                    Some(note) => note,
                    None => "This device has everything that the project asks for".into(),
                };
                return Ok(());
            }
            (_, "More of the list") => {
                let count = match self.wires.face {
                    Face::Missing => self.gone().len(),
                    _ => self.ports(self.wires.input).len(),
                };
                let (leaf, pages) = self.leaf(count);
                self.wires.leaf = choices::pick(leaf, d, pages, choices::leaf)?;
                return Ok(());
            }
            (_, "Missing outputs") => {
                let silent = self.section().lost == Lost::Silence;
                let lost = match choices::either(silent, ["Master", "Silent"])? {
                    true => Lost::Silence,
                    false => Lost::Master,
                };
                self.section_set(|s| s.lost = lost);
            }
            _ => match self.wires.face {
                Face::Device => return self.device_tool(&label, d),
                Face::Set => return self.set_tool(group, &label, d),
                Face::Monitors => self.monitor_tool(group, &label, d)?,
                Face::Connectors => return self.port_tool_at(group, &label, k, d),
                Face::Hardware => return self.hardware_tool(&label, d),
                Face::Used => return self.used_tool(group, &label, k, d),
                Face::Check => return self.check_tool(group, &label),
                Face::Missing => {
                    let gone = self.gone();
                    let at = self.leaf(gone.len()).0 * LIST + k - 5;
                    let g = gone.get(at).context("Control changed")?.clone();
                    if d < 0 {
                        return self.gone_mend(&g);
                    }
                    return self.gone_show(&g);
                }
            },
        }
        self.wires_say(k);
        Ok(())
    }
    /// The control and its new value in the status line.
    fn wires_say(&mut self, k: usize) {
        if let Some(t) = self.wires_tools().into_iter().nth(k) {
            self.status = format!("{}   •   {}", t.label, t.value);
        }
        self.wires_noted();
    }
    fn gone_show(&mut self, g: &Gone) -> Result<()> {
        self.route_show(g.from)?;
        self.status = format!("{} {}, which is not on this device", g.name, g.wants);
        Ok(())
    }
    /// Go to a device of any chain.
    pub(super) fn device_show(&mut self, owner: auto::Owner, way: Way, module: u16) -> Result<()> {
        self.route_show(Route::Gear(Who::Device {
            owner,
            way,
            module,
            param: 0,
        }))
    }
    /// Go to what wants a connector.
    fn route_show(&mut self, from: Route) -> Result<()> {
        match from {
            Route::Track(i) | Route::Input(i) => self.show_track(i)?,
            Route::Bus(_) => self.open_routing()?,
            Route::Gear(Who::Modulator { owner, way, .. }) => match owner.host() {
                auto::Owner::Track(i) => {
                    self.show_track(i)?;
                    self.walk_to(way);
                }
                _ => self.open_routing()?,
            },
            Route::Gear(Who::Device {
                owner,
                way,
                module: id,
                ..
            }) => match owner.host() {
                auto::Owner::Bus(bus) => {
                    let b = self.now.session.routing.bus(bus);
                    let at = b.and_then(|b| b.effects.index_of(id)).unwrap_or(0);
                    self.open_bus_device(bus, at)?;
                }
                auto::Owner::Track(i) => {
                    self.show_track(i)?;
                    self.walk_to(way);
                    let at = self.lane().and_then(|l| l.sound.index_of(id));
                    let at = at.unwrap_or(0);
                    self.open_device(at)?;
                }
                _ => {}
            },
            Route::Gear(Who::Node { owner, way, id }) => {
                if let auto::Owner::Track(i) = owner {
                    self.show_track(i)?;
                    self.walk_to(way);
                    self.patch_module(id)?;
                }
            }
            Route::Gear(Who::Key { owner, way, jack }) => {
                let mut s = self.now.session.clone();
                let sound = sound_mut(&mut s, (owner, way));
                let all = sound.iter();
                let mut all = all.flat_map(|p| (0..p.len()).filter_map(|i| p.module(i)));
                let hears =
                    |t: Option<audio::plugins::Tap>| t.and_then(|t| t.jack()) == Some(jack);
                let one = all.find(|m| {
                    let plug = m.hosted.iter().flat_map(|p| p.taps()).any(|t| hears(Some(t.1)));
                    m.on && (hears(m.ear()) || plug)
                });
                let id = one.map(|m| m.id).context("This device is gone")?;
                self.device_show(owner, way, id)?;
            }
            Route::Gear(_) => {}
        }
        Ok(())
    }
    fn idle(&self) -> Result<()> {
        ensure!(self.play.is_none(), "Stop before switching devices");
        ensure!(!self.capturing(), commands::TAKING);
        Ok(())
    }
    /// Let go of the device after a change of its settings.
    fn device_changed(&mut self) {
        (self.wires.probe, self.wires.found) = (None, None);
        self.wires.check.stop();
        self.wires.way.let_go();
        self.tuner_stop();
        self.hand_close();
        self.wires.tried = None;
        self.wires.report = Report::default();
        self.panel.output_rate = None;
        self.wires_learn(true);
        self.rig();
    }
    fn device_tool(&mut self, label: &str, d: i32) -> Result<()> {
        let direct = self.panel.io.system != Kind::Jack;
        let server = "The sound server decides about that";
        match label {
            "Sound system" => {
                self.idle()?;
                let next = turn(&Kind::ALL, &self.panel.io.system, d, |k| k.name())?;
                if next == Kind::Joint {
                    self.set_ready()?;
                }
                self.panel.io.system = next;
                self.device_changed();
                self.status = match self.panel.io.system {
                    Kind::Direct => "Straight to the sound card".into(),
                    Kind::Joint => self.set_said(),
                    Kind::Jack => "A sound server with the JACK interface   •   It decides about \
                                   the rate and the buffer"
                        .into(),
                };
            }
            "Output device" | "Input device" => {
                ensure!(direct, server);
                if self.set_used() {
                    return self.open_face(Face::Set);
                }
                self.idle()?;
                self.device_step(label == "Input device", d)?;
                let said = std::mem::take(&mut self.status);
                self.device_changed();
                self.status = said;
            }
            "Sample rate" => {
                ensure!(direct, server);
                self.idle()?;
                self.rate_step(d)?;
                let (said, rate) = (std::mem::take(&mut self.status), self.panel.output_rate);
                self.device_changed();
                (self.status, self.panel.output_rate) = (said, rate);
            }
            "Buffer size" => {
                ensure!(direct, server);
                self.idle()?;
                let now = match self.panel.io.buffer {
                    0 => 512,
                    n => n,
                };
                self.panel.io.buffer = turn(&BUFFERS, &now, d, |n| n.to_string())?;
                self.device_changed();
                self.status = format!(
                    "{} samples   •   Small reacts faster, large is safer",
                    self.panel.io.buffer
                );
            }
            "Outputs open" | "Inputs open" => {
                self.idle()?;
                let input = label == "Inputs open";
                let io = &mut self.panel.io;
                let slot = if input { &mut io.ins } else { &mut io.outs };
                let name = |n: &u16| match n {
                    0 => "All of them".to_string(),
                    n => n.to_string(),
                };
                *slot = turn(&CHANNELS, slot, d, name)?;
                let n = *slot;
                self.device_changed();
                self.status = match n {
                    0 => format!("{label}: all that the device has"),
                    n => format!("{label}: {n}"),
                };
            }
            "Dropouts" | "Callback load" => {
                self.wires.rig.forget_worst();
                self.status =
                    "The highest load starts again. Dropouts count since the start".into();
            }
            "Follow it" | "Control it" => {
                let book = &mut self.wires.book;
                let slot = match label {
                    "Follow it" => &mut book.follow,
                    _ => &mut book.lead,
                };
                *slot ^= true;
                let word = on(*slot);
                self.wires.rolled = None;
                self.status = format!("{label}   •   {word}");
                if direct {
                    self.status += "   •   Only a sound server has a transport";
                }
            }
            _ => {
                let t = self.panel.tools.iter().find(|t| t.label == label);
                self.status = t.map_or(String::new(), |t| format!("{label}   •   {}", t.value));
            }
        }
        Ok(())
    }
    fn monitor_tool(&mut self, group: &str, label: &str, d: i32) -> Result<()> {
        self.ask_channels(false);
        let now = self.section();
        if let Some(place) = Place::ALL.into_iter().find(|p| p.name() == group) {
            let mut jack = now.at(place).jack;
            match label {
                "Heard" => self.sound_there(jack, !now.at(place).on)?,
                "Plays on" => {
                    let mut all: Vec<_> = self.port_choice(false).into_iter().map(Some).collect();
                    if !all.contains(&Some(jack)) {
                        all.push(Some(jack));
                    }
                    let (next, why) = self.step_free(&all, Some(jack), d, (Who::Monitor, false))?;
                    jack = next.unwrap_or(jack);
                    self.wires_note(why);
                }
                _ => {}
            }
            self.section_set(|s| {
                let m = s.at_mut(place);
                match label {
                    "Heard" => m.on ^= true,
                    "Plays on" => m.jack = jack,
                    "Level" => m.level = (m.level.round() + d as f32).min(Monitor::HIGH),
                    "Dim" => m.dim ^= true,
                    _ => m.mono ^= true,
                }
            });
            return Ok(());
        }
        match label {
            "Dim by" => self.section_set(|s| s.dim = (s.dim.round() + d as f32).clamp(-60., 0.)),
            _ => self.cue_step(d)?,
        }
        Ok(())
    }
    /// Outputs of their own for the cue, previews and keys that are played.
    pub(super) fn cue_jack(&self) -> Option<Jack> {
        self.section().cue
    }
    pub(super) fn cue_step(&mut self, d: i32) -> Result<()> {
        self.ask_channels(false);
        let mut all = vec![None];
        all.extend(self.port_choice(false).into_iter().map(Some));
        let now = self.section().cue;
        if now.is_some() && !all.contains(&now) {
            all.push(now);
        }
        let (cue, why) = self.step_free(&all, now, d, (Who::Monitor, false))?;
        self.wires_note(why);
        self.section_set(|s| s.cue = cue);
        Ok(())
    }
    /// Take over what an older version kept elsewhere, unless there is a choice.
    pub(super) fn cue_adopt(&mut self, old: Option<Jack>) {
        if self.section().cue.is_none() {
            // The device is not asked for before somebody listens.
            let section = Section {
                cue: old,
                ..self.section()
            };
            self.section_keep(section);
        }
        self.wires_store();
    }
    fn port_tool_at(&mut self, group: &str, label: &str, k: usize, d: i32) -> Result<()> {
        let input = self.wires.input;
        let count = self.ask_channels(input).unwrap_or(2);
        let ports = self.ports(input);
        let at = self.wires.at.min(ports.len().saturating_sub(1));
        if group != "Connector" {
            // Behind the rows of the card, and the two above them.
            self.wires.at = self.leaf(ports.len()).0 * LIST + k - PORT_ROWS - 2;
            let p = ports.get(self.wires.at).context("Control changed")?;
            self.status = match d > 0 {
                true => format!(
                    "{} chosen   •   Name and Width change it",
                    self.jack_name(input, p.jack)
                ),
                false => return self.port_name_ask(input, p.jack),
            };
            return Ok(());
        }
        match label {
            "Side" => {
                self.wires.input = choices::either(input, ["Outputs", "Inputs"])?;
                (self.wires.at, self.wires.leaf) = (0, 0);
                self.ask_channels(!input);
            }
            "Name" => {
                let p = ports.get(at).context("This device has no such ports")?;
                return self.port_name_ask(input, p.jack);
            }
            "DC-coupled" => {
                let p = ports.get(at).context("This device has no such ports")?;
                let (jack, dc) = (p.jack, !p.dc);
                self.port_edit(input, (jack, count), |side, jack, _| side.mark(jack, Mark::Dc, dc));
                let name = self.jack_name(input, jack);
                self.status = match dc {
                    true => {
                        format!("{name} passes voltages, as you say   •   Kept for this device")
                    }
                    false => format!("{name} is for sound only, as far as is known"),
                };
            }
            "Favourite" | "Hidden" => {
                let p = ports.get(at).context("This device has no such ports")?;
                let (mark, was) = match label {
                    "Hidden" => (Mark::Hidden, p.hidden),
                    _ => (Mark::Favourite, p.favourite),
                };
                let jack = p.jack;
                self.port_edit(input, (jack, count), |side, jack, _| side.mark(jack, mark, !was));
                let name = self.jack_name(input, jack);
                self.status = match (mark, was) {
                    (Mark::Hidden, false) => format!(
                        "{name} is in no list any more   •   What uses it already goes on"
                    ),
                    (Mark::Hidden, true) => format!("{name} can be chosen again"),
                    (_, false) => format!("{name} comes first wherever a port is chosen"),
                    (_, true) => format!("{name} is in its usual place again"),
                };
            }
            _ => {
                let p = ports.get(at).context("This device has no such ports")?;
                let jack = p.jack;
                choices::either(jack.width() == 1, ["Stereo", "Mono"])?;
                let done = self.port_edit(input, (jack, count), |side, jack, count| {
                    if jack.width() == 1 {
                        return side.join(jack, count);
                    }
                    side.split(jack);
                    true
                });
                ensure!(
                    done,
                    "There is no channel behind this one to put it together with"
                );
                self.status = match jack {
                    Jack::Pair(_) => "Two mono ports".into(),
                    Jack::Mono(_) => "One stereo port".into(),
                };
            }
        }
        Ok(())
    }
    fn port_name_ask(&mut self, input: bool, jack: Jack) -> Result<()> {
        let (io, book) = (self.device(), &self.wires.book);
        let side = match input {
            true => book.inputs(&io),
            false => book.outputs(&io),
        };
        let word = if input { "input" } else { "output" };
        let title = format!("Name of {word} {}", jack.label());
        let name = side.named(jack).unwrap_or_default();
        let note = "Kept for this device. Nothing takes the name away";
        self.enter(entry::What::Port(input, jack), &title, name, note);
        Ok(())
    }
    pub(super) fn port_named(&mut self, input: bool, jack: Jack, text: &str) -> Result<()> {
        let count = self.channels(input).unwrap_or(2);
        self.port_edit(input, (jack, count), |side, jack, _| {
            side.rename(jack, text);
        });
        self.status = format!("This port is {}", self.jack_name(input, jack));
        Ok(())
    }
    fn hardware_tool(&mut self, label: &str, d: i32) -> Result<()> {
        match label {
            "Plays on" => {
                self.ask_channels(false);
                self.wires.test.0 = self.jack_turn(false, self.wires.test.0, d)?;
                self.status = format!(
                    "Plays on   •   {}",
                    self.jack_name(false, self.wires.test.0)
                );
            }
            "Comes back on" => {
                self.ask_channels(true);
                // One channel is enough to listen to.
                let mut all = self.port_singles(true);
                let now = self.wires.test.1;
                if !all.contains(&now) {
                    all.push(now);
                }
                self.wires.test.1 = turn(&all, &now, d, |j| self.jack_name(true, *j))?;
                let name = self.jack_name(true, self.wires.test.1);
                self.status = format!("Comes back on   •   {name}");
            }
            "Measure" => return self.measure(),
            "Result" => {
                self.status = match &self.wires.found {
                    None => "Connect the output to the input with a cable, then measure".into(),
                    Some(Err(e)) => format!("No result: {e}"),
                    Some(Ok(f)) => {
                        format!("{} samples, of which the device tells {}", f.frames, f.told)
                    }
                }
            }
            "Use as offset" => return self.found_to_recorder(),
            "Use for its device" => return self.found_to_card(),
            "Recording offset" => {
                let far = record::Settings::FAR;
                self.recorder_set(|r| r.offset = (r.offset + d as i64).clamp(-far, far));
                self.status = format!("Recording offset   •   {}", self.recorder().offset);
            }
            "Device" => {
                let all = self.hard();
                ensure!(!all.is_empty(), "No track or bus has a hardware device");
                let row = |i: usize| {
                    let name = bay::name(&self.now.session, all[i].owner).unwrap_or_default();
                    choices::Row::new(format!("{} • {name}", i + 1))
                };
                let at = self.chosen_spot().0;
                self.wires.spot = choices::pick(at, d, all.len(), row)?;
            }
            "Its delay" => {
                let (_, spot) = self.chosen_spot();
                let spot = spot.context("No track or bus has a hardware device")?;
                let late = (spot.late as i64 + d as i64).clamp(0, bay::LATEST as i64);
                self.arrange_mark("Delay of the hardware", |s| {
                    let m = module_mut(s, (spot.owner, spot.way), spot.module);
                    let m = m.context("This device is gone")?;
                    let at = outboard::delay(m.kind).context("This device has no delay")?;
                    m.params[at] = late as f32;
                    Ok(())
                })?;
                self.rebuild()?;
            }
            "Use as delay" => return self.found_to_device(),
            "Needed by" => {
                self.status = match self.printed() {
                    Ok(None) => "No track uses hardware. Exports run as fast as they can".into(),
                    Ok(Some(_)) => "The hardware was heard. Exports run as fast as they can".into(),
                    Err(e) => e.to_string(),
                }
            }
            "Play and export" => return self.export_live(),
            "Play for stems" => return self.stems_live(),
            _ => return self.bounce_live(),
        }
        Ok(())
    }
}
/// The devices of a chain of a track, or of a bus.
pub(super) fn sound_mut(
    s: &mut Session,
    (owner, way): (auto::Owner, Way),
) -> Option<&mut audio::sound::Patch> {
    match owner.host() {
        auto::Owner::Track(i) => {
            let lane = &mut s.tracks.get_mut(i)?.lane;
            Some(&mut lane.within_mut(way.path())?.sound)
        }
        auto::Owner::Bus(bus) => {
            let mut all = s.routing.buses.iter_mut();
            Some(&mut all.find(|b| b.id == bus)?.effects)
        }
        _ => None,
    }
}
/// A device of a track or a bus, wherever it is nested.
pub(super) fn module_mut(
    s: &mut Session,
    at: (auto::Owner, Way),
    id: u16,
) -> Option<&mut audio::sound::Module> {
    let patch = sound_mut(s, at)?;
    let at = patch.index_of(id)?;
    patch.module_mut(at)
}

#[cfg(test)]
#[path = "wires/port_tests.rs"]
mod port_tests;
#[cfg(test)]
#[path = "wires_tests.rs"]
pub(super) mod tests;
