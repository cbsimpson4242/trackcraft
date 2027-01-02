// SPDX-License-Identifier: GPL-3.0-or-later
//! TrackCraft's own instruments and effects as devices of an exchange file.
//! Each has a lasting name, the parameters that automation can name, and a
//! state that brings it back exactly.
use super::super::{notefx::Chain, *};
use crate::audio::{
    automation::{self, Knob, Owner, Param},
    instruments::{self, Kind},
    modular,
    modulation::Modulators,
    routing, sound,
};
use serde_json::{json, Value};

#[path = "rack/fresh.rs"]
mod fresh;

pub const VENDOR: &str = "TrackCraft";
const PREFIX: &str = "com.trackcraft.";

/// A device, in the order that sound passes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    NoteFx,
    /// Hosted plug-ins that change notes ahead of the instrument.
    Players,
    Instrument,
    /// Chains in the place of the instrument, or beside it, with all in them.
    Container,
    /// An instrument outside of the computer, with the port it is behind.
    External,
    Plugin,
    /// Controllers that a hosted instrument is sent. They follow it.
    Controls,
    Modular,
    Sound,
    /// A filter, drive or delay by its place in the chain.
    Insert(usize),
    Quick,
    Motion,
    /// The gain and pan curves ahead of the devices.
    Envelope,
    Room,
    Sidechain,
    /// All modulators of a track or bus. They follow the devices they move.
    Modulators,
}
impl Unit {
    pub fn id(self) -> String {
        let name = match self {
            Self::NoteFx => "note-effects",
            Self::Players => "note-plug-ins",
            Self::Instrument => "instrument",
            Self::Container => "container",
            Self::External => "external-instrument",
            Self::Plugin => "plug-in",
            Self::Controls => "plug-in-controllers",
            Self::Modular => "modular",
            Self::Sound => "sound",
            Self::Insert(_) => "insert",
            Self::Quick => "quick-filter",
            Self::Motion => "motion",
            Self::Envelope => "envelope",
            Self::Room => "room",
            Self::Sidechain => "sidechain",
            Self::Modulators => "modulators",
        };
        format!("{PREFIX}{name}")
    }
    /// The first of its kind. The place of an insert is counted elsewhere.
    pub fn of(id: &str) -> Option<Self> {
        [
            Self::NoteFx,
            Self::Players,
            Self::Instrument,
            Self::Container,
            Self::External,
            Self::Controls,
            Self::Modular,
            Self::Sound,
            Self::Insert(0),
            Self::Quick,
            Self::Motion,
            Self::Envelope,
            Self::Room,
            Self::Sidechain,
            Self::Modulators,
        ]
        .into_iter()
        .find(|u| u.id() == id)
    }
    /// Role in an exchange file.
    pub fn role(self, l: Option<&Lane>) -> &'static str {
        let played = l.is_some_and(|l| l.sequence.is_some() || !l.notes.is_empty());
        match self {
            Self::NoteFx | Self::Players => "noteFX",
            Self::Instrument | Self::External => "instrument",
            Self::Modular | Self::Container if played => "instrument",
            _ => "audioFX",
        }
    }
    fn holds(self, l: Option<&Lane>, p: &Param) -> bool {
        match (self, p.base()) {
            (Self::Instrument, p) => p.played(),
            (Self::NoteFx, Param::Notes { .. } | Param::NoteNode { .. })
            | (Self::Container, Param::Within { .. } | Param::Rig(_) | Param::Edge { .. })
            | (Self::Plugin, Param::Plugin { .. })
            | (Self::Players, Param::Player { .. })
            | (Self::External | Self::Controls, Param::Control(_))
            | (Self::Modular, Param::Node { .. })
            | (Self::Sound, Param::Module { .. } | Param::Hosted { .. } | Param::Macro(_))
            | (Self::Quick, Param::Insert { device: 0, .. })
            | (Self::Motion, Param::Tremolo | Param::AutoPan)
            | (Self::Envelope, Param::Gain | Param::Pan)
            | (Self::Room, Param::Room)
            | (Self::Sidechain, Param::Sidechain(_))
            | (Self::Modulators, Param::Modulator { .. } | Param::Route { .. }) => true,
            (Self::Insert(i), Param::Insert { device, .. }) if *device != 0 => l
                .and_then(|l| automation::devices(l).nth(i))
                .is_some_and(|d| d.0 == *device),
            _ => false,
        }
    }
}

/// The parameters of one device, in an order that depends on its state alone.
pub fn params(s: &Session, owner: Owner, unit: Unit) -> Vec<Param> {
    let lane = match owner {
        Owner::Track(i) => s.tracks.get(i).map(|t| &t.lane),
        _ => None,
    };
    let mut all = automation::every(s, owner);
    if let (Unit::Room, Some(_)) = (unit, lane) {
        return vec![Param::Room];
    }
    all.retain(|p| unit.holds(lane, p));
    // Files count these. Those of earlier builds end before the settings that
    // came later. Chains of containers came between two rounds of such
    // settings, and have the first of them where they are.
    let added = |p: &Param| match p.inmost() {
        Param::Patch { kind, id } if matches!(p, Param::Within { .. }) => kind.latest(id),
        Param::Patch { kind, id } => kind.added(id),
        Param::Node { kind, param, .. } => *param as usize >= kind.first_settings(),
        _ => false,
    };
    // Those of sound devices came last of all.
    let newest = |p: &Param| match p.inmost() {
        Param::Module { kind, param, .. } => *param as usize >= kind.first(),
        _ => false,
    };
    // What has come since then stands behind all of it.
    let latest = |p: &Param| match p.inmost() {
        Param::Patch { kind, id } => kind.last_round(id),
        Param::Node { kind, param, .. } => *param as usize >= kind.known_settings(),
        Param::Modulator { kind, param, .. } => *param as usize >= kind.known_settings(),
        _ => false,
    };
    let (keyed, all): (Vec<_>, Vec<_>) = all.into_iter().partition(fresh::latest);
    let (behind, all): (Vec<_>, Vec<_>) = all.into_iter().partition(fresh::last);
    let (newer, all): (Vec<_>, Vec<_>) = all.into_iter().partition(fresh::newer);
    let (fresh, all): (Vec<_>, Vec<_>) = all.into_iter().partition(fresh::fresh);
    let (end, all): (Vec<_>, Vec<_>) = all.into_iter().partition(latest);
    let (last, all): (Vec<_>, Vec<_>) = all.into_iter().partition(newest);
    let (late, mut all): (Vec<_>, Vec<_>) = all.into_iter().partition(added);
    all.extend(late);
    all.extend(last);
    all.extend(end);
    all.extend(fresh);
    all.extend(newer);
    all.extend(behind);
    all.extend(keyed);
    all
}

/// The devices a track has, with whether each is on.
pub fn of_lane(t: &Track, envelope: bool) -> Vec<(Unit, bool)> {
    let l = &t.lane;
    let mut out = vec![];
    if let Ok(seq) = t.sequence() {
        if !seq.fx.is_empty() {
            out.push((Unit::NoteFx, true));
        }
        if !l.players.is_empty() {
            out.push((Unit::Players, true));
        }
        out.push((Unit::Instrument, true));
    }
    if let Some(rig) = &l.rig {
        out.push((Unit::Container, rig.on));
    }
    if l.midi.output.is_some() {
        out.push((Unit::External, true));
    }
    if envelope {
        out.push((Unit::Envelope, true));
    }
    if l.plugin.is_some() {
        out.push((Unit::Plugin, !l.bypass));
    }
    let controls = l.plugin.as_ref().map_or(0, |p| p.controls.len());
    if controls > 0 && l.midi.output.is_none() {
        out.push((Unit::Controls, true));
    }
    if l.modular != modular::Patch::default() {
        out.push((Unit::Modular, l.modular.enabled));
    }
    if l.sound != sound::Patch::default() {
        out.push((Unit::Sound, l.sound.enabled));
    }
    if l.fx != Fx::Dry {
        out.push((Unit::Quick, true));
    }
    out.extend((l.chain.iter().enumerate()).map(|(i, d)| (Unit::Insert(i), d.enabled)));
    let clips = l.clips.iter().chain(l.slots.iter().flatten().flatten());
    let curves: Vec<_> = l
        .curves
        .iter()
        .chain(clips.flat_map(|c| &c.curves))
        .chain(launcher::sweeps::curves(&l.sweeps))
        .collect();
    let has = |f: fn(&Param) -> bool| curves.iter().any(|c| f(c.param.base()));
    if l.depth != 0. || l.pan_depth != 0. || has(|p| matches!(p, Param::Tremolo | Param::AutoPan)) {
        out.push((Unit::Motion, true));
    }
    if l.send != 0. || has(|p| *p == Param::Room) {
        out.push((Unit::Room, true));
    }
    if l.routing.dynamics != Default::default() || has(|p| matches!(p, Param::Sidechain(_))) {
        out.push((
            Unit::Sidechain,
            l.routing.dynamics.key != routing::Key::None,
        ));
    }
    if !l.modulation.is_empty() {
        out.push((Unit::Modulators, true));
    }
    out
}
pub fn of_bus(b: &routing::Bus) -> Vec<(Unit, bool)> {
    let mut out = vec![];
    if b.effects != sound::Patch::default() {
        out.push((Unit::Sound, b.effects.enabled));
    }
    let moves = |c: &automation::Curve| matches!(c.param.base(), Param::Sidechain(_));
    if b.dynamics != Default::default() || b.curves
        .iter()
        .chain(launcher::sweeps::curves(&b.sweeps))
        .any(moves)
    {
        out.push((Unit::Sidechain, b.dynamics.key != routing::Key::None));
    }
    if !b.modulation.is_empty() {
        out.push((Unit::Modulators, true));
    }
    out
}
pub fn name(t: Option<&Track>, unit: Unit) -> String {
    let l = t.map(|t| &t.lane);
    match unit {
        Unit::NoteFx => "TrackCraft Note Effects".into(),
        Unit::Instrument => {
            let seq = t.and_then(|t| t.sequence().ok());
            let own = seq.map_or("Synth", |s| match (s.instrument, &s.patch) {
                (_, Some(p)) => p.kind.name(),
                (Instrument::Drums, _) => "Drums",
                (Instrument::Sampler, _) => "Sampler",
                _ => "Synth",
            });
            format!("TrackCraft {own}")
        }
        Unit::Container => {
            let kind = l.and_then(|l| l.rig.as_ref()).map(|r| r.kind.name());
            format!("TrackCraft {}", kind.unwrap_or("Container"))
        }
        Unit::Players => "TrackCraft Note Plug-ins".into(),
        Unit::Controls => "TrackCraft Plug-in Controllers".into(),
        Unit::External => "TrackCraft External Instrument".into(),
        Unit::Plugin => l
            .and_then(|l| l.plugin.as_ref())
            .map_or("Plug-in".into(), |p| p.name()),
        Unit::Modular => "TrackCraft Modular".into(),
        Unit::Sound => "TrackCraft Effects".into(),
        Unit::Insert(i) => {
            let fx = l.and_then(|l| l.chain.get(i)).map_or(Fx::Dry, |d| d.fx);
            format!("TrackCraft {fx:?}")
        }
        Unit::Quick => "TrackCraft Quick Insert".into(),
        Unit::Motion => "TrackCraft Motion".into(),
        Unit::Envelope => "TrackCraft Envelope".into(),
        Unit::Room => "TrackCraft Room Send".into(),
        Unit::Sidechain => "TrackCraft Sidechain".into(),
        Unit::Modulators => "TrackCraft Modulators".into(),
    }
}

/// What brings a device back. `samples` names the files of the track's bank,
/// and `source` the one of a simple sampler.
pub fn state(t: &Track, unit: Unit, samples: &[String], source: Option<&str>) -> Result<Value> {
    let l = &t.lane;
    Ok(match unit {
        Unit::NoteFx => json!({ "chain": t.sequence()?.fx }),
        Unit::Instrument => {
            let mut seq = t.sequence()?;
            seq.clear_notes();
            seq.fx = Chain::default();
            json!({
                "sequence": seq,
                "voice": l.voice,
                "swing": l.swing,
                "pattern": l.notes,
                "samples": samples,
                "source": source,
            })
        }
        Unit::Container => json!({ "container": l.rig }),
        Unit::External => json!({ "output": l.midi.output }),
        Unit::Players => json!({ "players": l.players }),
        Unit::Plugin | Unit::Controls => json!({}),
        Unit::Modular => json!({ "patch": l.modular }),
        Unit::Sound => json!({ "patch": l.sound }),
        Unit::Insert(i) => json!({ "device": l.chain.get(i).context("Missing device")? }),
        Unit::Quick => json!({ "fx": l.fx, "cutoff": l.cutoff }),
        Unit::Motion => json!({
            "tremolo": l.depth, "pan": l.pan_depth, "period": l.period
        }),
        Unit::Envelope => json!({}),
        Unit::Room => json!({ "send": l.send }),
        Unit::Sidechain => json!({ "dynamics": l.routing.dynamics }),
        Unit::Modulators => json!({ "modulation": l.modulation }),
    })
}
pub fn bus_state(b: &routing::Bus, unit: Unit) -> Value {
    match unit {
        Unit::Sound => json!({ "patch": b.effects }),
        Unit::Modulators => json!({ "modulation": b.modulation }),
        _ => json!({ "dynamics": b.dynamics }),
    }
}

/// How notes are played, once an instrument's state has been read.
#[derive(Clone, Debug)]
pub struct Player {
    pub seq: Sequence,
    pub voice: Voice,
    pub swing: u8,
    /// Notes of a classic one-bar pattern.
    pub pattern: Vec<(u8, u8, u8)>,
    pub samples: Vec<String>,
    pub source: Option<String>,
}
impl Player {
    /// For notes from elsewhere, at a tempo.
    pub fn plain(bpm: Bpm) -> Self {
        Self {
            seq: Sequence::new(bpm, 1),
            voice: Voice::Saw,
            swing: 0,
            pattern: vec![],
            samples: vec![],
            source: None,
        }
    }
    pub fn read(state: &Value) -> Result<Self> {
        let get = |name: &str| state.get(name).cloned().unwrap_or(Value::Null);
        let player = Self {
            seq: serde_json::from_value(get("sequence"))?,
            voice: serde_json::from_value(get("voice"))?,
            swing: serde_json::from_value(get("swing"))?,
            pattern: serde_json::from_value(get("pattern"))?,
            samples: serde_json::from_value(get("samples"))?,
            source: serde_json::from_value(get("source"))?,
        };
        ensure!(
            player.seq.valid()
                && player.seq.notes.is_empty()
                && player.swing <= 60
                && player.samples.len() <= bank::MAX_SAMPLES
                && edits::valid_notes(&player.pattern),
            "Invalid instrument settings"
        );
        Ok(player)
    }
    /// The closest sound to a General MIDI program, counted from zero.
    pub fn program(&mut self, program: u8) {
        const FAMILIES: [(Kind, &str); 16] = [
            (Kind::Fm, "Electric piano"),
            (Kind::Fm, "Glass bell"),
            (Kind::Organ, "Full drawbars"),
            (Kind::Polysynth, "Pluck"),
            (Kind::Polysynth, "Deep bass"),
            (Kind::Phase, "Bright strings"),
            (Kind::Phase, "Bright strings"),
            (Kind::Polysynth, "Soft brass"),
            (Kind::Wavetable, "Reed lead"),
            (Kind::Phase, "Hollow lead"),
            (Kind::Polysynth, "Sync lead"),
            (Kind::Polysynth, "Warm pad"),
            (Kind::Wavetable, "Moving pad"),
            (Kind::Polysynth, "Pluck"),
            (Kind::Fm, "Metal strike"),
            (Kind::Polysynth, "Wind"),
        ];
        let (kind, name) = FAMILIES[usize::from(program.min(127)) / 8];
        let all = instruments::factory(kind);
        if let Some(p) = all.into_iter().find(|p| p.name == name) {
            self.seq.play_with(p);
        }
    }
}

/// Put a device back on a track. Instruments and note effects are read before
/// the track exists, with its notes.
pub fn restore(l: &mut Lane, unit: Unit, on: bool, state: &Value) -> Result<()> {
    let get = |name: &str| state.get(name).cloned().unwrap_or(Value::Null);
    match unit {
        Unit::NoteFx | Unit::Instrument | Unit::Plugin | Unit::Controls | Unit::Envelope => {}
        Unit::Players => {
            let players: Vec<hosted::Player> = serde_json::from_value(get("players"))?;
            let mut test = l.clone();
            test.players = players;
            ensure!(test.valid_plugins(), "Invalid note plug-ins");
            *l = test;
        }
        Unit::Container => {
            let mut rig: Box<rig::Rig> = serde_json::from_value(get("container"))?;
            rig.on = on;
            let mut test = l.clone();
            test.rig = Some(rig);
            ensure!(test.valid_studio_settings(), "Invalid container");
            *l = test;
        }
        Unit::External => {
            let mut midi = l.midi.clone();
            midi.output = serde_json::from_value(get("output"))?;
            ensure!(midi.valid(), "Invalid MIDI connection");
            l.midi = midi;
        }
        Unit::Modular => {
            let mut p: modular::Patch = serde_json::from_value(get("patch"))?;
            ensure!(p.valid(), "Invalid modular patch");
            p.enabled = on;
            l.modular = p;
        }
        Unit::Sound => l.sound = effects(state, on)?,
        Unit::Insert(_) => {
            let mut d: Device = serde_json::from_value(get("device"))?;
            d.enabled = on;
            let mut test = l.clone();
            test.chain.push(d);
            ensure!(test.valid_studio_settings(), "Invalid insert settings");
            *l = test;
        }
        Unit::Quick => {
            let cutoff: f64 = serde_json::from_value(get("cutoff"))?;
            ensure!((30. ..=20000.).contains(&cutoff), "Invalid filter settings");
            (l.fx, l.cutoff) = (serde_json::from_value(get("fx"))?, cutoff);
        }
        Unit::Motion => {
            let mut test = l.clone();
            test.depth = serde_json::from_value(get("tremolo"))?;
            test.pan_depth = serde_json::from_value(get("pan"))?;
            test.period = serde_json::from_value(get("period"))?;
            ensure!(test.valid_studio_settings(), "Invalid motion settings");
            *l = test;
        }
        Unit::Room => {
            let send: f64 = serde_json::from_value(get("send"))?;
            ensure!((0. ..=1.).contains(&send), "Invalid room send");
            l.send = send;
        }
        Unit::Sidechain => l.routing.dynamics = dynamics(state)?,
        Unit::Modulators => l.modulation = modulators(state)?,
    }
    Ok(())
}
pub fn effects(state: &Value, on: bool) -> Result<sound::Patch> {
    let patch = state.get("patch").cloned().unwrap_or(Value::Null);
    let mut p: sound::Patch = serde_json::from_value(patch)?;
    ensure!(p.valid(), "Invalid effect settings");
    p.enabled = on;
    Ok(p)
}
pub fn modulators(state: &Value) -> Result<Modulators> {
    let m = state.get("modulation").cloned().unwrap_or(Value::Null);
    let m: Modulators = serde_json::from_value(m)?;
    ensure!(m.valid(), "Invalid modulators");
    Ok(m)
}
pub fn dynamics(state: &Value) -> Result<routing::Dynamics> {
    let d = state.get("dynamics").cloned().unwrap_or(Value::Null);
    let d: routing::Dynamics = serde_json::from_value(d)?;
    ensure!(d.valid(), "Invalid sidechain settings");
    Ok(d)
}

/// A setting of one of the exchange format's own devices.
pub type Setting = (&'static str, f64);
/// Equalizers, compressors, gates and limiters that every program knows, as a
/// module. Settings outside its range are held at the end of it.
pub fn known(kind: sound::Kind, settings: &[Setting]) -> sound::Module {
    let mut m = sound::Module::new(kind);
    for (name, value) in settings {
        let i = kind.specs().iter().position(|s| s.name == *name);
        if let Some((i, spec)) = i.and_then(|i| Some((i, kind.specs().get(i)?))) {
            m.params[i] = spec.value(spec.norm(*value as f32));
        }
    }
    m
}
/// The plain value that an insert's knob had, for other programs to show.
pub fn shown(s: &Session, owner: Owner, p: &Param) -> Option<(String, f32)> {
    let info = automation::info(s, owner, p)?;
    let value = automation::read(s, owner, p)?;
    let name = match p {
        Param::Insert { knob, .. } if *knob != Knob::Amount => info.name,
        _ => info.label(),
    };
    Some((name, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::modulation::{self, Home, Kind as Mover, Modulator, MAX_ROUTES};

    /// A track with these sound devices and patch modules.
    fn with(sounds: &[sound::Kind], modules: &[modular::Kind]) -> Result<Session> {
        let mut t = create("Track".into(), |w| {
            w.write_sample(0f32)?;
            Ok(w.write_sample(0f32)?)
        })?;
        let p = &mut t.lane.sound;
        p.enabled = true;
        for kind in sounds {
            p.insert(p.len().checked_sub(1), sound::Module::new(*kind))?;
        }
        t.lane.modular.enabled = !modules.is_empty();
        for &kind in modules {
            t.lane.modular.add(modular::Node::new(kind))?;
        }
        Ok(Session {
            tracks: vec![t],
            ..Session::default()
        })
    }
    /// Move all of a track's parameters of one device by modulators at home on
    /// it, and find each of them in the engine, the files and the lists.
    fn walk(s: &Session, unit: Unit, home: Home, specs: usize, what: &str) -> Result<usize> {
        let owner = Owner::Track(0);
        let known = modulation::homes(s, owner);
        assert!(known.iter().any(|h| h.0 == home), "{what} has no home");
        assert!(modulation::stands(&s.tracks[0].lane, home), "{what}");
        let mine = |p: &Param| match (home, p) {
            (Home::Module(id), Param::Module { module, .. }) => *module == id,
            (Home::Notes(id), Param::Notes { effect, .. } | Param::NoteNode { effect, .. }) => {
                *effect == id
            }
            (Home::Patch, Param::Node { .. }) => true,
            _ => false,
        };
        let mut held = params(s, owner, unit);
        held.retain(mine);
        assert_eq!(held.len(), specs, "{what} has settings without an address");
        let mut moved = s.clone();
        let mut count = 0;
        let mut id = 0;
        for p in &held {
            let info = automation::info(s, owner, p);
            let info = info.with_context(|| format!("{what} {p:?} says nothing"))?;
            assert!(!info.name.is_empty() && automation::read(s, owner, p).is_some());
            let label = format!("{what} {}", info.label());
            if modulation::refusal(s, owner, p).is_some() {
                let m = Modulator::new(Mover::Macro, home);
                let mut s = s.clone();
                let id = modulation::all_mut(&mut s, owner).unwrap().add(m)?;
                assert!(modulation::assign(&mut s, owner, id, 0, p, 0.3).is_err());
                continue;
            }
            if count % MAX_ROUTES == 0 {
                let mut m = Modulator::new(Mover::Macro, home);
                m.params[0] = 1.;
                id = modulation::all_mut(&mut moved, owner).unwrap().add(m)?;
            }
            count += 1;
            modulation::assign(&mut moved, owner, id, 0, p, 0.3).context(label)?;
        }
        // Every one of them has a line in the engine that a modulator moves.
        let lines = crate::audio::swayed(&moved)?;
        assert_eq!(lines, count, "{what} is not moved in every way");
        Ok(count)
    }

    #[test]
    fn what_came_in_the_last_rounds_is_counted_last() -> Result<()> {
        use sound::Kind::*;
        let kinds = [Echo, Chorus, DelayPlus, Flanger, FourTap, Phaser, Gain, Tremolo];
        let s = with(&kinds, &[])?;
        let owner = Owner::Track(0);
        let all: Vec<_> = params(&s, owner, Unit::Sound)
            .iter()
            .filter_map(|p| match p {
                Param::Module { kind, param, .. } => {
                    Some((*kind, kind.specs()[*param as usize].name))
                }
                _ => None,
            })
            .collect();
        let end = [
            (DelayPlus, "Blur"),
            (FourTap, "Blur"),
            (Echo, "In time"),
            (Chorus, "Sync"),
            (Chorus, "Beats"),
            (Chorus, "Phase"),
            (DelayPlus, "In time"),
            (Flanger, "Sync"),
            (Flanger, "Beats"),
            (Flanger, "Phase"),
            (FourTap, "In time"),
            (Phaser, "Phase"),
            (Tremolo, "Phase"),
        ];
        assert!(all.ends_with(&end), "{all:?}");
        Ok(())
    }
    #[test]
    fn every_setting_of_every_sound_device_can_be_modulated_and_exchanged() -> Result<()> {
        let mut count = 0;
        for kind in sound::Kind::ALL {
            let s = with(&[kind], &[])?;
            let id = s.tracks[0].lane.sound.modules[0].id;
            let (home, specs) = (Home::Module(id), kind.specs().len());
            count += walk(&s, Unit::Sound, home, specs, kind.name())?;
        }
        assert!(count > 400, "{count}");
        Ok(())
    }
    #[test]
    fn every_setting_of_every_note_effect_can_be_modulated_and_exchanged() -> Result<()> {
        use crate::session::notefx::{Device, Kind};
        let mut count = 0;
        for kind in Kind::ALL {
            let mut s = with(&[], &[])?;
            let mut d = Device::new(kind);
            d.pattern();
            d.id = 5;
            let all = match d.patch.as_ref() {
                Some(p) => p.patch().nodes.iter().map(|n| n.params.len()).sum(),
                None => d.settings().count(),
            };
            let mut q = Sequence::new(120, 1);
            q.fx.0.push(d);
            s.tracks[0].lane.sequence = Some(q);
            count += walk(&s, Unit::NoteFx, Home::Notes(5), all, kind.name())?;
        }
        assert!(count > 300, "{count}");
        Ok(())
    }
    #[test]
    fn every_setting_of_every_patch_module_can_be_modulated_and_exchanged() -> Result<()> {
        use modular::Kind;
        let mut count = 0;
        // With a source and an output around it, so that the patch runs.
        for kind in Kind::ALL.iter().copied() {
            let mut s = with(&[], &[Kind::Constant, Kind::Output, kind])?;
            let p = &mut s.tracks[0].lane.modular;
            p.connect(modular::Cable {
                from: 0,
                output: 0,
                to: 1,
                input: 0,
                amount: 1.,
            })?;
            let all = p.nodes.iter().map(|n| n.params.len()).sum();
            count += walk(&s, Unit::Modular, Home::Patch, all, kind.name())?;
        }
        assert!(count > 1000, "{count}");
        Ok(())
    }
}
