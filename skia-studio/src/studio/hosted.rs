// SPDX-License-Identifier: GPL-3.0-or-later
//! The device page of hosted plug-ins, and what goes on between them and the
//! project.
//!
//! Every plug-in of the project that runs has an instance, which this holds on
//! to. The project follows what is done in the plug-in's own window at once,
//! and the instance follows what is done here. Whatever a plug-in has besides
//! its parameters is fetched once it has come to rest, and before a save.
use super::nest::{edits::Where, row::Seat as DeviceSeat, tree::Item};
use super::*;
use session::listening::Who as Listening;
use crate::{
    audio::{
        automation::{self as auto, Owner, Param},
        instruments::MAX_STACK,
        modulation::Home,
        plugins::{
            self,
            live::{self, Instance, Job, Status, Word},
            presets::{Loaded, Preset},
            News, Plugin, Tap, Wanted,
        },
        routing::Key,
    },
    bridge::Tool,
    session::{
        hosted::{self, Role, Seat, Spot},
        rig::Way,
        LiveMidi,
    },
};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Whether the notes of a track go to it directly, so that they can be stacked.
fn stacks(seat: Seat, p: &Plugin) -> bool {
    p.instrument() && seat.spot == Spot::Own
}
/// The longest tail that a plug-in is given, in words.
fn ring_name(seconds: u16) -> String {
    match seconds {
        0 => "Off".into(),
        n => format!("{n} s"),
    }
}
const PAGES: [&str; 8] = [
    "Device",
    "Parameters",
    "Connections",
    "Hosting",
    "Ports",
    "Programs",
    "Messages",
    "Side inputs",
];
/// The page of what the side inputs listen to.
pub(super) const SIDES: usize = 7;
/// Parameters on show at once.
const BANK: usize = 8;
/// A plug-in has come to rest after so long.
const REST: Duration = Duration::from_millis(400);
/// How long instances live on that the project no longer has, for undo.
const LINGER: Duration = Duration::from_secs(20);
/// How long a save waits for plug-ins to hand over their settings.
const PATIENCE: Duration = Duration::from_secs(10);
/// One that fails again so soon after it got its last settings back starts from
/// those of the project the next time.
const RELAPSE: Duration = Duration::from_secs(30);
pub(super) const NONE: &str = "Add a plug-in to this channel first";
const NO_X11: &str = "This plug-in needs XWayland for its window, and that is not running. Its parameters are on the next pages here";
/// Controllers that the page offers, the common ones first.
const CONTROLLERS: [u8; 12] = [1, 129, 128, 11, 7, 10, 64, 74, 71, 2, 5, 130];

struct Kept {
    of: Arc<Instance>,
    /// When the project last had it.
    seen: Instant,
}
#[derive(Default)]
pub(super) struct Rack {
    /// The device page is about plug-ins now.
    open: bool,
    pub(super) page: usize,
    /// The plug-in on show, by its instance.
    pub(super) uid: u64,
    bank: usize,
    control: usize,
    kept: Vec<Kept>,
    looked: Option<Instant>,
    /// Instances whose settings are to be fetched, and when.
    due: HashMap<u64, Instant>,
    /// Asked for, and not here yet.
    asked: HashMap<u64, Instant>,
    /// What undo goes back to, from before a plug-in began to change itself.
    base: Option<Revision>,
    /// Parameters that are held in a plug-in's window.
    pub(super) held: Vec<(u64, u32)>,
    last: Option<(u64, u32)>,
    pub(super) presets: HashMap<u64, Vec<Preset>>,
    pub(super) chosen: HashMap<u64, usize>,
    /// Which channel and place the next new plug-in is for.
    adding: Option<(Owner, Option<u16>)>,
    /// The same for one that goes somewhere into the devices of a track.
    pub(super) within: Option<Within>,
    /// The plug-in that the next one takes the place of, in its other format.
    pub(super) exchanging: Option<u64>,
    capture: Option<Capture>,
    /// Channel and class that the scanned file went to last.
    placed: Option<u64>,
    /// The file list is open for a preset of this plug-in.
    wanted: Option<u64>,
    /// Plug-ins of the project that were not approved when a check began.
    waiting: Vec<u64>,
    /// How fast a key comes up, until it does.
    lift: Option<(u8, u8, u8)>,
    /// How plug-ins are kept apart on this computer.
    pub(super) rules: std::cell::OnceCell<plugins::Rules>,
    /// When a plug-in last got back what it had before it stopped, and what the
    /// project had for it until then.
    recovered: HashMap<u64, (Instant, Plugin)>,
    pub(super) guests: guests::Guests,
    pub(super) windows: plug_windows::Windows,
    pub(super) census: census::Known,
    /// Settings on their way into a preset file, and since when.
    keeping: Option<(u64, Instant)>,
    /// Plug-ins whose window goes over to the instance that plays now.
    moving: std::collections::HashSet<u64>,
}
/// The track, the device that was chosen there, and where from that.
#[derive(Clone, Copy)]
pub(super) struct Within {
    pub track: usize,
    pub way: Way,
    pub item: Item,
    pub to: Where,
    /// A gap of the row of devices, which comes before all that.
    pub seat: Option<DeviceSeat>,
}
impl Rack {
    pub fn active(&self) -> bool {
        !self.due.is_empty()
            || self.census.looking()
            || !self.asked.is_empty()
            || self.capture.is_some()
            || self.kept.iter().any(|k| {
                k.of.editing.load(std::sync::atomic::Ordering::Relaxed)
                    || k.of.status() == Status::Loading
            })
    }
    /// Whether the page is open, which each window has for itself.
    pub fn shown(&self) -> bool {
        self.open
    }
    pub fn opened(&mut self) -> &mut bool {
        &mut self.open
    }
    /// Leave the sound pages as they were.
    pub fn close(&mut self) {
        self.open = false;
    }
}
/// Notes of a plug-in on their way into a track.
struct Capture {
    track: usize,
    sent: Vec<audio::Sent>,
}

/// The address of a parameter of the plug-in in a seat.
pub(super) fn address(seat: Seat, p: &Plugin, id: u32) -> Param {
    let param = match seat.spot {
        Spot::Own => Param::Plugin {
            plugin: p.id().into(),
            id,
        },
        Spot::Player(at) => Param::Player { at: at as u8, id },
        Spot::Module(module) => Param::Hosted { module, id },
    };
    param.under(seat.way)
}
fn bytes_of(m: LiveMidi) -> Option<[u8; 3]> {
    let low = |v: u8| v & 127;
    Some(match m {
        LiveMidi::On {
            channel,
            key,
            velocity,
        } => [0x90 | channel & 15, low(key), low(velocity)],
        LiveMidi::Off { channel, key } => [0x80 | channel & 15, low(key), 0],
        LiveMidi::Control {
            channel,
            control,
            value,
        } => [0xb0 | channel & 15, low(control), low(value)],
        LiveMidi::Pressure {
            channel,
            key: None,
            value,
        } => [0xd0 | channel & 15, low(value), 0],
        LiveMidi::Pressure {
            channel,
            key: Some(key),
            value,
        } => [0xa0 | channel & 15, low(key), low(value)],
        LiveMidi::Bend { channel, value } => {
            let v = (value as i32 + 8192).clamp(0, 16383) as u16;
            [0xe0 | channel & 15, v as u8 & 127, (v >> 7) as u8]
        }
        // It goes along with the end of its note.
        LiveMidi::Lift { .. } | LiveMidi::Express { .. } => return None,
    })
}

/// Another channel that a side chain or a receiver takes its sound from, or that
/// a picture compares with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Feed {
    Nothing,
    Track(usize),
    Bus(u16),
}
impl Feed {
    /// The channel that something is on.
    pub fn of(owner: Owner) -> Self {
        match owner {
            Owner::Track(i) => Self::Track(i),
            Owner::Bus(id) => Self::Bus(id),
            _ => Self::Nothing,
        }
    }
}

impl Studio {
    // -------------------------------------------------------- what is on show

    pub(super) fn hosted_open(&self) -> bool {
        self.tab == Tab::Tools(6)
            && self.hosted.open
            && self.panel.browser.is_none()
            && !self.now.session.tracks.is_empty()
    }
    /// The plug-ins of the channel that the sound pages are for.
    fn hosted_seats(&self) -> Vec<(Seat, bool, &Plugin)> {
        let (owner, mut way) = (self.sound_owner(), self.way());
        if matches!(owner, Owner::Bus(_)) {
            way = Default::default();
        }
        let mut all = self.now.session.seats();
        all.retain(|(seat, ..)| seat.owner == owner && seat.way == way);
        all
    }
    pub(super) fn hosted_seat(&self) -> Option<(Seat, bool, &Plugin)> {
        let all = self.hosted_seats();
        let at = all.iter().position(|x| x.2.uid() == self.hosted.uid);
        all.get(at.unwrap_or(0)).copied()
    }
    /// Whose modulators belong to the page.
    pub(super) fn hosted_home(&self) -> Option<Home> {
        Some(match self.hosted_seat()?.0.spot {
            Spot::Own => Home::Plugin,
            Spot::Player(at) => Home::Player(at as u8),
            Spot::Module(id) => Home::Module(id),
        })
    }
    /// Open the page for one plug-in.
    pub(super) fn show_plugin(&mut self, uid: u64) -> Result<()> {
        let seat = self.now.session.seat_of(uid);
        let seat = seat.context("This plug-in is gone")?;
        self.action(Action::Tab(Tab::Tools(6)))?;
        match seat.owner.host() {
            Owner::Track(i) | Owner::Clip(i, _) => {
                self.now.track = i;
                self.sound_of_bus(None);
                self.walk_to(seat.way);
            }
            Owner::Bus(id) => self.sound_of_bus(Some(id)),
            Owner::Slot(..) => {}
        }
        self.hosted.open = true;
        self.hosted.uid = uid;
        self.hosted.bank = 0;
        self.refresh_tools(self.desk.height);
        self.status = "Left click raises, right click lowers, Ctrl makes fine steps".into();
        Ok(())
    }
    /// The page for the channel on show, whatever is on it.
    pub(super) fn open_plugins(&mut self) -> Result<()> {
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        let bus = self.sound_bus();
        self.action(Action::Tab(Tab::Tools(6)))?;
        self.sound_of_bus(bus);
        self.hosted.open = true;
        self.refresh_tools(self.desk.height);
        Ok(())
    }
    /// If this sound device is a plug-in, its page is the one to show.
    pub(super) fn hosted_instead(&mut self) {
        let hosted = self.sound_at().1.and_then(|m| m.hosted.as_ref());
        if let Some(uid) = hosted.map(|p| p.uid()) {
            (self.hosted.open, self.hosted.uid, self.hosted.bank) = (true, uid, 0);
        }
    }
    pub(super) fn hosted_instance(&mut self, uid: u64) -> Result<Arc<Instance>> {
        // One that is still loading may yet be refused for want of approval.
        let runs = |i: &Arc<Instance>| matches!(i.status(), Status::Running);
        let resting = self.now.session.seat_of(uid);
        ensure!(
            !resting.is_some_and(|seat| self.seat_off(seat)),
            "This plug-in is deactivated. Bring it back first"
        );
        let approved = || {
            let seat = self.now.session.seat_of(uid);
            seat.and_then(|s| self.now.session.plugin(s))
                .is_some_and(Plugin::approved)
        };
        if let Some(i) = live::find(uid).filter(|i| runs(i) || approved()) {
            self.hosted_keep(&i);
            return Ok(i);
        }
        let seat = self.now.session.seat_of(uid);
        let p = seat.and_then(|s| self.now.session.plugin(s));
        let p = p.context("This plug-in is gone")?;
        ensure!(
            p.approved(),
            "Approve {} on the Inserts page first",
            p.path().display()
        );
        let wanted = Wanted {
            sides: p.side_bits(),
            ..Wanted::default()
        };
        let i = Instance::start(p, wanted);
        self.hosted_keep(&i);
        Ok(i)
    }
    fn hosted_keep(&mut self, i: &Arc<Instance>) {
        let kept = &mut self.hosted.kept;
        if !kept.iter().any(|k| Arc::ptr_eq(&k.of, i)) {
            kept.push(Kept {
                of: i.clone(),
                seen: Instant::now(),
            });
        }
    }
    /// Let go of plug-ins that are deactivated, so that their processes end.
    /// What they had to say has been fetched before.
    pub(super) fn hosted_release_off(&mut self) {
        let s = &self.now.session;
        let off = |uid| s.seat_of(uid).is_some_and(|seat| self.seat_off(seat));
        let gone: Vec<u64> = self.hosted.kept.iter().map(|k| k.of.uid()).collect();
        let gone: Vec<u64> = gone.into_iter().filter(|uid| off(*uid)).collect();
        let h = &mut self.hosted;
        h.kept.retain(|k| !gone.contains(&k.of.uid()));
        h.held.retain(|x| !gone.contains(&x.0));
        h.due.retain(|uid, _| !gone.contains(uid));
        h.asked.retain(|uid, _| !gone.contains(uid));
    }
    fn hosted_order(&mut self, uid: u64, job: Job) -> Result<()> {
        self.hosted_instance(uid)?.order(job);
        Ok(())
    }
    /// The parameter that control `k` sets.
    pub(super) fn hosted_param(&self, k: usize) -> Option<(Owner, Param)> {
        let (seat, _, p) = self.hosted_seat()?;
        let of = |id| Some((seat.owner, address(seat, p, id)));
        match (self.hosted.page, k) {
            (1, 3) => self.hosted_touched(),
            (1, 4..) => of(p.params().get(self.hosted_bank(p) * BANK + k - 4)?.id),
            (0, 2) => of(p.own_bypass()?.id),
            (2, 14) => {
                let cc = CONTROLLERS[self.hosted.control % CONTROLLERS.len()];
                Some((seat.owner, Param::Control(cc)))
            }
            _ => None,
        }
    }
    fn hosted_bank(&self, p: &Plugin) -> usize {
        let banks = p.params().len().div_ceil(BANK).max(1);
        self.hosted.bank.min(banks - 1)
    }
    /// The parameters on show, for the inspector.
    pub(super) fn hosted_rows(&self, track: usize) -> Vec<(u64, u32, String, String)> {
        let all = self.now.session.tracks[track].lane.hosted();
        let mine = all.iter().find(|x| x.2.uid() == self.hosted.uid);
        let Some((spot, _, p)) = mine.or(all.first()) else {
            return vec![];
        };
        let seat = Seat {
            owner: Owner::Track(track),
            way: Default::default(),
            spot: *spot,
        };
        let from = self.hosted_bank(p) * BANK;
        let shown = p.params().iter().skip(from).take(BANK);
        shown
            .map(|x| {
                let text = self.hosted_value(seat, p, x.id);
                (p.uid(), x.id, x.name.clone(), text)
            })
            .collect()
    }
    fn hosted_value(&self, seat: Seat, p: &Plugin, id: u32) -> String {
        let param = address(seat, p, id);
        let info = auto::info(&self.now.session, seat.owner, &param);
        let value = self.param_now(seat.owner, &param);
        info.zip(value)
            .map_or(String::new(), |(i, v)| i.scale.show(v))
    }
    fn hosted_status(&self, p: &Plugin) -> (String, bool) {
        match live::find(p.uid()).map(|i| (i.status(), i)) {
            None if self
                .now
                .session
                .seat_of(p.uid())
                .is_some_and(|s| self.seat_off(s)) =>
            {
                ("Deactivated".into(), false)
            }
            None if !p.approved() => ("Not approved here".into(), true),
            None => ("Not loaded".into(), false),
            Some((Status::Loading, _)) => ("Loading".into(), false),
            Some((Status::Failed(why), _)) => (why, true),
            Some((Status::Running, i)) => {
                let late = i.misses.load(std::sync::atomic::Ordering::Relaxed);
                match late {
                    0 => ("Running".into(), false),
                    n => (format!("Running, {n} late"), false),
                }
            }
        }
    }
    pub(super) fn key_name(&self, key: Key) -> String {
        let s = &self.now.session;
        let track = |id: u16| {
            let mut all = s.tracks.iter();
            all.find(|t| id != 0 && t.lane.routing.id == id)
        };
        match key {
            Key::None => "Nothing".into(),
            Key::Track(id) => track(id).map_or("Missing track".into(), |t| t.lane.name.clone()),
            Key::Bus(id) => s
                .routing
                .bus(id)
                .map_or("Missing bus".into(), |b| b.name.clone()),
            Key::Input(jack) => format!("Input {}", jack.label()),
            Key::Own => "This chain, ahead of its devices".into(),
        }
    }

    /// Why the pages have no such control now.
    pub(super) fn hosted_missing(&self, group: &str, label: &str) -> Option<&'static str> {
        let first = matches!(label, "Page" | "Device");
        match (self.hosted_seat().is_some(), group, label) {
            (true, "Plug-in", "Add plug-in") => Some("It is under Setup once there is a plug-in"),
            (false, "Plug-in", "Add plug-in") => None,
            (false, ..) if !first => Some(NONE),
            _ => None,
        }
    }
    /// Why the actions for the plug-in on show cannot run.
    pub(super) fn hosted_refusal(&self) -> Option<&'static str> {
        let Some((_, _, p)) = self.hosted_seat() else {
            return Some(NONE);
        };
        (!p.approved()).then_some("Approve its file on the Inserts page first")
    }
    pub(super) fn outputs_refusal(&self) -> Option<&'static str> {
        let i = self.now.track;
        let p = self
            .now
            .session
            .tracks
            .get(i)
            .and_then(|t| t.lane.instrument());
        match p.map(|p| p.has().outs.len()) {
            None => Some("Put a plug-in instrument on this track first"),
            Some(0) => Some("This plug-in has no further outputs"),
            Some(n) if self.now.session.outs_of(i) >= n => Some("Every output has a track already"),
            _ => None,
        }
    }
    pub(super) fn capture_refusal(&self) -> Option<&'static str> {
        let l = self.now.session.tracks.get(self.now.track).map(|t| &t.lane);
        let sends = l.is_some_and(|l| l.hosted().iter().any(|x| x.1 && x.2.has().sends));
        let on = self.hosted.capture.is_some();
        (!sends && !on).then_some("No plug-in on this track sends notes")
    }
    pub(super) fn hosted_tools(&self) -> Vec<Tool> {
        const G: &str = "Plug-in";
        let page = self.hosted.page % PAGES.len();
        let now = self.hosted_seat();
        let count = self.hosted_seats().len();
        let mut out = vec![
            tool(G, "Page", PAGES[page], false),
            tool(
                G,
                "Device",
                now.map_or("None".into(), |(_, _, p)| match count {
                    0 | 1 => p.name(),
                    n => format!("{}, one of {n}", p.name()),
                }),
                false,
            ),
        ];
        let Some((seat, on, p)) = now else {
            out.push(tool(G, "Add plug-in", self.sound_channel(), false));
            return out;
        };
        let own = self.now.session.chosen;
        let uid = p.uid();
        let instance = live::find(uid);
        let kept = instance.as_ref();
        match page {
            0 => {
                let (text, bad) = self.hosted_status(p);
                let editing =
                    kept.is_some_and(|i| i.editing.load(std::sync::atomic::Ordering::Relaxed));
                let list = self.hosted.presets.get(&uid);
                let preset = match (list, self.hosted.chosen.get(&uid)) {
                    (Some(l), Some(&at)) if at < l.len() => l[at].name.clone(),
                    (Some(l), _) if l.is_empty() => "None".into(),
                    (Some(l), _) => format!("{} to choose from", l.len()),
                    _ => "Look".into(),
                };
                out.extend([
                    tool(G, "Power", if on { "On" } else { "Off" }, on),
                    tool(
                        G,
                        "Own window",
                        match self.window_refusal(p) {
                            _ if editing => "Open",
                            Some(why) => why,
                            None => "Show",
                        },
                        editing,
                    ),
                    tool("State", "Health", text, bad),
                    tool("State", "Reload", "From the project", false),
                    tool(
                        "State",
                        "Processor",
                        kept.map_or("—".into(), |i| format!("{:.1}%", i.load() * 100.)),
                        false,
                    ),
                    tool(
                        "State",
                        "Latency",
                        format!(
                            "{} frames, {:.1} ms",
                            p.latency(own),
                            f64::from(p.latency(own)) * 1000. / own.f64()
                        ),
                        false,
                    ),
                    tool("Presets", "Preset", preset, false),
                    tool(
                        "Presets",
                        "Load preset",
                        format!(".{}", p.preset_ending()),
                        false,
                    ),
                    tool("Presets", "Save preset", "Music/TrackCraft", false),
                    tool("Presets", "Remove", "Take it off", false),
                    tool("Setup", "Add plug-in", self.sound_channel(), false),
                    tool("Setup", "Move", self.hosted_place(seat), false),
                    tool(
                        "Setup",
                        "Window scale",
                        p.scale.map_or("Screen".into(), |s| format!("{s}%")),
                        p.scale.is_some(),
                    ),
                    tool(
                        "Setup",
                        "Longest tail",
                        match (p.ring, p.tail(session::Rate::FILE)) {
                            (0, _) => "Off".into(),
                            (n, 0) => format!("{n} s"),
                            (n, t) if u64::from(t) > u64::from(n) * RATE as u64 => {
                                format!("{n} s, asks for more")
                            }
                            (n, t) => format!("{n} s, asks {:.1} s", t as f64 / RATE as f64),
                        },
                        p.ring > 0,
                    ),
                ]);
            }
            1 => {
                let banks = p.params().len().div_ceil(BANK).max(1);
                let bank = self.hosted_bank(p);
                let last = self.hosted_param(3);
                let last = last.and_then(|(o, x)| auto::info(&self.now.session, o, &x));
                out.extend([
                    tool(G, "Bank", format!("{} of {banks}", bank + 1), false),
                    tool(
                        G,
                        "Last touched",
                        last.map_or("None yet".into(), |i| i.name),
                        false,
                    ),
                ]);
                let shown = p.params().iter().skip(bank * BANK).take(BANK);
                for (n, x) in shown.enumerate() {
                    let group = if n < 4 {
                        "Parameters"
                    } else {
                        "More parameters"
                    };
                    let curve = address(seat, p, x.id);
                    let moves = self.now.session.steers(seat.owner, &curve);
                    let on = x.bypass && x.value > x.min;
                    let text = self.hosted_value(seat, p, x.id);
                    out.push(tool(group, &x.name, text, moves || on));
                }
            }
            3 => self.hosting_tools(p, &mut out),
            SIDES => self.side_tools(seat, p, &mut out),
            4.. => self.guest_tools(page, p, &mut out),
            _ => {
                let side = Listening::Side(seat, self.side_shown(p));
                let track = match seat.owner {
                    Owner::Track(i) => Some(i),
                    _ => None,
                };
                let outs = p.has().outs.len();
                let used = track.map_or(0, |i| self.now.session.outs_of(i));
                let has = |yes: bool| if yes { "Yes" } else { "No" };
                let cc = CONTROLLERS[self.hosted.control % CONTROLLERS.len()];
                let sent = p.controls.iter().find(|c| c.0 == cc);
                out.extend([
                    tool(
                        "Side-chain",
                        "Listens to",
                        match p.sides().len() {
                            0 => "No such input".into(),
                            _ => self.heard_name(side),
                        },
                        p.tap(self.side_shown(p)).is_some(),
                    ),
                    tool(
                        "Side-chain",
                        "Taken",
                        self.source_place(side),
                        false,
                    ),
                    tool(
                        "Side-chain",
                        "Further outputs",
                        match outs {
                            0 => "None".into(),
                            n => format!("{used} of {n} in use"),
                        },
                        used > 0,
                    ),
                    tool("Side-chain", "Make tracks", "One for each", false),
                    tool("Notes", "Takes notes", has(p.has().hears), false),
                    tool("Notes", "Sends notes", has(p.has().sends), false),
                    tool(
                        "Notes",
                        "Record notes",
                        match &self.hosted.capture {
                            Some(c) => format!("{} so far", c.sent.len()),
                            None => "Start".into(),
                        },
                        self.hosted.capture.is_some(),
                    ),
                    tool(
                        "Notes",
                        "Note effects",
                        track.map_or(0, |i| self.now.session.tracks[i].lane.players.len()),
                        false,
                    ),
                    tool("Controllers", "Controller", auto::control_name(cc), false),
                    tool(
                        "Controllers",
                        "Send it",
                        if sent.is_some() { "On" } else { "Off" },
                        sent.is_some(),
                    ),
                    tool(
                        "Controllers",
                        "Curve",
                        if sent.is_some() { "Show" } else { "—" },
                        false,
                    ),
                    tool("Controllers", "All sent", p.controls.len(), false),
                    tool(
                        "Controllers",
                        "Resting value",
                        sent.map_or("—".into(), |c| c.1.to_string()),
                        false,
                    ),
                ]);
                let room = p.room().filter(|_| stacks(seat, p));
                let moves = p.params().iter().filter(|x| p.has().moves_notes(x.id));
                let moves = moves.count();
                out.extend([
                    tool(
                        "Voice stack",
                        "Stacked voices",
                        room.map_or("—".into(), |r| r.1.to_string()),
                        room.is_some_and(|r| r.1 > 1),
                    ),
                    tool(
                        "Voice stack",
                        "Most voices",
                        match room {
                            Some((1, each)) => format!("1 note x {each}"),
                            Some((notes, each)) => format!("{notes} notes x {each}"),
                            None => "—".into(),
                        },
                        false,
                    ),
                    tool(
                        "Voice stack",
                        "Moved per note",
                        match moves {
                            _ if !p.instrument() => "—".into(),
                            0 => "None".into(),
                            1 => "1 setting".into(),
                            n => format!("{n} settings"),
                        },
                        moves > 0,
                    ),
                ]);
            }
        }
        out
    }
    fn hosted_place(&self, seat: Seat) -> String {
        match seat.spot {
            Spot::Own => {
                let p = self.now.session.plugin(seat);
                match p.is_some_and(Plugin::instrument) {
                    true => "Instrument".into(),
                    false => "Into the chain".into(),
                }
            }
            Spot::Player(i) => format!("Note effect {}", i + 1),
            Spot::Module(id) => {
                let p = self.sound_patch();
                p.and_then(|p| Some((p.index_of(id)?, p.len())))
                    .map_or(String::new(), |(i, n)| format!("{} of {n}", i + 1))
            }
        }
    }
    pub(super) fn sound_channel(&self) -> String {
        match self.sound_owner() {
            Owner::Bus(id) => {
                let bus = self.now.session.routing.bus(id);
                bus.map_or("Bus".into(), |b| b.name.clone())
            }
            _ => format!("Track {}", self.now.track + 1),
        }
    }

    // --------------------------------------------------------------- controls

    pub(super) fn hosted_tool(&mut self, k: usize, d: i32) -> Result<()> {
        self.release()?;
        let d = d.signum();
        if k == 0 {
            self.hosted.page = choices::pick(self.hosted.page, d, PAGES.len(), |i| PAGES[i])?;
            return Ok(());
        }
        let all: Vec<u64> = self.hosted_seats().iter().map(|x| x.2.uid()).collect();
        let Some((seat, on, p)) = self.hosted_seat() else {
            return match k {
                2 => self.add_plugin(),
                _ => anyhow::bail!(NONE),
            };
        };
        let p = &p.clone();
        let (uid, name) = (p.uid(), p.name());
        if k == 1 {
            let names: Vec<String> = self.hosted_seats().iter().map(|x| x.2.name()).collect();
            let at = all.iter().position(|u| *u == uid).unwrap_or(0);
            let row = |i: usize| choices::Row::new(&names[i]).id(all[i]);
            self.hosted.uid = all[choices::pick(at, d, all.len(), row)?];
            self.hosted.bank = 0;
            return Ok(());
        }
        self.hosted.uid = uid;
        match (self.hosted.page, k) {
            (3, _) => self.hosting_tool(p, k, d)?,
            (SIDES, _) => self.side_tool(seat, p, k, d)?,
            (page @ 4.., _) => self.guest_tool(page, seat, p, k, d)?,
            (0, 2) => self.plugin_power(seat, !on)?,
            (0, 3) => self.plugin_window(uid)?,
            (0, 4) => self.status = format!("{name}   •   {}", self.hosted_status(p).0),
            (0, 5) => self.plugin_reload(uid)?,
            (0, 6) => {
                self.status =
                    format!("{name} needs this share of one processor core while it plays");
            }
            (0, 7) => {
                self.status =
                    format!("Everything else waits for {name}, so all tracks stay in step");
            }
            (0, 8) => self.plugin_preset(uid, d)?,
            (0, 9) => {
                let ending = p.preset_ending();
                let dir = panels::folder("Presets")?;
                self.hosted.wanted = Some(uid);
                self.browse(dir)?;
                self.status = format!("Choose a preset for {name}: .{ending} or its own kind");
            }
            (0, 10) => self.plugin_preset_save(uid)?,
            (0, 11) => self.plugin_remove(seat, &name)?,
            (0, 12) => self.add_plugin()?,
            (0, 13) => self.plugin_move(seat, d)?,
            (0, 14) => {
                const SCALES: [Option<u16>; 7] = [
                    None,
                    Some(75),
                    Some(100),
                    Some(125),
                    Some(150),
                    Some(200),
                    Some(300),
                ];
                let name = |s: &Option<u16>| match s {
                    None => "Screen".to_string(),
                    Some(n) => format!("{n}%"),
                };
                let next = choices::turn(&SCALES, &p.scale, d, name)?;
                self.plugin_change(seat, "Window scale", |p| {
                    p.scale = next;
                    // The size that it had was for the other scale.
                    p.sized = None;
                    Ok(())
                })?;
                self.status = "Used when its window opens the next time".into();
            }
            (0, 15) => {
                const TAILS: [u16; 9] = [0, 1, 2, 5, 10, 15, 20, 30, plugins::MAX_RING];
                let at = TAILS.iter().rposition(|t| *t <= p.ring).unwrap_or(0);
                let next = TAILS[choices::pick_to(at, d, TAILS.len(), |i| ring_name(TAILS[i]))?];
                self.plugin_change(seat, "Longest tail", |p| {
                    p.ring = next;
                    Ok(())
                })?;
            }
            (1, 2) => {
                let (all, now) = (p.params(), self.hosted_bank(p));
                let name = |i: usize| {
                    let end = all.len().min((i + 1) * BANK);
                    let first = all.get(i * BANK).map_or("None", |x| &x.name);
                    format!("{} to {end}, from {first}", i * BANK + 1)
                };
                let banks = all.len().div_ceil(BANK).max(1);
                self.hosted.bank = choices::pick(now, d, banks, name)?;
            }
            (1, 3) => {
                let (uid, id) = self.hosted.last.context("Turn a knob of a plug-in first")?;
                self.show_plugin(uid)?;
                self.hosted.page = 1;
                self.hosted_reveal(id);
                let key = self.desk.map.label("control.learn");
                self.status = format!("{key} binds the next knob that moves to it");
            }
            (1, _) => {
                let (owner, param) = self.hosted_param(k).context("Unknown control")?;
                self.hosted_step(owner, param, d)?;
            }
            (2, 2) => self.side_source(seat, p, d)?,
            (2, 3) => self.source_turn_place(Listening::Side(seat, self.side_shown(p)), d)?,
            (2, 4) => {
                let outs: Vec<_> = p.has().outs.iter().map(|o| o.name.clone()).collect();
                self.status = match outs.is_empty() {
                    true => format!("{name} has only one output"),
                    false => format!("{name}   •   {}", outs.join(", ")),
                };
            }
            (2, 5) => self.plugin_outputs()?,
            (2, 6 | 7 | 9) => {
                self.status =
                    "Note effects change the notes of a track before its plug-in instrument \
                     or patch plays them"
                        .into();
            }
            (2, 8) => self.capture_notes()?,
            (2, 10) => {
                let n = CONTROLLERS.len();
                let name = |i: usize| auto::control_name(CONTROLLERS[i]);
                self.hosted.control = choices::pick(self.hosted.control % n, d, n, name)?;
            }
            (2, 11) => {
                ensure!(
                    p.instrument() && seat.spot == Spot::Own,
                    "Controllers go to the instrument of a track"
                );
                let cc = CONTROLLERS[self.hosted.control % CONTROLLERS.len()];
                self.plugin_change(seat, "Controller", |p| {
                    match p.controls.iter().position(|c| c.0 == cc) {
                        Some(at) => drop(p.controls.remove(at)),
                        None => p.controls.push((cc, if cc == 129 { 64 } else { 0 })),
                    }
                    Ok(())
                })?;
            }
            (2, 12) => {
                let (owner, param) = self.hosted_param(14).context("Send it first")?;
                self.automate(owner, param)?;
            }
            (2, 14) => {
                let (owner, param) = self.hosted_param(14).context("Send it first")?;
                ensure!(
                    auto::info(&self.now.session, owner, &param).is_some(),
                    "Send it first"
                );
                self.hosted_step(owner, param, d)?;
            }
            (2, 15) => {
                ensure!(
                    p.room().is_some() && stacks(seat, p),
                    "This plug-in does not say that it can play one key several times"
                );
                let most = MAX_STACK.min(p.has().voices as usize) as i32;
                let next = (p.stack.max(1) as i32 + d).clamp(1, most) as u8;
                self.plugin_change(seat, "Stacked voices", |p| {
                    // One is what a project without the setting has.
                    p.stack = if next == 1 { 0 } else { next };
                    Ok(())
                })?;
            }
            (2, 16) => {
                self.status = match p.room().filter(|_| stacks(seat, p)) {
                    Some((notes, each)) => {
                        format!(
                            "{name} says it has {} voices   •   {notes} at once with {each} each",
                            p.has().voices
                        )
                    }
                    None => format!("{name} does not say how many voices it has for one key"),
                };
            }
            (2, 17) => {
                let has = p.has();
                let names = p.params().iter().filter(|x| has.moves_notes(x.id));
                let names: Vec<_> = names.map(|x| x.name.as_str()).collect();
                self.status = match names.is_empty() {
                    true => format!("{name} moves its parameters for all notes at once"),
                    false => format!(
                        "Modulators move these for each note   •   {}",
                        names.join(", ")
                    ),
                };
            }
            (2, _) => {
                let all = p.controls.iter().map(|c| auto::control_name(c.0));
                let all: Vec<_> = all.collect();
                self.status = match all.is_empty() {
                    true => "No controllers are sent".into(),
                    false => all.join(", "),
                };
            }
            _ => anyhow::bail!("Unknown control"),
        }
        Ok(())
    }
    /// Turn a parameter by a step, or by a tenth of one with Ctrl.
    fn hosted_step(&mut self, owner: Owner, param: Param, d: i32) -> Result<()> {
        let info = auto::info(&self.now.session, owner, &param);
        let info = info.context("This parameter is gone")?;
        let now = auto::read(&self.now.session, owner, &param).unwrap_or(0.);
        if let Some(to) = choices::settings::asked(&info.scale, now) {
            return self.param_moved(owner, param, to?);
        }
        let size = match (info.scale.steps(), self.midi.roll.mods.ctrl) {
            (0, false) => 0.02,
            (0, true) => 0.002,
            (n, _) => 1. / n as f32,
        };
        self.param_moved(owner, param, (now + d as f32 * size).clamp(0., 1.))
    }
    /// Whether such a parameter is one of a few named things.
    pub(super) fn hosted_listed(&self, uid: u64, id: u32) -> bool {
        let s = &self.now.session;
        let p = s.seat_of(uid).and_then(|seat| Some((seat, s.plugin(seat)?)));
        let info = p.and_then(|(seat, p)| auto::info(s, seat.owner, &address(seat, p, id)));
        info.is_some_and(|i| choices::settings::names(&i.scale).is_some())
    }
    /// The same from the inspector: a step, or what was typed.
    pub(super) fn hosted_type(&mut self, uid: u64, id: u32, by: Result<i32, &str>) -> Result<()> {
        let seat = self.now.session.seat_of(uid);
        let seat = seat.context("This plug-in is gone")?;
        let p = self.now.session.plugin(seat).context(NONE)?;
        let param = address(seat, p, id);
        match by {
            Ok(d) => self.hosted_step(seat.owner, param, d),
            // The plug-in knows best what its words mean.
            Err(words) => {
                self.hosted_order(uid, Job::Say(id, words.trim().into()))?;
                self.hosted_touch(uid);
                Ok(())
            }
        }
    }
    /// The control of a parameter, if the plug-in that has it is on show.
    pub(super) fn hosted_find(&mut self, owner: Owner, param: &Param) {
        let Some((seat, _, p)) = self.hosted_seat().filter(|_| self.hosted.open) else {
            return;
        };
        let id = own_id(seat, param).filter(|_| seat.owner.host() == owner.host());
        // The insert of an older project says which plug-in it means.
        let other = matches!(param, Param::Plugin { plugin, .. } if plugin != p.id());
        if let Some(id) = id.filter(|_| !other) {
            self.hosted.page = 1;
            self.hosted_reveal(id);
        }
    }
    fn hosted_reveal(&mut self, id: u32) {
        let at = self.hosted_seat().and_then(|(_, _, p)| {
            let mut all = p.params().iter();
            all.position(|x| x.id == id)
        });
        if let Some(at) = at {
            self.hosted.bank = at / BANK;
            self.refresh_tools(self.desk.height);
            self.panel.focus = Some(4 + at % BANK);
        }
    }

    /// Change what the project has of one plug-in, as one step.
    pub(super) fn plugin_change(
        &mut self,
        seat: Seat,
        label: &str,
        edit: impl FnOnce(&mut Plugin) -> Result<()>,
    ) -> Result<()> {
        self.saying = Some(label.into());
        let done = self.change(|s, _, _| {
            edit(s.plugin_mut(seat).context("This plug-in is gone")?)?;
            audio::routing::check(s)
        });
        self.saying = None;
        done
    }
    pub(super) fn plugin_power(&mut self, seat: Seat, on: bool) -> Result<()> {
        self.change(|s, _, _| s.power_plugin(seat, on))
    }
    /// Show the plug-in's own window, or close it.
    fn plugin_window(&mut self, uid: u64) -> Result<()> {
        let i = self.hosted_instance(uid)?;
        let seat = self.now.session.seat_of(uid).context(NONE)?;
        let p = self.now.session.plugin(seat).context(NONE)?;
        if i.editing.load(std::sync::atomic::Ordering::Relaxed) {
            i.order(Job::CloseEditor);
            return Ok(());
        }
        if self.window_plain(p) {
            let name = p.name();
            let none = !self.habits_want(uid);
            self.plugin_controls(uid)?;
            if none {
                self.status =
                    format!("{name} has no window of its own   •   Its parameters are here");
            }
            return Ok(());
        }
        let wayland = self.plugin_beside_x();
        ensure!(self.window_refusal(p).is_none(), NO_X11);
        i.order(Job::Tell(plugins::offers::Tell::Desk(self.window_desk(p))));
        let place = plugins::Place {
            at: self.window_corner(p.window),
            scale: p.scale.map(|s| f64::from(s) / 100.),
            wayland,
            above: wayland && self.prefs.set.plugins_above,
        };
        let name = p.name();
        i.order(Job::Editor(place, name.clone()));
        self.status = format!("Opening the window of {name}");
        Ok(())
    }
    pub(super) fn plugin_window_now(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let (_, _, p) = self.hosted_seat().context(NONE)?;
        self.plugin_window(p.uid())
    }
    /// Start it again from what the project has, and with it whatever stopped
    /// along with it.
    pub(super) fn plugin_reload(&mut self, uid: u64) -> Result<()> {
        let mut all = vec![uid];
        if let Some(i) = live::find(uid).filter(|i| matches!(i.status(), Status::Failed(_))) {
            let stopped = self.plugins_stopped();
            let others = i.others().into_iter().map(|o| o.0);
            all.extend(others.filter(|o| stopped.contains(o)));
        }
        let restored = self.plugins_restore(&all)?;
        self.plugins_again(&all)?;
        let with = match restored {
            0 => "the settings of the project",
            _ if self.hosted.recovered.contains_key(&uid) => "the settings it had last",
            _ => "the settings from before that, as it stopped again at once",
        };
        self.status = match all.len() {
            1 => format!("Loading it again with {with}"),
            n => format!(
                "Loading it and {} others again, which stopped with it",
                n - 1
            ),
        };
        Ok(())
    }
    /// What plug-ins last told before they stopped goes into the project, as one
    /// step that can be undone. How many had something to tell.
    pub(super) fn plugins_restore(&mut self, all: &[u64]) -> Result<usize> {
        let mut found = vec![];
        for uid in all {
            let i = live::find(*uid).filter(|i| matches!(i.status(), Status::Failed(_)));
            let seat = self.now.session.seat_of(*uid);
            let (Some(i), Some(seat)) = (i, seat) else {
                continue;
            };
            let p = self.now.session.plugin(seat).context(NONE)?;
            match self.hosted.recovered.remove(uid) {
                // That is what it cannot live with.
                Some((t, before)) if t.elapsed() < RELAPSE => found.push((seat, before)),
                _ => {
                    let Some(mut new) = i.last(p) else {
                        continue;
                    };
                    // A control with a curve stays where it was put.
                    for id in self.hosted_curved(seat) {
                        if let Some(old) = p.params().iter().find(|x| x.id == id) {
                            let _ = new.set(id, old.value);
                        }
                    }
                    let now = (Instant::now(), p.clone());
                    self.hosted.recovered.insert(*uid, now);
                    found.push((seat, new));
                }
            }
        }
        if !found.is_empty() {
            let name = match &found[..] {
                [(_, p)] => p.name(),
                _ => "Plug-in".into(),
            };
            self.saying = Some(format!("{name} settings from before it stopped"));
            let done = self.change(|s, _, _| {
                for (seat, new) in &found {
                    *s.plugin_mut(*seat).context("This plug-in is gone")? = new.clone();
                }
                Ok(())
            });
            self.saying = None;
            done?;
        }
        Ok(found.len())
    }
    pub(super) fn plugins_again(&mut self, all: &[u64]) -> Result<()> {
        for uid in all {
            live::retire(*uid);
            let h = &mut self.hosted;
            h.kept.retain(|k| k.of.uid() != *uid);
            h.due.remove(uid);
            h.asked.remove(uid);
        }
        for uid in all {
            self.hosted_instance(*uid)?;
        }
        if !all.is_empty() {
            self.handplay.again();
        }
        if let Some(play) = self.play.as_ref().filter(|_| !all.is_empty()) {
            // The next mix takes the new ones.
            if play.replace_graph(&self.now.session, self.looping)? {
                self.live.base = Some(self.now.session.clone());
                self.hold_on();
            }
        }
        Ok(())
    }
    pub(super) fn plugin_reload_now(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let (_, _, p) = self.hosted_seat().context(NONE)?;
        self.plugin_reload(p.uid())
    }
    fn plugin_remove(&mut self, seat: Seat, name: &str) -> Result<()> {
        self.change(|s, _, _| {
            match (seat.spot, seat.owner.host()) {
                (Spot::Own, Owner::Track(i)) => {
                    let l = s.tracks[i].lane.within_mut(seat.way.path()).context(NONE)?;
                    l.plugin = None;
                    l.bypass = false;
                }
                // Curves name them by position.
                (Spot::Player(n), Owner::Track(i)) => {
                    let lent = s.lend_slots(i);
                    s.tracks[i].remove_player(seat.way, n)?;
                    if lent {
                        s.return_slots(i);
                    }
                }
                (Spot::Module(id), _) => {
                    let sound = sound_of(s, seat)?;
                    let at = sound.index_of(id).context("This plug-in is gone")?;
                    sound.remove(at);
                }
                _ => {}
            }
            Ok(())
        })?;
        self.status = format!("{name} removed   •   Ctrl+Z to undo");
        Ok(())
    }
    fn plugin_move(&mut self, seat: Seat, d: i32) -> Result<()> {
        if seat.spot == Spot::Own {
            return self.plugin_join(seat);
        }
        self.change(|s, _, _| {
            match (seat.spot, seat.owner.host()) {
                (Spot::Player(n), Owner::Track(i)) => {
                    let lent = s.lend_slots(i);
                    let t = &mut s.tracks[i];
                    let last = t.lane.within(seat.way.path()).context(NONE)?.players.len() - 1;
                    let to = (n as i32 + d).clamp(0, last as i32) as usize;
                    t.carry_player(seat.way, n, seat.way, to)?;
                    if lent {
                        s.return_slots(i);
                    }
                }
                (Spot::Module(id), _) => {
                    let sound = sound_of(s, seat)?;
                    let at = sound.index_of(id).context("This plug-in is gone")?;
                    sound.shift(at, d);
                }
                _ => {}
            }
            Ok(())
        })
    }
    /// The effect behind all devices, as older projects have it, becomes the
    /// last one of the chain. It sounds the same there.
    fn plugin_join(&mut self, seat: Seat) -> Result<()> {
        let Owner::Track(i) = seat.owner.host() else {
            anyhow::bail!(NONE);
        };
        let l = self.now.session.tracks[i]
            .lane
            .within(seat.way.path())
            .context(NONE)?;
        ensure!(
            l.plugin.as_ref().is_some_and(|p| !p.instrument()),
            "An instrument has a fixed place, ahead of all devices"
        );
        ensure!(
            l.sound.enabled || l.sound.is_empty(),
            "Turn the track sound on first, or this plug-in would fall silent as well"
        );
        self.saying = Some("Move plug-in into the chain".into());
        let done = self.change(|s, _, _| {
            let l = s.tracks[i].lane.within_mut(seat.way.path()).context(NONE)?;
            let on = !std::mem::take(&mut l.bypass);
            let plugin = l.plugin.take().context(NONE)?;
            let mut m = audio::sound::Module::host(plugin);
            m.on = on;
            l.sound.enabled = true;
            let at = l.sound.insert(None, m)?;
            let module = l.sound.module(at).context(NONE)?.id;
            for m in l
                .modulation
                .list
                .iter_mut()
                .filter(|m| m.home == Home::Plugin)
            {
                m.home = Home::Module(module);
            }
            s.tracks[i].rename(seat.way, &|p| {
                Some(match p {
                    Param::Plugin { id, .. } => Param::Hosted { module, id: *id },
                    p => p.clone(),
                })
            })?;
            Ok(())
        });
        self.saying = None;
        done
    }
    /// All that something can listen to, in the order the controls go through.
    pub(super) fn feeds(&self) -> Vec<Feed> {
        let s = &self.now.session;
        let mut all = vec![Feed::Nothing];
        all.extend((0..s.tracks.len()).map(Feed::Track));
        all.extend(s.routing.buses.iter().map(|b| Feed::Bus(b.id)));
        all
    }
    /// What every control calls it.
    pub(super) fn feed_name(&self, feed: Feed) -> String {
        match feed {
            Feed::Nothing => self.key_name(Key::None),
            Feed::Bus(id) => self.key_name(Key::Bus(id)),
            // It may have no number yet, which only a listener needs.
            Feed::Track(i) => {
                let t = self.now.session.tracks.get(i);
                t.map_or("Missing track".into(), |t| t.lane.name.clone())
            }
        }
    }
    /// Have something on a channel listen to the next track or bus. `put` tells
    /// a project what it listens to.
    pub(super) fn turn_source(
        &mut self,
        owner: Owner,
        was: Option<Tap>,
        d: i32,
        put: &dyn Fn(&mut Session, Option<Tap>) -> Result<()>,
    ) -> Result<()> {
        let s = &self.now.session;
        let all = self.feeds();
        let now = Feed::find(s, was);
        let (pre, first) = was.map_or((false, false), |t| (t.pre, t.first));
        let own = Feed::of(owner);
        let at = all.iter().position(|x| *x == now).unwrap_or(0) as i32;
        // Whatever would feed back into itself is passed over, and named.
        let mut refused = vec![];
        for step in 1..=all.len() as i32 {
            let next = all[(at + d * step).rem_euclid(all.len() as i32) as usize];
            if next == own && next != Feed::Nothing {
                continue;
            }
            let mut draft = s.clone();
            let key = match next {
                Feed::Nothing => Key::None,
                Feed::Bus(id) => Key::Bus(id),
                Feed::Track(i) => audio::routing::track_key(&mut draft, i)?,
            };
            let tap = (key != Key::None).then_some(Tap { key, pre, first });
            put(&mut draft, tap)?;
            if audio::routing::check(&draft).is_err() {
                refused.push(self.key_name(key));
                continue;
            }
            self.change(|s, _, _| {
                *s = draft;
                Ok(())
            })?;
            if !refused.is_empty() {
                self.status = format!(
                    "{} would feed back into itself   •   Passed over",
                    refused.join(", ")
                );
            }
            return Ok(());
        }
        anyhow::bail!("Nothing here can be listened to without feeding back into itself")
    }
    /// Tracks for the further outputs of the selected track's instrument.
    pub(super) fn plugin_outputs(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let track = self.now.track;
        let mut made = vec![];
        self.saying = Some("Output tracks".into());
        let done = self.change(|s, _, _| {
            made = s.spread_outputs(track)?;
            Ok(())
        });
        self.saying = None;
        done?;
        self.status = format!(
            "{} made for the other outputs   •   Ctrl+Z to undo",
            arrange::count(made.len(), "track")
        );
        Ok(())
    }
    /// Effects on everything that goes to the master.
    pub(super) fn mix_effects(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        if self
            .now
            .session
            .routing
            .bus(self.now.session.routing.main)
            .is_none()
        {
            self.saying = Some("Mix effects".into());
            let done = self.change(|s, _, _| s.routing.whole_mix().map(drop));
            self.saying = None;
            done?;
        }
        let main = self.now.session.routing.main;
        self.action(Action::Tab(Tab::Tools(6)))?;
        self.sound_of_bus(Some(main));
        self.hosted.open = true;
        self.refresh_tools(self.desk.height);
        self.status = "The whole mix goes through this bus on its way to the master".into();
        Ok(())
    }

    // ---------------------------------------------------------------- presets

    fn plugin_preset(&mut self, uid: u64, d: i32) -> Result<()> {
        let Some(list) = self.hosted.presets.get(&uid) else {
            let seat = self.now.session.seat_of(uid).context(NONE)?;
            let files = self.now.session.plugin(seat).context(NONE)?.preset_files();
            self.hosted.presets.insert(uid, files);
            self.hosted_order(uid, Job::Presets)?;
            self.status = "Looking for its presets".into();
            return Ok(());
        };
        ensure!(!list.is_empty(), "This plug-in offers no presets");
        let (n, was) = (list.len(), self.hosted.chosen.get(&uid).copied());
        let step = || {
            Ok(match was {
                Some(at) => (at as i32 + d).rem_euclid(n as i32) as usize,
                None if d > 0 => 0,
                None => n - 1,
            })
        };
        let at = choices::choose(was, n, |i| list[i].name.as_str(), step)?;
        let preset = list[at].clone();
        let more = match list.len() < plugins::presets::MOST {
            true => "",
            false => " and more that are not listed",
        };
        self.hosted.chosen.insert(uid, at);
        self.status = format!("{} of {n}{more}   •   {}", at + 1, preset.name);
        self.plugin_preset_load(uid, preset)
    }
    pub(super) fn plugin_preset_now(&mut self, d: i32) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        let (_, _, p) = self.hosted_seat().context(NONE)?;
        self.plugin_preset(p.uid(), d)
    }
    /// What plug-ins that are running offer, and a number that is another one
    /// when that has changed.
    pub(super) fn hosted_offers(&self) -> (u64, Vec<(&Plugin, &[Preset])>) {
        let all = &self.hosted.presets;
        let number = |(uid, l): (&u64, &Vec<Preset>)| (uid ^ (l.len() as u64 + 1)) >> 1;
        let sum = all.iter().map(number).sum();
        let mine = all.iter().filter_map(|(uid, l)| {
            let seat = self.now.session.seat_of(*uid)?;
            Some((self.now.session.plugin(seat)?, &l[..]))
        });
        (sum, mine.collect())
    }
    /// Show a file that nobody has approved yet, so that `Trust & run` puts it
    /// on this channel.
    pub(super) fn plugin_offer(&mut self, path: PathBuf, owner: Owner) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        self.show_control(controls::Sheet::Inserts, "Files", "File")?;
        self.hosted.adding = Some((owner, None));
        self.hosted.within = None;
        self.mix_choose(path)
    }
    /// The place among the devices of a track that it is meant for.
    pub(super) fn plugin_there(&mut self, at: Option<(usize, Way, Item)>) {
        self.hosted.within = at.map(|(track, way, item)| Within {
            track,
            way,
            item,
            to: Where::Behind,
            seat: None,
        });
    }
    /// The same for a gap in the row of devices.
    pub(super) fn plugin_seat(&mut self, seat: DeviceSeat) {
        self.hosted.within = Some(Within {
            track: seat.track,
            way: seat.way,
            item: Item::Instrument,
            to: Where::Behind,
            seat: Some(seat),
        });
    }
    /// The same for the place of a device that is there.
    pub(super) fn plugin_instead(
        &mut self,
        site: session::preset::Site,
        which: session::preset::rack::Which,
    ) -> Result<()> {
        let l = self.lane_of(site).context(NONE)?;
        let item = super::browser::take::row_of(l, which).context(NONE)?;
        let Owner::Track(track) = site.owner else {
            anyhow::bail!("Choose a device of a track");
        };
        self.hosted.within = Some(Within {
            track,
            way: site.way,
            item,
            to: Where::Instead,
            seat: None,
        });
        Ok(())
    }
    pub(super) fn plugin_twin(&self, p: &Plugin) -> Option<(PathBuf, String)> {
        self.census().twin(p).map(|t| (t.path, t.id))
    }
    pub(super) fn plugin_preset_load(&mut self, uid: u64, preset: Preset) -> Result<()> {
        use plugins::presets::From;
        let seat = self.now.session.seat_of(uid).context(NONE)?;
        let p = self.now.session.plugin(seat).context(NONE)?;
        if let From::File(path, None) = &preset.from {
            if let Loaded::State(state) = p.read_preset(path)? {
                return self.plugin_state(uid, &state);
            }
        }
        self.hosted_begin();
        self.hosted_order(uid, Job::Preset(preset))
    }
    fn plugin_state(&mut self, uid: u64, state: &[u8]) -> Result<()> {
        self.hosted_begin();
        self.hosted_order(uid, Job::Take(state.to_vec()))?;
        self.hosted_touch(uid);
        Ok(())
    }
    /// A chosen or dropped file, if it is a preset for the plug-in on show.
    pub(super) fn plugin_preset_file(&mut self, path: &Path) -> Result<bool> {
        let listed = self.hosted.wanted.take();
        let listed = listed.filter(|_| self.panel.browser.is_some());
        let shown = match self.hosted_open() {
            true => self.hosted_seat().map(|x| x.2.uid()),
            false => None,
        };
        let Some(uid) = listed.or(shown) else {
            return Ok(false);
        };
        let seat = self.now.session.seat_of(uid).context(NONE)?;
        let p = self.now.session.plugin(seat).context(NONE)?;
        let sound = path.extension().and_then(|x| x.to_str()).is_some_and(|x| {
            let known = ["wav", "flac", "aif", "aiff", "mp3", "ogg", "opus", "m4a"];
            known.contains(&x) || ["mid", "midi", "tcs"].contains(&x)
        });
        if listed.is_none() && sound {
            return Ok(false);
        }
        match p.read_preset(path)? {
            Loaded::State(state) => self.plugin_state(uid, &state)?,
            Loaded::Own(preset) => {
                self.hosted_begin();
                self.hosted_order(uid, Job::Preset(preset))?;
            }
        }
        if listed.is_some() {
            self.panel.browser = None;
            self.show_plugin(uid)?;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        self.status = format!("Loading {name}");
        Ok(true)
    }
    /// The file list shows everything that could be a preset.
    pub(super) fn hosted_wants(&self, path: &Path) -> bool {
        let known = |uid| {
            let seat = self.now.session.seat_of(uid);
            seat.and_then(|s| self.now.session.plugin(s))
        };
        let p = self.hosted.wanted.and_then(known);
        p.is_some_and(|p| {
            let ending = path.extension().and_then(|x| x.to_str());
            let own = p.preset_ending();
            // Only the plug-in knows the files of a CLAP.
            path.is_file() && (ending == Some(own) || own == "clap-preset" && ending.is_some())
        })
    }
    /// The parameter that was last turned in a plug-in's own window.
    pub(super) fn hosted_touched(&self) -> Option<(Owner, Param)> {
        let (uid, id) = self.hosted.last?;
        self.hosted_setting(uid, id)
    }
    /// A setting of a plug-in by the plug-in's lasting number.
    pub(super) fn hosted_setting(&self, uid: u64, id: u32) -> Option<(Owner, Param)> {
        let seat = self.now.session.seat_of(uid)?;
        let p = self.now.session.plugin(seat)?;
        Some((seat.owner, address(seat, p, id)))
    }
    /// Save its sound as a preset. One that runs is asked for the settings that
    /// belong into one, which can be fewer than a project keeps.
    fn plugin_preset_save(&mut self, uid: u64) -> Result<()> {
        let runs = live::find(uid).filter(|i| i.status() == Status::Running);
        if let Some(i) = runs {
            self.hosted.keeping = Some((uid, Instant::now()));
            i.order(Job::Keep);
            self.status = format!("Asking {} for its settings", i.label);
            return Ok(());
        }
        let seat = self.now.session.seat_of(uid).context(NONE)?;
        // The file has no place for parameters beside it.
        let p = self.now.session.plugin(seat).context(NONE)?;
        ensure!(
            p.params().iter().all(|p| p.value == p.base),
            "Show its window or play first, so that it can hand over its settings"
        );
        let path = self.plugin_preset_write(uid, None)?;
        self.status = format!("Saved   •   {}", path.display());
        Ok(())
    }
    /// Write a preset file, from this state or from the one of the project.
    fn plugin_preset_write(&mut self, uid: u64, state: Option<plugins::State>) -> Result<PathBuf> {
        let seat = self.now.session.seat_of(uid).context(NONE)?;
        let p = self.now.session.plugin(seat).context(NONE)?;
        let data = p.preset_file(state.as_ref())?;
        let clean = |c: char| if c.is_alphanumeric() { c } else { '_' };
        let name: String = p.name().chars().map(clean).collect();
        let dir = panels::folder("Presets")?;
        let ending = p.preset_ending();
        let path = (1..10_000)
            .map(|n| dir.join(format!("{name}-{n:02}.{ending}")))
            .find(|p| !p.exists())
            .context("Too many presets of this plug-in")?;
        session::atomic_file(&path, false, |f| {
            use std::io::Write;
            Ok(f.write_all(&data)?)
        })?;
        // It is one of those to choose from now.
        if let Some(list) = self.hosted.presets.get_mut(&uid) {
            list.push(Preset {
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                from: plugins::presets::From::File(path.clone(), None),
            });
        }
        Ok(path)
    }

    // --------------------------------------------------------------- new ones

    /// Choose a file on the Inserts page for the channel on show here.
    pub(super) fn add_plugin(&mut self) -> Result<()> {
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        ensure!(!self.now.session.tracks.is_empty(), commands::NO_TRACKS);
        let here = self.plugin_here();
        let within = self.plugin_chain(here);
        let name = self.sound_channel();
        self.show_control(controls::Sheet::Inserts, "Files", "File")?;
        self.hosted.adding = Some(here);
        self.hosted.within = within;
        if !self.mix_has_files() {
            self.mix_find()?;
        }
        self.status = format!("Choose a file, then Trust & run puts it on {name}");
        Ok(())
    }
    /// The channel on show, and the module there that a new one comes behind.
    fn plugin_here(&self) -> (Owner, Option<u16>) {
        let after = match (self.hosted_open(), self.hosted_seat()) {
            (true, Some((seat, ..))) => match seat.spot {
                Spot::Module(id) => Some(id),
                _ => None,
            },
            _ => None,
        };
        (self.sound_owner(), after)
    }
    /// The chain on show, if that is not the one of the track itself.
    fn plugin_chain(&self, (owner, after): (Owner, Option<u16>)) -> Option<Within> {
        let way = self.way();
        let Owner::Track(track) = owner else {
            return None;
        };
        let last = self.lane().and_then(|l| l.sound.modules.last());
        let item = after
            .or(last.map(|m| m.id))
            .map_or(Item::Instrument, Item::Module);
        (way != Way::default()).then_some(Within {
            track,
            way,
            item,
            to: Where::Behind,
            seat: None,
        })
    }
    /// Check one plug-in of a file, and put it on the channel on show.
    pub(super) fn plugin_add_found(&mut self, path: PathBuf, id: String) -> Result<()> {
        let here = self.plugin_here();
        let within = self.plugin_chain(here);
        self.mix_check(path, id)?;
        self.hosted.adding = Some(here);
        self.hosted.within = within;
        Ok(())
    }
    /// Where the plug-in that is being checked belongs.
    pub(super) fn plugin_goal(&self, track: usize) -> Owner {
        if let Some(w) = self
            .hosted
            .within
            .filter(|w| w.track < self.now.session.tracks.len())
        {
            return Owner::Track(w.track);
        }
        let owner = self.hosted.adding.map(|a| a.0);
        let bus = owner
            .filter(|o| matches!(o, Owner::Bus(id) if self.now.session.routing.bus(*id).is_some()));
        bus.unwrap_or(Owner::Track(track))
    }
    /// Put a checked plug-in on a channel, or in place of the one from the same
    /// file that was put there just before.
    pub(super) fn plugin_place(&mut self, owner: Owner, plugin: Plugin, again: bool) -> Result<()> {
        let old = self.hosted.placed.filter(|_| again);
        let old = old.and_then(|uid| self.now.session.seat_of(uid));
        let after = self
            .hosted
            .adding
            .filter(|a| a.0 == owner)
            .and_then(|a| a.1);
        let mut within = self
            .hosted
            .within
            .filter(|w| Owner::Track(w.track) == owner);
        if let (None, Some(seat), Owner::Track(track)) = (within, old, owner) {
            let (way, item, to) = (seat.way, seat_item(seat), Where::Behind);
            let deep = seat.owner == owner && way != Way::default();
            within = deep.then_some(Within {
                track,
                way,
                item,
                to,
                seat: None,
            });
        }
        if let Some(within) = within {
            return self.plugin_place_within(within, plugin, old);
        }
        let mut new = None;
        self.saying = Some(format!("Insert {}", plugin.name()));
        let done = self.change(|s, _, _| {
            let mut after = after;
            if let Some(seat) = old.filter(|o| o.owner == owner && o.way == Way::default()) {
                match (seat.spot, owner) {
                    (Spot::Module(id), _) => {
                        let sound = match owner {
                            Owner::Bus(b) => {
                                let at = s.routing.index(b).context("This bus is gone")?;
                                &mut s.routing.buses[at].effects
                            }
                            Owner::Track(i) | Owner::Clip(i, _) => &mut s.tracks[i].lane.sound,
                            Owner::Slot(..) => anyhow::bail!("This plug-in is gone"),
                        };
                        let at = sound.index_of(id).context("This plug-in is gone")?;
                        let before = at.checked_sub(1).and_then(|i| sound.module(i));
                        after = before.map(|m| m.id);
                        sound.remove(at);
                    }
                    (Spot::Player(n), Owner::Track(i)) => {
                        s.tracks[i].lane.players.remove(n);
                    }
                    (Spot::Own, Owner::Track(i)) => s.tracks[i].lane.plugin = None,
                    _ => {}
                }
            }
            let sound = match owner {
                Owner::Bus(b) => s.routing.bus(b).map(|b| &b.effects),
                Owner::Track(i) | Owner::Clip(i, _) => s.tracks.get(i).map(|t| &t.lane.sound),
                Owner::Slot(..) => None,
            };
            let at = after.and_then(|id| sound?.index_of(id));
            let seat = hosted::insert(s, owner, plugin, at)?;
            new = s.plugin(seat).map(|p| p.uid());
            audio::routing::check(s)
        });
        self.saying = None;
        done?;
        self.hosted.placed = new;
        if let Some(uid) = new {
            self.hosted.uid = uid;
        }
        Ok(())
    }
    /// Choose a file for a place among the devices of the selected track.
    pub(super) fn add_plugin_at(&mut self, way: Way, item: Item, to: Where) -> Result<()> {
        self.sound_of_bus(None);
        self.add_plugin()?;
        let track = self.now.track;
        self.hosted.within = Some(Within {
            track,
            way,
            item,
            to,
            seat: None,
        });
        let name = match to {
            Where::Instead => "in its place",
            Where::Inside => "into this chain",
            _ => "behind the chosen device",
        };
        self.status = format!("Choose a file, then Trust & run puts it {name}");
        Ok(())
    }
    fn plugin_place_within(
        &mut self,
        w: Within,
        mut plugin: Plugin,
        old: Option<Seat>,
    ) -> Result<()> {
        plugin.renew();
        let uid = plugin.uid();
        let old = old.filter(|o| o.owner == Owner::Track(w.track));
        let same = old.filter(|o| {
            let p = self.now.session.plugin(*o);
            p.is_some_and(|p| hosted::role(p) == hosted::role(&plugin))
        });
        self.now.track = w.track;
        if let (Where::Instead, None) = (w.to, old) {
            // What would be lost is told first.
            let at = match w.item {
                // For a layer that is what plays in it.
                Item::Cell(id) if hosted::role(&plugin) == hosted::Role::Instrument => {
                    let way = w.way.then(id);
                    let t = self.now.session.tracks.get(w.track).context(NONE)?;
                    let l = t.lane.within(way.path()).context(NONE)?;
                    let own = l.plugin.is_some();
                    (way, if own { Item::Plugin } else { Item::Instrument })
                }
                item => (w.way, item),
            };
            let found = self.device_in(w.track, at).context(NONE)?;
            ensure!(
                super::nest::swap::matches(found.1, &plugin),
                "This plug-in does something else than the device there"
            );
            self.hosted.placed = Some(uid);
            self.hosted.uid = uid;
            return self.swap_ready(super::nest::swap::Pending::hosted(found, plugin));
        }
        let label = format!("Insert {}", plugin.name());
        let placed = self.hosted.placed;
        self.nest_change(&label, |t, around| {
            if let Some(seat) = same {
                // Another one from the same file.
                let mut plugin = Some(plugin);
                let l = t.lane.within_mut(seat.way.path()).context(NONE)?;
                l.hosted_mut(&mut |p| {
                    if placed == Some(p.uid()) {
                        plugin.take().into_iter().for_each(|new| *p = new);
                    }
                });
                return Ok(Some((seat.way, seat_item(seat))));
            }
            if let Some(seat) = old {
                super::nest::edits::remove(t, seat.way, seat_item(seat))?;
            }
            if let Some(seat) = w.seat {
                return t.seat_plugin(seat, plugin, around.pace()).map(Some);
            }
            t.put_plugin(w.way, w.item, w.to, plugin, around.pace())
                .map(Some)
        })?;
        self.hosted.placed = Some(uid);
        self.hosted.uid = uid;
        Ok(())
    }
    /// A file was approved that plug-ins of the project have waited for. They get
    /// going with the settings that they have. False if there are none.
    pub(super) fn plugin_waited(&mut self, list: &[Plugin]) -> Result<bool> {
        let mut found = vec![];
        for (seat, _, p) in self.now.session.seats() {
            let same = list.iter().find(|x| x.id() == p.id());
            let silent =
                live::find(p.uid()).is_none_or(|i| matches!(i.status(), Status::Failed(_)));
            if let Some(new) = same.filter(|x| silent && (x.path() == p.path() || !p.approved())) {
                if self.hosted.waiting.contains(&p.uid()) {
                    found.push((seat, p.uid(), new.clone()));
                }
            }
        }
        self.hosted.waiting.clear();
        if found.is_empty() {
            return Ok(false);
        }
        // Those that were only switched off until now go on again.
        let settled = found.iter().all(|(seat, _, new)| {
            let p = self.now.session.plugin(*seat);
            p.is_some_and(|p| p.path() == new.path() && !p.held)
        });
        if !settled {
            self.saying = Some(format!("Approve {}", found[0].2.name()));
            let done = self.change(|s, _, _| {
                for (seat, _, new) in &found {
                    let p = s.plugin_mut(*seat).context(NONE)?;
                    let held = p.held;
                    p.found(new);
                    if held {
                        s.power_plugin(*seat, true)?;
                    }
                }
                Ok(())
            });
            self.saying = None;
            done?;
        }
        for (_, uid, _) in &found {
            self.plugin_reload(*uid)?;
        }
        self.status = format!("{} approved and ready", found[0].2.name());
        Ok(true)
    }
    /// Remember which plug-ins cannot run yet, ahead of approving a file.
    pub(super) fn plugin_waits(&mut self) {
        let all = self.now.session.seats().into_iter();
        let waiting = all.filter(|(_, _, p)| !p.approved()).map(|x| x.2.uid());
        self.hosted.waiting = waiting.collect();
        self.hosted.exchanging = None;
    }
    pub(super) fn plays_notes(&self, owner: Owner) -> bool {
        match owner {
            Owner::Track(i) => {
                let track = self.now.session.tracks.get(i);
                track.is_some_and(|t| t.sequence().is_ok())
            }
            _ => false,
        }
    }
    /// Whether a channel can have this plug-in at all.
    pub(super) fn plugin_fits(&self, owner: Owner, p: &Plugin) -> bool {
        hosted::role(p) == Role::Effect || self.plays_notes(owner)
    }
    /// What a new plug-in is best put on: a channel that plays notes and has
    /// nobody to play them needs an instrument, and every other one an effect.
    pub(super) fn plugin_suits(&self, owner: Owner, p: &Plugin) -> bool {
        let played = match owner {
            Owner::Track(i) => {
                let own = self.now.session.tracks[i].lane.plugin.as_ref();
                own.is_some_and(Plugin::instrument)
            }
            _ => false,
        };
        (hosted::role(p) != Role::Effect) == (self.plays_notes(owner) && !played)
    }

    // -------------------------------------------------------- live playing

    /// Play on the plug-in instrument of the selected track, or on those in its
    /// container. False if something else has to be heard, too, or none runs.
    pub(super) fn hosted_play(&mut self, message: LiveMidi) -> bool {
        let track = self.now.session.tracks.get(self.now.track);
        let lanes = track.map(|t| t.lane.lanes()).unwrap_or_default();
        let mut players = lanes.iter().filter(|l| l.rigged().is_none());
        let hosted = lanes.iter().any(|l| l.instrument().is_some());
        let alone = players.all(|l| l.instrument().is_some());
        let Some(play) = self.play.as_ref().filter(|p| hosted && !p.done()) else {
            return false;
        };
        let mut bytes = bytes_of(message);
        match (message, &mut bytes) {
            (
                LiveMidi::Lift {
                    channel,
                    key,
                    velocity,
                },
                _,
            ) => self.hosted.lift = Some((channel, key, velocity)),
            (LiveMidi::Off { channel, key }, Some(bytes)) => {
                let lift = self.hosted.lift.take();
                let mine = lift.filter(|l| (l.0, l.1) == (channel, key));
                bytes[2] = mine.map_or(0, |l| l.2 & 127);
            }
            _ => {}
        }
        if let Some(bytes) = bytes {
            play.midi(self.now.track, bytes);
        }
        alone
    }
    /// Hand a parameter that was moved here to its instance.
    pub(super) fn hosted_hear(&self, owner: Owner, param: &Param) {
        let all = self.now.session.seats();
        for (seat, _, p) in all.iter().filter(|x| x.0.owner == owner.host()) {
            let Some(id) = own_id(*seat, param) else {
                continue;
            };
            let value = p.params().iter().find(|x| x.id == id).map(|x| x.value);
            if let (Some(i), Some(value)) = (live::find(p.uid()), value) {
                i.set(id, value);
            }
        }
    }
    /// Every instance gets the settings that the project has. True if nothing
    /// else has changed since the mix was made, so it can go on as it is.
    pub(super) fn hosted_follow(&mut self) -> bool {
        self.now.session.settle_plugins();
        for (_, _, p) in self.now.session.seats() {
            if let Some(i) = live::find(p.uid()) {
                i.follow(p);
            }
        }
        let (Some(play), Some(base)) = (&self.play, &self.live.base) else {
            return false;
        };
        if play.done() || base.tracks.len() != self.now.session.tracks.len() {
            return false;
        }
        let (old, new) = (base.seats(), self.now.session.seats());
        let known = old.iter().zip(&new);
        let same = old.len() == new.len()
            && known
                .clone()
                .all(|(a, b)| (a.0, a.1) == (b.0, b.1) && b.2.alike(a.2));
        if !same || known.clone().all(|(a, b)| a.2 == b.2) {
            return false;
        }
        let mut plain = self.now.session.clone();
        for (seat, _, p) in &old {
            if let Some(to) = plain.plugin_mut(*seat) {
                *to = (*p).clone();
            }
        }
        if !sound::device::unchanged(base, &plain) {
            return false;
        }
        self.live.base = Some(self.now.session.clone());
        true
    }

    // ------------------------------------------------- what the plug-ins say

    /// Something in a plug-in begins to change on its own.
    pub(super) fn hosted_begin(&mut self) {
        let fresh = self
            .hosted
            .base
            .as_ref()
            .is_none_or(|b| b.id != self.now.id);
        if fresh {
            self.hosted.base = Some(self.now.clone());
        }
    }
    pub(super) fn hosted_touch(&mut self, uid: u64) {
        self.hosted.due.insert(uid, Instant::now() + REST);
    }
    pub(super) fn hosted_tick(&mut self) {
        // A place is meant for the next file, not for one much later.
        if self.tab != Tab::Tools(5) && self.mix.pending.is_none() {
            self.hosted.within = None;
        }
        self.plugs_tick();
        let now = Instant::now();
        let look = self
            .hosted
            .looked
            .is_none_or(|t| now - t > Duration::from_millis(250));
        if look {
            self.hosted.looked = Some(now);
            let mut found = vec![];
            for (seat, _, p) in self.now.session.seats() {
                if !self.seat_off(seat) {
                    found.extend(live::find(p.uid()));
                }
            }
            for i in &found {
                self.hosted_keep(i);
            }
            // The one on show runs, so that its values come in its own words.
            let shown = self.hosted_seat().filter(|_| self.hosted_open());
            let shown = shown.filter(|x| x.2.approved() && !self.seat_off(x.0));
            let shown = shown.map(|x| x.2.uid());
            if let Some(uid) = shown.filter(|uid| live::find(*uid).is_none()) {
                let _ = self.hosted_instance(uid);
            }
            self.guests_introduce();
            self.hosted.kept.retain_mut(|k| {
                if found.iter().any(|i| Arc::ptr_eq(i, &k.of)) {
                    k.seen = now;
                }
                now - k.seen < LINGER
            });
        }
        self.hosted_listen();
        // Nothing is fetched from under a hand.
        let held = &self.hosted.held;
        let due = self.hosted.due.iter();
        let due = due.filter(|(uid, t)| **t <= now && !held.iter().any(|x| x.0 == **uid));
        let due: Vec<u64> = due.map(|x| *x.0).collect();
        for uid in due {
            self.hosted.due.remove(&uid);
            if let Some(i) = live::find(uid).filter(|i| !matches!(i.status(), Status::Failed(_))) {
                self.hosted.asked.insert(uid, now);
                i.order(Job::Save);
            }
        }
        if self.hosted.capture.is_some() && self.play.is_none() {
            if let Err(e) = self.capture_notes() {
                self.status = format!("{e:#}");
            }
        }
        if let (Some(c), Some(play)) = (&mut self.hosted.capture, &self.play) {
            c.sent.extend(play.sent());
        }
    }
    fn hosted_listen(&mut self) {
        let all: Vec<_> = self.hosted.kept.iter().map(|k| k.of.clone()).collect();
        for i in all {
            for word in i.listen() {
                self.hosted_word(&i, word);
            }
        }
    }
    fn hosted_word(&mut self, i: &Arc<Instance>, word: Word) {
        let uid = i.uid();
        // One that has been replaced has nothing to say any more, but where its
        // window was.
        if live::find(uid).is_some_and(|x| !Arc::ptr_eq(&x, i)) {
            let at = match word {
                Word::News(News::Closed(at)) => at,
                Word::News(News::Failed(_)) | Word::Failed(_) => None,
                _ => return,
            };
            if self.hosted.moving.remove(&uid) {
                let seat = self.now.session.seat_of(uid);
                let p = seat.and_then(|s| self.now.session.plugin_mut(s));
                if let Some(p) = p.filter(|_| at.is_some()) {
                    p.window = at;
                }
                if let Err(e) = self.plugin_window(uid) {
                    self.status = format!("{}: {e:#}", i.label);
                }
            }
            return;
        }
        if let Word::Saved(..) = &word {
            self.hosted.asked.remove(&uid);
        }
        let Some(seat) = self.now.session.seat_of(uid) else {
            return;
        };
        let name = i.label.clone();
        match word {
            Word::News(News::Begin(id)) => {
                self.hosted.held.push((uid, id));
                self.hosted.last = Some((uid, id));
            }
            Word::News(News::Set(id, value)) => {
                let _ = self.hosted_moved(seat, uid, id, value);
            }
            Word::News(News::End(id)) => {
                self.hosted.held.retain(|h| *h != (uid, id));
                self.hosted_let_go(seat, id);
                self.hosted_touch(uid);
            }
            Word::News(News::Dirty | News::Values) => {
                self.hosted_begin();
                self.hosted_touch(uid);
            }
            Word::News(News::Rescan) => i.order(Job::Params),
            Word::Opened(_) | Word::News(News::Latency(_)) => {
                let has = i.has();
                let Some(p) = self.now.session.plugin_mut(seat) else {
                    return;
                };
                let moved = p.latency(i.rate()) != has.latency;
                let before = (p.side_bits(), p.taps().collect::<Vec<_>>());
                p.note_at(has, i.rate());
                // Inputs that came, went or changed places while it runs.
                let sides = before != (p.side_bits(), p.taps().collect::<Vec<_>>());
                if moved || sides {
                    self.handplay.again();
                }
                if (moved || sides) && self.play.is_some() {
                    self.status = match moved {
                        true => format!("{name} has another latency. The mix follows"),
                        false => format!("{name} has other side inputs. The mix follows"),
                    };
                    if let Err(e) = self.rebuild() {
                        self.status = format!("{e:#}");
                    }
                }
            }
            Word::Params(params) => {
                if let Some(p) = self.now.session.plugin_mut(seat) {
                    p.learn(params);
                    i.agree(p);
                }
                self.status = format!("{name} has other parameters now");
            }
            Word::Saved(params, state) => self.hosted_saved(i, seat, params, state),
            Word::Offers => {
                // Names of keys may be on the pads and in the roll.
                self.midi.pads_changed();
            }
            Word::Menu(param, items) => {
                if let Err(e) = self.guest_menu_came(uid, param, items) {
                    self.status = format!("{name}: {e:#}");
                }
            }
            Word::Kept(state) => {
                if self.hosted.keeping.take_if(|k| k.0 == uid).is_some() {
                    self.status = match self.plugin_preset_write(uid, Some(state)) {
                        Ok(path) => format!("Saved   •   {}", path.display()),
                        Err(e) => format!("{name}: {e:#}"),
                    };
                }
            }
            Word::Meant(id, words, value) => {
                if let Err(e) = self.strand_meant((uid, id), &words, value) {
                    self.status = format!("{name}: {e:#}");
                }
            }
            // What follows from these comes as a word of its own.
            Word::News(News::Offers | News::Shape | News::Texts | News::Menu(_)) => {}
            Word::News(News::Exclusive(..)) => {}
            Word::News(News::Clear(id)) => {
                let deed = plugins::offers::Deed::ClearCurve;
                let _ = self.guest_deed(uid, id, deed);
            }
            Word::News(News::Do(id, deed)) => {
                if let Err(e) = self.guest_deed(uid, id, deed) {
                    self.status = format!("{name}: {e:#}");
                }
            }
            Word::News(News::Page(page)) => self.guest_page(seat, uid, page),
            Word::News(News::Tail(_)) => {
                // The song may end later for it. The mix that plays goes on.
                let has = i.has();
                if let Some(p) = self.now.session.plugin_mut(seat) {
                    p.note_at(has.clone(), i.rate());
                }
                if let Some(p) = self.live.base.as_mut().and_then(|b| b.plugin_mut(seat)) {
                    p.note_at(has, i.rate());
                }
            }
            Word::News(News::Said(how, words)) => {
                if how >= 2 {
                    self.status = format!("{name}: {words}");
                }
            }
            Word::Presets(mut list) => {
                let files = self.hosted.presets.entry(uid).or_default();
                list.append(files);
                *files = list;
                self.status = match files.len() {
                    0 => format!("{name} offers no presets"),
                    n => format!("{name} has {}", arrange::count(n, "preset")),
                };
                if self.hosted.guests.listing.take_if(|x| *x == uid).is_some() {
                    if let Err(e) = self.guest_presets_listed(uid) {
                        self.status = format!("{e:#}");
                    }
                }
            }
            Word::Editor(Ok(())) => self.status = format!("{name} is open in its own window"),
            Word::Editor(Err(e)) => {
                // Its parameters can always be shown.
                let shown =
                    self.hosted_open() && self.hosted_seat().is_some_and(|x| x.2.uid() == uid);
                if shown {
                    let _ = self.plugin_controls(uid);
                }
                self.status = format!("{name}: {e}");
            }
            Word::News(News::Key(n)) => {
                if let Err(e) = self.guest_key(n as usize) {
                    self.status = format!("{e:#}");
                }
            }
            Word::News(News::Sized(w, h)) => {
                if let Some(p) = self.now.session.plugin_mut(seat) {
                    p.sized = Some((w, h));
                }
            }
            Word::Problem(e) => self.status = format!("{name}: {e}"),
            Word::News(News::Closed(at)) => {
                if let Some(p) = self.now.session.plugin_mut(seat).filter(|_| at.is_some()) {
                    p.window = at;
                }
                self.hosted_begin();
                self.hosted_touch(uid);
            }
            Word::News(News::Failed(e)) | Word::Failed(e) => {
                self.hosted.held.retain(|h| h.0 != uid);
                self.hosted.due.remove(&uid);
                self.hosted.asked.remove(&uid);
                // Whoever took it along is the one to read about.
                if !(i.taken_along() && self.status.contains(" stopped: ")) {
                    self.status = format!(
                        "{name} stopped: {e}   •   Reload brings it back, the rest goes on"
                    );
                }
            }
        }
    }
    /// A knob was turned in the plug-in. The project has it at once.
    fn hosted_moved(&mut self, seat: Seat, uid: u64, id: u32, value: f64) -> Result<()> {
        let p = self.now.session.plugin(seat).context(NONE)?;
        let old = p.params().iter().find(|x| x.id == id);
        let old = old.context("Unknown parameter")?.value;
        let param = address(seat, p, id);
        self.hosted.last = Some((uid, id));
        let held = self.hosted.held.contains(&(uid, id));
        if self.strand_writes(seat.owner) {
            // A pass writes it down, and leaves the control where it was.
            let mut draft = self.now.session.clone();
            draft.plugin_mut(seat).context(NONE)?.set(id, value)?;
            if let Some(v) = auto::read(&draft, seat.owner, &param) {
                self.arrange.strands.touched = Some((seat.owner, param.clone()));
                let how = if held {
                    envelope::Hold::Drag
                } else {
                    envelope::Hold::Brief
                };
                self.take_hold(seat.owner, param, v, how);
            }
            return Ok(());
        }
        // Only a hand takes a parameter from its curve. While that plays, some
        // plug-ins tell its values back.
        let hand = held || self.play.is_none();
        let leaves = hand && self.now.session.steers(seat.owner, &param);
        if old == value && !leaves {
            return Ok(());
        }
        self.hosted_begin();
        self.now
            .session
            .plugin_mut(seat)
            .context(NONE)?
            .set(id, value)?;
        self.hosted_touch(uid);
        if self.play.is_some() {
            // Nothing for the mix to do, as the plug-in has it already.
            if let Some(p) = self.live.base.as_mut().and_then(|b| b.plugin_mut(seat)) {
                let _ = p.set(id, value);
            }
        }
        let info = auto::info(&self.now.session, seat.owner, &param);
        if let Some(info) = info {
            let v = info.scale.norm(value);
            self.status = format!("{}   •   {}", info.label(), info.scale.show(v));
        }
        if leaves {
            self.strand_hand(seat.owner, param);
        } else {
            self.hosted_stand(seat.owner, &param);
            if hand {
                self.arrange.strands.touched = Some((seat.owner, param));
            }
        }
        Ok(())
    }
    /// A parameter with a curve that nobody listens to stands where it was put,
    /// and the mix that plays has to know where that is.
    pub(super) fn hosted_stand(&self, owner: Owner, param: &Param) {
        let hosted = matches!(
            param,
            Param::Plugin { .. } | Param::Hosted { .. } | Param::Player { .. }
        );
        let s = &self.now.session;
        let Some(play) = self.handplay.sounding(&self.play).filter(|_| hosted) else {
            return;
        };
        let curve = auto::points(s, owner, param).is_some_and(|p| !p.is_empty());
        if let (true, Some(v)) = (curve && !s.reads(owner, param), auto::read(s, owner, param)) {
            play.stand(owner, param, v);
        }
    }
    /// The hand in the plug-in's window let go, and so does the pass.
    fn hosted_let_go(&mut self, seat: Seat, id: u32) {
        if let Some(p) = self.now.session.plugin(seat) {
            let param = address(seat, p, id);
            self.let_go_of(seat.owner, &param);
        }
    }
    fn hosted_saved(
        &mut self,
        i: &Instance,
        seat: Seat,
        params: Vec<plugins::Param>,
        state: plugins::State,
    ) {
        let newer = i.values();
        let curved = self.hosted_curved(seat);
        let Some(p) = self.now.session.plugin_mut(seat) else {
            return;
        };
        let before = p.clone();
        p.absorb(params, state);
        // Whatever was moved since it was asked is not in there yet.
        for x in p.params().to_vec() {
            if let Some(v) = newer.get(&x.id).filter(|v| **v != x.value) {
                let moved = before
                    .params()
                    .iter()
                    .any(|o| o.id == x.id && o.value == *v);
                if moved && self.hosted.due.contains_key(&i.uid()) {
                    let _ = p.set(x.id, *v);
                }
            }
        }
        // A control with a curve stays where it was put, whatever a pass did.
        for x in before.params().iter().filter(|x| curved.contains(&x.id)) {
            let _ = p.set(x.id, x.value);
        }
        i.agree(p);
        let name = p.name();
        let copy = p.clone();
        if let Some(b) = self.live.base.as_mut().and_then(|b| b.plugin_mut(seat)) {
            *b = copy;
        }
        let base = self.hosted.base.take().filter(|b| b.id == self.now.id);
        match base {
            Some(base) if base.session.plugin(seat) != self.now.session.plugin(seat) => {
                self.saying = Some(format!("{name} settings"));
                self.commit_step(base);
            }
            _ => {}
        }
    }
    /// Parameters of a plug-in that a curve moves or is written for. What the
    /// plug-in has for them is not where they were put.
    fn hosted_curved(&self, seat: Seat) -> Vec<u32> {
        let s = &self.now.session;
        let writes = self.strand_writes(seat.owner);
        let counts =
            |c: &&auto::Curve| writes || c.points.is_empty() || s.reads(seat.owner, &c.param);
        let curves = auto::curves(s, seat.owner).iter().filter(counts);
        curves.filter_map(|c| own_id(seat, &c.param)).collect()
    }
    /// Have every plug-in hand over what it has not told yet, ahead of a save or
    /// an export. One that takes too long is left out.
    pub(super) fn hosted_flush(&mut self) {
        let now = Instant::now();
        self.hosted_ask();
        while !self.hosted.asked.is_empty() && now.elapsed() < PATIENCE {
            self.hosted_listen();
            std::thread::sleep(Duration::from_millis(1));
        }
        self.hosted.asked.clear();
    }
    /// Another playback is about to go on in place of this one, with instances
    /// of its own as long as both are heard. What these have not told yet goes
    /// into the project before that. Gives the ones that play now.
    pub(super) fn hosted_leave(&mut self) -> Vec<Arc<Instance>> {
        let open = |k: &Kept| k.of.editing.load(std::sync::atomic::Ordering::Relaxed);
        if !self.hosted.due.is_empty() || self.hosted.kept.iter().any(open) {
            self.hosted_flush();
        }
        let all = self.now.session.seats();
        all.iter().filter_map(|x| live::find(x.2.uid())).collect()
    }
    /// The other playback has them. Hands and windows go over to those.
    pub(super) fn hosted_arrive(&mut self, before: Vec<Arc<Instance>>) {
        for old in before {
            let uid = old.uid();
            let Some(new) = live::find(uid).filter(|new| !Arc::ptr_eq(new, &old)) else {
                continue;
            };
            self.hosted_keep(&new);
            let mut held = std::mem::take(&mut self.hosted.held);
            let (gone, rest) = held.drain(..).partition(|h| h.0 == uid);
            self.hosted.held = rest;
            let gone: Vec<(u64, u32)> = gone;
            if let Some(seat) = self.now.session.seat_of(uid) {
                for (_, id) in gone {
                    self.hosted_let_go(seat, id);
                }
            }
            if old.editing.load(std::sync::atomic::Ordering::Relaxed) {
                // It opens again as soon as this one says where it was.
                self.hosted.moving.insert(uid);
                old.order(Job::CloseEditor);
            }
        }
    }
    /// Somebody holds a knob in the window of a plug-in.
    pub(super) fn hosted_held(&self) -> bool {
        // One that was taken out meanwhile does not let go any more.
        let mut held = self.hosted.held.iter();
        held.any(|h| self.now.session.seat_of(h.0).is_some())
    }
    /// The same without waiting here, for a save that begins once they have.
    /// `since` keeps when it was first asked for. True when it can begin.
    pub(super) fn hosted_ready(&mut self, since: &mut Option<Instant>) -> bool {
        let began = match *since {
            Some(at) => at,
            None => {
                self.hosted_ask();
                *since.insert(Instant::now())
            }
        };
        self.hosted_listen();
        let ready = self.hosted.asked.is_empty() || began.elapsed() > PATIENCE;
        if ready {
            self.hosted.asked.clear();
            *since = None;
        }
        ready
    }
    fn hosted_ask(&mut self) {
        self.hosted_listen();
        let now = Instant::now();
        let all: Vec<_> = self.hosted.kept.iter().map(|k| k.of.clone()).collect();
        for (_, _, p) in self.now.session.seats() {
            if let Some(i) = live::find(p.uid()) {
                i.follow(p);
            }
        }
        for i in &all {
            let open = i.editing.load(std::sync::atomic::Ordering::Relaxed);
            let uid = i.uid();
            let moved = self.now.session.seat_of(uid).is_some_and(|s| {
                let p = self.now.session.plugin(s);
                p.is_some_and(|p| p.params().iter().any(|p| p.value != p.base))
            });
            let waits = self.hosted.due.remove(&uid).is_some();
            if (open || waits || moved) && i.status() == Status::Running {
                self.hosted.asked.insert(uid, now);
                i.order(Job::Save);
            }
        }
    }
    /// Another project comes on show. This one lets go of its processes.
    pub(super) fn hosted_rest(&mut self) {
        self.hosted_flush();
        self.hosted.kept.clear();
        self.hosted.held.clear();
        self.hosted.capture = None;
    }

    // -------------------------------------------- notes that a plug-in sends

    pub(super) fn hosted_capturing(&self) -> bool {
        self.hosted.capture.is_some()
    }
    /// Begin to note down what the plug-ins of this track send, or put it on a
    /// track of its own.
    pub(super) fn capture_notes(&mut self) -> Result<()> {
        if let Some(mut c) = self.hosted.capture.take() {
            if let Some(play) = &self.play {
                play.note_down(false);
                c.sent.extend(play.sent());
            }
            return self.capture_done(c);
        }
        let track = self.now.track;
        let t = self.now.session.tracks.get(track);
        let l = &t.context(commands::NO_TRACKS)?.lane;
        ensure!(
            l.hosted().iter().any(|(_, on, p)| *on && p.has().sends),
            "No plug-in on this track sends notes"
        );
        ensure!(!self.live.running, commands::LIVE);
        ensure!(!self.capturing(), commands::TAKING);
        if self.play.is_none() {
            self.start_playing()?;
        }
        if let Some(play) = &self.play {
            play.sent();
            play.note_down(true);
        }
        self.hosted.capture = Some(Capture {
            track,
            sent: vec![],
        });
        self.status = "Noting down what it plays. The same control ends it".into();
        Ok(())
    }
    fn capture_done(&mut self, c: Capture) -> Result<()> {
        let s = &self.now.session;
        let lap = self.arrange.cycle.filter(|_| self.looping);
        let mut sent: Vec<_> = c.sent.into_iter().filter(|m| m.track == c.track).collect();
        sent.sort_by_key(|m| m.frame);
        if let Some((from, to)) = lap {
            // Of several times around the loop, the last whole one counts.
            let len = to - from;
            let round = |f: u64| f.saturating_sub(from) / len;
            let last = sent.iter().map(|m| round(m.frame)).max().unwrap_or(0);
            let want = last.saturating_sub(1);
            sent.retain(|m| round(m.frame) == want);
            sent.iter_mut().for_each(|m| m.frame -= want * len);
        }
        let map = s.sections();
        let tick = |frame: u64| -> u32 {
            let beats = tempo::beat(&map, frame as f64);
            (beats * session::BAR as f64 / 4.).round() as u32
        };
        let mut notes: Vec<session::Note> = vec![];
        let mut down: HashMap<(u8, u8), usize> = HashMap::new();
        let mut knobs: Vec<(u8, Vec<auto::Point>)> = vec![];
        let end = sent.last().map_or(0, |m| tick(m.frame));
        for m in &sent {
            let at = tick(m.frame);
            let [status, key, velocity] = m.data;
            let who = (status & 15, key);
            match status >> 4 {
                9 if velocity > 0 => {
                    down.insert(who, notes.len());
                    notes.push(session::Note {
                        tick: at,
                        key,
                        len: 0,
                        velocity,
                        expression: Default::default(),
                        ops: Default::default(),
                    });
                }
                8 | 9 => {
                    if let Some(n) = down.remove(&who) {
                        notes[n].len = at.saturating_sub(notes[n].tick).max(1);
                    }
                }
                0xb | 0xd | 0xe => {
                    let (cc, value) = match status >> 4 {
                        0xb => (key, velocity as f32 / 127.),
                        0xd => (128, key as f32 / 127.),
                        _ => (129, ((velocity as u16) << 7 | key as u16) as f32 / 16383.),
                    };
                    let list = match knobs.iter().position(|k| k.0 == cc) {
                        Some(at) => &mut knobs[at].1,
                        None => {
                            knobs.push((cc, vec![]));
                            &mut knobs.last_mut().expect("just added").1
                        }
                    };
                    list.retain(|p| p.at != m.frame);
                    list.push(auto::Point::new(m.frame, value, auto::Shape::Hold));
                }
                _ => {}
            }
        }
        notes.iter_mut().filter(|n| n.len == 0).for_each(|n| {
            // Still held as it ended.
            n.len = end.saturating_sub(n.tick).max(1);
        });
        ensure!(!notes.is_empty(), "It sent no notes");
        let bar = session::BAR;
        let bars = notes.iter().map(|n| (n.tick + n.len).div_ceil(bar)).max();
        let bars = bars.unwrap_or(1).clamp(1, session::MAX_BARS);
        let mut q = session::Sequence::new(s.bpm, bars as _);
        notes.retain(|n| n.tick < bars * bar);
        let count = notes.len();
        q.notes = notes;
        let from = &s.tracks[c.track];
        let mut t = session::sequence_track(
            format!("{} (played)", from.lane.name),
            q,
            from.lane.voice,
            0,
            &[],
        )?;
        t.lane.volume = from.lane.volume;
        t.lane.folder = from.lane.folder;
        t.lane.routing.output = from.lane.routing.output;
        t.lane.plugin = from.lane.plugin.clone().map(|mut p| {
            p.renew();
            for (cc, _) in &knobs {
                if !p.controls.iter().any(|c| c.0 == *cc) {
                    p.controls.push((*cc, if *cc == 129 { 64 } else { 0 }));
                }
            }
            p
        });
        t.lane.modular = from.lane.modular.clone();
        t.lane.sound = from.lane.sound.clone();
        let at = c.track + 1;
        self.saying = Some("Record plug-in notes".into());
        let done = self.change(|s, _, _| {
            ensure!(s.tracks.len() < session::MAX_TRACKS, "Track limit reached");
            s.tracks[c.track].lane.mute = true;
            s.tracks.insert(at, t);
            for f in &mut s.folders {
                if f.at >= at {
                    f.at += 1;
                }
            }
            if s.tracks[at].lane.instrument().is_some() {
                for (cc, points) in knobs {
                    auto::store(s, Owner::Track(at), &Param::Control(cc), points)?;
                }
            }
            Ok(())
        });
        self.saying = None;
        done?;
        self.status = format!(
            "{} on a track of their own   •   The original is muted",
            arrange::count(count, "note")
        );
        Ok(())
    }
}
/// The plug-in's own number for a parameter, if it is one of this seat.
pub(super) fn own_id(seat: Seat, param: &Param) -> Option<u32> {
    match (seat.spot, &*param.past(seat.way)?) {
        (Spot::Own, Param::Plugin { id, .. }) => Some(*id),
        (Spot::Player(n), Param::Player { at, id }) if *at as usize == n => Some(*id),
        (Spot::Module(m), Param::Hosted { module, id }) if *module == m => Some(*id),
        _ => None,
    }
}
fn seat_item(seat: Seat) -> Item {
    match seat.spot {
        Spot::Own => Item::Plugin,
        Spot::Player(n) => Item::Player(n),
        Spot::Module(id) => Item::Module(id),
    }
}
/// The sound that has the plug-in of a seat among its devices.
fn sound_of(s: &mut Session, seat: Seat) -> Result<&mut audio::sound::Patch> {
    Ok(match seat.owner.host() {
        Owner::Bus(b) => {
            let at = s.routing.index(b).context("This bus is gone")?;
            &mut s.routing.buses[at].effects
        }
        Owner::Track(i) | Owner::Clip(i, _) => {
            let l = s.tracks[i].lane.within_mut(seat.way.path());
            &mut l.context("This plug-in is gone")?.sound
        }
        Owner::Slot(..) => anyhow::bail!("This plug-in is gone"),
    })
}

#[cfg(test)]
#[path = "hosting_tests.rs"]
mod hosting_tests;
#[cfg(test)]
#[path = "hosted_row_tests.rs"]
mod row_tests;
#[cfg(test)]
#[path = "hosted_lanes_tests.rs"]
mod lanes_tests;
#[cfg(test)]
#[path = "hosted_tests.rs"]
pub(super) mod tests;
