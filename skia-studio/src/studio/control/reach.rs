// SPDX-License-Identifier: GPL-3.0-or-later
//! The program behind the table of places. A script or a client of the network
//! reads and writes here, and everything it does goes the way that a learned
//! control goes, with the same delay taken into account.
use super::{
    places::{Aspect, Browse, Cell, Field, Glass, Kind, Of, Part, Place, Spot, Strip},
    profile::Pad,
    remote::{self, Focus},
    script::{
        lang::rgb,
        run::{Index, World},
        Value,
    },
    walk::{self, Step},
    *,
};
use crate::session::{control::Page, interchange, tempo};
use audio::{instruments::Kind as Plays, routing::Side};
use std::{fmt::Write as _, rc::Rc};

#[path = "reach/layers.rs"]
mod layers;
#[path = "reach/more.rs"]
mod more;
#[path = "reach/remotes.rs"]
mod remotes;
#[path = "reach/turns.rs"]
mod turns;

/// Tracks of a bank, and of the window on the launcher, at first.
const BANK: usize = 8;

/// What a script or client looks at. Each has its own, or shares one.
pub struct Cursor {
    /// It has a track of its own and does not follow the selection.
    pub own: bool,
    /// That track, and what it is known by when others come and go.
    track: usize,
    known: (u32, String, usize),
    focus: Focus,
    /// First track of the bank, how many it has, and whether it goes along.
    pub bank: usize,
    pub size: usize,
    follow: bool,
    /// The cursor track when the bank last moved.
    seen: Option<usize>,
    pub grid: (usize, usize),
    pub extent: (usize, usize),
    /// The pad that it has asked to begin with, and the bank that was shown.
    drums: Option<(usize, usize)>,
    /// The window that pages open in, from 1. 0 is wherever the program likes.
    window: usize,
    /// Settings that a hand is on.
    touched: Vec<(Owner, Param)>,
    /// Slots that are held down, by their place in the window.
    down: Vec<((usize, usize), (usize, usize))>,
    /// Slots are pressed for the second way to launch.
    second: bool,
    /// Keys that are held down.
    keys: Vec<u8>,
    /// The version of the project that this was put right for.
    version: Option<u64>,
    /// The device that the focus of its own is on.
    stay: remote::Stay,
    pages: Option<Pages>,
    sight: Option<remotes::Sight>,
    /// The window on the notes of a clip, and the address of the setting whose
    /// automation curve is meant.
    steps: more::Grid,
    curve: String,
}
struct Pages {
    of: (u64, u64, usize, usize),
    place: Option<remote::Place>,
    list: Vec<Page>,
}
impl Default for Cursor {
    fn default() -> Self {
        Self {
            own: false,
            track: 0,
            known: Default::default(),
            focus: Focus::default(),
            bank: 0,
            size: BANK,
            follow: true,
            seen: None,
            grid: (0, 0),
            extent: (BANK, BANK),
            drums: None,
            window: 0,
            touched: vec![],
            down: vec![],
            second: false,
            keys: vec![],
            version: None,
            stay: Default::default(),
            pages: None,
            sight: None,
            steps: Default::default(),
            curve: String::new(),
        }
    }
}
impl Cursor {
    pub fn own(track: usize) -> Self {
        Self {
            own: true,
            track,
            ..Self::default()
        }
    }
    /// Another project is on show.
    pub fn moved_on(&mut self) {
        self.steps.moved_on();
        *self = Self {
            steps: std::mem::take(&mut self.steps),
            // Whoever holds a key there lets it go here.
            keys: std::mem::take(&mut self.keys),
            own: self.own,
            size: self.size,
            follow: self.follow,
            extent: self.extent,
            window: self.window,
            ..Self::default()
        };
    }
    fn name(&mut self, s: &Session) {
        let Some(t) = s.tracks.get(self.track) else {
            return;
        };
        let name = &t.lane.name;
        let same = s.tracks[..self.track].iter();
        let nth = same.filter(|t| t.lane.name == *name).count();
        self.known = (t.lane.routing.id.into(), name.clone(), nth);
    }
    /// Find the track again after others came, went or moved, and keep every
    /// window inside the project.
    fn settle(&mut self, a: &Studio) {
        let s = &a.now.session;
        let n = s.tracks.len();
        if self.version != Some(a.now.id) {
            if self.own && self.version.is_some() {
                let (id, name, nth) = &self.known;
                let here = |t: &session::Track| t.lane.name == *name;
                let same = s.tracks.get(self.track).is_some_and(here);
                let by_id = |t: &session::Track| *id > 0 && u32::from(t.lane.routing.id) == *id;
                let named = || {
                    let mut all = s.tracks.iter().enumerate().filter(|(_, t)| here(t));
                    all.nth(*nth).map(|x| x.0)
                };
                let count = s.tracks.iter().filter(|t| here(t)).count();
                // By identity, or by name. A new name stays where it is.
                let found = s.tracks.iter().position(by_id);
                let found = found.or_else(|| if same && count == 1 { None } else { named() });
                self.track = found.unwrap_or(self.track);
                self.stay.moved(self.track);
            }
            self.track = self.track.min(n.saturating_sub(1));
            self.name(s);
            self.version = Some(a.now.id);
        }
        if self.own {
            let (track, at) = (self.track, self.focus.device);
            self.focus.device = self.stay.find(s, a.now.id, track, at);
        }
        let last = n.saturating_sub(self.size);
        let at = self.at(a);
        if self.follow && self.seen != Some(at) {
            if at < self.bank || at >= self.bank + self.size {
                self.bank = at / self.size * self.size;
            }
            self.seen = Some(at);
        }
        self.bank = self.bank.min(last);
        self.grid.0 = self.grid.0.min(n.saturating_sub(self.extent.0));
        self.grid.1 = (self.grid.1).min(s.scene_count().saturating_sub(self.extent.1));
    }
    /// The cursor track.
    pub fn at(&self, a: &Studio) -> usize {
        if self.own {
            self.track
        } else {
            a.now.track
        }
    }
    fn focus(&self, a: &Studio) -> Focus {
        if self.own {
            self.focus
        } else {
            a.control.focus
        }
    }
    fn look(&mut self, a: &mut Studio, f: Focus) {
        if self.own {
            self.focus = f;
        } else {
            a.control.focus = f;
        }
    }
}

/// Letters of an address: small ones, digits and lines between them.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '#' => out.push_str("sharp"),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "setting".into()
    } else {
        out.into()
    }
}
/// Addresses of every setting of a track, a bus or the project, without whose
/// they are. Two that are called the same are told apart by number.
pub fn addresses(s: &Session, owner: Owner) -> Vec<(String, Param)> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for p in auto::list(s, owner) {
        let Some(info) = auto::info(s, owner, &p) else {
            continue;
        };
        let mut at = format!("{}/{}", slug(&info.group), slug(&info.name));
        let n = seen.entry(at.clone()).or_default();
        *n += 1;
        if *n > 1 {
            let _ = write!(at, ".{n}");
        }
        out.push((at, p));
    }
    if let Owner::Track(_) = owner {
        // What older projects had goes on under its name, see `session/older`.
        for (at, p) in [
            ("sends/room", Param::Room),
            ("motion/tremolo", Param::Tremolo),
            ("motion/auto-pan", Param::AutoPan),
        ] {
            if out.iter().all(|x| x.0 != at) {
                out.push((at.into(), p));
            }
        }
    }
    // Macros that a sound had to itself are found where they always were.
    for p in s.older_macros(owner) {
        if let Some(info) = auto::info(s, owner, &p) {
            let at = format!("{}/{}", slug(&info.group), slug(&info.name));
            if out.iter().all(|x| x.0 != at) {
                out.push((at, p));
            }
        }
    }
    out
}

/// The addresses of an owner with what each of them is.
type Listed = Arc<Vec<(String, Param)>>;
/// Addresses that were worked out for one version of the project.
#[derive(Default)]
pub struct Book {
    version: Option<u64>,
    known: Vec<(Owner, Listed)>,
}
impl Studio {
    pub(in crate::studio) fn addresses(&mut self, owner: Owner) -> Listed {
        let book = &mut self.control.book;
        if book.version != Some(self.now.id) {
            book.version = Some(self.now.id);
            book.known.clear();
        }
        if let Some(k) = book.known.iter().find(|k| k.0 == owner) {
            return k.1.clone();
        }
        let all = Arc::new(addresses(&self.now.session, owner));
        self.control.book.known.push((owner, all.clone()));
        all
    }
    /// The full address of a setting.
    pub(in crate::studio) fn address_of(&mut self, owner: Owner, param: &Param) -> Option<String> {
        let whose = match owner {
            Owner::Track(i) => format!("track/{}", i + 1),
            Owner::PROJECT => "project".into(),
            Owner::Bus(id) => {
                let mut all = self.now.session.routing.buses.iter();
                format!("bus/{}", all.position(|b| b.id == id)? + 1)
            }
            Owner::Clip(..) | Owner::Slot(..) => return None,
        };
        let all = self.addresses(owner);
        let found = all.iter().find(|x| x.1 == *param)?;
        Some(format!("{whose}/{}", found.0))
    }
    /// Whose settings begin with this, such as `track/1`, and that written the
    /// way addresses have it.
    pub(super) fn owner_at(&self, whose: &str) -> Option<(Owner, String)> {
        if whose == "project" {
            return Some((Owner::PROJECT, whose.into()));
        }
        let (kind, n) = whose.split_once('/')?;
        let i = n.parse::<usize>().ok()?.checked_sub(1)?;
        let s = &self.now.session;
        let owner = match kind {
            "track" => (i < s.tracks.len()).then_some(Owner::Track(i))?,
            "bus" => Owner::Bus(s.routing.buses.get(i)?.id),
            _ => return None,
        };
        Some((owner, format!("{kind}/{}", i + 1)))
    }
    /// What an address names.
    pub(super) fn setting_at(&mut self, address: &str) -> Option<(Owner, Param)> {
        // One part says whose it is, or two with a number.
        let parts = if address.starts_with("project/") {
            1
        } else {
            2
        };
        let end = address.match_indices('/').nth(parts - 1)?.0;
        let (owner, _) = self.owner_at(&address[..end])?;
        let rest = &address[end + 1..];
        let all = self.addresses(owner);
        let found = all.iter().find(|x| x.0 == rest)?;
        Some((owner, found.1.clone()))
    }
    pub(super) fn beat_of(&self, frame: u64) -> f64 {
        tempo::beat(&self.now.session.sections(), frame as f64)
    }
    fn frame_of(&self, beat: f64) -> u64 {
        let s = &self.now.session;
        tempo::frame(&s.sections(), beat).min(s.end())
    }
    fn round(&self) -> (u64, u64) {
        let whole = (0, self.now.session.end());
        self.arrange.cycle.unwrap_or(whole)
    }
}

/// One thing that happens: whoever wants it, and how long ago.
pub struct Reach<'a> {
    pub a: &'a mut Studio,
    pub c: &'a mut Cursor,
    pub at: Instant,
    /// Notes for whatever plays, as if they came from a port.
    pub notes: &'a mut Vec<(Instant, LiveMidi)>,
    /// Whoever wants it is not here, but somewhere on the network.
    pub far: bool,
}
type Told<T> = std::result::Result<T, String>;
/// A strip of the mixer setting that is one of the program's own.
enum Knob {
    Param(Owner, Param),
    Master,
    /// One outside of any device.
    User(usize),
}
fn number(v: &Value) -> Told<f64> {
    match v {
        Value::Num(n) => Ok(*n),
        Value::Bool(b) => Ok(f64::from(*b)),
        v => Err(format!("A number belongs here, not a {}", v.kind())),
    }
}
/// A side of the crossfader as a number: 0 for neither, 1 for A and 2 for B.
fn side(s: Option<Side>) -> Value {
    match s {
        None => 0usize,
        Some(Side::A) => 1,
        Some(Side::B) => 2,
    }
    .into()
}
fn side_of(n: f64) -> Option<Side> {
    match n.round() as i64 {
        i64::MIN..=0 => None,
        1 => Some(Side::A),
        _ => Some(Side::B),
    }
}
fn show_color(c: u32) -> Value {
    format!("#{c:06x}").into()
}
const STATES: [Pad; 7] = [
    Pad::Empty,
    Pad::Armed,
    Pad::Loaded,
    Pad::Stopping,
    Pad::Queued,
    Pad::Playing,
    Pad::Recording,
];

impl<'a> Reach<'a> {
    pub fn new(
        a: &'a mut Studio,
        c: &'a mut Cursor,
        at: Instant,
        notes: &'a mut Vec<(Instant, LiveMidi)>,
    ) -> Self {
        a.remote_stay();
        c.settle(a);
        let far = false;
        Self {
            a,
            c,
            at,
            notes,
            far,
        }
    }
    fn say(&mut self, done: Result<()>) {
        if let Err(e) = done {
            self.a.status = format!("{e:#}");
        }
    }
    /// The numbers of a path from zero.
    fn nth(at: &[Index], i: usize) -> Told<usize> {
        match at.get(i) {
            Some(Index::Num(n)) if *n >= 1 => Ok(*n as usize - 1),
            Some(Index::Num(n)) => Err(format!("Places count from 1, so {n} is none")),
            Some(Index::Text(t)) => Err(format!("\"{t}\" is no number of a place")),
            None => Err("A number is missing".into()),
        }
    }
    fn words(at: &[Index], i: usize) -> Told<Rc<str>> {
        match at.get(i) {
            Some(Index::Text(t)) => Ok(t.clone()),
            Some(Index::Num(n)) => Err(format!("{n} is a number where a text belongs")),
            None => Err("A text is missing".into()),
        }
    }
    /// The track of a path, and how many numbers were used for it.
    fn track(&self, of: Of, at: &[Index]) -> Told<(Option<usize>, usize)> {
        let (i, used) = match of {
            Of::Cursor => (self.c.at(self.a), 0),
            Of::Bank => {
                let n = Self::nth(at, 0)?;
                if n >= self.c.size {
                    return Ok((None, 1));
                }
                (self.c.bank + n, 1)
            }
            Of::All => (Self::nth(at, 0)?, 1),
        };
        Ok(((i < self.a.now.session.tracks.len()).then_some(i), used))
    }
    /// The setting behind a place. None if it is not there now.
    fn knob(&mut self, spot: Spot, at: &[Index]) -> Told<Option<Knob>> {
        let s = &self.a.now.session;
        Ok(match spot {
            Spot::Track(of, field) => {
                let (track, used) = self.track(of, at)?;
                let Some(i) = track else { return Ok(None) };
                let param = match field {
                    Field::Level => Param::Volume,
                    Field::Pan => Param::Balance,
                    Field::Send => {
                        let n = Self::nth(at, used)?;
                        match s.tracks[i].lane.routing.sends.get(n) {
                            Some(x) => Param::Send(x.bus),
                            // Without buses the first is the shared room.
                            None if n == 0 && s.tracks[i].lane.routing.sends.is_empty() => {
                                Param::Room
                            }
                            None => return Ok(None),
                        }
                    }
                    Field::Param => {
                        let name = Self::words(at, used)?;
                        let all = self.a.addresses(Owner::Track(i));
                        let found = all.iter().find(|x| *x.0 == *name);
                        let Some(found) = found else { return Ok(None) };
                        found.1.clone()
                    }
                    _ => return Ok(None),
                };
                Some(Knob::Param(Owner::Track(i), param))
            }
            Spot::Knob => {
                let n = Self::nth(at, 0)?;
                let track = self.c.at(self.a);
                let f = self.c.focus(self.a);
                let pages = self.pages();
                let page = pages.get(f.page.min(pages.len().max(1) - 1));
                let slot = page.and_then(|p| p.slots.get(n)).cloned().flatten();
                let place = self.c.pages.as_ref().and_then(|p| p.place);
                let session = &self.a.now.session;
                slot.zip(place).and_then(|(s, place)| {
                    let owner = remote::owner_in(session, track, place, &s)?;
                    Some(Knob::Param(owner, s.param))
                })
            }
            Spot::Remote(_) => self.remote_knob(Self::nth(at, 0)?),
            Spot::Mover(_) | Spot::User(_) => self.knob_more(spot, at)?,
            Spot::Bus(strip) => {
                let Some(b) = s.routing.buses.get(Self::nth(at, 0)?) else {
                    return Ok(None);
                };
                let param = match strip {
                    Strip::Level => Param::Volume,
                    Strip::Pan => Param::Balance,
                    _ => return Ok(None),
                };
                Some(Knob::Param(Owner::Bus(b.id), param))
            }
            Spot::Layer(strip) => {
                let Some(lane) = self.layer(at)? else {
                    return Ok(None);
                };
                let param = match strip {
                    Strip::Level => Param::Volume,
                    Strip::Pan => Param::Balance,
                    _ => return Ok(None),
                };
                let whose = lane.track().map(Owner::Track);
                whose.zip(lane.setting(param)).map(|(o, p)| Knob::Param(o, p))
            }
            Spot::Trim(k) => {
                let of = session::stemtypes::Type::ALL.get(usize::from(k));
                of.map(|of| Knob::Param(Owner::PROJECT, Param::Trim(of.clone())))
            }
            Spot::Master(strip) => Some(match strip {
                Strip::Fade => Knob::Param(Owner::PROJECT, Param::Crossfade),
                Strip::CueLevel => Knob::Param(Owner::PROJECT, Param::CueLevel),
                Strip::CueMix => Knob::Param(Owner::PROJECT, Param::CueMix),
                _ => Knob::Master,
            }),
            Spot::Param => {
                let address = Self::words(at, 0)?;
                let found = self.a.setting_at(&address);
                found.map(|(owner, param)| Knob::Param(owner, param))
            }
            _ => None,
        })
    }
    fn read_knob(&mut self, knob: Knob, aspect: Aspect) -> Value {
        if let Knob::User(n) = knob {
            return match aspect {
                Aspect::Value => self.a.user_value(n).into(),
                Aspect::Text => self.a.user_text(n).into(),
                Aspect::Name => self.a.user_name(n).into(),
                Aspect::Steps => (self.a.user_steps(n) as usize).into(),
                Aspect::Touch => false.into(),
            };
        }
        let Knob::Param(owner, param) = knob else {
            let m = self.a.now.session.master;
            return match aspect {
                Aspect::Value => (m / 1.5).into(),
                Aspect::Text if m < 0.001 => "-inf dB".into(),
                Aspect::Text => format!("{:.1} dB", 20. * m.log10() + 0.).into(),
                Aspect::Name => "Master volume".into(),
                Aspect::Steps => 0usize.into(),
                Aspect::Touch => false.into(),
            };
        };
        if aspect == Aspect::Touch {
            return (self
                .c
                .touched
                .iter()
                .any(|t| (t.0, &t.1) == (owner, &param)))
            .into();
        }
        // A knob of a page is called what the page calls it.
        let Some(info) = auto::info(&self.a.now.session, owner, &param) else {
            return Value::None;
        };
        match aspect {
            Aspect::Name => info.name.into(),
            Aspect::Steps => (info.scale.steps() as usize).into(),
            _ => {
                let Some(v) = self.a.param_now(owner, &param) else {
                    return Value::None;
                };
                match aspect {
                    Aspect::Text => info.scale.show(v).into(),
                    _ => v.into(),
                }
            }
        }
    }
    fn write_knob(&mut self, knob: Knob, v: f64) {
        let v = v.clamp(0., 1.) as f32;
        // The mouse owns the project until its drag ends.
        if self.a.drag.is_some() {
            return;
        }
        let ago = self.at.elapsed();
        match knob {
            Knob::Master => self.a.control_set(Aim::Master, v, ago),
            Knob::User(n) => self.a.user_turn(n, v, ago, self.far),
            Knob::Param(owner, param) => {
                let held = self
                    .c
                    .touched
                    .iter()
                    .any(|t| (t.0, &t.1) == (owner, &param));
                if held && self.a.armed() {
                    self.a.controller_held(owner, param, v, ago);
                } else {
                    self.a.control_set(Aim::Param(owner, param), v, ago);
                }
            }
        }
    }
    fn touch(&mut self, knob: Knob, on: bool) {
        let Knob::Param(owner, param) = knob else {
            return;
        };
        let same = |t: &(Owner, Param)| (t.0, &t.1) == (owner, &param);
        let held = self.c.touched.iter().any(same);
        if on && !held {
            self.c.touched.push((owner, param.clone()));
            if self.a.armed() && self.a.drag.is_none() {
                // From here on the curve is what the hand makes of it.
                if let Some(v) = self.a.param_now(owner, &param) {
                    let ago = self.at.elapsed();
                    self.a.controller_held(owner, param, v, ago);
                }
            }
        } else if !on && held {
            self.c.touched.retain(|t| !same(t));
            self.a.let_go_of(owner, &param);
        }
    }

    // ------------------------------------------------------------- patterns

    /// How far the next number in the path of a place goes now.
    pub fn count(&self, p: &Place, at: &[Index]) -> usize {
        if let Some(n) = self.count_more(p.spot, at) {
            return n;
        }
        let s = &self.a.now.session;
        match (p.spot, at.len()) {
            (Spot::Track(Of::Bank, _), 0) => self.c.size,
            (Spot::Track(Of::All, _), 0) => s.tracks.len(),
            (Spot::Track(of, Field::Send | Field::SendName), _) => {
                let i = self.track(of, at).ok().and_then(|t| t.0);
                i.map_or(0, |i| s.tracks[i].lane.routing.sends.len().max(1))
            }
            (Spot::Knob | Spot::Remote(_), _) => session::control::SLOTS,
            (Spot::Bus(_), _) => s.routing.buses.len(),
            (Spot::Layer(_), _) => self.layers().len(),
            (Spot::ColumnStop | Spot::ColumnBusy, _) => self.c.extent.0,
            (Spot::ColumnClip | Spot::ColumnTurn(_), _) => self.c.extent.0,
            (Spot::CellTurn(_), 0) => self.c.extent.0,
            (Spot::CellTurn(_), _) => self.c.extent.1,
            (
                Spot::SceneLaunch | Spot::SceneSecond | Spot::SceneName | Spot::SceneState,
                _,
            ) => self.c.extent.1,
            (Spot::CellState | Spot::CellName | Spot::CellColor, 0) => self.c.extent.0,
            (Spot::CellPress | Spot::CellSecond | Spot::CellDo(_), 0) => self.c.extent.0,
            (Spot::CellState | Spot::CellName | Spot::CellColor, _) => self.c.extent.1,
            (Spot::CellPress | Spot::CellSecond | Spot::CellDo(_), _) => self.c.extent.1,
            (Spot::DrumName | Spot::DrumKey | Spot::DrumLit | Spot::DrumHit, _) => {
                audio::instruments::PADS
            }
            _ => 0,
        }
    }
    /// Every text that may stand at the end of the path of a place.
    pub fn texts(&mut self, p: &Place, at: &[Index]) -> Vec<String> {
        let names = |a: &mut Studio, owner, whose: &str| -> Vec<String> {
            let all = a.addresses(owner);
            all.iter().map(|x| format!("{whose}{}", x.0)).collect()
        };
        match p.spot {
            Spot::Param => {
                let s = &self.a.now.session;
                let tracks = (0..s.tracks.len()).map(|i| format!("track/{}", i + 1));
                let buses = (0..s.routing.buses.len()).map(|i| format!("bus/{}", i + 1));
                let all: Vec<_> = tracks.chain(buses).chain(["project".into()]).collect();
                let all = all.iter().filter_map(|w| self.a.owner_at(w));
                let all: Vec<_> = all.collect();
                all.iter()
                    .flat_map(|(owner, w)| names(self.a, *owner, &format!("{w}/")))
                    .collect()
            }
            Spot::Track(of, _) => match self.track(of, at) {
                Ok((Some(i), _)) => names(self.a, Owner::Track(i), ""),
                _ => vec![],
            },
            Spot::Command | Spot::CommandName | Spot::CommandReady => {
                let all = commands::registry().list.iter();
                all.map(|c| c.id.to_string()).collect()
            }
            _ => vec![],
        }
    }
    /// Whether this very text may stand there.
    pub fn has_text(&mut self, p: &Place, at: &[Index], text: &str) -> bool {
        match p.spot {
            Spot::Param => self.a.setting_at(text).is_some(),
            Spot::Track(of, _) => match self.track(of, at) {
                Ok((Some(i), _)) => {
                    let all = self.a.addresses(Owner::Track(i));
                    all.iter().any(|x| x.0 == text)
                }
                _ => false,
            },
            _ => commands::registry().find(text).is_some(),
        }
    }

    // --------------------------------------------------------------- devices

    fn devices(&self) -> Vec<(remote::Place, String)> {
        let t = self.a.now.session.tracks.get(self.c.at(self.a));
        t.map_or(vec![], |t| remote::places(&t.lane))
    }
    fn device(&self) -> Option<(usize, usize, remote::Place, String)> {
        let all = self.devices();
        let n = all.len();
        let at = self.c.focus(self.a).device.min(n.checked_sub(1)?);
        let (place, name) = all.into_iter().nth(at)?;
        Some((at, n, place, name))
    }
    /// The pages of the device, which are asked for many times in a row.
    fn pages(&mut self) -> &[Page] {
        let track = self.c.at(self.a);
        let device = self.c.focus(self.a).device;
        let of = (self.a.now.id, self.a.control.kinds_at, track, device);
        if self.c.pages.as_ref().is_none_or(|p| p.of != of) {
            let place = self.device().map(|d| d.2);
            let list = place.map_or(vec![], |p| self.a.device_pages(track, p).0);
            self.c.pages = Some(Pages { of, place, list });
        }
        &self.c.pages.as_ref().expect("made just now").list
    }
    fn go_device(&mut self, to: usize) {
        let f = Focus {
            device: to,
            ..Focus::default()
        };
        self.c.look(self.a, f);
    }
    fn lane(&self) -> Option<&session::Lane> {
        let t = self.a.now.session.tracks.get(self.c.at(self.a));
        t.map(|t| &t.lane)
    }
    /// Where a step from the device leads.
    fn step(&self, step: Step) -> Option<usize> {
        walk::step(self.lane()?, self.device()?.0, step)
    }
    /// The device as the list of devices of its track has it.
    fn part(&self) -> Option<(usize, rest::Part)> {
        let (way, item) = walk::row(self.lane()?, self.device()?.2)?;
        Some((self.c.at(self.a), rest::Part::Within(way, item)))
    }
    /// The device as presets have it.
    fn whole(&self) -> Result<(session::preset::Site, session::preset::rack::Which)> {
        let track = self.c.at(self.a);
        let row = self.device().and_then(|d| walk::row(self.lane()?, d.2));
        let found = row.and_then(|r| self.a.device_in(track, r));
        found.context("Presets are for devices. Choose one first")
    }
    fn go_page(&mut self, to: usize) {
        let mut f = self.c.focus(self.a);
        f.turn(remote::Level::Device, to);
        self.c.look(self.a, f);
    }

    // --------------------------------------------------------------- strips

    /// Bring a switch to where it should be with whatever changes its side.
    fn flip(&mut self, now: bool, want: bool, change: impl FnOnce(&mut Studio) -> Result<()>) {
        if now != want && self.a.drag.is_none() {
            let done = change(self.a);
            self.say(done);
        }
    }
    fn read_track(&mut self, of: Of, f: Field, at: &[Index]) -> Told<Value> {
        let (track, used) = self.track(of, at)?;
        let Some(i) = track else {
            return Ok(match f {
                Field::Exists => false.into(),
                _ => Value::None,
            });
        };
        let l = &self.a.now.session.tracks[i].lane;
        Ok(match f {
            Field::Exists => true.into(),
            Field::Number => (i + 1).into(),
            Field::Name => l.name.as_str().into(),
            Field::Color => show_color(interchange::hue_rgb(l.look.color, i)),
            Field::Mute => l.mute.into(),
            Field::Solo => l.solo.into(),
            Field::Arm => self.a.live.armed(i).into(),
            Field::Records => {
                let all = session::takes::Wanted::ALL;
                let at = all.iter().position(|w| *w == l.record.takes);
                at.unwrap_or(0).into()
            }
            Field::Monitor => {
                let all = session::takes::Monitor::ALL;
                let at = all.iter().position(|m| *m == l.record.monitor);
                at.unwrap_or(0).into()
            }
            Field::Selected => (i == self.c.at(self.a)).into(),
            Field::Meter => self.a.peaks.get(i).copied().unwrap_or(0.).into(),
            Field::Cue => l.routing.cue.into(),
            Field::Side => side(l.routing.side),
            Field::Active => (!l.rest.track).into(),
            Field::Reading => (!l.strands.deaf).into(),
            Field::Writing => self.a.strand_own_mode(Owner::Track(i)).into(),
            Field::Strays => (!l.strands.held.is_empty()).into(),
            Field::Sends => l.routing.sends.len().into(),
            Field::SendName => {
                let n = Self::nth(at, used)?;
                let bus = l.routing.sends.get(n).map(|s| s.bus);
                let bus = bus.and_then(|b| self.a.now.session.routing.bus(b));
                bus.map_or(Value::None, |b| b.name.as_str().into())
            }
            Field::Level | Field::Pan | Field::Send | Field::Param => Value::None,
            Field::Select | Field::HandBack => Value::None,
        })
    }
    fn write_track(&mut self, of: Of, f: Field, at: &[Index], v: &Value) -> Told<()> {
        if (of, f) == (Of::Cursor, Field::Number) {
            let n = number(v)?;
            let last = self.a.now.session.tracks.len();
            if last > 0 {
                self.go((n.round() as i64 - 1).clamp(0, last as i64 - 1) as usize);
            }
            return Ok(());
        }
        let Some(i) = self.track(of, at)?.0 else {
            return Ok(());
        };
        let l = &self.a.now.session.tracks[i].lane;
        let (mute, solo) = (l.mute, l.solo);
        match f {
            Field::Mute => self.flip(mute, v.yes(), |a| a.action(Mute(i))),
            Field::Solo => self.flip(solo, v.yes(), |a| a.solo_set(Some(i), None, !solo)),
            Field::Arm => {
                let now = self.a.live.armed(i);
                self.flip(now, v.yes(), |a| a.arm(i));
            }
            Field::Cue => {
                let now = l.routing.cue;
                self.flip(now, v.yes(), |a| a.cue_these(&(vec![i], vec![])));
            }
            Field::Side => {
                let (now, want) = (l.routing.side, side_of(number(v)?));
                self.flip(now == want, true, |a| a.side_set((&[i], &[]), want));
            }
            Field::Active => {
                let now = !l.rest.track;
                self.flip(now, v.yes(), |a| a.strips_turn(&[i], &[]));
            }
            Field::Reading => {
                let now = !l.strands.deaf;
                self.flip(now, v.yes(), |a| a.strand_listen(Owner::Track(i)));
            }
            Field::Writing => {
                let mode = number(v)?.round().clamp(0., 3.) as usize;
                if mode != self.a.strand_own_mode(Owner::Track(i)) {
                    self.a.strand_set_mode(Owner::Track(i), mode);
                }
            }
            Field::Name => {
                let name: String = v.show().trim().chars().take(80).collect();
                if name.is_empty() || name == l.name {
                    return Ok(());
                }
                let done = self.a.arrange_mark("Track name", |s| {
                    s.tracks[i].lane.name = name;
                    Ok(())
                });
                self.say(done);
            }
            Field::Color => {
                let Some(c) = rgb(&v.show()) else {
                    return Err("A color is written \"#ff8000\"".into());
                };
                let color = interchange::nearest_hue(c);
                if color != l.look.color {
                    let done = self.a.arrange_mark("Track color", |s| {
                        s.tracks[i].lane.look.color = color;
                        Ok(())
                    });
                    self.say(done);
                }
            }
            Field::Records => {
                let want = number(v)?.round() as i32;
                let all = session::takes::Wanted::ALL;
                let now = all.iter().position(|w| *w == l.record.takes);
                let now = now.unwrap_or(0) as i32;
                if want != now {
                    let done = self.a.kinds_step(i, want - now);
                    self.say(done);
                }
            }
            Field::Monitor => {
                let want = number(v)?.round() as i32;
                let all = session::takes::Monitor::ALL;
                let now = all.iter().position(|m| *m == l.record.monitor);
                let now = now.unwrap_or(0) as i32;
                if want != now {
                    let done = self.a.monitor_step(i, want - now);
                    self.say(done);
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Put the cursor on a track.
    fn go(&mut self, i: usize) {
        if self.c.own {
            self.c.track = i;
            self.c.name(&self.a.now.session);
            self.c.focus = Focus::default();
        } else if i != self.a.now.track {
            let done = self.a.show_track(i);
            self.say(done);
        }
        self.c.settle(self.a);
    }
    fn bus(&self, at: &[Index]) -> Told<Option<(usize, u16)>> {
        let n = Self::nth(at, 0)?;
        let b = self.a.now.session.routing.buses.get(n);
        Ok(b.map(|b| (n, b.id)))
    }

    // -------------------------------------------------------------- launcher

    fn cell(&self, at: &[Index]) -> Told<(usize, usize)> {
        let (x, y) = (Self::nth(at, 0)?, Self::nth(at, 1)?);
        Ok((self.c.grid.0 + x, self.c.grid.1 + y))
    }
    /// Whether there is a slot, with a word for whoever presses it if takes
    /// are in the way.
    fn there(&mut self, i: usize, j: usize) -> bool {
        let s = &self.a.now.session;
        if i >= s.tracks.len() || j >= s.scene_count() {
            return false;
        }
        if self.a.capturing() || self.a.drag.is_some() {
            self.a.status = commands::TAKING.into();
            return false;
        }
        true
    }
    fn do_cell(&mut self, what: Cell, i: usize, j: usize) {
        if !self.there(i, j) {
            return;
        }
        let a = &mut *self.a;
        let filled = !a.now.session.slot_free(i, j);
        let done = match what {
            Cell::Launch if filled => a.launch(Some(i), Some(j)),
            Cell::Launch => Ok(()),
            Cell::Select => {
                a.grid_focus(i, j);
                Ok(())
            }
            Cell::Record => {
                let taking = a.live.take.as_ref().is_some_and(|t| t.is(i, j));
                if filled {
                    a.status = "This slot has a clip already".into();
                    Ok(())
                } else {
                    let armed = taking || a.live.armed(i);
                    let ready = if armed { Ok(()) } else { a.arm(i) };
                    ready.and_then(|()| a.slot_act(i, j))
                }
            }
        };
        self.say(done);
    }

    // ----------------------------------------------------------------- notes

    fn drum(&self) -> Option<&audio::instruments::Patch> {
        let t = self.a.now.session.tracks.get(self.a.now.track)?;
        let p = t.lane.sequence.as_ref()?.patch.as_ref()?;
        (p.kind == Plays::Drums).then_some(p)
    }
    fn drum_key(&self, at: &[Index]) -> Told<Option<(usize, u8)>> {
        let i = self.first_pad() + Self::nth(at, 0)?;
        let there = self.drum().filter(|_| i < audio::instruments::PADS);
        Ok(there.map(|p| (i, p.key_of(i))))
    }
    /// The pad that the first one of a controller stands for.
    fn first_pad(&self) -> usize {
        let bank = self.a.pad_bank().unwrap_or(0);
        match self.c.drums {
            Some((first, then)) if then == bank => first,
            _ => bank * 16,
        }
    }
    fn note(&mut self, m: LiveMidi) {
        if self.notes.len() < 1024 {
            self.notes.push((self.at, m));
        }
    }
    fn play(&mut self, key: u8, velocity: f64) {
        self.lift(key);
        self.c.keys.push(key);
        self.note(LiveMidi::On {
            channel: 0,
            key,
            velocity: (velocity * 127.).round().clamp(1., 127.) as u8,
        });
    }
    fn lift(&mut self, key: u8) {
        if self.c.keys.contains(&key) {
            self.c.keys.retain(|k| *k != key);
            self.note(LiveMidi::Off { channel: 0, key });
        }
    }
    /// Let go of everything that is held: keys, clips and settings.
    pub fn let_all_go(&mut self) {
        for key in std::mem::take(&mut self.c.keys) {
            self.note(LiveMidi::Off { channel: 0, key });
        }
        for (_, (i, j)) in std::mem::take(&mut self.c.down) {
            self.a.pad_press(i, j, false);
        }
        for (owner, param) in std::mem::take(&mut self.c.touched) {
            self.a.let_go_of(owner, &param);
        }
    }
}

impl World for Reach<'_> {
    fn read(&mut self, p: &'static Place, at: &[Index], aspect: Aspect) -> Told<Value> {
        if p.kind == Kind::Setting {
            let knob = self.knob(p.spot, at)?;
            let named = p.spot == Spot::Knob && aspect == Aspect::Name;
            if named {
                // Pages have names of their own for some.
                let n = Self::nth(at, 0)?;
                let f = self.c.focus(self.a);
                let pages = self.pages();
                let page = pages.get(f.page.min(pages.len().max(1) - 1));
                let slot = page.and_then(|p| p.slots.get(n)).cloned().flatten();
                let own = slot.map(|s| s.name).filter(|n| !n.is_empty());
                if let Some(own) = own {
                    return Ok(own.into());
                }
            }
            if let (Spot::Remote(_), Aspect::Name) = (p.spot, aspect) {
                if let Some(own) = self.remote_named(Self::nth(at, 0)?) {
                    return Ok(own.into());
                }
            }
            return Ok(knob.map_or(Value::None, |k| self.read_knob(k, aspect)));
        }
        if let Some(v) = self.read_more(p.spot, at) {
            return v;
        }
        let a = &*self.a;
        let s = &a.now.session;
        Ok(match p.spot {
            Spot::Playing => a.play.is_some().into(),
            Spot::Recording => a.capturing().into(),
            Spot::Mastered => a.master_told().0.into(),
            Spot::MasterTime => a.master_told().1.into(),
            Spot::Looping => a.looping.into(),
            Spot::LoopStart => a.beat_of(a.round().0).into(),
            Spot::LoopEnd => a.beat_of(a.round().1).into(),
            Spot::Tempo => match a.tempo_now() {
                Some(v) => ((auto::song::plain(v) * 100.).round() / 100.).into(),
                None => Value::None,
            },
            Spot::Beat => a.beat_of(a.cursor).into(),
            Spot::Seconds => (a.cursor as f64 / RATE as f64).into(),
            Spot::Length => a.beat_of(s.end()).into(),
            Spot::Clock => a.clock_text(true).into(),
            Spot::Click => a.control.click.into(),
            Spot::Punch => (a.panel.punch_in.is_some() && a.panel.punch_out.is_some()).into(),
            Spot::PunchIn => a
                .panel
                .punch_in
                .map_or(Value::None, |f| a.beat_of(f).into()),
            Spot::PunchOut => a
                .panel
                .punch_out
                .map_or(Value::None, |f| a.beat_of(f).into()),
            Spot::Writing => a.envelope.mode.into(),
            Spot::Strays => a.strand_strays().into(),
            Spot::Clip(part) => {
                let track = s.tracks.get(a.now.track);
                let clip = track.and_then(|t| t.lane.clips.get(a.now.clip));
                let Some((t, c)) = track.zip(clip).filter(|(_, c)| !c.is_blank()) else {
                    return Ok(match part {
                        Part::Exists => false.into(),
                        _ => Value::None,
                    });
                };
                let beat = |frame| a.beat_of(frame);
                match part {
                    Part::Exists => true.into(),
                    Part::Name => c.name().into(),
                    Part::Start => beat(c.start).into(),
                    Part::Length => (beat(c.start + c.len) - beat(c.start)).into(),
                    Part::Loops => c.loops().into(),
                    Part::Audio => (!t.lane.keys(c)).into(),
                    Part::Devices if t.lane.keys(c) => Value::None,
                    Part::Devices => (!c.past).into(),
                    Part::Linked => t.lane.linked_at(session::takes::Place::Clip(a.now.clip)).into(),
                }
            }
            Spot::SyncOn => a.sync.meet.on().into(),
            Spot::SyncMembers => match a.sync.meet.on() {
                true => a.sync.meet.view.members.into(),
                false => 0usize.into(),
            },
            Spot::Tracks => s.tracks.len().into(),
            Spot::Track(of, f) => return self.read_track(of, f, at),
            Spot::BankStart => (self.c.bank + 1).into(),
            Spot::BankSize => self.c.size.into(),
            Spot::BankFollow => self.c.follow.into(),
            Spot::Devices => self.devices().len().into(),
            Spot::Device => self.device().map_or(Value::None, |d| (d.0 + 1).into()),
            Spot::DeviceName => self.device().map_or(Value::None, |d| d.3.into()),
            Spot::Pages => self.pages().len().into(),
            Spot::Page | Spot::PageName => {
                let f = self.c.focus(self.a);
                let pages = self.pages();
                let Some(last) = pages.len().checked_sub(1) else {
                    return Ok(Value::None);
                };
                let i = f.page.min(last);
                match p.spot {
                    Spot::Page => (i + 1).into(),
                    _ => pages[i].name.as_str().into(),
                }
            }
            Spot::DeviceDepth => match (self.lane(), self.device()) {
                (Some(l), Some(d)) => walk::depth(l, d.0).into(),
                _ => Value::None,
            },
            Spot::DeviceHolds => self.step(Step::Into).is_some().into(),
            Spot::DeviceActive => {
                let part = self.part();
                let off = part.and_then(|(i, p)| a.part_state(Owner::Track(i), p));
                off.map_or(Value::None, |off| (!off).into())
            }
            Spot::Browser(what) => {
                let b = &a.browser;
                match what {
                    Browse::Open => (b.shown.is_some() || a.windows.browses()).into(),
                    Browse::Search => b.filter.text.as_str().into(),
                    Browse::Count => b.count().into(),
                    Browse::Number => match b.item() {
                        Some(_) => (b.at + 1).into(),
                        None => Value::None,
                    },
                    Browse::Name => b
                        .item()
                        .map_or(Value::None, |i| i.about.name.as_str().into()),
                    _ => Value::None,
                }
            }
            Spot::Window(what) => match what {
                Glass::Count => a.window_count().into(),
                Glass::Number => (a.window_at() + 1).into(),
                Glass::Pages => self.c.window.into(),
                _ => Value::None,
            },
            Spot::Buses => s.routing.buses.len().into(),
            Spot::Bus(strip) => {
                let Some((n, id)) = self.bus(at)? else {
                    return Ok(match strip {
                        Strip::Exists => false.into(),
                        _ => Value::None,
                    });
                };
                let b = &s.routing.buses[n];
                match strip {
                    Strip::Exists => true.into(),
                    Strip::Name => b.name.as_str().into(),
                    Strip::Mute => b.mute.into(),
                    Strip::Solo => b.solo.into(),
                    Strip::Meter => a.mixer.level(mixer::Lane::Bus(id)).peak.into(),
                    Strip::Cue => b.cue.into(),
                    Strip::Side => side(b.side),
                    Strip::Active => (!b.off).into(),
                    _ => Value::None,
                }
            }
            Spot::Master(_) => a.master_peak.into(),
            Spot::GridTrack => (self.c.grid.0 + 1).into(),
            Spot::GridScene => (self.c.grid.1 + 1).into(),
            Spot::GridWidth => self.c.extent.0.into(),
            Spot::GridHeight => self.c.extent.1.into(),
            Spot::GridSecond => self.c.second.into(),
            Spot::CellState => {
                let (i, j) = self.cell(at)?;
                a.pad_state(i, j).name().into()
            }
            Spot::CellName | Spot::CellColor => {
                let (i, j) = self.cell(at)?;
                let Some((t, cue)) = s.tracks.get(i).zip(a.cue_at(i, j)) else {
                    return Ok(Value::None);
                };
                match p.spot {
                    Spot::CellName => a.slot_name(i, j).into(),
                    _ => show_color(match cue.color {
                        0 => interchange::hue_rgb(t.lane.look.color, i),
                        n => interchange::hue_rgb(n, 0),
                    }),
                }
            }
            Spot::CellTurn(what) => {
                let (i, j) = self.cell(at)?;
                self.cell_turn(i, j, what)
            }
            Spot::ColumnTurn(what) => self.column_turn(self.c.grid.0 + Self::nth(at, 0)?, what),
            Spot::ColumnClip => self.column_clip(self.c.grid.0 + Self::nth(at, 0)?),
            Spot::Scenes => s.scene_count().into(),
            Spot::SceneName => {
                let j = self.c.grid.1 + Self::nth(at, 0)?;
                if j >= s.scene_count() {
                    return Ok(Value::None);
                }
                match s.scene(j).name {
                    n if n.is_empty() => format!("Scene {}", j + 1).into(),
                    n => n.into(),
                }
            }
            Spot::SceneState => {
                let j = self.c.grid.1 + Self::nth(at, 0)?;
                let all = (0..s.tracks.len()).map(|i| a.pad_state(i, j));
                let rank = |p: &Pad| STATES.iter().position(|s| s == p);
                all.max_by_key(rank).unwrap_or(Pad::Empty).name().into()
            }
            Spot::ColumnBusy => a.live.holds(self.c.grid.0 + Self::nth(at, 0)?).into(),
            Spot::Drums => self.drum().is_some().into(),
            Spot::DrumFirst => (self.first_pad() + 1).into(),
            Spot::DrumName => {
                let key = self.drum_key(at)?;
                let name = key.and_then(|(i, _)| self.drum()?.pad_name(i));
                name.map_or(Value::None, Value::from)
            }
            Spot::DrumKey => self
                .drum_key(at)?
                .map_or(Value::None, |k| (k.1 as usize).into()),
            Spot::DrumLit => {
                let key = self.drum_key(at)?.map(|k| k.1);
                key.is_some_and(|k| a.playing.lit(k) || self.c.keys.contains(&k))
                    .into()
            }
            Spot::Root | Spot::Scale => match (s.tonal.at(a.cursor), p.spot) {
                (None, _) => Value::None,
                (Some(k), Spot::Root) => (k.root as usize).into(),
                (Some(k), _) => k.scale().name.into(),
            },
            Spot::CommandName | Spot::CommandReady => {
                let id = Self::words(at, 0)?;
                let Some(i) = commands::registry().find(&id) else {
                    return Err(format!("There is no command called {id}"));
                };
                match p.spot {
                    Spot::CommandName => commands::registry().list[i].name.as_ref().into(),
                    _ => a.blocked_in(i, &a.layers()).is_none().into(),
                }
            }
            Spot::CanUndo => (!a.undo.is_empty()).into(),
            Spot::CanRedo => (!a.redo.is_empty()).into(),
            Spot::Status => a.status.as_str().into(),
            Spot::Title => a.title.as_str().into(),
            Spot::Dirty => a.dirty().into(),
            // Whatever is only done or pressed has nothing to read.
            _ => Value::None,
        })
    }
    fn write(&mut self, p: &'static Place, at: &[Index], aspect: Aspect, v: &Value) -> Told<()> {
        if p.kind == Kind::Setting {
            let knob = self.knob(p.spot, at)?;
            let Some(knob) = knob else { return Ok(()) };
            if self.far && matches!(&knob, Knob::Param(_, p) if net::connector(p)) {
                return Err("Connectors are chosen at the program itself".into());
            }
            match aspect {
                Aspect::Touch => self.touch(knob, v.yes()),
                _ => {
                    let v = number(v)?;
                    self.write_knob(knob, v);
                }
            }
            return Ok(());
        }
        if !p.write {
            return Err(format!("{} can only be read", p.script()));
        }
        // Numbers stay between their ends.
        let n = match p.kind {
            Kind::Number(low, high, _) => number(v)?.clamp(low, high),
            _ => 0.,
        };
        if let Some(done) = self.write_more(p.spot, at, n, v) {
            return done;
        }
        let place = (n.round() as usize).saturating_sub(1);
        match p.spot {
            Spot::Playing => {
                let now = self.a.play.is_some();
                self.flip(now, v.yes(), |a| a.action(Play));
            }
            Spot::Recording => {
                let now = self.a.capturing();
                self.flip(now, v.yes(), |a| a.action(Record));
            }
            Spot::Looping => {
                let now = self.a.looping;
                self.flip(now, v.yes(), |a| a.action(Loop));
            }
            Spot::Click => {
                let now = self.a.control.click;
                self.flip(now, v.yes(), Studio::toggle_click);
            }
            Spot::Tempo => {
                // The way of a control that was learned for it.
                let tempo = Knob::Param(Owner::PROJECT, Param::Tempo);
                self.write_knob(tempo, f64::from(auto::song::norm(n)));
            }
            Spot::Beat | Spot::Seconds => {
                if self.a.live.running || self.a.capturing() || self.a.drag.is_some() {
                    self.a.status = commands::TAKING.into();
                    return Ok(());
                }
                let to = match p.spot {
                    Spot::Beat => self.a.frame_of(n),
                    _ => ((n * RATE as f64) as u64).min(self.a.now.session.end()),
                };
                self.a.seek_to(to);
            }
            Spot::Punch => {
                let on = self.a.panel.punch_in.is_some() && self.a.panel.punch_out.is_some();
                if on == v.yes() || self.a.capturing() {
                    return Ok(());
                }
                let marked = self.a.arrange.range.or(self.a.arrange.cycle);
                let (from, to) = match (v.yes(), marked) {
                    (false, _) => (None, None),
                    (true, Some((a, b))) => (Some(a), Some(b)),
                    (true, None) => {
                        self.a.status = "Mark a stretch of the song or a loop first".into();
                        return Ok(());
                    }
                };
                (self.a.panel.punch_in, self.a.panel.punch_out) = (from, to);
                self.a.status = if on { "Punch off" } else { "Punch on" }.into();
            }
            Spot::PunchIn | Spot::PunchOut => {
                if self.a.capturing() {
                    return Ok(());
                }
                let f = Some(self.a.frame_of(n));
                match p.spot {
                    Spot::PunchIn => self.a.panel.punch_in = f,
                    _ => self.a.panel.punch_out = f,
                }
            }
            Spot::Writing => {
                let mode = n.round() as usize;
                if mode != self.a.envelope.mode && mode < envelope::MODES.len() {
                    self.a.finish_write();
                    self.a.envelope.mode = mode;
                    self.a.status = format!("Automation   •   {}", envelope::MODES[mode]);
                }
            }
            Spot::Clip(Part::Devices) => {
                let done = self.a.clip_through(v.yes());
                self.say(done);
            }
            Spot::Clip(Part::Loops) => {
                let a = &self.a;
                let clip = a.now.session.tracks.get(a.now.track);
                let clip = clip.and_then(|t| t.lane.clips.get(a.now.clip));
                if let Some(now) = clip.filter(|c| !c.is_blank()).map(|c| c.loops()) {
                    self.flip(now, v.yes(), |a| a.clip_do(clips::Key::Loop));
                }
            }
            // It opens a port of this computer.
            Spot::SyncOn if self.far => {
                return Err("The shared session is turned on and off at the computer".into())
            }
            Spot::SyncOn => {
                let now = self.a.sync.meet.on();
                self.flip(now, v.yes(), Studio::session_toggle);
            }
            Spot::Track(of, f) => return self.write_track(of, f, at, v),
            Spot::BankStart => {
                self.c.bank = place;
                self.c.seen = Some(self.c.at(self.a));
                self.c.settle(self.a);
            }
            Spot::BankSize => {
                self.c.size = n.round() as usize;
                self.c.settle(self.a);
            }
            Spot::BankFollow => self.c.follow = v.yes(),
            Spot::Device => {
                let count = self.devices().len();
                if count > 0 {
                    self.go_device(place.min(count - 1));
                }
            }
            Spot::Page => {
                let count = self.pages().len();
                if count > 0 {
                    self.go_page(place.min(count - 1));
                }
            }
            Spot::Remote(what) => self.write_remote(what, place),
            Spot::DeviceActive => {
                let Some((i, part)) = self.part() else {
                    return Ok(());
                };
                let owner = Owner::Track(i);
                if let Some(off) = self.a.part_state(owner, part) {
                    let want = v.yes();
                    self.flip(!off, want, |a| a.parts_rest(owner, &[part], !want));
                }
            }
            Spot::Browser(what) => {
                let far = self.far;
                let done = match what {
                    Browse::Open => {
                        let b = &self.a.browser;
                        let now = b.shown.is_some() || self.a.windows.browses();
                        match (now, v.yes()) {
                            (false, true) => self.a.browser_reach(far),
                            (true, false) => {
                                // Wherever it is, it comes here to be closed.
                                let here = self.a.browser_reach(far);
                                here.and_then(|()| self.a.browser_close())
                            }
                            _ => Ok(()),
                        }
                    }
                    Browse::Search => self.a.browser_reach(far).map(|()| {
                        self.a.browser_look_for(&v.show());
                    }),
                    _ => self.a.browser_reach(far).map(|()| {
                        self.a.browser_choose(place);
                    }),
                };
                self.say(done);
            }
            Spot::Window(Glass::Pages) => self.c.window = n.round() as usize,
            Spot::Window(_) => {
                let done = self.a.window_to(place, false);
                self.say(done);
            }
            Spot::Bus(strip) => {
                let Some((n, id)) = self.bus(at)? else {
                    return Ok(());
                };
                let b = &self.a.now.session.routing.buses[n];
                match strip {
                    Strip::Cue => {
                        let now = b.cue;
                        self.flip(now, v.yes(), |a| a.cue_these(&(vec![], vec![id])));
                        return Ok(());
                    }
                    Strip::Side => {
                        let (now, want) = (b.side, side_of(number(v)?));
                        self.flip(now == want, true, |a| a.side_set((&[], &[id]), want));
                        return Ok(());
                    }
                    Strip::Active => {
                        let now = !b.off;
                        self.flip(now, v.yes(), |a| a.strips_turn(&[], &[id]));
                        return Ok(());
                    }
                    _ => {}
                }
                let (now, want) = match strip {
                    Strip::Mute => (b.mute, v.yes()),
                    _ => (b.solo, v.yes()),
                };
                self.flip(now, want, |a| {
                    if strip != Strip::Mute {
                        return a.solo_set(None, Some(id), want);
                    }
                    a.bus_change(id, "Mute bus", |b| {
                        b.mute = want;
                        Ok(())
                    })
                });
            }
            Spot::GridTrack | Spot::GridScene => {
                match p.spot {
                    Spot::GridTrack => self.c.grid.0 = place,
                    _ => self.c.grid.1 = place,
                }
                self.c.settle(self.a);
            }
            Spot::GridWidth | Spot::GridHeight => {
                match p.spot {
                    Spot::GridWidth => self.c.extent.0 = n.round() as usize,
                    _ => self.c.extent.1 = n.round() as usize,
                }
                self.c.settle(self.a);
            }
            Spot::GridSecond => self.c.second = number(v)? > 0.,
            Spot::CellPress | Spot::CellSecond => {
                let second = p.spot == Spot::CellSecond || self.c.second;
                let here = (Self::nth(at, 0)?, Self::nth(at, 1)?);
                let held = self.c.down.iter().position(|d| d.0 == here);
                // Wherever the window is now, it lets go of what it pressed.
                if let Some(k) = held {
                    let (_, (i, j)) = self.c.down.remove(k);
                    self.a.pad_press(i, j, false);
                }
                if number(v)? > 0. {
                    let (i, j) = self.cell(at)?;
                    self.c.down.push((here, (i, j)));
                    self.a.by_way(second, |a| a.pad_press(i, j, true));
                }
            }
            Spot::DrumFirst => {
                let most = audio::instruments::PADS;
                let bank = self.a.pad_bank().unwrap_or(0);
                self.c.drums = Some((place.min(most - 1), bank));
            }
            Spot::DrumHit => {
                let v = number(v)?;
                match self.drum_key(at)? {
                    Some((_, key)) if v > 0. => self.play(key, v),
                    Some((_, key)) => self.lift(key),
                    None => {}
                }
            }
            Spot::Status => self.a.status = v.show().chars().take(200).collect(),
            _ => {}
        }
        Ok(())
    }
    fn act(&mut self, p: &'static Place, at: &[Index], args: &[Value]) -> Told<()> {
        let arg = |i: usize| args.get(i).map_or(Ok(0.), number);
        let key = |v: f64| {
            let k = Some(v).filter(|k| k.fract() == 0. && (0. ..128.).contains(k));
            k.map(|k| k as u8)
                .ok_or_else(|| format!("Keys go from 0 to 127, not {v}"))
        };
        let word = *p.parts.last().expect("a path has parts");
        // Two of a kind differ by their last word.
        let way: i64 = if word.starts_with("previous") { -1 } else { 1 };
        if let Some(done) = self.do_more(p.spot, at, args, way) {
            self.c.settle(self.a);
            return done;
        }
        let by = arg(0)?.round().clamp(-1e6, 1e6) as i64;
        let near =
            |at: usize, by: i64, n: usize| (at as i64 + by).clamp(0, n.max(1) as i64 - 1) as usize;
        match p.spot {
            Spot::Play => {
                let done = self.a.action(Play);
                self.say(done);
            }
            Spot::Stop => {
                let done = self.a.action(Stop);
                self.say(done);
            }
            Spot::Tap => {
                let done = self.a.tap_at(self.at);
                self.say(done);
            }
            Spot::Bars => {
                for _ in 0..by.unsigned_abs().min(1000) {
                    self.a.seek_bars(by.signum() as i32);
                }
            }
            Spot::Jog => self.a.jog(by as i32),
            Spot::HandBack if self.a.strand_strays() => {
                let done = self.a.strand_return_all();
                self.say(done);
            }
            Spot::HandBack => {}
            Spot::Track(of, Field::HandBack) => {
                if let Some(i) = self.track(of, at)?.0 {
                    let held = &self.a.now.session.tracks[i].lane.strands.held;
                    if !held.is_empty() {
                        let done = self.a.strand_return(Owner::Track(i), None);
                        self.say(done);
                    }
                }
            }
            Spot::Track(of, Field::Select) => {
                if let Some(i) = self.track(of, at)?.0 {
                    if self.c.own && of == Of::Cursor {
                        // Bring the selection to the cursor.
                        let done = self.a.show_track(i);
                        self.say(done);
                    } else {
                        self.go(i);
                    }
                }
            }
            Spot::CursorMove => {
                let n = self.a.now.session.tracks.len();
                if n > 0 {
                    self.go(near(self.c.at(self.a), way, n));
                }
            }
            Spot::BankMove => {
                let by = match word {
                    "move" => by,
                    _ => way * self.c.size as i64,
                };
                let n = self.a.now.session.tracks.len();
                self.c.bank = near(self.c.bank, by, n);
                self.c.seen = Some(self.c.at(self.a));
                self.c.settle(self.a);
            }
            Spot::DeviceMove => {
                if let Some((i, n, ..)) = self.device() {
                    self.go_device((i as i64 + way).rem_euclid(n as i64) as usize);
                }
            }
            Spot::DeviceStep(step) => match self.step(step) {
                Some(to) => self.go_device(to),
                None => {
                    self.a.status = match step {
                        Step::Into => "There is nothing in this device",
                        Step::Out => "This device is right on the track",
                        Step::Next | Step::NextChain => "This is the last one here",
                        Step::Previous | Step::PreviousChain => "This is the first one here",
                    }
                    .into();
                }
            },
            Spot::DevicePreset => {
                let far = self.far;
                let here = self.whole();
                let done = here.and_then(|w| self.a.preset_step_at(w, way as i32, far));
                self.say(done);
            }
            Spot::DeviceReplace => {
                let here = self.whole();
                let done = here.and_then(|w| self.a.browser_replace_at(w));
                self.a.browser.far = self.far;
                self.say(done);
            }
            Spot::Browser(Browse::Cancel) => {
                // Nothing opens only to be closed.
                let done = match self.a.browser.shown.is_some() || self.a.windows.browses() {
                    true => {
                        let ready = self.a.browser_reach(self.far);
                        ready.and_then(|()| self.a.browser_cancel())
                    }
                    false => Ok(()),
                };
                self.say(done);
            }
            Spot::Browser(what) => {
                let ready = self.a.browser_reach(self.far);
                let done = ready.and_then(|()| match what {
                    Browse::Move => {
                        let to = near(self.a.browser.at, way, self.a.browser.count());
                        self.a.browser_choose(to);
                        Ok(())
                    }
                    Browse::Try => self.a.browser_try(),
                    _ => self.a.browser_commit(),
                });
                self.say(done);
            }
            Spot::Window(Glass::Next) => {
                let done = self.a.window_next();
                self.say(done);
            }
            Spot::Window(_) => {
                let n = arg(0)?;
                if n.fract() != 0. || !(1. ..=windows::MOST as f64).contains(&n) {
                    return Err(format!("Windows go from 1 to {}, not {n}", windows::MOST));
                }
                let done = self.a.window_send(Some(n as usize - 1));
                self.say(done);
            }
            Spot::PageMove => {
                let at = self.c.focus(self.a).page;
                let n = self.pages().len();
                if n > 0 {
                    let at = at.min(n - 1) as i64;
                    self.go_page((at + way).rem_euclid(n as i64) as usize);
                }
            }
            Spot::GridMove => {
                let down = arg(1)?.round().clamp(-1e6, 1e6) as i64;
                let s = &self.a.now.session;
                let (n, m) = (s.tracks.len(), s.scene_count());
                self.c.grid = (near(self.c.grid.0, by, n), near(self.c.grid.1, down, m));
                self.c.settle(self.a);
            }
            Spot::GridStop => {
                if self.a.live.owns_any() {
                    let done = self.a.halt(None);
                    self.say(done);
                }
            }
            Spot::CellDo(what) => {
                let (i, j) = self.cell(at)?;
                self.do_cell(what, i, j);
            }
            Spot::ColumnStop => {
                let i = self.c.grid.0 + Self::nth(at, 0)?;
                if self.a.live.holds(i) {
                    let done = self.a.halt(Some(i));
                    self.say(done);
                }
            }
            Spot::SceneLaunch | Spot::SceneSecond => {
                let j = self.c.grid.1 + Self::nth(at, 0)?;
                if self.there(0, j) {
                    let second = p.spot == Spot::SceneSecond;
                    let done = self.a.by_way(second, |a| a.launch_pad(j));
                    self.say(done);
                }
            }
            Spot::NotesPlay => {
                let v = arg(1)?;
                self.play(key(arg(0)?)?, v.clamp(0., 1.));
            }
            Spot::NotesStop => self.lift(key(arg(0)?)?),
            Spot::NotesBend => {
                let v = (arg(0)?.clamp(0., 1.) * 16383.).round() as i32 - 8192;
                self.note(LiveMidi::Bend {
                    channel: 0,
                    // Half way is no bend at all.
                    value: if v == 0 || v == -1 { 0 } else { v as i16 },
                });
            }
            Spot::NotesPressure => {
                let key = args.get(1).map(number).transpose()?.map(key).transpose()?;
                self.note(LiveMidi::Pressure {
                    channel: 0,
                    key,
                    value: (arg(0)?.clamp(0., 1.) * 127.).round() as u8,
                });
            }
            Spot::NotesControl => {
                let n = arg(0)?;
                if n.fract() != 0. || !(0. ..120.).contains(&n) {
                    return Err(format!("Controllers go from 0 to 119, not {n}"));
                }
                self.note(LiveMidi::Control {
                    channel: 0,
                    control: n as u8,
                    value: (arg(1)?.clamp(0., 1.) * 127.).round() as u8,
                });
            }
            Spot::NotesOff => {
                self.c.keys.clear();
                let done = self.a.panic();
                self.say(done);
            }
            Spot::Command => {
                let id = Self::words(at, 0)?;
                if commands::registry().find(&id).is_none() {
                    return Err(format!("There is no command called {id}"));
                }
                // Pages for a kind of device are a file of this computer.
                let kept = self.a.view_level() == remote::Level::Kind;
                if self.far && kept && &*id == "remote.take" {
                    return Err("Pages for a kind of device are made at the computer".into());
                }
                if self.c.window > 0 && id.starts_with("go.") {
                    if let Err(e) = self.a.window_to(self.c.window - 1, true) {
                        self.a.status = format!("{e:#}");
                        return Ok(());
                    }
                }
                self.a.control_command(&id);
                // A page beside the mixer goes where there are pages.
                self.a.windows_settle();
            }
            Spot::Undo => {
                let done = self.a.action(Undo);
                self.say(done);
            }
            Spot::Redo => {
                let done = self.a.action(Redo);
                self.say(done);
            }
            _ => {}
        }
        // Whatever was done may have changed what there is.
        self.c.settle(self.a);
        Ok(())
    }
}
