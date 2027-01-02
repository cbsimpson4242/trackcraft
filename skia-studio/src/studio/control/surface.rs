// SPDX-License-Identifier: GPL-3.0-or-later
//! Surfaces at work: what a profile's controls do to the project, and what the
//! device shows of it. A port with a profile has a `Unit`, which remembers its
//! window of tracks, its part of the clip grid, and what it was told last.
use super::{
    mapping::{Grip, Move, Value},
    motors::{self, Ask, Button, Face, Mode, Ring},
    ports::{Heard, Out},
    profile::{Deed, Light, Pad, Profile, Protocol, Strip, WINDOW},
    *,
};
use crate::session::control::{Goal, Signal, Source};
use launch::Now;

/// State of a surface with motor faders.
#[derive(Default)]
struct Motors {
    surface: motors::Surface,
    mode: Mode,
    /// Which send the knobs are on.
    send: u8,
    /// Faders and knobs have changed places.
    flip: bool,
    seconds: bool,
    zoom: bool,
    /// Strips whose level is shown while a finger is on their fader.
    touched: [bool; motors::STRIPS + 1],
    /// Whose page the knobs are on, and since when. It stands in the lower
    /// line for a moment, whoever turned the page.
    page: Option<(String, Instant)>,
}
/// How long the name of a page stands in place of the values.
const NAMED: Duration = Duration::from_millis(1500);
pub struct Unit {
    pub port: String,
    pub profile: Arc<Profile>,
    out: Option<Out>,
    /// First track of the window, and first track and scene of the grid.
    pub bank: usize,
    pub grid: (usize, usize),
    /// The track that was selected when the window last moved.
    selected: Option<usize>,
    grips: HashMap<usize, Grip>,
    /// What each light was sent last, by its place in the profile.
    sent: HashMap<(u8, usize), Vec<u8>>,
    /// Pads that are down, with their clips.
    down: Vec<(Signal, usize, usize)>,
    /// The button is held with which pads launch the second way.
    second: bool,
    motors: Option<Box<Motors>>,
}
impl Unit {
    /// Nothing that comes from it is a note for a track.
    pub(super) fn plays_nothing(&self) -> bool {
        self.motors.is_some()
    }
    /// It asks with exclusive messages of its own.
    pub fn answers(&self) -> bool {
        self.motors.is_some()
    }
}
impl Unit {
    /// Another project is on show. Its tracks are found and shown afresh.
    pub fn moved_on(&mut self) {
        self.selected = None;
        self.grips.clear();
        self.down.clear();
        self.second = false;
    }
    fn new(port: String, profile: Arc<Profile>, out: Option<Out>) -> Self {
        if let Some(out) = &out {
            profile.hello.iter().for_each(|m| out.later(m.clone()));
        }
        let motors = (profile.protocol == Protocol::Motors).then(Box::default);
        Self {
            port,
            out,
            bank: 0,
            grid: (0, 0),
            selected: None,
            grips: HashMap::new(),
            sent: HashMap::new(),
            down: vec![],
            second: false,
            motors,
            profile,
        }
    }
    /// Put the lights out and say goodbye.
    pub fn leave(&mut self) {
        let Some(out) = &self.out else { return };
        if let Some(m) = &mut self.motors {
            m.surface.dark().into_iter().for_each(|b| out.later(b));
        }
        for (i, c) in self.profile.controls.iter().enumerate() {
            if let Some(Light::States(to, [off, ..])) = &c.light {
                if self.sent.contains_key(&(0, i)) {
                    out.later(to.bytes(0., Some(off.value), off.channel));
                }
            }
        }
        for (g, grid) in self.profile.grids.iter().enumerate() {
            for (i, (_, _, to)) in grid.pads.iter().enumerate() {
                if self.sent.contains_key(&(g as u8 + 1, i)) {
                    out.later(to.bytes(0., Some(0), None));
                }
            }
        }
        self.sent.clear();
        self.profile
            .goodbye
            .iter()
            .for_each(|m| out.later(m.clone()));
    }
}

impl Studio {
    /// Make a unit for every open port with a profile.
    pub(super) fn surfaces_connect(&mut self) {
        let mut open = self.control.ports.with_role(|r| r.surface);
        // A script has the lights and faders of its port to itself.
        open.retain(|p| !self.control.stations.has(p));
        self.control.units.retain_mut(|u| {
            let wanted = open.contains(&u.port);
            if !wanted {
                u.leave();
            }
            wanted
        });
        for port in open {
            let profile = self.profile_of(&port);
            let at = self.control.units.iter().position(|u| u.port == port);
            match (profile, at) {
                (None, Some(i)) => self.control.units.remove(i).leave(),
                (Some(p), Some(i)) if self.control.units[i].profile.name != p.name => {
                    self.control.units[i].leave();
                    let out = self.control.ports.out(&port);
                    self.control.units[i] = Unit::new(port, p, out);
                }
                (Some(p), None) => {
                    let out = self.control.ports.out(&port);
                    self.control.units.push(Unit::new(port, p, out));
                }
                _ => {}
            }
        }
    }
    pub(super) fn unit(&self, port: &str) -> Option<usize> {
        self.control.units.iter().position(|u| u.port == port)
    }
    /// A message for the profile of its port. True if it belongs to that.
    pub(super) fn surface_message(
        &mut self,
        h: &Heard,
        port: &str,
        moves: &[Move],
        ago: Duration,
    ) -> bool {
        let Some(u) = self.unit(port) else {
            return false;
        };
        if self.control.units[u].motors.is_some() {
            self.motors_message(u, h, ago);
            return true;
        }
        let profile = self.control.units[u].profile.clone();
        let mut used = profile.takes(h.message);
        for m in moves {
            if let Some((g, track, scene)) = profile.pad(m.channel, m.signal) {
                let _ = g;
                used = true;
                let down = matches!(m.value, Value::At(x, _) if x > 0.);
                self.pad(u, m.signal, (track, scene), down);
            }
            if let Some(i) = profile.find(m.channel, m.signal) {
                used = true;
                self.deed(u, i, m, ago);
            }
        }
        used
    }
    /// A pad of a grid went down or up.
    fn pad(&mut self, u: usize, signal: Signal, (track, scene): (u8, u8), down: bool) {
        let unit = &mut self.control.units[u];
        if !down {
            // Let go of the clip it began, wherever the grid is now.
            let held = unit.down.iter().position(|d| d.0 == signal);
            if let Some(i) = held {
                let (_, i, j) = unit.down.remove(i);
                self.pad_press(i, j, false);
            }
            return;
        }
        let (i, j) = (unit.grid.0 + track as usize, unit.grid.1 + scene as usize);
        unit.down.retain(|d| d.0 != signal);
        unit.down.push((signal, i, j));
        let second = unit.second;
        self.by_way(second, |a| a.pad_press(i, j, true));
    }
    pub(in crate::studio) fn pad_press(&mut self, i: usize, j: usize, down: bool) {
        let s = &self.now.session;
        if i >= s.tracks.len() || j >= s.scene_count() {
            return;
        }
        if self.capturing() || self.drag.is_some() {
            if down {
                self.status = commands::TAKING.into();
            }
            return;
        }
        let done = if !self.now.session.slot_free(i, j) {
            self.slot_press(i, j, down)
        } else if !down {
            Ok(())
        } else if self.live.armed(i) {
            self.slot_act(i, j)
        } else if self.live.holds(i) {
            // An empty slot stops its track.
            self.halt(Some(i))
        } else {
            Ok(())
        };
        if let Err(e) = done {
            self.status = format!("{e:#}");
        }
    }
    /// A control of a profile has moved.
    fn deed(&mut self, u: usize, at: usize, m: &Move, ago: Duration) {
        let c = self.control.units[u].profile.controls[at].clone();
        if self.drag.is_some() {
            return;
        }
        let from = Source {
            port: String::new(),
            channel: None,
            signal: m.signal,
        };
        let mut mapping = Mapping::new(from, Goal::Master);
        (mapping.reading, mapping.takeover) = (c.reading, c.takeover);
        let bank = self.control.units[u].bank;
        if c.deed.continuous() {
            let mut grip = self.control.units[u].grips.remove(&at).unwrap_or_default();
            if c.deed == Deed::Jog {
                let n = match m.value {
                    Value::By(n) => n,
                    Value::At(_, raw) => raw.and_then(|v| c.reading.steps(v)).unwrap_or(0),
                };
                self.jog(n);
            } else if let Some((aim, now, steps)) = self.strip_goal(&c.deed, bank) {
                if let Some(v) = grip.turn(&mapping, m.value, now, steps) {
                    self.control_set(aim, v, ago);
                }
            }
            self.control.units[u].grips.insert(at, grip);
            return;
        }
        let pressed = matches!(m.value, Value::At(x, _) if x > 0.);
        if c.deed == Deed::Second {
            self.control.units[u].second = pressed;
        }
        if !pressed {
            return;
        }
        let done = self.button(u, &c.deed);
        if let Err(e) = done {
            self.status = format!("{e:#}");
        }
    }
    /// What a strip's control sets, with its value and steps.
    fn strip_goal(&self, deed: &Deed, bank: usize) -> Option<(Aim, f32, u32)> {
        match deed {
            Deed::Master => self.control_goal(&Goal::Master),
            Deed::Remote(i) => self.control_goal(&Goal::Remote(*i)),
            Deed::Track(strip, i) => {
                let i = bank + *i as usize;
                let t = self.now.session.tracks.get(i)?;
                let param = match strip {
                    Strip::Volume => Param::Volume,
                    Strip::Pan => Param::Balance,
                    Strip::Send(n) => match t.lane.routing.sends.get(*n as usize) {
                        Some(s) => Param::Send(s.bus),
                        // Without buses the first send is the shared room.
                        None if *n == 0 && t.lane.routing.sends.is_empty() => Param::Room,
                        None => return None,
                    },
                    _ => return None,
                };
                self.aim(Owner::Track(i), param)
            }
            _ => None,
        }
    }
    fn button(&mut self, u: usize, deed: &Deed) -> Result<()> {
        let bank = self.control.units[u].bank;
        let here = |i: u8, a: &Self| -> Result<usize> {
            let i = bank + i as usize;
            ensure!(i < a.now.session.tracks.len(), "There is no track here");
            Ok(i)
        };
        match deed {
            Deed::Play => self.action(Play),
            Deed::Stop => self.action(Stop),
            Deed::Record => self.action(Record),
            Deed::Loop => self.action(Loop),
            Deed::Click => self.toggle_click(),
            Deed::Undo => self.action(Undo),
            Deed::Redo => self.action(Redo),
            Deed::Command(id) => {
                self.control_command(id);
                Ok(())
            }
            Deed::Bank(d) => {
                self.bank(u, *d as i32);
                Ok(())
            }
            Deed::Track(strip, i) => {
                let i = here(*i, self)?;
                match strip {
                    Strip::Mute => self.action(Mute(i)),
                    Strip::Solo => self.action(Solo(i)),
                    Strip::Arm => self.arm(i),
                    Strip::Select => self.show_track(i),
                    _ => Ok(()),
                }
            }
            Deed::Page(d) => self.remote_turn(*d as i32),
            Deed::Device(d) => self.remote_device(*d as i32),
            Deed::SceneAt(i) => self.launch_pad(*i as usize),
            Deed::Scene(i) => {
                let j = self.control.units[u].grid.1 + *i as usize;
                self.launch_pad(j)
            }
            Deed::StopTrack(i) => {
                let i = self.control.units[u].grid.0 + *i as usize;
                if self.live.holds(i) {
                    self.halt(Some(i))?;
                }
                Ok(())
            }
            Deed::StopAll => self.halt(None),
            // Pads ask for it when they are pressed.
            Deed::Second => Ok(()),
            Deed::Grid(x, y) => {
                self.grid_move(u, *x as i32, *y as i32);
                Ok(())
            }
            Deed::Jog | Deed::Master | Deed::Remote(_) => Ok(()),
        }
    }
    /// Move the window of tracks, and say where it is.
    fn bank(&mut self, u: usize, d: i32) {
        let n = self.now.session.tracks.len();
        let unit = &mut self.control.units[u];
        let last = n.saturating_sub(WINDOW) as i32;
        // Pages end with a full window, single steps with the last track.
        unit.bank = (unit.bank as i32 + d).clamp(0, last) as usize;
        unit.grips.clear();
        unit.selected = Some(self.now.track);
        let (from, to) = (unit.bank + 1, (unit.bank + WINDOW).min(n));
        self.status = format!("{}   •   Tracks {from} to {to}", unit.profile.name);
    }
    fn grid_size(&self, u: usize) -> (usize, usize) {
        let g = self.control.units[u].profile.grids.first();
        g.map_or((WINDOW, WINDOW), |g| (g.tracks as usize, g.scenes as usize))
    }
    fn grid_move(&mut self, u: usize, x: i32, y: i32) {
        let (tracks, scenes) = self.grid_size(u);
        let s = &self.now.session;
        let most = (
            s.tracks.len().saturating_sub(tracks) as i32,
            s.scene_count().saturating_sub(scenes) as i32,
        );
        let (all, count) = (s.tracks.len(), s.scene_count());
        let g = &mut self.control.units[u].grid;
        g.0 = (g.0 as i32 + x).clamp(0, most.0) as usize;
        g.1 = (g.1 as i32 + y).clamp(0, most.1) as usize;
        self.status = format!(
            "Pads on tracks {} to {}, scenes {} to {}",
            g.0 + 1,
            (g.0 + tracks).min(all),
            g.1 + 1,
            (g.1 + scenes).min(count)
        );
    }
    /// Move the playhead by so many steps of the grid.
    pub(super) fn jog(&mut self, n: i32) {
        if n == 0 || self.live.running || self.capturing() {
            return;
        }
        let s = &self.now.session;
        let to = s.ahead(self.cursor, n as f64 / 4.).min(s.end());
        self.seek_to(to);
    }
    pub(super) fn seek_bars(&mut self, d: i32) {
        if self.live.running || self.capturing() {
            return;
        }
        let map = self.now.session.sections();
        // Back goes to the start of this bar first.
        let to = match d > 0 {
            true => tempo::next_line(&map, self.cursor, Section::measure),
            false => {
                let near = self.cursor.saturating_sub(RATE as u64 / 500);
                tempo::last_line(&map, near, Section::measure)
            }
        };
        self.seek_to(to.min(self.now.session.end()));
    }
    pub(in crate::studio) fn seek_to(&mut self, to: u64) {
        let playing = self.play.is_some();
        let done = (|| {
            if playing {
                self.pause()?;
            }
            self.cursor = to;
            if playing {
                self.start_playing()?;
            }
            Ok(())
        })();
        self.surface_error(done);
    }
    fn surface_error(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.status = format!("{e:#}");
        }
    }

    // ------------------------------------------------------------ feedback

    /// Bring every surface up to date.
    pub(super) fn surfaces_show(&mut self) {
        let remotes = |u: &Unit| {
            let mut all = u.profile.controls.iter();
            u.motors.is_some()
                || all.any(|c| matches!(c.deed, Deed::Remote(_)) && c.light.is_some())
        };
        if self.control.units.iter().any(remotes) {
            self.control.glance = self.remote_page();
        }
        self.surfaces_tell();
        self.control.glance = None;
    }
    fn surfaces_tell(&mut self) {
        for u in 0..self.control.units.len() {
            self.window_follow(u);
            let messages = if self.control.units[u].motors.is_some() {
                self.motors_show(u)
            } else {
                self.lights(u)
            };
            if let Some(out) = &self.control.units[u].out {
                for m in messages {
                    out.later(m);
                }
            }
        }
    }
    /// Keep the selected track in the window once it has changed.
    fn window_follow(&mut self, u: usize) {
        let (n, selected) = (self.now.session.tracks.len(), self.now.track);
        let unit = &mut self.control.units[u];
        let last = n.saturating_sub(WINDOW);
        let before = unit.bank;
        if unit.profile.follow && unit.selected != Some(selected) {
            unit.selected = Some(selected);
            if selected < unit.bank || selected >= unit.bank + WINDOW {
                unit.bank = selected / WINDOW * WINDOW;
            }
        }
        unit.bank = unit.bank.min(last);
        if unit.bank != before {
            unit.grips.clear();
        }
        let (tracks, scenes) = self.grid_size(u);
        let most = self.now.session.scene_count().saturating_sub(scenes);
        let g = &mut self.control.units[u].grid;
        (g.0, g.1) = (g.0.min(n.saturating_sub(tracks)), g.1.min(most));
    }
    /// Off, on or waiting: 0, 1 or 2.
    fn lit(&self, u: usize, deed: &Deed) -> usize {
        let unit = &self.control.units[u];
        let lane = |i: u8| {
            let i = unit.bank + i as usize;
            self.now.session.tracks.get(i).map(|t| (i, &t.lane))
        };
        let scene = |j: usize| {
            let tracks = launch::groups::numbers(&self.now.session, None);
            let mut out = 0;
            for i in tracks {
                match self.live.state(i, j) {
                    Now::Playing | Now::Recording | Now::Stopping => return 1,
                    Now::Queued | Now::Armed => out = 2,
                    Now::Idle => {}
                }
            }
            out
        };
        let (tracks, scenes) = self.grid_size(u);
        let s = &self.now.session;
        let on = match deed {
            Deed::Play => self.play.is_some(),
            Deed::Stop => self.play.is_none(),
            Deed::Record => self.recording(),
            Deed::Loop => self.looping,
            Deed::Click => self.control.click,
            Deed::Undo => !self.undo.is_empty(),
            Deed::Redo => !self.redo.is_empty(),
            Deed::Track(Strip::Mute, i) => lane(*i).is_some_and(|l| l.1.mute),
            Deed::Track(Strip::Solo, i) => lane(*i).is_some_and(|l| l.1.solo),
            Deed::Track(Strip::Arm, i) => lane(*i).is_some_and(|l| self.live.armed(l.0)),
            Deed::Track(Strip::Select, i) => lane(*i).is_some_and(|l| l.0 == self.now.track),
            Deed::SceneAt(j) => return scene(*j as usize),
            Deed::Scene(j) => return scene(unit.grid.1 + *j as usize),
            Deed::StopTrack(i) => self.live.holds(unit.grid.0 + *i as usize),
            Deed::StopAll => self.live.owns_any(),
            Deed::Second => unit.second,
            // Lights where there is more to see.
            Deed::Grid(x, y) => match (*x, *y) {
                (..=-1, _) => unit.grid.0 > 0,
                (1.., _) => unit.grid.0 + tracks < s.tracks.len(),
                (_, ..=-1) => unit.grid.1 > 0,
                _ => unit.grid.1 + scenes < s.scene_count(),
            },
            Deed::Bank(d) if *d < 0 => unit.bank > 0,
            Deed::Bank(_) => unit.bank + WINDOW < s.tracks.len(),
            _ => false,
        };
        on.into()
    }
    pub(in crate::studio) fn pad_state(&self, i: usize, j: usize) -> Pad {
        let s = &self.now.session;
        if i >= s.tracks.len() || j >= s.scene_count() {
            return Pad::Empty;
        }
        match self.live.state(i, j) {
            Now::Queued | Now::Armed => Pad::Queued,
            Now::Playing => Pad::Playing,
            Now::Recording => Pad::Recording,
            Now::Stopping => Pad::Stopping,
            Now::Idle if !s.slot_free(i, j) => Pad::Loaded,
            Now::Idle if self.live.armed(i) => Pad::Armed,
            Now::Idle => Pad::Empty,
        }
    }
    /// Messages for the lights of a profile that have changed.
    fn lights(&mut self, u: usize) -> Vec<Vec<u8>> {
        let profile = self.control.units[u].profile.clone();
        let mut want: Vec<((u8, usize), Vec<u8>)> = vec![];
        for (i, c) in profile.controls.iter().enumerate() {
            let Some(light) = &c.light else { continue };
            let bytes = match light {
                Light::Value(to) => {
                    let bank = self.control.units[u].bank;
                    let value = self.strip_goal(&c.deed, bank).map_or(0., |g| g.1);
                    to.bytes(value, None, None)
                }
                Light::States(to, states) => {
                    let color = states[self.lit(u, &c.deed)];
                    to.bytes(0., Some(color.value), color.channel)
                }
            };
            want.push(((0, i), bytes));
        }
        let origin = self.control.units[u].grid;
        for (g, grid) in profile.grids.iter().enumerate() {
            for (i, (track, scene, to)) in grid.pads.iter().enumerate() {
                let (t, s) = (origin.0 + *track as usize, origin.1 + *scene as usize);
                let color = grid.colors[self.pad_state(t, s) as usize];
                let bytes = to.bytes(0., Some(color.value), color.channel);
                want.push(((g as u8 + 1, i), bytes));
            }
        }
        let sent = &mut self.control.units[u].sent;
        want.retain(|(key, bytes)| sent.get(key) != Some(bytes));
        want.into_iter()
            .map(|(key, bytes)| {
                sent.insert(key, bytes.clone());
                bytes
            })
            .collect()
    }

    // -------------------------------------------------------------- Motors

    fn motors(&mut self, u: usize) -> &mut Motors {
        let m = &mut self.control.units[u].motors;
        m.get_or_insert_with(Box::default)
    }
    fn motors_message(&mut self, u: usize, h: &Heard, ago: Duration) {
        let Some(ask) = self.motors(u).surface.hear(h.message) else {
            return;
        };
        let done = self.motors_ask(u, ask, ago);
        self.surface_error(done);
    }
    /// What a knob is on, and what a fader is on when they change places.
    fn motors_knob(&self, u: usize, i: u8) -> Option<(Aim, f32, u32)> {
        let unit = &self.control.units[u];
        let m = unit.motors.as_ref()?;
        let deed = match m.mode {
            Mode::Pan => Deed::Track(Strip::Pan, i),
            Mode::Send => Deed::Track(Strip::Send(m.send), i),
            Mode::Device => Deed::Remote(i),
        };
        self.strip_goal(&deed, unit.bank)
    }
    fn motors_volume(&self, u: usize, i: u8) -> Option<(Aim, f32, u32)> {
        let bank = self.control.units[u].bank;
        self.strip_goal(&Deed::Track(Strip::Volume, i), bank)
    }
    fn motors_ask(&mut self, u: usize, ask: Ask, ago: Duration) -> Result<()> {
        let flip = self.motors(u).flip;
        match ask {
            Ask::Touch(i, down) => {
                self.motors(u).touched[i as usize] = down;
                Ok(())
            }
            Ask::Fader(..) if self.drag.is_some() => Ok(()),
            Ask::Fader(8, x) => {
                // The master goes to the same place on the scale.
                let v = motors::volume(x) * 2. / 1.5;
                self.control_set(Aim::Master, v.min(1.), ago);
                Ok(())
            }
            Ask::Fader(i, x) => {
                let goal = if flip {
                    self.motors_knob(u, i)
                } else {
                    self.motors_volume(u, i)
                };
                let Some((aim, ..)) = goal else {
                    return Ok(());
                };
                let v = if aim_is_volume(&aim) {
                    motors::volume(x)
                } else {
                    x
                };
                self.control_set(aim, v, ago);
                Ok(())
            }
            Ask::Turn(..) if self.drag.is_some() => Ok(()),
            Ask::Turn(i, n) => {
                let goal = if flip {
                    self.motors_volume(u, i)
                } else {
                    self.motors_knob(u, i)
                };
                let Some((aim, now, steps)) = goal else {
                    return Ok(());
                };
                let one = if steps > 0 {
                    1. / steps as f32
                } else {
                    1. / 100.
                };
                self.control_set(aim, (now + n as f32 * one).clamp(0., 1.), ago);
                Ok(())
            }
            Ask::Jog(n) => {
                self.jog(n);
                Ok(())
            }
            Ask::Press(b) => self.motors_press(u, b, ago),
        }
    }
    fn motors_press(&mut self, u: usize, b: Button, ago: Duration) -> Result<()> {
        let device = self.motors(u).mode == Mode::Device;
        let track = |strip, i| Deed::Track(strip, i);
        match b {
            Button::Arm(i) => self.button(u, &track(Strip::Arm, i)),
            Button::Solo(i) => self.button(u, &track(Strip::Solo, i)),
            Button::Mute(i) => self.button(u, &track(Strip::Mute, i)),
            Button::Select(i) => self.button(u, &track(Strip::Select, i)),
            Button::Knob(i) => {
                // Back to where it rests: the middle, or nothing.
                let Some((aim, _, steps)) = self.motors_knob(u, i) else {
                    return Ok(());
                };
                let rest = match (&aim, self.motors(u).mode) {
                    (_, Mode::Pan) => 0.5,
                    (_, Mode::Send) => 0.,
                    (Aim::Param(owner, param), Mode::Device) if steps == 1 => {
                        let now = self.param_now(*owner, param).unwrap_or(0.);
                        1. - now.round()
                    }
                    _ => return Ok(()),
                };
                self.control_set(aim, rest, ago);
                Ok(())
            }
            Button::Mode(mode) => {
                let m = self.motors(u);
                let again = m.mode == mode;
                m.mode = mode;
                match mode {
                    Mode::Send if again => {
                        let most = self.now.session.tracks.iter();
                        let most = most.map(|t| t.lane.routing.sends.len()).max();
                        let m = self.motors(u);
                        m.send = (m.send + 1) % most.unwrap_or(1).clamp(1, audio::routing::MAX_SENDS) as u8;
                    }
                    Mode::Device if again => return self.remote_device(1),
                    _ => {}
                }
                Ok(())
            }
            // While the knobs are on a device, single steps turn its pages.
            Button::Bank(d @ (1 | -1)) if device => self.remote_turn(d as i32),
            Button::Bank(d) => {
                self.bank(u, d as i32);
                Ok(())
            }
            Button::Flip => {
                self.motors(u).flip ^= true;
                Ok(())
            }
            Button::Time => {
                self.motors(u).seconds ^= true;
                Ok(())
            }
            Button::Function(i) => self.button(u, &Deed::Scene(i)),
            Button::Shift => Ok(()),
            Button::Automation(mode) => {
                self.finish_write();
                self.envelope.mode = mode as usize;
                let mode = envelope::MODES[mode as usize];
                self.status = format!("Automation   •   {mode}");
                Ok(())
            }
            Button::Save => self.action(Save),
            Button::Undo => self.action(Undo),
            Button::Redo => self.action(Redo),
            Button::Loop => self.action(Loop),
            Button::Click => self.toggle_click(),
            Button::Seek(d) => {
                self.seek_bars(d as i32);
                Ok(())
            }
            Button::Stop => self.action(Stop),
            Button::Play => self.action(Play),
            Button::Record => self.action(Record),
            Button::Zoom => {
                self.motors(u).zoom ^= true;
                Ok(())
            }
            Button::Up | Button::Down => {
                let d = if b == Button::Up { -1 } else { 1 };
                let to = self.now.track as i32 + d;
                if to >= 0 && (to as usize) < self.now.session.tracks.len() {
                    self.show_track(to as usize)?;
                }
                Ok(())
            }
            Button::Left | Button::Right => {
                let left = b == Button::Left;
                let zoom = self.motors(u).zoom;
                self.action(match (zoom, left) {
                    (true, true) => ZoomOut,
                    (true, false) => ZoomIn,
                    (false, true) => Previous,
                    (false, false) => Next,
                })
            }
        }
    }
    fn motors_show(&mut self, u: usize) -> Vec<Vec<u8>> {
        let mut out = vec![];
        if let Some(slot) = self.control.ports.slot_of(&self.control.units[u].port) {
            for m in self.control.ports.system(slot) {
                out.extend(motors::Surface::answer(&m));
            }
        }
        let face = self.motors_face(u);
        out.extend(self.motors(u).surface.show(&face));
        out
    }
    /// The name of the page that the knobs are on, while it is news.
    fn motors_page(&mut self, u: usize) -> Option<String> {
        if self.motors(u).mode != Mode::Device {
            self.motors(u).page = None;
            return None;
        }
        let name = self.remote_page().map(|p| p.0.name).unwrap_or_default();
        let name = format!("{}: {name}", self.level_title(self.remote_level()));
        let page = &mut self.motors(u).page;
        if page.as_ref().is_none_or(|p| p.0 != name) {
            *page = Some((name, Instant::now()));
        }
        let (name, since) = page.as_ref()?;
        (since.elapsed() < NAMED).then(|| name.clone())
    }
    fn motors_face(&mut self, u: usize) -> Face {
        let named = self.motors_page(u);
        let unit = &self.control.units[u];
        let m = unit.motors.as_ref().expect("a unit with motors");
        let mut face = Face {
            master: motors::position(self.now.session.master / 2.),
            beats: !m.seconds,
            any_solo: self.now.session.tracks.iter().any(|t| t.lane.solo),
            ..Face::default()
        };
        for (i, s) in face.strips.iter_mut().enumerate() {
            let knob = self.motors_knob(u, i as u8);
            let volume = self.motors_volume(u, i as u8);
            let (up, round) = if m.flip {
                (&knob, &volume)
            } else {
                (&volume, &knob)
            };
            s.fader = match up {
                Some((aim, v, _)) if aim_is_volume(aim) => motors::position(*v),
                Some((_, v, _)) => *v,
                None => 0.,
            };
            s.ring = match round {
                None => Ring::Off,
                Some((Aim::Param(_, Param::Balance), v, _)) => Ring::Middle(*v),
                Some((aim, v, _)) if aim_is_volume(aim) => Ring::Fill(motors::position(*v)),
                Some((_, v, 1..)) => Ring::Dot(*v),
                Some((_, v, _)) => Ring::Fill(*v),
            };
            if let Some((Aim::Param(owner, param), v, _)) = &knob {
                if let Some(info) = auto::info(&self.now.session, *owner, param) {
                    s.bottom = info.scale.show(*v).replace(' ', "");
                }
            }
            let at = unit.bank + i;
            if m.mode == Mode::Device {
                s.top = self.remote(i).map_or(String::new(), |r| r.name);
            }
            let Some(t) = self.now.session.tracks.get(at) else {
                continue;
            };
            if m.mode != Mode::Device {
                s.top = t.lane.name.clone();
            }
            if m.touched[i] {
                if let Some((Aim::Param(owner, param), v, _)) = up {
                    if let Some(info) = auto::info(&self.now.session, *owner, param) {
                        s.bottom = info.scale.show(*v).replace(' ', "");
                    }
                }
            }
            (s.mute, s.solo) = (t.lane.mute, t.lane.solo);
            (s.arm, s.select) = (self.live.armed(at), at == self.now.track);
            s.level = self.peaks.get(at).copied().unwrap_or(0.);
        }
        face.banner = named;
        face.assignment = match m.mode {
            Mode::Pan => "PN".into(),
            // Two characters is all it has.
            Mode::Send if m.send < 9 => format!("S{}", m.send + 1),
            Mode::Send => format!("{:>2}", m.send + 1),
            Mode::Device => {
                let page = self.remote_page().map_or(0, |p| p.1 + 1);
                format!("{:>2}", page % 100)
            }
        };
        let lit = &mut face.lit;
        let mut on = |b, yes: bool| {
            if yes {
                lit.push(b);
            }
        };
        on(Button::Mode(m.mode), true);
        on(Button::Flip, m.flip);
        on(Button::Zoom, m.zoom);
        on(Button::Loop, self.looping);
        on(Button::Click, self.control.click);
        on(Button::Play, self.play.is_some());
        on(Button::Stop, self.play.is_none());
        on(Button::Record, self.recording() || self.midi_recording());
        on(Button::Automation(self.envelope.mode as u8), true);
        on(Button::Save, self.dirty());
        for i in 0..8 {
            on(Button::Function(i), self.lit(u, &Deed::Scene(i)) == 1);
        }
        face.time = self.clock_text(!m.seconds);
        face
    }
    /// The playhead for ten digits: bar, beat, sixteenth and ticks, or hours,
    /// minutes, seconds and thousandths.
    pub(super) fn clock_text(&self, beats: bool) -> String {
        let at = self.cursor;
        if !beats {
            let ms = at * 1000 / RATE as u64;
            let (h, m, s) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
            return format!("{h:>3}.{m:02}.{s:02}.{:03}", ms % 1000);
        }
        let s = self.now.session.section(at);
        let meter = s.meter.max(1) as u64;
        // In beats of the meter.
        let whole = s.line(at, s.unit()).0;
        let beat = (s.lead + s.gone(at as f64)) / s.unit() + 1e-6;
        let rest = (beat - whole as f64).clamp(0., 0.999_999) * 4.;
        format!(
            "{:>3}.{:>2}.{:>2}.{:03}",
            (s.bar + whole / meter) % 1000,
            whole % meter + 1,
            rest as u64 + 1,
            (rest.fract() * 120.) as u64
        )
    }
}
fn aim_is_volume(aim: &Aim) -> bool {
    matches!(aim, Aim::Param(_, Param::Volume | Param::Send(_)))
}
