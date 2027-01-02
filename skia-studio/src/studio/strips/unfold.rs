// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip of a track unfolds into strips for the layers of its instrument,
//! or for the pads of its drum machine, and those unfold again. What is
//! unfolded is remembered by each window.
//!
//! A layer sets what the Devices tab sets, and a pad what the page of the drum
//! machine sets: all of them are settings of the track, so that curves,
//! modulators and controllers find them at the same address from everywhere.
use super::super::{
    mixer::{Insert, Key, Lane, Level, Slot, Spot, Strip},
    nest::tree::{self, Item},
    *,
};
use crate::{
    audio::{
        automation::{Owner, Param},
        instruments::{self, pad_place, Kind as Sort, MUTE, PADS, SOLO},
        routing::Send,
        within::Inner,
    },
    session::{
        rig::{Kind, Way},
        Lane as Channel,
    },
};

/// Settings of a pad in the drum machine.
const GAIN: usize = 7;
const PAN: usize = 8;
/// The most that the gain of a pad does, 12 dB, and that of any fader.
const LOUD: f64 = 3.981_071_705_534_972_5;
const FULL: f64 = 2.;
/// How long a meter goes on for a controller that no longer asks for it.
const ASKED: std::time::Duration = std::time::Duration::from_secs(2);
/// Travel of a pad's gain in decibels.
const LOW: f64 = -60.;
pub(in crate::studio) const HIGH: f64 = 12.;

pub const NO_LAYERS: &str = "Only folders and instruments with layers or pads unfold";
const WHOLE: &str = "Only whole tracks can do that. Go to the strip of the track";
const BARE: &str = "This pad has no devices yet. Add a send, or put devices on it first";

/// A chain whose layers or pads have strips of their own, with the name of its
/// track, which finds it again when the tracks move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub track: usize,
    pub way: Way,
    pub name: String,
}
/// One strip that a chain unfolds into.
#[derive(Clone, Copy)]
enum Inside {
    /// By position.
    Cell(usize),
    Pad(usize),
}

impl Lane {
    /// The track that a strip is of, or of a part of.
    pub fn track(self) -> Option<usize> {
        match self {
            Self::Track(i) | Self::Layer(i, _) | Self::Pad(i, ..) => Some(i),
            Self::Folder(..) | Self::Bus(_) | Self::Stem(_) => None,
        }
    }
    fn pad(self) -> Option<u8> {
        match self {
            Self::Pad(_, _, pad) => Some(pad),
            _ => None,
        }
    }
    /// The chain of the track that it is about.
    pub fn way(self) -> Way {
        match self {
            Self::Layer(_, way) | Self::Pad(_, way, _) => way,
            _ => Way::default(),
        }
    }
    /// It is a layer or a pad.
    pub fn inner(self) -> bool {
        matches!(self, Self::Layer(..) | Self::Pad(..))
    }
    /// What the end of its fader is, as linear gain.
    pub fn most(self) -> f64 {
        match self {
            Self::Pad(..) => LOUD,
            _ => FULL,
        }
    }
    /// The gain that a setting of its fader stands for, and back.
    pub fn gain(self, v: f32) -> f64 {
        match (self, f64::from(v)) {
            (Self::Pad(..), v) if v <= 0. => 0.,
            (Self::Pad(..), v) => 10f64.xpowf((LOW + v * (HIGH - LOW)) / 20.),
            (_, v) => v * FULL,
        }
    }
    pub fn ungain(self, gain: f64) -> f32 {
        match self {
            Self::Pad(..) => {
                let db = 20. * gain.max(1e-6).xlog10();
                // As exact as the page of the drum machine has it.
                let db = (db * 10.).round() / 10.;
                ((db - LOW) / (HIGH - LOW)).clamp(0., 1.) as f32
            }
            _ => (gain / FULL).clamp(0., 1.) as f32,
        }
    }
    /// The whole for the engine's meters.
    pub fn told(self) -> Option<Inner> {
        match self {
            Self::Layer(track, way) => Some(Inner {
                track,
                way,
                pad: None,
            }),
            Self::Pad(track, way, pad) => Some(Inner {
                track,
                way,
                pad: Some(pad),
            }),
            _ => None,
        }
    }
    /// Where one of the settings that all strips have is for this one.
    pub fn setting(self, p: Param) -> Option<Param> {
        match self {
            Self::Layer(_, way) => Some(p.under(way)),
            Self::Pad(_, way, pad) => {
                let k = match p {
                    Param::Volume => GAIN,
                    Param::Balance => PAN,
                    Param::Mute => MUTE,
                    _ => return None,
                };
                Some(of_pad(way, pad, k))
            }
            _ => Some(p),
        }
    }
}
fn of_pad(way: Way, pad: u8, k: usize) -> Param {
    let kind = Sort::Drums;
    let id = kind.layout().id(pad_place(pad.into(), k));
    Param::Patch { kind, id }.under(way)
}
/// A share of a range leaves the last bit of a number open. A pad gets just the
/// decibels that its own page writes.
pub(in crate::studio) fn neat(s: &mut Session, owner: Owner, p: &Param) {
    let (way, own) = p.split();
    let (
        Owner::Track(i),
        Param::Patch {
            kind: Sort::Drums,
            id,
        },
    ) = (owner, own)
    else {
        return;
    };
    let l = s
        .tracks
        .get_mut(i)
        .and_then(|t| t.lane.within_mut(way.path()));
    let kit = l.and_then(|l| l.sequence.as_mut()?.patch.as_mut());
    if let Some((p, k)) = kit.zip(Sort::Drums.layout().find(id)) {
        p.put(k, ((f64::from(p.at(k)) * 1e4).round() / 1e4) as f32);
    }
}
fn kit(l: &Channel) -> Option<&instruments::Patch> {
    let p = l.sequence.as_ref()?.patch.as_ref()?;
    let plugin = l.plugin.as_ref().is_some_and(|p| p.instrument());
    (p.kind == Sort::Drums && !plugin && l.rigged().is_none()).then_some(p)
}
/// The strips of a chain, from left to right.
fn insides(l: &Channel) -> Vec<Inside> {
    let rig = l.rig.as_deref();
    let Some(patch) = kit(l) else {
        let all = rig.map_or(0, |r| r.cells.len());
        return (0..all).map(Inside::Cell).collect();
    };
    let Some(rig) = rig.filter(|r| r.kind == Kind::Pads) else {
        let used = |p: &usize| patch.pad_name(*p).is_some();
        return (0..PADS).filter(used).map(Inside::Pad).collect();
    };
    // The chain of a pad plays in its place.
    let mut all = vec![];
    for p in 0..PADS {
        let own = |c: &session::rig::Cell| c.pad.map(usize::from) == Some(p);
        match rig.cells.iter().position(own) {
            Some(k) => all.push(Inside::Cell(k)),
            None if patch.pad_name(p).is_some() => all.push(Inside::Pad(p)),
            None => {}
        }
    }
    let lost = |k: &usize| rig.cells[*k].pad.is_none_or(|p| usize::from(p) >= PADS);
    all.extend((0..rig.cells.len()).filter(lost).map(Inside::Cell));
    all
}
/// It has layers or pads to show.
fn unfolds(l: &Channel) -> bool {
    let rig = l.rig.as_deref().is_some_and(|r| !r.cells.is_empty());
    rig || kit(l).is_some_and(|p| (0..PADS).any(|i| p.pad_name(i).is_some()))
}
/// Where a track is that was `at` a place under this name: there, or at the
/// nearest place with the name.
pub(super) fn place_of(tracks: &[session::Track], at: usize, name: &str) -> usize {
    let called = |i: &usize| tracks.get(*i).is_some_and(|t| t.lane.name == name);
    if called(&at) {
        return at;
    }
    let same = (0..tracks.len()).filter(called);
    same.min_by_key(|i| i.abs_diff(at)).unwrap_or(at)
}
fn holds(outer: Way, inner: Way) -> bool {
    inner.path().len() > outer.path().len() && inner.path().starts_with(outer.path())
}

/// Sends as a strip shows them: the bus with its name, how much, and whether
/// it is ahead of the fader.
type Named<'a> = dyn Fn(&[Send]) -> Vec<(u16, String, f32, bool)> + 'a;
/// What the strips of one track are made with.
struct Making<'a> {
    track: usize,
    rows: &'a [tree::Row],
    open: &'a [Open],
    sends: &'a Named<'a>,
}

impl Studio {
    fn chain(&self, track: usize, way: Way) -> Option<&Channel> {
        self.now.session.tracks.get(track)?.lane.within(way.path())
    }
    /// The chain whose strips are shown or not from here: its own, or that
    /// around a strip that has none.
    fn unfold_at(&self, lane: Lane) -> Option<(usize, Way)> {
        let track = lane.track()?;
        let own = match lane {
            Lane::Pad(..) => return Some((track, lane.way())),
            _ => lane.way(),
        };
        if self.chain(track, own).is_some_and(unfolds) {
            return Some((track, own));
        }
        own.out().map(|(way, _)| (track, way))
    }
    pub(in crate::studio) fn unfolded(&self, track: usize, way: Way) -> bool {
        let mut open = self.mixer.own.open.iter();
        open.any(|o| (o.track, o.way) == (track, way))
    }
    /// Chains stay unfolded when their tracks get another place or name.
    pub(in crate::studio) fn unfold_sync(&mut self) {
        if self.mixer.own.open.is_empty() {
            return;
        }
        let tracks = &self.now.session.tracks;
        let holds = |i: usize, way: Way| {
            let l = tracks.get(i).and_then(|t| t.lane.within(way.path()));
            l.is_some_and(unfolds)
        };
        self.mixer.own.open.retain_mut(|o| {
            o.track = place_of(tracks, o.track, &o.name);
            if let Some(t) = tracks.get(o.track) {
                o.name.clone_from(&t.lane.name);
            }
            holds(o.track, o.way)
        });
    }
    /// Whether the strip of a track folds, and if it is folded now.
    pub(in crate::studio) fn fold_state(&self, track: usize) -> Option<bool> {
        let there = self.chain(track, Way::default()).is_some_and(unfolds);
        there.then(|| !self.unfolded(track, Way::default()))
    }
    /// Every device of a track, folded in the list of them or not.
    pub(in crate::studio) fn tree_whole(&self, track: usize) -> Vec<tree::Row> {
        let t = self.now.session.tracks.get(track);
        t.map_or(vec![], |t| tree::rows(&t.lane, &|_, _, usual| usual))
    }
    /// Put the strips of what is unfolded behind that of the track.
    pub(in crate::studio) fn strips_unfold(
        &self,
        strips: &mut Vec<Strip>,
        track: usize,
        sends: &Named<'_>,
    ) {
        if !self.unfolded(track, Way::default()) {
            return;
        }
        let Some(outer) = strips.last_mut() else {
            return;
        };
        let rows = self.tree_whole(track);
        let of = Making {
            track,
            rows: &rows,
            open: &self.mixer.own.open,
            sends,
        };
        // What a strip of its own shows is not listed twice.
        outer.inserts.retain(|i| match i.slot {
            Slot::Nested(way, _) => way == Way::default(),
            _ => true,
        });
        let depth = outer.depth;
        self.unfold_chain(strips, &of, Way::default(), depth + 1);
    }
    fn unfold_chain(&self, strips: &mut Vec<Strip>, of: &Making, way: Way, depth: u8) {
        let Some(l) = self.chain(of.track, way) else {
            return;
        };
        for x in insides(l) {
            match (x, l.rig.as_deref(), kit(l)) {
                (Inside::Pad(p), _, Some(patch)) => {
                    strips.push(pad_strip(of, way, patch, p, depth))
                }
                (Inside::Cell(k), Some(rig), _) => {
                    let c = &rig.cells[k];
                    let own = way.then(c.id);
                    let open = of.open.iter().any(|o| (o.track, o.way) == (of.track, own));
                    strips.push(Strip {
                        lane: Lane::Layer(of.track, own),
                        name: tree::cell_name(l, rig, k),
                        depth,
                        folded: unfolds(&c.lane).then_some(!open),
                        gain: c.lane.volume,
                        pan: c.lane.pan,
                        mute: c.lane.mute,
                        solo: c.lane.solo,
                        safe: false,
                        cue: false,
                        side: None,
                        off: c.off || l.chain_rests(Way::default().then(c.id)),
                        comment: c.lane.comment.clone(),
                        output: String::new(),
                        group: String::new(),
                        sends: (of.sends)(&c.lane.routing.sends),
                        inserts: inserts_in(of, own, c.on, open),
                        stem: None,
                    });
                    if open {
                        self.unfold_chain(strips, of, own, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    // -------------------------------------------------------------- the focus

    /// Choose a layer or pad, so that its pages show the same.
    pub(in crate::studio) fn unfold_choose(&mut self, lane: Lane) {
        match lane {
            Lane::Layer(_, way) => {
                if let Some((out, id)) = way.out() {
                    self.tree_go(out, Item::Cell(id));
                }
            }
            Lane::Pad(_, way, pad) => {
                self.walk_to(way);
                self.midi.inst.pad = pad.into();
            }
            _ => {}
        }
    }
    /// The strip that stands in for one that is not there.
    pub(in crate::studio) fn unfold_around(strips: &[Strip], lane: Lane) -> Option<usize> {
        let there = |l: Lane| strips.iter().position(|s| s.lane == l);
        let track = lane.track().filter(|_| lane.inner())?;
        let mut way = lane.way();
        if let Lane::Layer(..) = lane {
            way = way.out().map_or(way, |w| w.0);
        }
        while way != Way::default() {
            if let Some(n) = there(Lane::Layer(track, way)) {
                return Some(n);
            }
            way = way.out()?.0;
        }
        there(Lane::Track(track))
    }

    // ----------------------------------------------------------- what it does

    /// Show the layers or pads of a strip, or put them away. From one of them
    /// the strip around it folds.
    fn unfold_turn(&mut self, lane: Lane) -> Result<()> {
        let (track, way) = self.unfold_at(lane).context(NO_LAYERS)?;
        let l = self.chain(track, way).context("This strip is gone")?;
        let (n, pads) = (insides(l).len(), kit(l).is_some());
        ensure!(n > 0, NO_LAYERS);
        let name = self.now.session.tracks[track].lane.name.clone();
        let open = self.unfolded(track, way);
        let own = &mut self.mixer.own.open;
        match open {
            // Those inside of it are remembered.
            true => own.retain(|o| (o.track, o.way) != (track, way)),
            false => own.push(Open { track, way, name }),
        }
        let outer = match way == Way::default() {
            true => Lane::Track(track),
            false => Lane::Layer(track, way),
        };
        self.mixer_refresh();
        if let Some(k) = self.mixer.strips.iter().position(|s| s.lane == outer) {
            if self.mixer.at != k {
                self.mixer_select(k)?;
            }
            self.mixer_reveal();
        }
        let what = match pads {
            true => arrange::count(n, "pad"),
            false => arrange::count(n, "layer"),
        };
        self.status = match open {
            true => said!("{what} folded into one strip", what),
            false => said!("{what} beside each other   •   F folds them again", what),
        };
        Ok(())
    }
    /// Set a value of a layer or pad as its own page does, in one step.
    pub(in crate::studio) fn part_put(&mut self, owner: Owner, p: Param, v: f32) -> Result<()> {
        if self.strand_writes(owner) && self.play.is_some() {
            self.take_hold(owner, p, v, envelope::Hold::Brief);
            return Ok(());
        }
        ensure!(!self.live.running, commands::LIVE);
        self.param_rest(None);
        let played = p.played();
        self.param_moved(owner, p, v)?;
        // A pad is rendered, which only waits while a knob still turns.
        if played {
            self.midi_settings()?;
        }
        self.param_rest(None);
        Ok(())
    }
    pub(in crate::studio) fn inner_mute(&mut self, lane: Lane) -> Result<()> {
        let owner = Owner::Track(lane.track().context(NO_LAYERS)?);
        let p = lane.setting(Param::Mute).context(NO_LAYERS)?;
        let now = self.param_now(owner, &p).context("This strip is gone")?;
        self.part_put(owner, p, 1. - now.round())
    }
    /// Deactivate a layer or pad, or bring it back.
    pub(in crate::studio) fn inner_rest(&mut self, lane: Lane, off: bool) -> Result<()> {
        let part = match lane {
            Lane::Layer(_, way) => {
                let (out, id) = way.out().context("This layer is gone")?;
                rest::Part::Within(out, Item::Cell(id))
            }
            _ => rest::Part::PadIn(lane.way(), usize::from(lane.pad().context(NO_LAYERS)?)),
        };
        let owner = Owner::Track(lane.track().context(NO_LAYERS)?);
        self.parts_rest(owner, &[part], off)
    }
    /// The strips of all layers and pads of a track, however deep, in the
    /// order in which they unfold.
    pub(in crate::studio) fn inner_lanes(&self, track: usize) -> Vec<Lane> {
        fn walk(l: &Channel, at: (usize, Way), all: &mut Vec<Lane>) {
            for x in insides(l) {
                match x {
                    Inside::Pad(p) => all.push(Lane::Pad(at.0, at.1, p as u8)),
                    Inside::Cell(k) => {
                        let Some(c) = l.rig.as_deref().and_then(|r| r.cells.get(k)) else {
                            continue;
                        };
                        let own = at.1.then(c.id);
                        all.push(Lane::Layer(at.0, own));
                        walk(&c.lane, (at.0, own), all);
                    }
                }
            }
        }
        let mut all = vec![];
        if let Some(l) = self.chain(track, Way::default()) {
            walk(l, (track, Way::default()), &mut all);
        }
        all
    }
    /// What is told about one of them: its name, and whether it is muted, on
    /// solo and active.
    pub(in crate::studio) fn inner_told(&self, lane: Lane) -> Option<(String, bool, bool, bool)> {
        let track = lane.track()?;
        if let Lane::Pad(_, way, p) = lane {
            let patch = kit(self.chain(track, way)?)?;
            let on = |k: usize| patch.at(pad_place(p.into(), k)) >= 0.5;
            let off = patch.pads.get(usize::from(p)).is_some_and(|x| x.off);
            let name = patch.pad_name(p.into()).unwrap_or_default();
            return Some((name.to_string(), on(MUTE), on(SOLO), !off));
        }
        let (out, id) = lane.way().out()?;
        let l = self.chain(track, out)?;
        let rig = l.rig.as_deref()?;
        let k = rig.cells.iter().position(|c| c.id == id)?;
        let c = &rig.cells[k];
        Some((tree::cell_name(l, rig, k), c.lane.mute, c.lane.solo, !c.off))
    }
    /// The peak of one of them, for a controller. It is measured from the next
    /// moment on, for as long as somebody goes on asking.
    pub(in crate::studio) fn inner_peak(&mut self, lane: Lane) -> f32 {
        let now = Instant::now();
        let asked = &mut self.mixer.asked;
        match asked.iter_mut().find(|x| x.0 == lane) {
            Some(x) => x.1 = now,
            None => asked.push((lane, now)),
        }
        self.mixer.level(lane).peak
    }
    fn pad_switch(&mut self, lane: Lane, k: usize) -> Result<()> {
        let Lane::Pad(i, way, pad) = lane else {
            return Ok(());
        };
        let (owner, p) = (Owner::Track(i), of_pad(way, pad, k));
        let now = self.param_now(owner, &p).context("This pad is gone")?;
        self.part_put(owner, p, 1. - now.round())
    }
    /// Change the layers beside this one, all in one step.
    fn layers_change(
        &mut self,
        (track, way): (usize, Way),
        label: &str,
        edit: impl FnOnce(&mut session::rig::Rig, u16) -> Result<()>,
    ) -> Result<()> {
        let (out, id) = way.out().context("This layer is gone")?;
        self.arrange_change(label, |s| {
            let lent = s.lend_slots(track);
            let t = s.tracks.get_mut(track).context("This layer is gone")?;
            let old = t.clone();
            let l = t.lane.within_mut(out.path());
            let r = l.and_then(|l| l.rig.as_mut());
            edit(r.context("This layer is gone")?, id)?;
            if lent {
                s.return_slots(track);
            }
            s.reprint(track, &old)
        })
    }
    /// Solo a layer or pad. `alone` takes the solos of those beside it away.
    pub(in crate::studio) fn solo_inside(&mut self, lane: Lane, alone: bool) -> Result<()> {
        match lane {
            Lane::Layer(i, way) => self.layers_change((i, way), "Solo layer", |r, id| {
                let only = r.cells.iter().all(|c| c.lane.solo == (c.id == id));
                for c in &mut r.cells {
                    if c.id == id {
                        c.lane.solo = !(only && alone || c.lane.solo && !alone);
                    } else if alone {
                        c.lane.solo = false;
                    }
                }
                Ok(())
            }),
            Lane::Pad(..) if !alone => self.pad_switch(lane, SOLO),
            Lane::Pad(i, way, pad) => {
                let l = self.chain(i, way).and_then(kit);
                let p = l.context("This pad is gone")?;
                let on = |k: usize| p.at(pad_place(k, SOLO)) >= 0.5;
                let only = (0..PADS).all(|k| on(k) == (k == usize::from(pad)));
                self.patch_edit("Solo pad", |p, _| {
                    for k in 0..PADS {
                        let want = !only && k == usize::from(pad);
                        p.put(pad_place(k, SOLO), f32::from(u8::from(want)));
                    }
                    Ok(())
                })
            }
            _ => Ok(()),
        }
    }
    /// A pad gets a chain that begins with its own sound, and then this send.
    fn pad_send(&mut self, way: Way, pad: u8, track: usize) -> Result<()> {
        let l = self.chain(track, way).and_then(kit);
        let patch = l.context("This pad is gone")?;
        let own = patch.lone_pad(pad.into());
        let own = own.context("This pad has no sound yet")?;
        // Its level, pan and switches go along with the sound.
        let mut at = None;
        self.arrange_change("Send of a pad", |s| {
            let lent = s.lend_slots(track);
            let old = s.tracks[track].clone();
            let t = &mut s.tracks[track];
            let id = t.pad_with(way, pad.into(), own)?;
            let lane = Lane::Layer(track, way.then(id));
            if lent {
                s.return_slots(track);
            }
            s.reprint(track, &old)?;
            super::super::mixer::add_send(s, lane)?;
            at = Some(lane);
            Ok(())
        })?;
        self.mixer_refresh();
        let mine = |s: &Strip| Some(s.lane) == at;
        if let Some(n) = self.mixer.strips.iter().position(mine) {
            self.mixer_select(n)?;
        }
        self.mixer.spot = Spot::Send(0);
        self.status = said!(
            "Pad {pad} plays a chain of its own now, which has the send",
            pad = pad + 1
        );
        Ok(())
    }
    /// What a key of the mixer does to one of these strips. False leaves it to
    /// what the key does to any strip.
    pub(in crate::studio) fn unfold_do(&mut self, k: Key) -> Result<bool> {
        let Some(lane) = self.mixer.strips.get(self.mixer.at).map(|s| s.lane) else {
            return Ok(false);
        };
        if let (Lane::Track(i), Key::Fold) = (lane, k) {
            ensure!(self.fold_state(i).is_some(), NO_LAYERS);
            return self.unfold_turn(lane).map(|_| true);
        }
        if !lane.inner() {
            return Ok(false);
        }
        if let Some(no) = self.inner_refusal(k) {
            bail!("{no}", no);
        }
        match (k, lane) {
            (Key::Fold, _) => {
                self.unfold_turn(lane)?;
                return Ok(true);
            }
            (Key::Mute, _) => self.inner_mute(lane)?,
            (Key::Solo, _) => self.solo_inside(lane, self.solo_ends())?,
            (Key::SoloOnly, _) => self.solo_inside(lane, true)?,
            (Key::RestStrip, _) => {
                let off = self.mixer.strips[self.mixer.at].off;
                self.inner_rest(lane, !off)?;
                return Ok(true);
            }
            (Key::AddSend, Lane::Pad(i, way, pad)) => {
                self.pad_send(way, pad, i)?;
                return Ok(true);
            }
            _ => return Ok(false),
        }
        self.mixer_say();
        Ok(true)
    }
    /// Why a key does nothing on the strip of a layer or pad.
    pub(in crate::studio) fn inner_refusal(&self, k: Key) -> Option<&'static str> {
        let s = self.mixer.strips.get(self.mixer.at)?;
        if let (Lane::Track(i), Key::Fold) = (s.lane, k) {
            return self.fold_state(i).is_none().then_some(NO_LAYERS);
        }
        if !s.lane.inner() {
            return None;
        }
        let pad = matches!(s.lane, Lane::Pad(..));
        match k {
            Key::Cue | Key::Side(_) | Key::SoloSafe | Key::Arm => Some(WHOLE),
            Key::Bypass | Key::Rest | Key::Open | Key::Carry(_) if pad => Some(BARE),
            _ => None,
        }
    }

    // ----------------------------------------------------------------- meters

    /// The levels of all of them that any window shows.
    pub(in crate::studio) fn inner_tick(&mut self, seen: &[Lane], fall: f32) {
        let now = Instant::now();
        let mut old = std::mem::take(&mut self.mixer.inner);
        self.mixer.asked.retain(|x| now - x.1 < ASKED);
        let asked = self.mixer.asked.iter().map(|x| x.0);
        let seen: Vec<Lane> = seen.iter().copied().chain(asked).collect();
        let want: Vec<Inner> = seen.iter().filter_map(|l| l.told()).collect();
        if let Some(p) = self.handplay.sounding(&self.play) {
            p.levels().within.want(&want);
        }
        let time = self.printed_time();
        let mut ahead = vec![];
        for lane in &seen {
            if self.mixer.inner.iter().any(|x| x.0 == *lane) {
                continue;
            }
            let was = old.iter().position(|x| x.0 == *lane);
            let mut l = was.map_or(Level::default(), |k| old.swap_remove(k).1);
            let play = self.handplay.sounding(&self.play);
            let told = || play?.levels().within.told(lane.told()?);
            let found = told().or_else(|| {
                // Pads of a track that was rendered.
                let Lane::Pad(i, way, pad) = *lane else {
                    return None;
                };
                if way != Way::default() {
                    return None;
                }
                if !ahead.contains(&i) {
                    ahead.push(i);
                }
                self.printed_pad(i, pad, time?)
            });
            let (peak, rms) = found.unwrap_or_default();
            l.hear(peak, rms, fall, now);
            self.mixer.inner.push((*lane, l));
        }
        // Clip marks of those that are out of sight stay.
        old.retain(|x| x.1.clip);
        self.mixer.inner.extend(old);
        self.printed_tick(&ahead);
    }
}
fn pad_strip(of: &Making, way: Way, patch: &instruments::Patch, p: usize, depth: u8) -> Strip {
    let lane = Lane::Pad(of.track, way, p as u8);
    let at = |k: usize| patch.at(pad_place(p, k));
    let gain = f64::from(at(GAIN));
    Strip {
        lane,
        name: told!("{number} {pad_name}", number = p + 1, pad_name = patch.pad_name(p).unwrap_or_default()),
        depth,
        folded: None,
        gain: match gain <= LOW {
            true => 0.,
            false => 10f64.xpowf(gain / 20.),
        },
        pan: f64::from(at(PAN)) / 100.,
        mute: at(MUTE) >= 0.5,
        solo: at(SOLO) >= 0.5,
        safe: false,
        cue: false,
        side: None,
        off: patch.pads.get(p).is_some_and(|x| x.off),
        comment: String::new(),
        output: String::new(),
        group: String::new(),
        sends: vec![],
        inserts: vec![],
        stem: None,
    }
}
/// The devices of a layer, without those that have strips of their own.
fn inserts_in(of: &Making, own: Way, on: bool, open: bool) -> Vec<Insert> {
    let mine = |r: &&tree::Row| r.way == own || holds(own, r.way) && !open;
    let mut rows = of.rows.iter().filter(mine).peekable();
    let base = rows.peek().map_or(0, |r| r.depth);
    let one = |r: &tree::Row| Insert {
        slot: Slot::Nested(r.way, r.item),
        name: r.name.clone(),
        on: r.on && on,
        off: r.off,
        depth: r.depth.saturating_sub(base).min(255) as u8,
        pic: None,
        key: String::new(),
    };
    rows.filter(|r| !matches!(r.item, Item::Chain(..)))
        .map(one)
        .collect()
}

#[cfg(test)]
#[path = "unfold_tests.rs"]
pub mod tests;
